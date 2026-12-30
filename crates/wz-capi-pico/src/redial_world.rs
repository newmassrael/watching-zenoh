// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! Sessions of the simulated world (`crate::sim_world`) whose stream the program's stack loses,
//! by a send that fails, a reset or a close: the session that dialled the stream dials it again as
//! its reconnect policy says, as `zext/transport.h` promises a dialled session, and a listener
//! takes that dial as it took the first; a session whose policy dials no lost endpoint again (a
//! peer by its mode, any session under `none`) dials it no more, and a session the application
//! drives is not due again at once for want of a link.

use core::ffi::CStr;

use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
use crate::result::{ZResult, Z_OK};
use crate::session::{engine_held, session_handle};
use crate::session_step::{zext_session_step, zext_session_step_report_t};
use crate::sim_world::{Fault, Node, World};
use crate::{
    z_put, z_put_options_default, z_put_options_t, z_session_loan, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t,
};

/// Every way the world's stack loses a stream.
const FAULTS: [Fault; 4] = [
    Fault::SendFails,
    Fault::SendFailsWithin,
    Fault::Reset,
    Fault::Closed,
];

/// How many links of `node`'s session are up.
fn faces_up(node: &Node) -> usize {
    // SAFETY: a session of the world's, whose handle stands while the test holds the node.
    unsafe { session_handle(z_session_loan(node.place())) }
        .map_or(0, |handle| engine_held(handle).faces_up())
}

/// A put of one byte on `demo/a` on `node`'s session under congestion control `BLOCK`, a put
/// that waits for room rather than drop, and what it answered.
fn put(node: &Node) -> ZResult {
    let mut owned = z_owned_bytes_t::null_value();
    // SAFETY: every pointer is to a live value of this frame or the node's session; the payload
    // starts null and the put consumes it.
    unsafe {
        assert_eq!(
            crate::bytes::z_bytes_copy_from_buf(&mut owned, b"v".as_ptr(), 1),
            Z_OK
        );
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
        let mut payload = z_moved_bytes_t { _this: owned };
        let mut options = core::mem::MaybeUninit::<z_put_options_t>::uninit();
        z_put_options_default(options.as_mut_ptr());
        (*options.as_mut_ptr()).congestion_control = crate::qos::Z_CONGESTION_CONTROL_BLOCK;
        z_put(
            z_session_loan(node.place()),
            z_view_keyexpr_loan(&key),
            &mut payload,
            options.as_ptr(),
        )
    }
}

/// The program goes on writing on `node`'s session: three puts, the world turned after each, as
/// the program's stack reports and the session's read task runs between two calls of a program. A
/// put that finds no room on its link waits for a turn, which no other thread of a test makes.
fn puts(world: &World, node: &Node) {
    for _ in 0..3 {
        let _ = put(node);
        world.turn();
    }
}

/// Whether the next session queues the least a link queues (`least_room`), each answer a build
/// has.
const LEAST_ROOMS: &[bool] = if cfg!(feature = "config-limits") {
    &[false, true]
} else {
    &[false]
};

/// Have the next session `world` opens queue the least a link queues of what the program hands
/// in, one whole frame (`APP_LINK_QUEUE_BYTES`), where `least`.
fn least_room(world: &World, least: bool) {
    #[cfg(feature = "config-limits")]
    if least {
        world.limit_next_open(&format!("APP_LINK_QUEUE_BYTES={}", crate::sim_world::FRAME));
    }
    #[cfg(not(feature = "config-limits"))]
    let _ = (world, least);
}

/// When `node`'s session is next due, in milliseconds, as a step of it on the test's thread
/// reports.
fn next_due_ms(node: &Node) -> u32 {
    let mut report = zext_session_step_report_t::default();
    // SAFETY: a session of the world's, on the test's thread, which steps it, and a report of this
    // frame.
    let stepped = unsafe { zext_session_step(z_session_loan(node.place()), 0, &mut report) };
    assert_eq!(stepped, Z_OK);
    report.next_due_ms
}

/// What a step of `node`'s session on the test's thread answers, with no report.
fn step_answer(node: &Node) -> ZResult {
    // SAFETY: a session of the world's, on the test's thread, which steps it.
    unsafe { zext_session_step(z_session_loan(node.place()), 0, core::ptr::null_mut()) }
}

/// The modes a dialler of these tests is opened in: a client, whose mode dials a lost endpoint
/// again, and, where the build reads a stated policy and carries a pace past a mode's, a peer that
/// states it does.
const DIALLERS: &[bool] = if cfg!(all(feature = "config-policy", feature = "reconnect-pace")) {
    &[false, true]
} else {
    &[false]
};

/// Have the next session `world` opens state the session policies `stated`, each a key and its
/// value.
#[cfg(feature = "config-policy")]
pub(crate) fn policies_next_open(world: &World, stated: &'static [(&'static CStr, &'static CStr)]) {
    world.configure_next_open(move |config| {
        for (key, value) in stated {
            // SAFETY: the config the open is about to consume, loaned, and C strings.
            let told = unsafe {
                crate::config_policy::zext_config_set_policy(config, key.as_ptr(), value.as_ptr())
            };
            assert_eq!(told, Z_OK, "a test build's domain holds {key:?} {value:?}");
        }
    });
}

/// Have the next session `world` opens be a peer where `peer`, and dial a lost endpoint again at
/// once and every reconnect interval after whatever its mode: a client does by its mode
/// (`as-mode`), and a peer is opened under `at-once-then-interval` (`DIALLERS` holds a peer
/// only where the build reads it).
fn dialler_next_open(world: &World, peer: bool) {
    if peer {
        world.peer_next_open();
        #[cfg(all(feature = "config-policy", feature = "reconnect-pace"))]
        policies_next_open(world, &[(c"reconnect", c"at-once-then-interval")]);
    }
}

/// The wait between rounds of dials after a loss with nothing stated (`RECONNECT_INTERVAL_MS`),
/// zenoh-pico's reopen period.
fn reconnect_interval_ms() -> u64 {
    wz_session_core::limits::SessionLimits::defaults().reconnect_interval_ms() as u64
}

/// A session, a peer under `at-once-then-interval` or a client, that dialled the listening session,
/// driven by the library or by the application, loses its stream to each fault, and the program is
/// asked for a dial again, which comes up on the listener. The CONTROL is the one dial before the
/// loss. Turned red by a dialler that dials a lost endpoint no more.
#[test]
fn a_dialler_whose_stream_is_lost_dials_it_again() {
    for fault in FAULTS {
        for (driven, peer, &least) in [true, false].into_iter().flat_map(|driven| {
            DIALLERS
                .iter()
                .flat_map(move |&peer| LEAST_ROOMS.iter().map(move |least| (driven, peer, least)))
        }) {
            let world = World::new();
            let listening = world.listening();
            dialler_next_open(&world, peer);
            least_room(&world, least);
            let dialling = if driven {
                world.driven()
            } else {
                world.dialling()
            };
            world.turns_until("the link to come up", || {
                faces_up(&dialling) == 1 && faces_up(&listening) == 1
            });
            let case = format!("{fault:?}, driven {driven}, peer {peer}, least room {least}");
            assert_eq!(world.dials(), 1, "CONTROL: {case}");
            world.fault(&dialling, fault);
            // The first put's send would block where the send fails, and each after the loss
            // finds no link.
            puts(&world, &dialling);
            let again = world.turn_until(|| {
                world.dials() == 2 && faces_up(&dialling) == 1 && faces_up(&listening) == 1
            });
            assert!(
                again,
                "{case}: the dialler dialled again ({} dials, {} faces up, next due {} ms)",
                world.dials(),
                faces_up(&dialling),
                next_due_ms(&dialling)
            );
            world.end([dialling, listening]);
        }
    }
}

/// When a session dials again after its dialled stream was lost to `fault`, and each round of
/// dials after: the session, a peer where `peer` and driven by the application where `driven`,
/// is opened with `open` having its way with the world, and every dial after the loss is refused.
/// Answers how long after the loss the first dial went, and the waits between the next three.
fn redial_cadence(
    fault: Fault,
    driven: bool,
    peer: bool,
    open: impl FnOnce(&World),
) -> (u64, [u64; 3]) {
    let world = World::new();
    let listening = world.listening();
    if peer {
        world.peer_next_open();
    }
    open(&world);
    let dialling = if driven {
        world.driven()
    } else {
        world.dialling()
    };
    world.turns_until("the link to come up", || {
        faces_up(&dialling) == 1 && faces_up(&listening) == 1
    });
    assert_eq!(
        world.dials(),
        1,
        "CONTROL: {fault:?}, driven {driven}, peer {peer}"
    );
    world.refuse_dials();
    world.fault(&dialling, fault);
    puts(&world, &dialling);
    // A send that fails is told at a later pass than the fault, so the loss is timed where the
    // session holds no link any more.
    world.turns_until("the loss", || faces_up(&dialling) == 0);
    let lost_at = world.now_ms();
    world.turns_until("the first dial after the loss", || world.dials() == 2);
    let first = world.now_ms() - lost_at;
    let mut rounds = [0; 3];
    for (round, wait) in (3..).zip(rounds.iter_mut()) {
        let refused_at = world.now_ms();
        world.turns_until("the next round of dials", || world.dials() == round);
        *wait = world.now_ms() - refused_at;
    }
    world.end([dialling, listening]);
    (first, rounds)
}

