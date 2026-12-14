// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! Sessions of the simulated world (`crate::sim_world`) whose stream the program's stack loses,
//! by a send that fails, a reset or a close: the session that dialled the stream dials it again on
//! its reconnect schedule whatever its mode, as `zext/transport.h` promises a dialled session, and
//! a listener takes that dial as it took the first; under `no-redial` a session dials it no
//! more, and a session the application drives is not due again at once for want of a link.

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

/// Whether the next session holds the least room a link holds (`least_room`), each answer a build
/// has.
const LEAST_ROOMS: &[bool] = if cfg!(feature = "config-limits") {
    &[false, true]
} else {
    &[false]
};

/// Have the next session `world` opens hold the least a link holds, one whole frame
/// (`APP_LINK_QUEUE_BYTES`), where `least`: its link then has no room for a put behind another
/// one the program's stack has not taken.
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
#[cfg(feature = "config-policy")]
fn step_answer(node: &Node) -> ZResult {
    // SAFETY: a session of the world's, on the test's thread, which steps it.
    unsafe { zext_session_step(z_session_loan(node.place()), 0, core::ptr::null_mut()) }
}

/// A peer that dialled the listening session, driven by the library or by the application, loses
/// its stream to each fault, and the program is asked for a dial again, which comes up on the
/// listener. The CONTROL is the one dial before the loss. Turned red by a peer that dials a lost
/// endpoint no more (`pico_redial_ms` answering `None` for a peer by default).
#[test]
fn a_peer_whose_dialled_stream_is_lost_dials_it_again() {
    for fault in FAULTS {
        for (driven, &least) in [true, false]
            .into_iter()
            .flat_map(|driven| LEAST_ROOMS.iter().map(move |least| (driven, least)))
        {
            let world = World::new();
            let listening = world.listening();
            world.peer_next_open();
            least_room(&world, least);
            let dialling = if driven {
                world.driven()
            } else {
                world.dialling()
            };
            world.turns_until("the peer's link to come up", || {
                faces_up(&dialling) == 1 && faces_up(&listening) == 1
            });
            assert_eq!(
                world.dials(),
                1,
                "CONTROL: {fault:?}, driven {driven}, least room {least}"
            );
            world.fault(&dialling, fault);
            // The first put's send would block where the send fails, and each after the loss
            // finds no link.
            puts(&world, &dialling);
            let again = world.turn_until(|| {
                world.dials() == 2 && faces_up(&dialling) == 1 && faces_up(&listening) == 1
            });
            assert!(
                again,
                "{fault:?}, driven {driven}, least room {least}: the peer dialled again ({} dials, {} faces up, next \
                 due {} ms)",
                world.dials(),
                faces_up(&dialling),
                next_due_ms(&dialling)
            );
            world.end([dialling, listening]);
        }
    }
}

/// A session, a peer or a client, driven by the library or by the application, whose dialled
/// stream is lost to each fault dials it again in the turn it was lost, with the world's time
/// where the loss left it, and once that dial is refused dials again exactly the reopen period
/// later, round after round: zenoh-pico's reopen task, spawned at the loss and woken that period
/// after each failed open, the period read from the constant the sessions are built with. The
/// CONTROL is the one dial before the loss. Turned red by a loss that waits before it dials, and
/// by a round that waits another period than `PICO_REOPEN_MS` or grows its wait.
#[test]
fn a_lost_stream_is_dialled_in_the_turn_of_the_loss_and_each_reopen_period_after() {
    let reopen_ms = crate::session::PICO_REOPEN_MS.get();
    for fault in FAULTS {
        for driven in [true, false] {
            for (peer, &least) in [true, false]
                .into_iter()
                .flat_map(|peer| LEAST_ROOMS.iter().map(move |least| (peer, least)))
            {
                let world = World::new();
                let listening = world.listening();
                if peer {
                    world.peer_next_open();
                }
                least_room(&world, least);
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
                    "CONTROL: {fault:?}, driven {driven}, peer {peer}, least room {least}"
                );
                world.refuse_dials();
                world.fault(&dialling, fault);
                puts(&world, &dialling);
                // A send that fails is told at a later pass than the fault, so the loss is
                // timed where the session holds no link any more.
                world.turns_until("the loss", || faces_up(&dialling) == 0);
                let lost_at = world.now_ms();
                world.turns_until("the first dial after the loss", || world.dials() == 2);
                assert_eq!(
                    world.now_ms(),
                    lost_at,
                    "{fault:?}, driven {driven}, peer {peer}, least room {least}: dialled again in the turn of the loss"
                );
                for round in 3..=5 {
                    let refused_at = world.now_ms();
                    world.turns_until("the next round of dials", || world.dials() == round);
                    assert_eq!(
                        world.now_ms() - refused_at,
                        reopen_ms,
                        "{fault:?}, driven {driven}, peer {peer}, least room {least}: dial {round} one reopen period \
                         after the last was refused"
                    );
                }
                world.end([dialling, listening]);
            }
        }
    }
}