/// A client with nothing stated, driven by the library or by the application, whose dialled
/// stream is lost to each fault dials it again in the turn it was lost, with the world's time
/// where the loss left it, and once that dial is refused dials again exactly the reconnect
/// interval later, round after round: zenoh-pico's reopen task, spawned at the loss and woken
/// that period after each failed open. Turned red by a loss that waits before it dials, and by a
/// round that waits another period than `RECONNECT_INTERVAL_MS` or grows its wait.
#[test]
fn a_client_dials_a_lost_stream_in_the_turn_of_the_loss_and_each_interval_after() {
    let interval = reconnect_interval_ms();
    for fault in FAULTS {
        for driven in [true, false] {
            assert_eq!(
                redial_cadence(fault, driven, false, |_| {}),
                (0, [interval; 3]),
                "{fault:?}, driven {driven}"
            );
        }
    }
}

/// Under each reconnect value that dials again, a session of either mode, driven by the library
/// or by the application, whose dialled stream is lost to each fault dials it first when its
/// value says (in the turn of the loss under at-once-then-interval and under immediate-backoff,
/// which this build has no connect schedule to grow; one interval after it under fixed-interval;
/// the lease the session states after it under after-peer-lease) and then every reconnect
/// interval. Turned red by a value read as another, or by the mode read past as-mode.
#[cfg(all(feature = "config-policy", feature = "reconnect-pace"))]
#[test]
fn each_reconnect_value_dials_a_lost_stream_at_its_own_waits() {
    let interval = reconnect_interval_ms();
    let lease_ms = wz_session_core::limits::SessionLimits::defaults().pico_lease_ms() as u64;
    let values: [(&'static [(&'static CStr, &'static CStr)], u64); 4] = [
        (&[(c"reconnect", c"at-once-then-interval")], 0),
        (&[(c"reconnect", c"immediate-backoff")], 0),
        (&[(c"reconnect", c"fixed-interval")], interval),
        (&[(c"reconnect", c"after-peer-lease")], lease_ms),
    ];
    assert_ne!(
        lease_ms, interval,
        "CONTROL: the lease is told apart from the interval"
    );
    for (stated, first) in values {
        for fault in FAULTS {
            for (driven, peer) in [(true, true), (false, false), (false, true)] {
                assert_eq!(
                    redial_cadence(fault, driven, peer, |world| policies_next_open(
                        world, stated
                    )),
                    (first, [interval; 3]),
                    "{stated:?}, {fault:?}, driven {driven}, peer {peer}"
                );
            }
        }
    }
}

/// A session that dials a lost endpoint no more, a peer with nothing stated and a peer or a client
/// under reconnect none, that dialled the listening session, driven by the library or by the
/// application, loses its stream to each fault and dials it no more, past the period a redial
/// would wait. A peer goes on, and a step of it never reports it due again at once, which would
/// have an application that drives it spin; a client, left with no link and none to dial, ends its
/// session, which a step of it then answers. The CONTROL is the one dial before the loss. Turned
/// red by a peer that dials again by default, by `none` left unread, and by a peer with no link
/// to dial reporting itself due at once.
#[test]
fn a_session_that_does_not_redial_dials_a_lost_stream_no_more_and_is_not_due_at_once() {
    #[cfg(all(feature = "config-policy", feature = "reconnect-pace"))]
    const NONE: &[(&CStr, &CStr)] = &[(c"reconnect", c"none")];
    // Each a peer where it holds, and the policies its open states.
    #[cfg(all(feature = "config-policy", feature = "reconnect-pace"))]
    let cases: &[(bool, &'static [(&'static CStr, &'static CStr)])] =
        &[(true, &[]), (true, NONE), (false, NONE)];
    #[cfg(not(all(feature = "config-policy", feature = "reconnect-pace")))]
    let cases: &[(bool, &'static [(&'static CStr, &'static CStr)])] = &[(true, &[])];
    for fault in FAULTS {
        for driven in [true, false] {
            for &(peer, stated) in cases {
                let world = World::new();
                let listening = world.listening();
                if peer {
                    world.peer_next_open();
                }
                #[cfg(feature = "config-policy")]
                policies_next_open(&world, stated);
                let dialling = if driven {
                    world.driven()
                } else {
                    world.dialling()
                };
                world.turns_until("the link to come up", || {
                    faces_up(&dialling) == 1 && faces_up(&listening) == 1
                });
                let case = format!("{fault:?}, driven {driven}, peer {peer}, {stated:?}");
                assert_eq!(world.dials(), 1, "CONTROL: {case}");
                world.fault(&dialling, fault);
                puts(&world, &dialling);
                assert!(
                    world.turn_until(|| faces_up(&dialling) == 0),
                    "{case}: the session saw its link go"
                );
                // Past the period a redial waits, twice over.
                for _ in 0..4 {
                    world.advance_ms(600);
                    let _ = world.turn_until(|| world.dials() == 2);
                    if driven && !peer {
                        assert_eq!(
                            step_answer(&dialling),
                            crate::result::Z_ERR_SESSION_CLOSED,
                            "{case}: a client with no link and none to dial ends its session"
                        );
                    } else if driven {
                        assert_ne!(
                            next_due_ms(&dialling),
                            0,
                            "{case}: a session with nothing to dial is due at once"
                        );
                    }
                }
                assert_eq!(
                    (world.dials(), faces_up(&dialling)),
                    (1, 0),
                    "{case}: a session that does not redial dialled again"
                );
                world.end([dialling, listening]);
            }
        }
    }
}

/// The listening session, driven by the library or by the application, loses the stream it
/// accepted to each fault; the session that dialled it, a client or a peer under
/// `at-once-then-interval`, dials again, and the
/// listener takes that dial and its face comes up again. The CONTROL is the one dial before the
/// loss. Turned red by a peer dialler that dials no more, and by a listener that takes no dial
/// once a stream it accepted failed.
#[test]
fn a_listener_whose_accepted_stream_is_lost_takes_the_dial_again() {
    for fault in FAULTS {
        for driven in [false, true] {
            for &peer in DIALLERS {
                let world = World::new();
                let listening = if driven {
                    let listening = world.listening_late();
                    world.report_listen(true);
                    listening
                } else {
                    world.listening()
                };
                dialler_next_open(&world, peer);
                let dialling = world.dialling();
                world.turns_until("the dialler's link to come up", || {
                    faces_up(&dialling) == 1 && faces_up(&listening) == 1
                });
                assert_eq!(world.dials(), 1, "CONTROL: {fault:?}, driven {driven}");
                world.fault(&listening, fault);
                let again = world.turn_until(|| {
                    world.dials() == 2 && faces_up(&dialling) == 1 && faces_up(&listening) == 1
                });
                assert!(
                    again,
                    "{fault:?}, driven {driven}, peer {peer}: the listener took the dial again \
                     ({} dials, {} faces up, next due {} ms)",
                    world.dials(),
                    faces_up(&listening),
                    next_due_ms(&listening)
                );
                world.end([dialling, listening]);
            }
        }
    }
}

/// Count a sample the subscriber of the test below heard.
unsafe extern "C" fn count_sample(
    _sample: *const crate::pubsub::z_loaned_sample_t,
    context: *mut core::ffi::c_void,
) {
    // SAFETY: the context is the test's counter, which outlives the subscriber.
    unsafe { &*context.cast::<core::sync::atomic::AtomicUsize>() }
        .fetch_add(1, core::sync::atomic::Ordering::SeqCst);
}

/// How long, on the world's clock, a put of the dialling session may go unheard by the listener's
/// subscriber after the dialler lost its stream: past the listener's lease, by which it lets go of
/// a link that carries nothing more, and two reopen periods after it.
const HEARD_AGAIN_WITHIN_MS: u64 = 14_000;

/// How long the dialler goes on putting once a put was heard again (`heard_again`): several
/// reopen periods, each of which a link that ends at its first frame would be dialled again in.
const HELD_FOR_MS: u64 = 5_000;

/// What `heard_again` found.
struct Heard {
    /// How long after the loss a put was heard again; `None` past `HEARD_AGAIN_WITHIN_MS`.
    after_ms: Option<u64>,
    /// The dials the world was asked for, `HELD_FOR_MS` after that.
    dials: usize,
    /// Whether the dialler held a link then.
    up: bool,
    /// How many `OpenAck`s the world carried renumbered.
    renumbered: usize,
}

/// A listening session whose subscriber counts what it hears, and a session, a peer where `peer`,
/// that dialled it once `before_dial` had its way with the world, and put until a put was heard.
/// The dialler then loses its stream as `lose` makes it lose it and puts every 100 ms of the
/// world's time: when after the loss a put was heard again, if within `HEARD_AGAIN_WITHIN_MS`; then
/// for `HELD_FOR_MS` more, at the end of which how many dials the world was asked for, whether the
/// dialler holds a link, and how many `OpenAck`s the world carried renumbered.
fn heard_again(
    peer: bool,
    before_dial: impl FnOnce(&World),
    lose: impl FnOnce(&World, &Node),
) -> Heard {
    use core::sync::atomic::{AtomicUsize, Ordering};
    let heard = AtomicUsize::new(0);
    let world = World::new();
    let listening = world.listening();
    // SAFETY: every pointer is to a live value of this frame or the listener's session; the
    // session, which holds the subscriber, ends below, before the counter.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
        let mut closure = crate::pubsub::z_moved_closure_sample_t {
            _this: crate::pubsub::z_owned_closure_sample_t {
                context: core::ptr::from_ref(&heard).cast_mut().cast(),
                call: Some(count_sample),
                drop: None,
            },
        };
        assert_eq!(
            crate::z_declare_background_subscriber(
                z_session_loan(listening.place()),
                z_view_keyexpr_loan(&key),
                &mut closure,
                core::ptr::null(),
            ),
            Z_OK
        );
    }
    dialler_next_open(&world, peer);
    before_dial(&world);
    let dialling = world.dialling();
    world.turns_until("the link to come up", || {
        faces_up(&dialling) == 1 && faces_up(&listening) == 1
    });
    world.turns_until("a put heard before the loss", || {
        let _ = put(&dialling);
        heard.load(Ordering::SeqCst) > 0
    });
    lose(&world, &dialling);
    puts(&world, &dialling);
    world.turns_until("the loss", || faces_up(&dialling) == 0);
    let lost_at = world.now_ms();
    let before = heard.load(Ordering::SeqCst);
    let mut heard_after = None;
    while world.now_ms() - lost_at <= HEARD_AGAIN_WITHIN_MS {
        world.advance_ms(100);
        let _ = put(&dialling);
        world.turn();
        if heard.load(Ordering::SeqCst) > before {
            heard_after = Some(world.now_ms() - lost_at);
            break;
        }
    }
    let held_from = world.now_ms();
    while world.now_ms() - held_from < HELD_FOR_MS {
        world.advance_ms(100);
        let _ = put(&dialling);
        world.turn();
    }
    let heard = Heard {
        after_ms: heard_after,
        dials: world.dials(),
        up: faces_up(&dialling) == 1,
        renumbered: world.renumbered(),
    };
    world.end([dialling, listening]);
    heard
}

/// A payload holding `bytes`, moved.
fn moved(bytes: &[u8]) -> z_moved_bytes_t {
    let mut owned = z_owned_bytes_t::null_value();
    // SAFETY: a place of this frame, and bytes that outlive the call.
    let copied =
        unsafe { crate::bytes::z_bytes_copy_from_buf(&mut owned, bytes.as_ptr(), bytes.len()) };
    assert_eq!(copied, Z_OK);
    z_moved_bytes_t { _this: owned }
}

/// A publisher's put with no options is sent from the plan its publisher kept once a put of it was
/// heard, spends its payload, and is heard as one with the default options is, which goes from the
/// plan too. One of several pieces is sent from the plan at the door as one of one piece is. One
/// with no payload, or with one an earlier put spent, is sent as a put of no bytes. Turned red by a bare put that keeps its payload,
/// is sent twice, or never reaches its plan, by one of several pieces left to the family, or by one of no payload
/// refused.
// Only a build whose sessions two threads may use keeps a plan of its writes (`wz_plans`).
#[cfg(feature = "multi-thread")]
#[test]
fn a_bare_put_of_a_publisher_is_sent_from_its_plan_and_spends_its_payload() {
    use crate::pubsub::send_rows::kept;
    use core::sync::atomic::{AtomicUsize, Ordering};
    let heard = AtomicUsize::new(0);
    let world = World::new();
    let listening = world.listening();
    let dialling = world.dialling();
    world.turns_until("the link to come up", || {
        faces_up(&dialling) == 1 && faces_up(&listening) == 1
    });
    // SAFETY: every pointer is to a live value of this frame or of a session of the world's; each
    // moved value is moved once; the publisher is let go of before the sessions, and those before
    // the counter.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
        let mut closure = crate::pubsub::z_moved_closure_sample_t {
            _this: crate::pubsub::z_owned_closure_sample_t {
                context: core::ptr::from_ref(&heard).cast_mut().cast(),
                call: Some(count_sample),
                drop: None,
            },
        };
        assert_eq!(
            crate::z_declare_background_subscriber(
                z_session_loan(listening.place()),
                z_view_keyexpr_loan(&key),
                &mut closure,
                core::ptr::null(),
            ),
            Z_OK
        );
        let mut publisher: crate::pubsub::z_owned_publisher_t = core::mem::zeroed();
        assert_eq!(
            crate::pubsub::z_declare_publisher(
                z_session_loan(dialling.place()),
                &mut publisher,
                z_view_keyexpr_loan(&key),
                core::ptr::null(),
            ),
            Z_OK
        );
        let loaned = crate::pubsub::z_publisher_loan(&publisher);
        let bare = |bytes: &[u8]| {
            let mut payload = moved(bytes);
            let answer = crate::pubsub::z_publisher_put(loaned, &mut payload, core::ptr::null());
            assert!(payload._this.handle.is_null(), "the payload is spent");
            answer
        };
        world.turns_until("a bare put from its plan", || {
            assert_eq!(bare(b"v"), Z_OK);
            kept() > 0
        });
        world.turns_until("the puts before it", || {
            let before = heard.load(Ordering::SeqCst);
            world.turn();
            heard.load(Ordering::SeqCst) == before
        });
        let (sent, before) = (kept(), heard.load(Ordering::SeqCst));
        assert_eq!(bare(&[7; 200]), Z_OK);
        assert_eq!(kept(), sent + 1, "from the plan");
        world.turns_until("the bare put", || {
            heard.load(Ordering::SeqCst) == before + 1
        });

        let mut options = core::mem::zeroed::<crate::pubsub::z_publisher_put_options_t>();
        crate::pubsub::z_publisher_put_options_default(&mut options);
        let mut payload = moved(b"v");
        let answer = crate::pubsub::z_publisher_put(loaned, &mut payload, &options);
        assert_eq!(answer, Z_OK);
        world.turns_until("the put with options", || {
            heard.load(Ordering::SeqCst) == before + 2
        });

        assert_eq!(kept(), sent + 2, "the put with the default options");

        assert!(payload._this.handle.is_null(), "the payload is spent");
        for none in [core::ptr::null_mut(), &raw mut payload] {
            assert_eq!(
                crate::pubsub::z_publisher_put(loaned, none, core::ptr::null()),
                Z_OK
            );
        }
        world.turns_until("the puts of no bytes", || {
            heard.load(Ordering::SeqCst) == before + 4
        });
        let sent = kept();

        // The delete leaves its own row as the last the family's body was handed.
        assert_eq!(
            crate::pubsub::z_publisher_delete(loaned, core::ptr::null()),
            Z_OK
        );
        let handed = crate::pubsub::send_rows::handed();
        let mut pieces = moved(b"ab");
        let mut writer: crate::serde::z_owned_bytes_writer_t = core::mem::zeroed();
        assert_eq!(crate::serde::z_bytes_writer_empty(&mut writer), Z_OK);
        let into = crate::serde::z_bytes_writer_loan_mut(&mut writer);
        for piece in [&mut pieces, &mut moved(b"cd")] {
            assert_eq!(crate::serde::z_bytes_writer_append(into, piece), Z_OK);
        }
        crate::serde::z_bytes_writer_finish(
            core::ptr::from_mut(&mut writer).cast(),
            &mut pieces._this,
        );
        let held = crate::bytes::bytes_ref(core::ptr::from_ref(&pieces._this).cast());
        assert_eq!(held.map(|bytes| bytes.pieces()), Some(2), "two pieces");
        assert_eq!(
            crate::pubsub::z_publisher_put(loaned, &mut pieces, core::ptr::null()),
            Z_OK
        );
        assert!(pieces._this.handle.is_null(), "the payload is spent");
        assert_eq!(kept(), sent + 2, "the delete and the pieces from the plan");
        assert_eq!(
            crate::pubsub::send_rows::handed(),
            handed,
            "the pieces at the door, not by the family's body"
        );
        world.turns_until("the pieces", || heard.load(Ordering::SeqCst) == before + 6);
        crate::pubsub::z_publisher_drop(crate::pubsub::z_publisher_move(&mut publisher));
    }
    world.end([dialling, listening]);
}

/// What the subscriber of the test below heard of a write: its kind, its payload, its time, the
/// length of its attachment and its encoding's text.
type HeardWrite = (
    crate::pubsub::z_sample_kind_t,
    Vec<u8>,
    Option<u64>,
    Option<usize>,
    String,
);

/// Keep what a sample carries in the test's list.
unsafe extern "C" fn keep_write(
    sample: *const crate::pubsub::z_loaned_sample_t,
    context: *mut core::ffi::c_void,
) {
    // SAFETY: the context is the test's list, which outlives the subscriber, and the sample is
    // loaned for the call, with everything read of it.
    unsafe {
        let payload = crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(sample));
        let payload = payload.and_then(|bytes| bytes.flat()).unwrap_or_default();
        let ts = crate::pubsub::z_sample_timestamp(sample);
        let time = (!ts.is_null()).then(|| crate::pubsub::z_timestamp_ntp64_time(ts));
        let attached = crate::bytes::bytes_ref(crate::pubsub::z_sample_attachment(sample));
        let mut text: crate::abi::z_owned_string_t = core::mem::zeroed();
        let named = crate::encoding::z_encoding_to_string(
            crate::pubsub::z_sample_encoding(sample),
            &mut text,
        );
        assert_eq!(named, Z_OK);
        let loaned = crate::bytes::z_string_loan(&text);
        let encoding = core::slice::from_raw_parts(
            crate::bytes::z_string_data(loaned).cast::<u8>(),
            crate::bytes::z_string_len(loaned),
        );
        let heard = &*context.cast::<wz_host_sync::Mutex<Vec<HeardWrite>>>();
        heard.lock().push((
            crate::pubsub::z_sample_kind(sample),
            payload.to_vec(),
            time,
            attached.map(|bytes| bytes.len()).filter(|len| *len > 0),
            String::from_utf8(encoding.to_vec()).unwrap(),
        ));
        crate::bytes::z_string_drop(core::ptr::from_mut(&mut text).cast());
    }
}

/// Every write of a publisher declared with an encoding is sent from the plan its first put made: a
/// put with NULL options and one with an attachment carry the publisher's encoding, one that brings
/// an encoding carries its own, and a delete goes too.
/// Turned red by a plan that a put bringing nothing is sent from without the encoding
/// (`HeldPuts::read`), by a publisher whose puts find none (`WriteFilter::publish_stated`), or by an
/// encoding laid over the put's own (`WriteFilter::fill`).
// Only a build whose sessions two threads may use keeps a plan of its writes (`wz_plans`).
#[cfg(feature = "multi-thread")]
#[test]
fn every_put_of_a_publisher_declared_with_an_encoding_carries_it_from_its_plan() {
    use crate::pubsub::send_rows::kept;
    let heard = wz_host_sync::Mutex::new(Vec::<HeardWrite>::new());
    let world = World::new();
    let listening = world.listening();
    let dialling = world.dialling();
    world.turns_until("the link to come up", || {
        faces_up(&dialling) == 1 && faces_up(&listening) == 1
    });
    // SAFETY: every pointer is to a live value of this frame or of a session of the world's; each
    // moved value is moved once; the publisher is let go of before the sessions, and those before
    // the list.
    unsafe {
        let encoded = |text: &core::ffi::CStr| {
            let mut encoding: crate::encoding::z_owned_encoding_t = core::mem::zeroed();
            assert_eq!(
                crate::encoding::z_encoding_from_str(&mut encoding, text.as_ptr()),
                Z_OK
            );
            encoding
        };
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
        let mut closure = crate::pubsub::z_moved_closure_sample_t {
            _this: crate::pubsub::z_owned_closure_sample_t {
                context: core::ptr::from_ref(&heard).cast_mut().cast(),
                call: Some(keep_write),
                drop: None,
            },
        };
        assert_eq!(
            crate::z_declare_background_subscriber(
                z_session_loan(listening.place()),
                z_view_keyexpr_loan(&key),
                &mut closure,
                core::ptr::null(),
            ),
            Z_OK
        );
        let mut declared: crate::pubsub::z_publisher_options_t = core::mem::zeroed();
        crate::pubsub::z_publisher_options_default(&mut declared);
        let mut encoding = encoded(c"text/plain;declared");
        declared.encoding = core::ptr::from_mut(&mut encoding).cast();
        let mut publisher: crate::pubsub::z_owned_publisher_t = core::mem::zeroed();
        assert_eq!(
            crate::pubsub::z_declare_publisher(
                z_session_loan(dialling.place()),
                &mut publisher,
                z_view_keyexpr_loan(&key),
                &declared,
            ),
            Z_OK
        );
        let loaned = crate::pubsub::z_publisher_loan(&publisher);
        let bare = || {
            let mut payload = moved(b"v");
            let answer = crate::pubsub::z_publisher_put(loaned, &mut payload, core::ptr::null());
            assert!(payload._this.handle.is_null(), "the payload is spent");
            answer
        };
        world.turns_until("a put with NULL options from its plan", || {
            let before = kept();
            assert_eq!(bare(), Z_OK);
            kept() > before
        });
        world.turns_until("the puts before it", || {
            let before = heard.lock().len();
            world.turn();
            heard.lock().len() == before
        });
        assert!(
            heard
                .lock()
                .iter()
                .all(|put| put.4 == "text/plain;declared"),
            "the first, which no plan stands for, as well"
        );
        heard.lock().clear();

        let sent = kept();
        assert_eq!(bare(), Z_OK);
        let mut options = core::mem::zeroed::<crate::pubsub::z_publisher_put_options_t>();
        crate::pubsub::z_publisher_put_options_default(&mut options);
        let mut attachment = moved(b"attached");
        options.attachment = &mut attachment;
        let mut payload = moved(b"v");
        assert_eq!(
            crate::pubsub::z_publisher_put(loaned, &mut payload, &options),
            Z_OK
        );
        let mut own = encoded(c"text/plain;own");
        crate::pubsub::z_publisher_put_options_default(&mut options);
        options.encoding = core::ptr::from_mut(&mut own).cast();
        let mut payload = moved(b"v");
        assert_eq!(
            crate::pubsub::z_publisher_put(loaned, &mut payload, &options),
            Z_OK
        );
        assert_eq!(
            crate::pubsub::z_publisher_delete(loaned, core::ptr::null()),
            Z_OK
        );
        assert_eq!(kept(), sent + 4, "each from the plan");
        world.turns_until("every write", || heard.lock().len() >= 4);
        world.turn();
        let carried: Vec<(Option<usize>, String)> = heard
            .lock()
            .iter()
            .take(3)
            .map(|put| (put.3, put.4.clone()))
            .collect();
        assert_eq!(
            carried,
            [
                (None, "text/plain;declared".into()),
                (Some(b"attached".len()), "text/plain;declared".into()),
                (None, "text/plain;own".into()),
            ]
        );
        assert_eq!(heard.lock().len(), 4, "each heard once");
        crate::pubsub::z_publisher_drop(crate::pubsub::z_publisher_move(&mut publisher));
    }
    world.end([dialling, listening]);
}

/// Every write of a publisher that brings its body alone is sent from the plan the first of them,
/// a stamped put, made: a put with a stamp, with an attachment, with an encoding, with a payload of
/// two pieces, with all of them, and a delete with none and with a stamp; each is heard once, in
/// order, with everything it brought, and what it moved in is spent. The CONTROL is the first,
/// which no plan stands for. Turned red by a door that sends such a write the general way, by one
/// that leaves a field out, or by one that keeps what was moved in.
// Only a build whose sessions two threads may use keeps a plan of its writes (`wz_plans`).
#[cfg(feature = "multi-thread")]
#[test]
fn every_write_of_a_publisher_is_sent_from_its_plan_with_what_it_brings() {
    use crate::pubsub::send_rows::kept;
    use crate::pubsub::{Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT};
    let heard = wz_host_sync::Mutex::new(Vec::<HeardWrite>::new());
    let world = World::new();
    let listening = world.listening();
    let dialling = world.dialling();
    world.turns_until("the link to come up", || {
        faces_up(&dialling) == 1 && faces_up(&listening) == 1
    });
    // SAFETY: every pointer is to a live value of this frame or of a session of the world's; each
    // moved value is moved once; the publisher is let go of before the sessions, and those before
    // the list.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
        let mut closure = crate::pubsub::z_moved_closure_sample_t {
            _this: crate::pubsub::z_owned_closure_sample_t {
                context: core::ptr::from_ref(&heard).cast_mut().cast(),
                call: Some(keep_write),
                drop: None,
            },
        };
        assert_eq!(
            crate::z_declare_background_subscriber(
                z_session_loan(listening.place()),
                z_view_keyexpr_loan(&key),
                &mut closure,
                core::ptr::null(),
            ),
            Z_OK
        );
        let mut publisher: crate::pubsub::z_owned_publisher_t = core::mem::zeroed();
        assert_eq!(
            crate::pubsub::z_declare_publisher(
                z_session_loan(dialling.place()),
                &mut publisher,
                z_view_keyexpr_loan(&key),
                core::ptr::null(),
            ),
            Z_OK
        );
        let loaned = crate::pubsub::z_publisher_loan(&publisher);
        let mut ts: crate::pubsub::z_timestamp_t = core::mem::zeroed();
        assert_eq!(
            crate::pubsub::z_timestamp_new(&mut ts, z_session_loan(dialling.place())),
            Z_OK
        );
        let time = Some(crate::pubsub::z_timestamp_ntp64_time(&ts));
        let mut put = |stamped: bool, attached: bool, encoded: bool, pieces: bool| {
            let mut options = core::mem::zeroed::<crate::pubsub::z_publisher_put_options_t>();
            crate::pubsub::z_publisher_put_options_default(&mut options);
            if stamped {
                options.timestamp = &mut ts;
            }
            let mut attachment = moved(b"attached");
            if attached {
                options.attachment = &mut attachment;
            }
            let mut encoding: crate::encoding::z_owned_encoding_t = core::mem::zeroed();
            assert_eq!(
                crate::encoding::z_encoding_from_str(&mut encoding, c"text/plain;x".as_ptr()),
                Z_OK
            );
            if encoded {
                options.encoding = core::ptr::from_mut(&mut encoding).cast();
            }
            let mut payload = moved(b"ab");
            if pieces {
                let mut writer: crate::serde::z_owned_bytes_writer_t = core::mem::zeroed();
                assert_eq!(crate::serde::z_bytes_writer_empty(&mut writer), Z_OK);
                let into = crate::serde::z_bytes_writer_loan_mut(&mut writer);
                for piece in [&mut payload, &mut moved(b"cd")] {
                    assert_eq!(crate::serde::z_bytes_writer_append(into, piece), Z_OK);
                }
                crate::serde::z_bytes_writer_finish(
                    core::ptr::from_mut(&mut writer).cast(),
                    &mut payload._this,
                );
                let held = crate::bytes::bytes_ref(core::ptr::from_ref(&payload._this).cast());
                assert_eq!(held.map(|bytes| bytes.pieces()), Some(2), "two pieces");
            }
            let answer = crate::pubsub::z_publisher_put(loaned, &mut payload, &options);
            assert!(payload._this.handle.is_null(), "the payload is spent");
            assert_eq!(attachment._this.handle.is_null(), attached, "and it alone");
            crate::bytes::z_bytes_drop(&mut attachment);
            crate::encoding::z_encoding_drop(core::ptr::from_mut(&mut encoding).cast());
            answer
        };
        let before = kept();
        world.turns_until("a stamped put from its plan", || {
            assert_eq!(put(true, false, false, false), Z_OK);
            kept() > before
        });
        world.turns_until("the puts before it", || {
            let before = heard.lock().len();
            world.turn();
            heard.lock().len() == before
        });
        heard.lock().clear();

        let sent = kept();
        let rows = [
            (true, false, false, false),
            (false, true, false, false),
            (false, false, true, false),
            (false, false, false, true),
            (true, true, true, true),
        ];
        for (stamped, attached, encoded, pieces) in rows {
            assert_eq!(put(stamped, attached, encoded, pieces), Z_OK);
        }
        assert_eq!(
            crate::pubsub::z_publisher_delete(loaned, core::ptr::null()),
            Z_OK
        );
        let mut options = core::mem::zeroed::<crate::pubsub::z_publisher_delete_options_t>();
        crate::pubsub::z_publisher_delete_options_default(&mut options);
        options.timestamp = &mut ts;
        assert_eq!(crate::pubsub::z_publisher_delete(loaned, &options), Z_OK);
        assert_eq!(kept(), sent + 7, "each from the plan");
        world.turns_until("every write", || heard.lock().len() >= 7);
        world.turn();

        let heard = heard.lock().clone();
        let default = heard[0].4.clone();
        let mut want: Vec<HeardWrite> = rows
            .iter()
            .map(|&(stamped, attached, encoded, pieces)| {
                (
                    Z_SAMPLE_KIND_PUT,
                    if pieces {
                        b"abcd".to_vec()
                    } else {
                        b"ab".to_vec()
                    },
                    time.filter(|_| stamped),
                    attached.then_some(b"attached".len()),
                    if encoded {
                        "text/plain;x".into()
                    } else {
                        default.clone()
                    },
                )
            })
            .collect();
        for stamp in [None, time] {
            want.push((
                Z_SAMPLE_KIND_DELETE,
                Vec::new(),
                stamp,
                None,
                default.clone(),
            ));
        }
        assert_eq!(heard, want);
        crate::pubsub::z_publisher_drop(crate::pubsub::z_publisher_move(&mut publisher));
    }
    world.end([dialling, listening]);
}

/// A session, a peer or a client, that dialled the listening session and put to its subscriber
/// loses its stream to each fault of its own program's stack, the connection under the listener
/// standing with nothing told to it, as a program whose own layer fails a link and leaves the
/// socket under it open; a put of it is heard again within `HEARD_AGAIN_WITHIN_MS`. The CONTROL is
/// a put heard before the fault. Turned red by a dialler whose link, dialled again beside the one
/// the listener still holds, never carries its puts to the subscriber.
#[test]
fn a_dialler_whose_stream_is_lost_unheard_by_the_listener_is_heard_again() {
    for fault in FAULTS {
        for &peer in DIALLERS {
            let heard = heard_again(
                peer,
                |_| {},
                |world, dialling| world.fault_unheard(dialling, fault),
            );
            assert!(
                heard.after_ms.is_some(),
                "{fault:?}, peer {peer}: no put heard {HEARD_AGAIN_WITHIN_MS} ms after the loss \
                 ({} dials)",
                heard.dials
            );
        }
    }
}

/// A session, a peer or a client, dialled to a listener whose `OpenAck` on every link from the loss
/// on announces an `initial_sn` 40 numbers before the one its first frame carries, as a listener
/// does that announces a new origin for each link and numbers its frames on from where its sending
/// stood: under the build's own `reliable-gap-reconnect`, and where a config states policies, under
/// the `until-declarations-synced` that ends a link at a jump of its reliable channel until the
/// peer's declarations are settled. It loses its stream to each fault, both ends told; it is heard
/// again within `HEARD_AGAIN_WITHIN_MS` and holds its link `HELD_FOR_MS` on, dialled three times
/// at most in all. The CONTROL is an `OpenAck` of a link dialled again carried renumbered. Turned
/// red by a dialler that takes the first frame of each link dialled again for a frame lost, ends
/// the link at it and dials again, without end (`drive::refuse_frame`).
#[test]
fn a_dialler_keeps_the_link_a_renumbering_listener_answers() {
    // The policies each dialler's open states: none, which leaves the build's own; and, where a
    // config states policies, the value that ends a link at a gap.
    #[cfg(feature = "config-policy")]
    const STATED: &[&[(&CStr, &CStr)]] = &[
        &[],
        &[(c"reliable-gap-reconnect", c"until-declarations-synced")],
    ];
    #[cfg(not(feature = "config-policy"))]
    const STATED: &[&[(&CStr, &CStr)]] = &[&[]];
    for fault in FAULTS {
        for &peer in DIALLERS {
            for &stated in STATED {
                let heard = heard_again(
                    peer,
                    |world| {
                        #[cfg(feature = "config-policy")]
                        policies_next_open(world, stated);
                        #[cfg(not(feature = "config-policy"))]
                        let _ = world;
                    },
                    |world, dialling| {
                        world.renumber_open_acks(40);
                        world.fault(dialling, fault);
                    },
                );
                let case = format!("{fault:?}, peer {peer}, {stated:?}");
                assert_ne!(
                    heard.renumbered, 0,
                    "CONTROL: {case}: an OpenAck of a link dialled again was renumbered"
                );
                assert!(
                    heard.after_ms.is_some() && heard.up && heard.dials <= 3,
                    "{case}: heard {:?} ms after the loss, then {} dials, link up {}",
                    heard.after_ms,
                    heard.dials,
                    heard.up
                );
            }
        }
    }
}

/// The payloads, each of one byte, the subscriber of the test below heard, in order.
#[cfg(all(
    feature = "link-history-gate",
    feature = "config-policy",
    feature = "reconnect-pace"
))]
unsafe extern "C" fn keep_byte(
    sample: *const crate::pubsub::z_loaned_sample_t,
    context: *mut core::ffi::c_void,
) {
    // SAFETY: the context is the test's list, which outlives the subscriber, and the sample is
    // loaned for the call.
    unsafe {
        let heard = &*context.cast::<std::sync::Mutex<Vec<u8>>>();
        let payload = crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(sample));
        heard
            .lock()
            .expect("the list")
            .extend_from_slice(payload.expect("a payload").as_slice());
    }
}

/// A publisher and a subscriber that each gate a new link on its history meet over a link that is
/// lost and dialled again: the new link's history brings the sample put while there was none, and
/// a put after it is heard at once, far inside the publisher's wait, as the history's answer
/// opened its gate. The link that stood at the declarations is gated by neither. Turned red by a
/// build whose engine refuses the history get of one node alone (`wz-capi-coop/get-to-peer` not
/// selected by `link-history-gate`): no history comes, and the put after it is sent nowhere.
#[cfg(all(
    feature = "link-history-gate",
    feature = "config-policy",
    feature = "reconnect-pace"
))]
#[test]
fn a_link_dialled_again_brings_its_history_and_then_the_puts_made_after_it() {
    use crate::advanced::{
        ze_advanced_publisher_loan, ze_advanced_publisher_move,
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_advanced_publisher_put, ze_advanced_subscriber_move,
        ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
        ze_owned_advanced_publisher_t, ze_owned_advanced_subscriber_t,
        ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
    };
    use crate::history_storage::{
        zext_advanced_publisher_options_t, zext_advanced_subscriber_options_t,
        zext_declare_advanced_publisher, zext_declare_advanced_subscriber,
    };
    /// The publisher's wait, longer than the world's time moves before the last put is heard.
    const WAIT_MS: u32 = 3_600_000;

    let heard: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
    let heard_are = |wanted: &[u8]| *heard.lock().expect("the list") == wanted;
    let world = World::new();
    let listening = world.listening();
    dialler_next_open(&world, true);
    let dialling = world.dialling();
    let both_up = || faces_up(&dialling) == 1 && faces_up(&listening) == 1;
    world.turns_until("the link to come up", both_up);

    // SAFETY: every pointer is to a live value of this frame or a node's session, the options are
    // plain data their defaults fill, and each entity is undeclared once below.
    let (mut publisher, mut subscriber) = unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/gated".as_ptr()),
            Z_OK
        );
        let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.publisher_options.congestion_control = crate::qos::Z_CONGESTION_CONTROL_BLOCK;
        options.cache.is_enabled = true;
        options.cache.max_samples = 4;
        let ext = zext_advanced_publisher_options_t {
            link_history_ms: WAIT_MS,
            ..zext_advanced_publisher_options_t::DEFAULT
        };
        let mut publisher = ze_owned_advanced_publisher_t::null_value();
        assert_eq!(
            zext_declare_advanced_publisher(
                z_session_loan(dialling.place()),
                &mut publisher,
                z_view_keyexpr_loan(&key),
                &options,
                &ext,
            ),
            Z_OK
        );
        let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut options);
        options.history.is_enabled = true;
        let ext = zext_advanced_subscriber_options_t {
            link_history: 1,
            ..zext_advanced_subscriber_options_t::DEFAULT
        };
        let mut closure = crate::pubsub::z_moved_closure_sample_t {
            _this: crate::pubsub::z_owned_closure_sample_t {
                context: core::ptr::from_ref(&heard).cast_mut().cast(),
                call: Some(keep_byte),
                drop: None,
            },
        };
        let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
        assert_eq!(
            zext_declare_advanced_subscriber(
                z_session_loan(listening.place()),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                &mut closure,
                &mut options,
                &ext,
            ),
            Z_OK
        );
        (publisher, subscriber)
    };
    let put_byte = |byte: u8| {
        let mut owned = z_owned_bytes_t::null_value();
        // SAFETY: the byte and the payload are this frame's, the put consumes the payload, and
        // the publisher is declared.
        unsafe {
            assert_eq!(
                crate::bytes::z_bytes_copy_from_buf(&mut owned, &byte, 1),
                Z_OK
            );
            let mut payload = z_moved_bytes_t { _this: owned };
            ze_advanced_publisher_put(
                ze_advanced_publisher_loan(&publisher),
                &mut payload,
                core::ptr::null_mut(),
            )
        }
    };
    world.turns_to_rest();
    assert_eq!(put_byte(b'a'), Z_OK);
    world.turns_until("the first put", || heard_are(b"a"));

    // Kept by the publisher's cache and carried by no link: the stream is gone, and the session
    // has had no turn to dial another.
    world.fault(&dialling, Fault::Reset);
    let _ = put_byte(b'b');
    world.turns_until("the link to come up again", || {
        world.dials() == 2 && both_up()
    });
    let again = world.now_ms();
    world.turns_until("the history of the link dialled again", || heard_are(b"ab"));
    assert_eq!(put_byte(b'c'), Z_OK);
    world.turns_until("the put after the history", || heard_are(b"abc"));
    assert!(
        world.now_ms() - again < u64::from(WAIT_MS),
        "the publisher's wait opened its gate, not the history"
    );

    // SAFETY: both are live and owned here, and given up by these calls.
    unsafe {
        assert_eq!(
            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
            Z_OK
        );
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
    }
    world.end([dialling, listening]);
}