/// The listening session, driven by the library or by the application, loses the stream it
/// accepted to each fault; the session that dialled it, a client or a peer, dials again, and the
/// listener takes that dial and its face comes up again. The CONTROL is the one dial before the
/// loss. Turned red by a peer dialler that dials no more, and by a listener that takes no dial
/// once a stream it accepted failed.
#[test]
fn a_listener_whose_accepted_stream_is_lost_takes_the_dial_again() {
    for fault in FAULTS {
        for driven in [false, true] {
            for peer in [false, true] {
                let world = World::new();
                let listening = if driven {
                    let listening = world.listening_late();
                    world.report_listen(true);
                    listening
                } else {
                    world.listening()
                };
                if peer {
                    world.peer_next_open();
                }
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

/// A session under `no-redial`, a peer or a client, that dialled the listening session, driven
/// by the library or by the application, loses its stream to each fault and dials it no more,
/// past the period a redial would wait. A peer goes on, and a step of it never reports it due
/// again at once, which would have an application that drives it spin; a client, left with no
/// link and none to dial, ends its session, which a step of it then answers. The CONTROL is the
/// one dial before the loss. Turned red by `pico_redial_ms` leaving the policy unread, and by a
/// peer with no link to dial reporting itself due at once.
#[cfg(feature = "config-policy")]
#[test]
fn a_session_under_no_redial_dials_a_lost_stream_no_more_and_is_not_due_at_once() {
    for fault in FAULTS {
        for driven in [true, false] {
            for peer in [true, false] {
                let world = World::new();
                let listening = world.listening();
                if peer {
                    world.peer_next_open();
                }
                world.configure_next_open(|config| {
                    // SAFETY: the config the open is about to consume, loaned, and C strings.
                    let stated = unsafe {
                        crate::config_policy::zext_config_set_policy(
                            config,
                            c"no-redial".as_ptr(),
                            c"on".as_ptr(),
                        )
                    };
                    assert_eq!(stated, Z_OK, "a test build's domain holds no-redial on");
                });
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
                world.fault(&dialling, fault);
                puts(&world, &dialling);
                assert!(
                    world.turn_until(|| faces_up(&dialling) == 0),
                    "{fault:?}, driven {driven}, peer {peer}: the session saw its link go"
                );
                // Past the period a redial waits, a second, twice over.
                for _ in 0..4 {
                    world.advance_ms(600);
                    let _ = world.turn_until(|| world.dials() == 2);
                    if driven && !peer {
                        assert_eq!(
                            step_answer(&dialling),
                            crate::result::Z_ERR_SESSION_CLOSED,
                            "{fault:?}: a client with no link and none to dial ends its session"
                        );
                    } else if driven {
                        let due = next_due_ms(&dialling);
                        assert_ne!(
                            due, 0,
                            "{fault:?}, peer {peer}: a session with nothing to dial is due at once"
                        );
                    }
                }
                assert_eq!(
                    (world.dials(), faces_up(&dialling)),
                    (1, 0),
                    "{fault:?}, driven {driven}, peer {peer}: a session under no-redial dialled again"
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
    if peer {
        world.peer_next_open();
    }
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

/// A session, a peer or a client, that dialled the listening session and put to its subscriber
/// loses its stream to each fault of its own program's stack, the connection under the listener
/// standing with nothing told to it, as a program whose own layer fails a link and leaves the
/// socket under it open; a put of it is heard again within `HEARD_AGAIN_WITHIN_MS`. The CONTROL is
/// a put heard before the fault. Turned red by a dialler whose link, dialled again beside the one
/// the listener still holds, never carries its puts to the subscriber.
#[test]
fn a_dialler_whose_stream_is_lost_unheard_by_the_listener_is_heard_again() {
    for fault in FAULTS {
        for peer in [true, false] {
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

/// A session, a peer or a client, under the `reliable-gap-reconnect` that ends a link at a jump of
/// its reliable channel until the peer's declarations are settled, dialled to a listener whose
/// `OpenAck` on every link from the loss on announces an `initial_sn` 40 numbers before the one
/// its first frame carries, as a listener does that announces a new origin for each link and
/// numbers its frames on from where its sending stood. It loses its stream to each fault, both
/// ends told; it is heard again within `HEARD_AGAIN_WITHIN_MS` and holds its link `HELD_FOR_MS`
/// on, dialled three times at most in all. The CONTROL is a put heard before the loss. Turned red by a
/// dialler that takes the first frame of each link dialled again for a frame lost, ends the link
/// at it and dials again, without end (`drive::refuse_frame`).
#[cfg(feature = "config-policy")]
#[test]
fn a_dialler_ending_links_at_a_gap_keeps_the_link_a_renumbering_listener_answers() {
    for fault in FAULTS {
        for peer in [true, false] {
            let heard = heard_again(
                peer,
                |world| {
                    world.configure_next_open(|config| {
                        // SAFETY: the config the open is about to consume, loaned, and C strings.
                        let stated = unsafe {
                            crate::config_policy::zext_config_set_policy(
                                config,
                                c"reliable-gap-reconnect".as_ptr(),
                                c"until-declarations-synced".as_ptr(),
                            )
                        };
                        assert_eq!(
                            stated, Z_OK,
                            "a test build's domain holds until-declarations-synced"
                        );
                    });
                },
                |world, dialling| {
                    world.renumber_open_acks(40);
                    world.fault(dialling, fault);
                },
            );
            assert_ne!(
                heard.renumbered, 0,
                "CONTROL: {fault:?}, peer {peer}: an OpenAck of a link dialled again was renumbered"
            );
            assert!(
                heard.after_ms.is_some() && heard.up && heard.dials <= 3,
                "{fault:?}, peer {peer}: heard {:?} ms after the loss, then {} dials, link up {}",
                heard.after_ms,
                heard.dials,
                heard.up
            );
        }
    }
}

/// The payloads, each of one byte, the subscriber of the test below heard, in order.
#[cfg(feature = "link-history-gate")]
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
#[cfg(feature = "link-history-gate")]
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
    world.peer_next_open();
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