/// A put that waits for room no turn gives back, as the test's thread is the one that turns the
/// world, ends the run and says so, not the runner's deadline: run in a process of its own, which
/// it ends. Turned red by a world whose waits read its time once and sleep
/// (`WorldTime::tell`), whose run never ends.
#[cfg(feature = "config-limits")]
#[test]
fn a_put_waiting_on_a_world_its_own_thread_turns_ends_the_run_by_name() {
    const WAITS: &str = "WZ_SIM_WORLD_WAITS";
    if std::env::var_os(WAITS).is_some() {
        let world = World::new();
        let _listening = world.listening();
        least_room(&world, true);
        let dialling = world.dialling();
        world.turns_until("the link to come up", || faces_up(&dialling) == 1);
        world.fault(&dialling, Fault::SendFails);
        for _ in 0..3 {
            let _ = put(&dialling);
        }
        // Reached by a world whose waits ended: the process then ends well, and the test is red.
        std::process::exit(0);
    }
    let ran = std::process::Command::new(std::env::current_exe().expect("this test's executable"))
        .args([
            "redial_world::a_put_waiting_on_a_world_its_own_thread_turns_ends_the_run_by_name",
            "--exact",
        ])
        .env(WAITS, "1")
        .output()
        .expect("the test runs again");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(
        !ran.status.success() && said.contains("STALL: a call waits on the world's time"),
        "{:?}: {said}",
        ran.status
    );
}

/// A peer whose one endpoint to dial the network refuses at its open, its first two dials, under
/// `listen-in-background` off and on, driven by the application or by the library. On, the session
/// starts alone with no link, as zenoh's peer does, and dials the endpoint again behind the open
/// at its connect pace until the third dial is taken and the link is up: zenoh's peer reads an
/// unstated connect timeout as `-1` and connects in the background
/// (`commons/zenoh-config/src/defaults.rs` @ `peer: Some(-1),`,
/// `zenoh/src/net/runtime/orchestrator.rs` @
/// `if let Err(e) = self.spawn_peer_connector(endpoint.clone()).await {`). Off, the open is
/// zenoh-pico's where it waits, the library driving: the endpoint is dialled once and, nothing else
/// held, the open fails. The open of a session the application drives does not wait, and its steps
/// dial again there too. The CONTROL is the off cell the library drives. Turned red by a session that starts alone and rests with no link
/// and no dial again (`OpenPersistence` read with pico's connect timeout under the policy).
#[cfg(all(feature = "config-policy", feature = "listen-in-background"))]
#[test]
fn a_peer_starting_alone_dials_its_refused_endpoint_until_its_link_is_up() {
    for driven in [true, false] {
        for background in [false, true] {
            let world = World::new();
            let listening = world.listening();
            world.peer_next_open();
            let stated: &'static [(&'static CStr, &'static CStr)] = if background {
                &[(c"listen-in-background", c"on")]
            } else {
                &[(c"listen-in-background", c"off")]
            };
            policies_next_open(&world, stated);
            world.refuse_next_dials(2);
            let cell = format!("driven {driven}, {stated:?}");
            let opened = if driven {
                world.try_driven()
            } else {
                world.try_dialling_by(|session, config, options| {
                    // SAFETY: the open's own arguments, handed on whole.
                    unsafe { crate::z_open(session, config, options) }
                })
            };
            if !background && !driven {
                assert_eq!(
                    opened.err(),
                    Some(crate::result::Z_ERR_TRANSPORT_OPEN_FAILED),
                    "CONTROL: {cell}: the open fails"
                );
                assert_eq!(
                    world.dials(),
                    1,
                    "CONTROL: {cell}: the endpoint dialled once"
                );
                world.end([listening]);
                continue;
            }
            let dialling = opened.unwrap_or_else(|code| panic!("{cell}: the open answered {code}"));
            world.turns_until("the link dialled behind the open to come up", || {
                faces_up(&dialling) == 1
            });
            assert_eq!(world.dials(), 3, "{cell}: two refused, the third taken");
            world.end([dialling, listening]);
        }
    }
}

/// What the session of a listener test states of its open.
#[cfg(all(feature = "config-policy", feature = "listen-in-background"))]
struct ListenerStates {
    policies: &'static [(&'static CStr, &'static CStr)],
    keys: &'static [(u8, &'static CStr)],
}

/// Open a peer that listens on the world's locator, driven by the application where `driven`,
/// under what `states` says, the program refusing the first listener it is asked for.
#[cfg(all(feature = "config-policy", feature = "listen-in-background"))]
fn listening_refused_once(
    world: &std::sync::Arc<World>,
    driven: bool,
    states: &'static ListenerStates,
) -> Result<Node, ZResult> {
    world.peer_next_open();
    world.configure_next_open(move |config| {
        // SAFETY: the config the open is about to consume, loaned, and C strings.
        unsafe {
            for (key, value) in states.keys {
                assert_eq!(crate::zp_config_insert(config, *key, value.as_ptr()), Z_OK);
            }
            for (key, value) in states.policies {
                assert_eq!(
                    crate::config_policy::zext_config_set_policy(
                        config,
                        key.as_ptr(),
                        value.as_ptr()
                    ),
                    Z_OK,
                    "a test build's domain holds {key:?} {value:?}"
                );
            }
        }
    });
    world.refuse_next_listens(1);
    world.try_listening_driven(driven)
}

/// A peer whose port another program holds at its open, driven by the application or by the
/// library, and that states no listen key: under `listen-in-background` it opens with no listener,
/// listens on the port again behind the open and takes a dial there, as a peer whose endpoint is
/// refused dials it again. The CONTROL is the policy off, zenoh-pico's open: the port is tried once
/// and the open fails. Turned red by an unstated listen key read past the policy
/// (`UnstatedKeys`).
#[cfg(all(feature = "config-policy", feature = "listen-in-background"))]
#[test]
fn a_peer_whose_port_is_held_at_its_open_listens_on_it_behind_the_open() {
    const OFF: ListenerStates = ListenerStates {
        policies: &[(c"listen-in-background", c"off")],
        keys: &[],
    };
    const ON: ListenerStates = ListenerStates {
        policies: &[(c"listen-in-background", c"on")],
        keys: &[],
    };
    for driven in [true, false] {
        let world = World::new();
        assert_eq!(
            listening_refused_once(&world, driven, &OFF).err(),
            Some(crate::result::Z_ERR_TRANSPORT_OPEN_FAILED),
            "CONTROL: driven {driven}: the open fails"
        );
        assert_eq!(world.listens(), 1, "CONTROL: driven {driven}: tried once");

        let world = World::new();
        let listening = listening_refused_once(&world, driven, &ON)
            .unwrap_or_else(|code| panic!("driven {driven}: the open answered {code}"));
        assert_eq!(
            world.listens(),
            1,
            "driven {driven}: tried once by the open"
        );
        world.turns_until("the port listened on behind the open", || {
            world.listens() == 2
        });
        let dialling = world.dialling();
        world.turns_until("a dial of the port to come up", || {
            faces_up(&dialling) == 1 && faces_up(&listening) == 1
        });
        world.end([dialling, listening]);
    }
}

/// A listen key the config states is read as it states it under `listen-in-background`: a listener
/// stated required fails the open, tried once though no timeout is stated, and one stated to be
/// tried once is listened on no more. Turned red by the policy's meaning written over a stated key,
/// or by a required listener tried without end where no timeout is stated.
#[cfg(all(
    feature = "config-policy",
    feature = "listen-in-background",
    feature = "unstable-api"
))]
#[test]
fn a_stated_listen_key_is_read_as_stated_under_listen_in_background() {
    use crate::config::{Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, Z_CONFIG_LISTEN_TIMEOUT_KEY};
    const REQUIRED: ListenerStates = ListenerStates {
        policies: &[(c"listen-in-background", c"on")],
        keys: &[(Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, c"true")],
    };
    const ONCE: ListenerStates = ListenerStates {
        policies: &[(c"listen-in-background", c"on")],
        keys: &[(Z_CONFIG_LISTEN_TIMEOUT_KEY, c"0")],
    };
    let world = World::new();
    assert_eq!(
        listening_refused_once(&world, true, &REQUIRED).err(),
        Some(crate::result::Z_ERR_TRANSPORT_OPEN_FAILED)
    );
    assert_eq!(world.listens(), 1, "a required listener is tried once");

    let world = World::new();
    let listening = listening_refused_once(&world, true, &ONCE)
        .unwrap_or_else(|code| panic!("the open answered {code}"));
    for _ in 0..4 {
        world.advance_ms(1_000);
        assert_eq!(step_answer(&listening), Z_OK);
    }
    assert_eq!(world.listens(), 1, "one tried once is let go of");
    world.end([listening]);
}

/// A session whose open returned before its links (`link-activation` `at-first-run`) and that must
/// listen: the program's first step finds the port held and answers what `z_open` answers at open,
/// and so does every step after it. The CONTROL is the same session under `listen-in-background`,
/// whose first step goes on and whose later ones listen on the port. Turned red by a step that
/// answers the session closed and not why.
#[cfg(all(feature = "config-policy", feature = "listen-in-background"))]
#[test]
fn the_first_step_that_cannot_listen_answers_as_the_open_would_have() {
    const REQUIRED: ListenerStates = ListenerStates {
        policies: &[
            (c"listen-in-background", c"off"),
            (c"link-activation", c"at-first-run"),
        ],
        keys: &[],
    };
    const BEHIND: ListenerStates = ListenerStates {
        policies: &[
            (c"listen-in-background", c"on"),
            (c"link-activation", c"at-first-run"),
        ],
        keys: &[],
    };
    let world = World::new();
    let listening = listening_refused_once(&world, true, &REQUIRED)
        .unwrap_or_else(|code| panic!("an open whose links wait answered {code}"));
    assert_eq!(world.listens(), 0, "the open listens on nothing");
    for step in ["the first step", "a step after it"] {
        assert_eq!(
            step_answer(&listening),
            crate::result::Z_ERR_TRANSPORT_OPEN_FAILED,
            "{step}"
        );
    }
    assert_eq!(world.listens(), 1);
    world.end([listening]);

    let world = World::new();
    let listening = listening_refused_once(&world, true, &BEHIND)
        .unwrap_or_else(|code| panic!("an open whose links wait answered {code}"));
    assert_eq!(step_answer(&listening), Z_OK, "CONTROL: the first step");
    assert_eq!(world.listens(), 1, "CONTROL");
    world.turns_until("the port listened on by a later step", || {
        world.listens() == 2
    });
    world.end([listening]);
}

/// A program that opens a session that only listens and returns before its links
/// (`link-activation` `at-first-run`) writes its history at once: every put of its replay publisher
/// is taken and kept from the first on, before a step made the port listen, and a subscriber that
/// comes later asks for its history and hears them all, in order. The CONTROL is a session that dials
/// under the same policy, whose put before its first step no transport took. Under
/// `dials-at-first-run` the port listens from the open on, and all of it holds alike. Turned red by a
/// put refused while the port is not listening yet (`-100`, `transport_under` of the engine), or an
/// open that leaves the port to the first step.
#[cfg(all(
    feature = "link-history-gate",
    feature = "config-policy",
    feature = "reconnect-pace"
))]
#[test]
fn a_replay_publisher_keeps_every_put_made_before_its_port_listens() {
    first_puts_are_kept(&[(c"link-activation", c"at-first-run")]);
    first_puts_are_kept(&[(c"link-activation", c"dials-at-first-run")]);
}

/// [`a_replay_publisher_keeps_every_put_made_before_its_port_listens`] under `policies`.
#[cfg(all(
    feature = "link-history-gate",
    feature = "config-policy",
    feature = "reconnect-pace"
))]
fn first_puts_are_kept(policies: &'static [(&'static CStr, &'static CStr)]) {
    use crate::advanced::{
        ze_advanced_publisher_loan, ze_advanced_publisher_move,
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_advanced_publisher_put, ze_advanced_subscriber_move,
        ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
        ze_declare_advanced_publisher, ze_declare_advanced_subscriber,
        ze_owned_advanced_publisher_t, ze_owned_advanced_subscriber_t,
        ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
    };

    let heard: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
    let world = World::new();
    world.peer_next_open();
    policies_next_open(&world, policies);
    let listening = world.listening();
    // SAFETY: the view is plain data the door writes, of this frame, and the text a C string.
    let key = unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/first".as_ptr()),
            Z_OK
        );
        key
    };
    // SAFETY: every pointer is to a live value of this frame or the node's session, and the options
    // are plain data their default fills.
    let mut publisher = unsafe {
        let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.cache.is_enabled = true;
        options.cache.max_samples = 4;
        let mut publisher = ze_owned_advanced_publisher_t::null_value();
        assert_eq!(
            ze_declare_advanced_publisher(
                z_session_loan(listening.place()),
                &mut publisher,
                z_view_keyexpr_loan(&key),
                &options,
            ),
            Z_OK
        );
        publisher
    };
    for byte in *b"abc" {
        let mut owned = z_owned_bytes_t::null_value();
        // SAFETY: the byte and the payload are this frame's, the put consumes the payload, and the
        // publisher is declared.
        let answered = unsafe {
            assert_eq!(
                crate::bytes::z_bytes_copy_from_buf(&mut owned, &byte, 1),
                Z_OK
            );
            let mut payload = z_moved_bytes_t { _this: owned };
            ze_advanced_publisher_put(
                ze_advanced_publisher_loan(&publisher),
                &mut payload,
                core::ptr::null_mut(),
            )
        };
        assert_eq!(answered, Z_OK, "the put of {}", char::from(byte));
    }
    assert_eq!(put(&listening), Z_OK, "a put of the session's too");
    // Its first step, which begins its links: a world whose sessions owe nothing rests without it.
    world.turn();

    let dialling = world.dialling();
    world.turns_until("the link to come up", || {
        faces_up(&dialling) == 1 && faces_up(&listening) == 1
    });
    // SAFETY: as the publisher's; the context outlives the subscriber, undeclared below.
    let mut subscriber = unsafe {
        let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut options);
        options.history.is_enabled = true;
        let mut closure = crate::pubsub::z_moved_closure_sample_t {
            _this: crate::pubsub::z_owned_closure_sample_t {
                context: core::ptr::from_ref(&heard).cast_mut().cast(),
                call: Some(keep_byte),
                drop: None,
            },
        };
        let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
        assert_eq!(
            ze_declare_advanced_subscriber(
                z_session_loan(dialling.place()),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                &mut closure,
                &mut options,
            ),
            Z_OK
        );
        subscriber
    };
    world.turns_until("the history", || {
        *heard.lock().expect("the list") == *b"abc"
    });
    // SAFETY: both are live and owned here, and given up by these calls.
    unsafe {
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
        assert_eq!(
            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
            Z_OK
        );
    }
    policies_next_open(&world, policies);
    let dials_later = world.driven();
    assert_eq!(
        put(&dials_later),
        crate::result::Z_ERR_TRANSPORT_TX_FAILED,
        "CONTROL: the link it dials is ahead"
    );
    world.end([dials_later, dialling, listening]);
}

/// What the open of a session the application drives leaves to its steps, under each value of
/// `link-activation`: all its links, its dials, or the handshake of a dial the open began.
#[cfg(feature = "config-policy")]
const RETURNING: [&[(&CStr, &CStr)]; 3] = [
    &[(c"link-activation", c"at-first-run")],
    &[(c"link-activation", c"dials-at-first-run")],
    &[(c"link-activation", c"at-open")],
];

/// A session whose open returns before its link ([`RETURNING`]) and that starts before the node it
/// dials, whose locator refuses it for 0, 1 and 5 seconds, holds its link
/// within a second of that node's coming, a client as a peer, with no connect key stated. The
/// CONTROL is the open that waits, a client's, which dials once and fails. Turned red by a client's
/// one dial read into an open that no longer waits for it (`UnstatedKeys`), which ends the session.
#[cfg(feature = "config-policy")]
#[test]
fn a_session_started_before_the_node_it_dials_reaches_it_once_it_is_there() {
    let world = World::new();
    let listening = world.listening();
    world.refuse_dials();
    let refused = world.try_dialling_by(|session, config, options| {
        // SAFETY: the open's own arguments, handed on whole.
        unsafe { crate::z_open(session, config, options) }
    });
    assert_eq!(
        refused.err(),
        Some(crate::result::Z_ERR_TRANSPORT_OPEN_FAILED),
        "CONTROL: an open that waits fails"
    );
    assert_eq!(world.dials(), 1, "CONTROL: dialled once");
    world.end([listening]);

    for stated in RETURNING {
        for peer in [false, true] {
            for late_ms in [0, 1_000, 5_000] {
                let cell = format!("{stated:?}, peer {peer}, {late_ms} ms late");
                let world = World::new();
                let listening = world.listening();
                world.refuse_dials();
                if peer {
                    world.peer_next_open();
                }
                policies_next_open(&world, stated);
                let dialling = world.driven();
                let opened_ms = world.now_ms();
                loop {
                    world.turn();
                    if world.now_ms() - opened_ms >= late_ms {
                        break;
                    }
                    world.advance_ms(100);
                }
                assert!(world.dials() >= 1, "{cell}: no dial was refused");
                assert_eq!(faces_up(&dialling), 0, "{cell}: nobody is there");
                world.refuse_next_dials(0);
                let there_ms = world.now_ms();
                world.turns_until("the link to the node that came late", || {
                    faces_up(&dialling) == 1
                });
                let waited_ms = world.now_ms() - there_ms;
                assert!(waited_ms <= 1_000, "{cell}: {waited_ms} ms");
                world.end([dialling, listening]);
            }
        }
    }
}

/// A session that needs its link, a client or a peer that states it fails on its endpoints
/// (`Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY`), and that nobody answers closes once the connect timeout
/// it states (`Z_CONFIG_CONNECT_TIMEOUT_KEY`) is over, though its open answered before its dial, and
/// its puts are refused as a closed session's. The CONTROL is the peer that states nothing of failing,
/// which goes on. Turned red by a timeout read for an open that waits alone
/// (`UnicastLink::dial_behind`).
#[cfg(all(feature = "config-policy", feature = "unstable-api"))]
#[test]
fn a_session_that_needs_a_node_closes_when_its_stated_time_is_over() {
    use crate::config::{Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, Z_CONFIG_CONNECT_TIMEOUT_KEY};
    use crate::result::Z_ERR_SESSION_CLOSED;
    const STATED_MS: u64 = 1_000;
    for stated in RETURNING {
        for (peer, fails) in [(false, false), (false, true), (true, true), (true, false)] {
            let cell = format!("{stated:?}, peer {peer}, fails {fails}");
            let world = World::new();
            world.refuse_dials();
            if peer {
                world.peer_next_open();
            }
            policies_next_open(&world, stated);
            world.configure_next_open(move |config| {
                let keys = [
                    (Z_CONFIG_CONNECT_TIMEOUT_KEY, c"1000"),
                    (Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, c"true"),
                ];
                for (key, value) in &keys[..1 + usize::from(fails)] {
                    // SAFETY: the config the open is about to consume, loaned, and a C string.
                    let told = unsafe { crate::zp_config_insert(config, *key, value.as_ptr()) };
                    assert_eq!(told, Z_OK, "{key:#x}");
                }
            });
            let dialling = world.driven();
            let from_ms = world.now_ms();
            let mut closed_ms = None;
            while world.now_ms() - from_ms <= 3 * STATED_MS {
                let answered = step_answer(&dialling);
                if answered != Z_OK {
                    // A step answers for the opening it made, and an open that began the dial for
                    // itself.
                    let by_steps = stated[0].1 != c"at-open";
                    let why = if by_steps {
                        crate::result::Z_ERR_TRANSPORT_OPEN_FAILED
                    } else {
                        Z_ERR_SESSION_CLOSED
                    };
                    assert_eq!(answered, why, "{cell}");
                    closed_ms = Some(world.now_ms() - from_ms);
                    break;
                }
                world.advance_ms(1);
            }
            if peer && !fails {
                assert_eq!(closed_ms, None, "CONTROL: {cell}");
            } else {
                assert!(
                    closed_ms.is_some_and(|ms| (STATED_MS..=STATED_MS + 4).contains(&ms)),
                    "{cell}: closed at {closed_ms:?}"
                );
                assert_eq!(put(&dialling), Z_ERR_SESSION_CLOSED, "{cell}");
            }
            world.end([dialling]);
        }
    }
}

/// A session whose open returns before its link and whose first handshake loses any one of its four
/// messages on the way dials again once that try's time is over, though no error told it of the
/// loss, and holds its link, up at both ends: a client as a peer, over a stream and over datagrams,
/// under each `link-activation` of a session the application drives, with no connect key stated. The
/// CONTROL is the same session with nothing lost, which dials once. Turned red by a client's one try
/// read into an open that no longer waits for it (`UnstatedKeys`), which ends the session as the
/// try's time is over, and by a retry the listener's next message ends where its OpenAck was lost
/// (`UnicastLink::dial_behind`).
#[cfg(feature = "config-policy")]
#[test]
fn a_session_whose_first_handshake_goes_unanswered_dials_again() {
    type Carries = fn() -> std::sync::Arc<World>;
    const HANDSHAKE: [&str; 4] = ["InitSyn", "InitAck", "OpenSyn", "OpenAck"];
    let worlds: &[(&str, Carries)] = &[
        ("streams", World::new),
        #[cfg(feature = "udp-listen")]
        ("datagrams", World::datagram),
    ];
    for (carried, world_of) in worlds {
        for stated in RETURNING {
            let scenes = [false, true]
                .into_iter()
                .flat_map(|peer| [None, Some(0), Some(1), Some(2), Some(3)].map(|at| (peer, at)));
            for (peer, lost) in scenes {
                let named = lost.map(|at: usize| HANDSHAKE[at]);
                let cell = format!("{carried}, {stated:?}, peer {peer}, lost {named:?}");
                let world = world_of();
                let listening = world.listening();
                if peer {
                    world.peer_next_open();
                }
                policies_next_open(&world, stated);
                if let Some(at) = lost {
                    world.lose_batch(at);
                }
                let dialling = world.driven();
                world.turns_until(&format!("the link: {cell}"), || {
                    faces_up(&dialling) == 1 && faces_up(&listening) == 1
                });
                assert_eq!(world.dials(), if lost.is_some() { 2 } else { 1 }, "{cell}");
                world.end([dialling, listening]);
            }
        }
    }
}

/// An open that waits for its link and whose handshake loses its OpenAck dials the node again
/// when it reads, where that OpenAck was due, what only a standing session sends, and answers with
/// its link up at both ends however many OpenAcks are lost in a row: a client as a peer, over a stream
/// and over datagrams. Where every one is lost it goes on within its open timeout, less often than it
/// did at first, and is answered near its end as the message zenoh-pico's open does not expect
/// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `_Z_ERROR_RETURN(_Z_ERR_MESSAGE_UNEXPECTED);`). The CONTROL is the open that loses nothing, which
/// dials once. Turned red by an open that ends at the first or the second (`UnicastLink::dial_anew`).
#[cfg(feature = "config-policy")]
#[test]
fn an_open_that_waits_dials_until_an_open_ack_comes_within_its_time() {
    /// The open timeout of a config that states none.
    const OPEN_MS: u64 = 10_000;
    /// More OpenAcks than an open dials for.
    const EVERY: usize = 1_000;
    type Carries = fn(u64) -> std::sync::Arc<World>;
    let worlds: &[(&str, Carries)] = &[
        ("streams", World::moving),
        #[cfg(feature = "udp-listen")]
        ("datagrams", World::moving_datagrams),
    ];
    for (carried, world_of) in worlds {
        for (peer, lost) in [false, true]
            .into_iter()
            .flat_map(|peer| [0, 1, 2, 3, 5, EVERY].map(|lost| (peer, lost)))
        {
            let cell = format!("{carried}, peer {peer}, {lost} lost");
            let world = world_of(1);
            let listening = world.listening();
            if peer {
                world.peer_next_open();
            }
            world.lose_open_acks(lost);
            let from_ms = world.now_ms();
            let opened = world.try_dialling_by(|session, config, options| {
                // SAFETY: the open's own arguments, handed on whole.
                unsafe { crate::z_open(session, config, options) }
            });
            let (took_ms, dials) = (world.now_ms() - from_ms, world.dials());
            match opened {
                Ok(dialling) => {
                    assert_eq!(dials, lost + 1, "{cell}");
                    world.turns_until(&format!("the link: {cell}"), || {
                        faces_up(&dialling) == 1 && faces_up(&listening) == 1
                    });
                    world.end([dialling, listening]);
                }
                Err(code) => {
                    assert_eq!(
                        (lost, code),
                        (EVERY, crate::result::Z_ERR_MESSAGE_UNEXPECTED),
                        "{cell}"
                    );
                    assert!(
                        (OPEN_MS - 2_000..=OPEN_MS + 100).contains(&took_ms),
                        "{cell}: ended after {took_ms} ms"
                    );
                    assert!((8..=20).contains(&dials), "{cell}: {dials} dials");
                    world.end([listening]);
                }
            }
        }
    }
}

/// A session whose open returned before its link and whose handshake over datagrams loses any one of
/// its four messages holds its link, up at both ends, within a second of the loss: the node is dialled
/// again from a socket of its own, a client as a peer, under each `link-activation` of a session the
/// application drives. The CONTROL is the handshake that loses nothing, which dials once. Turned red
/// by a dial that waits for one answer all of its time (`UnicastLink::ask_in_turns`), as
/// zenoh-pico's and zenoh's do, which brings the link up ten seconds late.
#[cfg(all(feature = "config-policy", feature = "udp-listen"))]
#[test]
fn a_handshake_over_datagrams_is_made_again_within_a_second_of_a_loss() {
    /// The first of the waits for an answer, and what the turns around it take.
    const WITHIN_MS: u64 = 1_000 + 100;
    const HANDSHAKE: [&str; 4] = ["InitSyn", "InitAck", "OpenSyn", "OpenAck"];
    let mut late = std::vec::Vec::new();
    for (stated, peer) in RETURNING
        .into_iter()
        .flat_map(|stated| [(stated, false), (stated, true)])
    {
        for lost in [None, Some(0), Some(1), Some(2), Some(3)] {
            let named = lost.map(|at: usize| HANDSHAKE[at]);
            let cell = format!("{stated:?}, peer {peer}, lost {named:?}");
            let world = World::datagram();
            let listening = world.listening();
            if peer {
                world.peer_next_open();
            }
            policies_next_open(&world, stated);
            if let Some(at) = lost {
                world.lose_batch(at);
            }
            let from_ms = world.now_ms();
            let dialling = world.driven();
            world.turns_until(&format!("the link: {cell}"), || {
                faces_up(&dialling) == 1 && faces_up(&listening) == 1
            });
            let took_ms = world.now_ms() - from_ms;
            let dials = world.dials();
            if took_ms > WITHIN_MS || dials != if lost.is_some() { 2 } else { 1 } {
                late.push(format!("{cell}: {took_ms} ms, {dials} dials"));
            }
            world.end([dialling, listening]);
        }
    }
    assert!(late.is_empty(), "{}", late.join("\n"));
}
