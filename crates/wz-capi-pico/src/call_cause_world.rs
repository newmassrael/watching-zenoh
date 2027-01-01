// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! Why a call of a session of the simulated world (`crate::sim_world`) failed (`call-cause`): a
//! declaration past the limit of its kind, on a session closed, and one whose key is none; and a put
//! whose link the network took. Each failure is the thread's next, told by its own code and kind,
//! whatever failed before it.

use core::cell::Cell;
use core::ffi::c_void;
use core::mem::{zeroed, ManuallyDrop};
use core::ptr::{null, null_mut};

use wz_session_core::link::LinkCauseKind;
use wz_session_core::link_restriction::LinkSlot;

use crate::abi::{z_loaned_keyexpr_t, z_owned_keyexpr_t};
use crate::call_cause::{last, Failure, Why};
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
use crate::ffi::SendPtr;
use crate::keyexpr::{
    z_declare_keyexpr, z_keyexpr_drop, z_keyexpr_from_str, z_keyexpr_move, z_undeclare_keyexpr,
};
use crate::liveliness::{
    z_liveliness_declare_subscriber, z_liveliness_declare_token, z_liveliness_token_drop,
    z_liveliness_token_move, z_owned_liveliness_token_t,
};
#[cfg(all(
    not(wz_additional_apart),
    feature = "config-policy",
    feature = "publication-options"
))]
use crate::publication::{
    zext_publisher_put, zext_put, zext_put_options_default, zext_put_options_t,
};
use crate::pubsub::{z_declare_publisher, z_owned_publisher_t, z_publisher_drop, z_publisher_move};
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
use crate::pubsub::{
    z_delete, z_delete_options_default, z_delete_options_t, z_publisher_options_default,
    z_publisher_options_t, z_put_options_default, z_put_options_t,
};
use crate::pubsub::{z_publisher_loan, z_publisher_put};
use crate::querier::{z_declare_querier, z_owned_querier_t, z_querier_drop, z_querier_move};
use crate::query::{
    z_closure_query, z_closure_query_move, z_declare_queryable, z_owned_closure_query_t,
    z_owned_queryable_t, z_queryable_drop, z_queryable_move,
};
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
use crate::query::{
    z_loaned_query_t, z_owned_query_t, z_query_clone, z_query_drop, z_query_loan, z_query_move,
    z_query_reply,
};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_ENTITY_UNKNOWN, Z_ERR_SESSION_CLOSED, Z_ERR_SYSTEM_OUT_OF_MEMORY,
    Z_ERR_TRANSPORT_TX_FAILED, Z_OK,
};
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
use crate::session::{zp_batch_flush, zp_batch_start, zp_batch_stop};
use crate::sim_world::{Fault, World};
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
use crate::{
    liveliness::z_liveliness_get,
    querier::{z_querier_get, z_querier_loan},
    z_bytes_copy_from_buf, z_bytes_drop,
};
use crate::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
    z_declare_subscriber, z_loaned_session_t, z_owned_bytes_t, z_owned_closure_sample_t,
    z_owned_subscriber_t, z_put, z_session_loan, z_subscriber_drop, z_subscriber_move,
    z_undeclare_subscriber,
};
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
use crate::{z_closure_reply, z_closure_reply_move, z_get, z_owned_closure_reply_t};

/// A declaration of a program's, by what it declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Keyexpr,
    Publisher,
    Querier,
    Subscriber,
    LivelinessSubscriber,
    Queryable,
    Token,
}

const KINDS: [Kind; 7] = [
    Kind::Keyexpr,
    Kind::Publisher,
    Kind::Querier,
    Kind::Subscriber,
    Kind::LivelinessSubscriber,
    Kind::Queryable,
    Kind::Token,
];

/// What a declaration made, let go of at the end of its test.
enum Declared {
    Keyexpr(z_owned_keyexpr_t),
    Publisher(z_owned_publisher_t),
    Querier(z_owned_querier_t),
    Subscriber(z_owned_subscriber_t),
    Queryable(z_owned_queryable_t),
    Token(z_owned_liveliness_token_t),
}

impl Declared {
    /// Undeclare it, declared on `zs`: what the call answered.
    #[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
    unsafe fn undeclare(mut self, zs: *const z_loaned_session_t) -> ZResult {
        match &mut self {
            Declared::Keyexpr(key) => z_undeclare_keyexpr(zs, z_keyexpr_move(key)),
            Declared::Publisher(publisher) => {
                crate::pubsub::z_undeclare_publisher(z_publisher_move(publisher))
            }
            Declared::Querier(querier) => {
                crate::querier::z_undeclare_querier(z_querier_move(querier))
            }
            Declared::Subscriber(subscriber) => {
                z_undeclare_subscriber(z_subscriber_move(subscriber))
            }
            Declared::Queryable(queryable) => {
                crate::query::z_undeclare_queryable(z_queryable_move(queryable))
            }
            Declared::Token(token) => {
                crate::liveliness::z_liveliness_undeclare_token(z_liveliness_token_move(token))
            }
        }
    }

    /// Let go of it, declared on `zs`.
    unsafe fn let_go(mut self, zs: *const z_loaned_session_t) {
        match &mut self {
            Declared::Keyexpr(key) => {
                assert_eq!(z_undeclare_keyexpr(zs, z_keyexpr_move(key)), Z_OK);
            }
            Declared::Publisher(publisher) => z_publisher_drop(z_publisher_move(publisher)),
            Declared::Querier(querier) => z_querier_drop(z_querier_move(querier)),
            Declared::Subscriber(subscriber) => z_subscriber_drop(z_subscriber_move(subscriber)),
            Declared::Queryable(queryable) => z_queryable_drop(z_queryable_move(queryable)),
            Declared::Token(token) => z_liveliness_token_drop(z_liveliness_token_move(token)),
        }
    }
}

/// A key on `text`, which outlives its use.
fn key(text: &str) -> z_loaned_keyexpr_t {
    z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len())
}

/// A sample closure that hears nothing.
unsafe fn sample_closure() -> z_owned_closure_sample_t {
    let mut closure: z_owned_closure_sample_t = zeroed();
    assert_eq!(z_closure_sample(&mut closure, None, None, null_mut()), Z_OK);
    closure
}

/// Declare a `kind` on `text` of the session `zs`: what the call answered, and what it made.
unsafe fn declare(kind: Kind, zs: *const z_loaned_session_t, text: &str) -> (ZResult, Declared) {
    let on = key(text);
    match kind {
        Kind::Keyexpr => {
            let mut made: z_owned_keyexpr_t = zeroed();
            let code = z_declare_keyexpr(zs, &mut made, &on);
            (code, Declared::Keyexpr(made))
        }
        Kind::Publisher => {
            let mut made: z_owned_publisher_t = zeroed();
            let code = z_declare_publisher(zs, &mut made, &on, null());
            (code, Declared::Publisher(made))
        }
        Kind::Querier => {
            let mut made: z_owned_querier_t = zeroed();
            let code = z_declare_querier(zs, &mut made, &on, null_mut());
            (code, Declared::Querier(made))
        }
        Kind::Subscriber => {
            let mut made: z_owned_subscriber_t = zeroed();
            let mut closure = sample_closure();
            let hears = z_closure_sample_move(&mut closure);
            let code = z_declare_subscriber(zs, &mut made, &on, hears, null());
            (code, Declared::Subscriber(made))
        }
        Kind::LivelinessSubscriber => {
            let mut made: z_owned_subscriber_t = zeroed();
            let mut closure = sample_closure();
            let hears = z_closure_sample_move(&mut closure);
            let code = z_liveliness_declare_subscriber(zs, &mut made, &on, hears, null_mut());
            (code, Declared::Subscriber(made))
        }
        Kind::Queryable => {
            let mut made: z_owned_queryable_t = zeroed();
            let mut closure: z_owned_closure_query_t = zeroed();
            assert_eq!(z_closure_query(&mut closure, None, None, null_mut()), Z_OK);
            let answers = z_closure_query_move(&mut closure);
            let code = z_declare_queryable(zs, &mut made, &on, answers, null());
            (code, Declared::Queryable(made))
        }
        Kind::Token => {
            let mut made: z_owned_liveliness_token_t = zeroed();
            let code = z_liveliness_declare_token(zs, &mut made, &on, null());
            (code, Declared::Token(made))
        }
    }
}

/// Fail a call for its key, so the thread's record holds a failure none of the calls after it is
/// read for: what `z_keyexpr_from_str` left, which is also the first failure judged here.
fn fail_for_a_key() -> Failure {
    let before = last().serial;
    // SAFETY: an owned key of zero bits is null, and the text is a C string.
    let code = unsafe {
        let mut made: z_owned_keyexpr_t = zeroed();
        let code = z_keyexpr_from_str(&mut made, c"a//b".as_ptr());
        z_keyexpr_drop(z_keyexpr_move(&mut made));
        code
    };
    assert_eq!(code, Z_EINVAL);
    let told = last();
    assert_eq!(
        told,
        Failure {
            serial: before.wrapping_add(1),
            result: Z_EINVAL,
            why: Why::of(LinkCauseKind::Unstated),
        },
        "a key that is none"
    );
    told
}

/// More declarations of one kind than any test build's limit on them admits.
const PAST_ANY_LIMIT: usize = 5_000;

/// A declaration past its kind's limit tells that limit, and one on a session closed tells the
/// session's state, each the thread's next failure over one of another cause before it: every kind
/// a program declares. Turned red by an exported function whose answer leaves outside
/// `crate::ffi::guarded`, under which the record still tells the key's failure.
#[test]
fn a_declaration_refused_tells_its_limit_and_its_sessions_state() {
    let world = World::new();
    #[cfg(feature = "config-limits")]
    world.limit_next_open(
        "MAX_SUBSCRIPTIONS=2,MAX_QUERYABLES=2,MAX_PUBLISHERS=2,MAX_QUERIERS=2,\
         MAX_DECLARED_KEYEXPRS=16,MAX_LOCAL_TOKENS=2,MAX_LIVELINESS_SUBSCRIPTIONS=2",
    );
    let mut node = world.listening();
    // SAFETY: a session of the world's, open or closed; each value declared on it is let go of
    // before it closes.
    unsafe {
        let zs = z_session_loan(node.place());
        for kind in KINDS {
            let mut held = Vec::new();
            let before = fail_for_a_key();
            let refused = loop {
                assert!(held.len() < PAST_ANY_LIMIT, "{kind:?} has a limit");
                let text = format!("demo/{kind:?}/{}", held.len());
                let (code, made) = declare(kind, zs, &text);
                if code != Z_OK {
                    break code;
                }
                assert_eq!(last(), before, "{kind:?} declared leaves the record");
                held.push(made);
            };
            assert_eq!(
                refused, Z_ERR_SYSTEM_OUT_OF_MEMORY,
                "{kind:?} past the limit"
            );
            assert_eq!(
                last(),
                Failure {
                    serial: before.serial.wrapping_add(1),
                    result: refused,
                    why: Why::of(LinkCauseKind::EntityLimit),
                },
                "{kind:?} past the limit"
            );
            assert!(!held.is_empty(), "CONTROL: {kind:?} within the limit");
            for made in held {
                made.let_go(zs);
            }
        }
        assert_eq!(world.close(&mut node), Z_OK);
        let zs = z_session_loan(node.place());
        for kind in KINDS {
            let before = fail_for_a_key();
            let (code, _) = declare(kind, zs, "demo/closed");
            assert_eq!(code, Z_ERR_SESSION_CLOSED, "{kind:?} on a closed session");
            assert_eq!(
                last(),
                Failure {
                    serial: before.serial.wrapping_add(1),
                    result: code,
                    why: Why::of(LinkCauseKind::WrongState),
                },
                "{kind:?} on a closed session"
            );
        }
    }
    world.end([node]);
}

/// A write to a peer that reads nothing, whose link has no more room, is told the want of room, the
/// link's slot and that one link did not take it, whether it waits for room or is dropped at once,
/// alone or beside a link that takes it, and whichever call makes it; the same peer reading again takes the next. The
/// session is a peer that asks to be told of its drops (`peer-drop-told`). The CONTROL is that writes
/// left before it. Turned red by a refusal for want of room that notes no link
/// (`wz_session_core::write_failure`), or a door whose answer leaves with no cause.
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
#[test]
fn a_write_a_full_link_refuses_tells_the_room_its_slot_and_its_count() {
    /// More writes than a link of any test build holds unsent.
    const FILL_AT_MOST: usize = 5_000;
    /// How far the world's time moves at each look.
    const STEP_MS: u64 = 1;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Door {
        Put,
        Delete,
        PublisherPut,
        #[cfg(feature = "publication-options")]
        ZextPut,
        #[cfg(feature = "publication-options")]
        ZextPublisherPut,
    }
    /// The other peer, where there is one.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Beside {
        None,
        /// It takes the write, and came up before the full link.
        Before,
        /// It takes the write, and came up after the full link.
        After,
        /// Its link is full too.
        Full,
    }
    // The writes a link took with nothing read of it.
    let mut fills = 0;
    let doors = [
        Door::Put,
        Door::Delete,
        Door::PublisherPut,
        #[cfg(feature = "publication-options")]
        Door::ZextPut,
        #[cfg(feature = "publication-options")]
        Door::ZextPublisherPut,
    ];
    for (waits, beside) in [
        (false, Beside::None),
        (true, Beside::None),
        (false, Beside::After),
        (false, Beside::Before),
        (true, Beside::After),
        (true, Beside::Before),
        (false, Beside::Full),
        (true, Beside::Full),
    ] {
        let others = matches!(beside, Beside::Before | Beside::After);
        for door in doors {
            let congestion = if waits {
                crate::qos::Z_CONGESTION_CONTROL_BLOCK
            } else {
                crate::qos::Z_CONGESTION_CONTROL_DROP
            };
            let world = World::moving(STEP_MS);
            crate::redial_world::policies_next_open(&world, &[(c"peer-drop-told", c"on")]);
            let sending = world.listening();
            let earlier = (beside == Beside::Before).then(|| world.dialling());
            let stopped = world.dialling();
            let later = (beside == Beside::After).then(|| world.dialling());
            let full = (beside == Beside::Full).then(|| world.dialling());
            world.turns_to_rest();
            // SAFETY: an open session of the world's; every value is this frame's, and the publisher
            // is let go of before its session closes.
            unsafe {
                let zs = z_session_loan(sending.place());
                let on = key("demo/full");
                let mut publisher: z_owned_publisher_t = zeroed();
                let mut stated: z_publisher_options_t = zeroed();
                z_publisher_options_default(&mut stated);
                stated.congestion_control = congestion;
                assert_eq!(z_declare_publisher(zs, &mut publisher, &on, &stated), Z_OK);
                world.turns_to_rest();
                let write = || {
                    let mut payload: z_owned_bytes_t = zeroed();
                    let bytes = [b'x'; 1000];
                    let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
                    assert_eq!(copied, Z_OK);
                    match door {
                        Door::Put => {
                            let mut options: z_put_options_t = zeroed();
                            z_put_options_default(&mut options);
                            options.congestion_control = congestion;
                            z_put(zs, &on, z_bytes_move(&mut payload), &options)
                        }
                        Door::Delete => {
                            z_bytes_drop(z_bytes_move(&mut payload));
                            let mut options: z_delete_options_t = zeroed();
                            z_delete_options_default(&mut options);
                            options.congestion_control = congestion;
                            z_delete(zs, &on, &options)
                        }
                        #[cfg(feature = "publication-options")]
                        Door::ZextPut => {
                            let mut options: z_put_options_t = zeroed();
                            z_put_options_default(&mut options);
                            options.congestion_control = congestion;
                            let mut stated: zext_put_options_t = zeroed();
                            stated.struct_size = size_of::<zext_put_options_t>();
                            zext_put_options_default(&mut stated);
                            let payload = z_bytes_move(&mut payload);
                            zext_put(zs, &on, payload, &options, &stated)
                        }
                        #[cfg(feature = "publication-options")]
                        Door::ZextPublisherPut => {
                            let from = z_publisher_loan(&publisher);
                            zext_publisher_put(from, z_bytes_move(&mut payload), null(), null())
                        }
                        Door::PublisherPut => {
                            let from = z_publisher_loan(&publisher);
                            z_publisher_put(from, z_bytes_move(&mut payload), null())
                        }
                    }
                };
                world.stop_reading(&stopped, 0);
                if let Some(full) = &full {
                    world.stop_reading(full, 0);
                }
                let before = fail_for_a_key();
                let mut taken = 0;
                let refused = loop {
                    if !waits && others && taken == 2 * fills {
                        break Z_OK;
                    }
                    let code = write();
                    if code != Z_OK {
                        break code;
                    }
                    assert_eq!(last(), before, "{door:?}: a write taken leaves the record");
                    taken += 1;
                    // The other peer reads what it is sent; the full link keeps the world from rest.
                    world.turn();
                    assert!(
                        taken < FILL_AT_MOST,
                        "{door:?}, {waits}, {beside:?}: the link fills"
                    );
                };
                if beside == Beside::None {
                    fills = taken;
                }
                if refused == Z_OK {
                    z_publisher_drop(z_publisher_move(&mut publisher));
                    world.read_again();
                    world.end(
                        [earlier, later, full, Some(stopped), Some(sending)]
                            .into_iter()
                            .flatten(),
                    );
                    continue;
                }
                let slot = LinkSlot::listener(0).map(LinkSlot::get);
                let native = last().why.native;
                assert_eq!(
                    (refused, last()),
                    (
                        Z_ERR_TRANSPORT_TX_FAILED,
                        Failure {
                            serial: before.serial.wrapping_add(1),
                            result: Z_ERR_TRANSPORT_TX_FAILED,
                            why: Why {
                                kind: LinkCauseKind::SendRoom,
                                native,
                                links_failed: if beside == Beside::Full { 2 } else { 1 },
                                slot,
                            },
                        }
                    ),
                    "{door:?}, waits: {waits}, beside: {beside:?}, after {taken} taken"
                );
                world.read_again();
                world.turns_to_rest();
                if !waits {
                    assert_eq!(write(), Z_OK, "{door:?}: a link read again takes a write");
                }
                z_publisher_drop(z_publisher_move(&mut publisher));
            }
            world.end(
                [earlier, later, full, Some(stopped), Some(sending)]
                    .into_iter()
                    .flatten(),
            );
        }
    }
}

/// A put of a peer that may be dropped and that its one link has no room for, under each value of
/// `peer-drop-told`: off, it answers `Z_OK` and the thread's last failure stays as it was; on, it
/// answers the failed send and that failure is the want of room. Its report says dropped under
/// either. The CONTROL is that puts were reported sent before it. Turned red by a put answered by the
/// other value, or by a report that says sent of one no link took.
#[cfg(all(
    not(wz_additional_apart),
    feature = "config-policy",
    feature = "publication-fallback"
))]
#[test]
fn a_peers_put_no_link_had_room_for_answers_as_its_policy_says() {
    use crate::publication::{ZEXT_SEND_DROPPED, ZEXT_SEND_SENT};
    /// More writes than a link of any test build holds unsent.
    const FILL_AT_MOST: usize = 5_000;
    /// How far the world's time moves at each look.
    const STEP_MS: u64 = 1;
    for told in [false, true] {
        let world = World::moving(STEP_MS);
        if told {
            crate::redial_world::policies_next_open(&world, &[(c"peer-drop-told", c"on")]);
        }
        let sending = world.listening();
        let stopped = world.dialling();
        world.turns_to_rest();
        world.stop_reading(&stopped, 0);
        let put = || reported_put(&sending, crate::qos::Z_CONGESTION_CONTROL_DROP);
        let before = fail_for_a_key();
        let mut taken = 0;
        let code = loop {
            let (code, outcome) = put();
            if outcome != ZEXT_SEND_SENT {
                assert_eq!(
                    outcome, ZEXT_SEND_DROPPED,
                    "told {told}, after {taken} taken"
                );
                break code;
            }
            assert_eq!(code, Z_OK, "told {told}, after {taken} taken");
            taken += 1;
            assert!(taken < FILL_AT_MOST, "told {told}: the link fills");
        };
        assert_ne!(taken, 0, "CONTROL: told {told}: the link takes one");
        if told {
            assert_eq!(code, Z_ERR_TRANSPORT_TX_FAILED);
            assert_eq!(last().why.kind, LinkCauseKind::SendRoom);
        } else {
            assert_eq!(code, Z_OK);
            assert_eq!(last(), before, "a put that goes on leaves the record");
        }
        world.read_again();
        world.end([stopped, sending]);
    }
}

/// What a put of 1000 bytes on `node` under `congestion` answers, and the outcome its report says.
#[cfg(all(
    not(wz_additional_apart),
    feature = "config-policy",
    feature = "publication-fallback"
))]
fn reported_put(
    node: &crate::sim_world::Node,
    congestion: crate::qos::z_congestion_control_t,
) -> (ZResult, crate::publication::zext_send_outcome_t) {
    use crate::publication::zext_send_report_t;
    // SAFETY: an open session of the world's; every value is this frame's until the call takes it.
    unsafe {
        let mut payload: z_owned_bytes_t = zeroed();
        let bytes = [b'x'; 1000];
        let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
        assert_eq!(copied, Z_OK);
        let mut options: z_put_options_t = zeroed();
        z_put_options_default(&mut options);
        options.congestion_control = congestion;
        let mut report: zext_send_report_t = zeroed();
        report.struct_size = size_of::<zext_send_report_t>();
        let mut stated: zext_put_options_t = zeroed();
        stated.struct_size = size_of::<zext_put_options_t>();
        zext_put_options_default(&mut stated);
        stated.report = &mut report;
        let zs = z_session_loan(node.place());
        let payload = z_bytes_move(&mut payload);
        let code = zext_put(zs, &key("demo/full"), payload, &options, &stated);
        (code, report.outcome)
    }
}

/// A put that may not be dropped, whose one link has no room for it until its wait is spent, under
/// each value of `tx-expiry-keeps-session`, of a peer and of a client. Off, the link ends for it and
/// the put answers `Z_OK`, as the policy states, so the report alone tells the program: dropped, and
/// the next put finds the link gone. On, the put answers the failed send. The CONTROL is that puts
/// were reported sent before it. Turned red by a report that says sent of a put no link took
/// (`WriteStatements::sent`), or by a put answered by the other value.
#[cfg(all(
    not(wz_additional_apart),
    feature = "config-policy",
    feature = "publication-fallback"
))]
#[test]
fn a_blocking_put_its_one_link_never_took_is_reported_dropped_as_the_link_ends_for_it() {
    use crate::publication::{ZEXT_SEND_DROPPED, ZEXT_SEND_REFUSED, ZEXT_SEND_SENT};
    /// More writes than a link of any test build holds unsent.
    const FILL_AT_MOST: usize = 5_000;
    /// How far the world's time moves at each look.
    const STEP_MS: u64 = 1;
    for (keeps, says) in [
        (c"off", (Z_OK, ZEXT_SEND_DROPPED)),
        (c"on", (Z_ERR_TRANSPORT_TX_FAILED, ZEXT_SEND_REFUSED)),
    ] {
        for client in [false, true] {
            let case = format!("keeps {keeps:?}, client {client}");
            let world = World::moving(STEP_MS);
            let state = || {
                world.configure_next_open(move |config| {
                    // SAFETY: the config the open is about to consume, loaned, and C strings.
                    let told = unsafe {
                        crate::config_policy::zext_config_set_policy(
                            config,
                            c"tx-expiry-keeps-session".as_ptr(),
                            keeps.as_ptr(),
                        )
                    };
                    assert_eq!(told, Z_OK, "a test build's domain holds both values");
                });
            };
            if !client {
                state();
            }
            let listening = world.listening();
            if client {
                state();
            }
            let dialling = world.dialling();
            let (sending, stopped) = if client {
                (&dialling, &listening)
            } else {
                (&listening, &dialling)
            };
            world.turns_to_rest();
            world.stop_reading(stopped, 0);
            let put = || reported_put(sending, crate::qos::Z_CONGESTION_CONTROL_BLOCK);
            let mut taken = 0;
            let ended = loop {
                let answer = put();
                if answer != (Z_OK, ZEXT_SEND_SENT) {
                    break answer;
                }
                taken += 1;
                assert!(taken < FILL_AT_MOST, "{case}: the link fills");
            };
            assert_ne!(taken, 0, "CONTROL: {case}: the link takes one");
            assert_eq!(ended, says, "{case}, after {taken} taken");
            if keeps == c"off" {
                let (_, next) = put();
                assert!(
                    ![ZEXT_SEND_SENT, ZEXT_SEND_DROPPED].contains(&next),
                    "{case}: the link ended for the put, and the next one is reported {next}"
                );
            }
            world.read_again();
            world.end([dialling, listening]);
        }
    }
}

/// The samples a peer heard, counted at `context`.
unsafe extern "C" fn hears(_: *const crate::z_loaned_sample_t, context: *mut c_void) {
    (*context.cast::<Cell<usize>>()).set((*context.cast::<Cell<usize>>()).get() + 1);
}

/// A payload of one byte.
unsafe fn one_byte() -> z_owned_bytes_t {
    let mut payload: z_owned_bytes_t = zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
    payload
}

/// The failure after `before`, of a call that answered `result` for the cause `kind`.
fn next(before: Failure, result: ZResult, kind: LinkCauseKind) -> Failure {
    Failure {
        serial: before.serial.wrapping_add(1),
        result,
        why: Why::of(kind),
    }
}

/// A put on a session that is closed tells the session's state. Turned red by a door that answers a
/// closed session past the boundary.
#[test]
fn a_put_on_a_closed_session_tells_its_state() {
    let world = World::new();
    let mut node = world.listening();
    assert_eq!(world.close(&mut node), Z_OK);
    let before = fail_for_a_key();
    // SAFETY: a session of the world's, closed; the payload is the put's.
    let code = unsafe {
        let zs = z_session_loan(node.place());
        z_put(
            zs,
            &key("demo/state"),
            z_bytes_move(&mut one_byte()),
            null(),
        )
    };
    assert_eq!(code, Z_ERR_SESSION_CLOSED);
    assert_eq!(last(), next(before, code, LinkCauseKind::WrongState));
    world.end([node]);
}

/// A get past those a session holds waiting tells that limit, apart from an entity's. Turned red by
/// a get's door that tells its code's kind alone.
#[test]
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
fn a_get_past_those_that_wait_tells_their_limit() {
    use wz_session_core::caps::MAX_PENDING_QUERIES;
    let world = World::new();
    let sending = world.listening();
    let answering = world.dialling();
    world.turns_to_rest();
    let before = fail_for_a_key();
    // SAFETY: an open session of the world's; every value is this frame's until the get takes it.
    unsafe {
        let zs = z_session_loan(sending.place());
        let mut waiting = 0;
        let code = loop {
            let mut closure: z_owned_closure_reply_t = zeroed();
            assert_eq!(z_closure_reply(&mut closure, None, None, null_mut()), Z_OK);
            let closure = z_closure_reply_move(&mut closure);
            // The query is lost on its way, so the get does not end.
            world.lose_batch(0);
            let code = z_get(zs, &key("demo/state"), c"".as_ptr(), closure, null_mut());
            if code != Z_OK {
                break code;
            }
            waiting += 1;
            assert!(waiting <= MAX_PENDING_QUERIES, "gets have a limit");
            world.turn();
        };
        assert!(waiting > 0, "CONTROL: a get within the limit");
        assert_eq!(last(), next(before, code, LinkCauseKind::PendingLimit));
    }
    world.end([answering, sending]);
}

/// The second undeclaration of a subscriber, whose place another holds, tells a stale handle, and the
/// other hears on; a put through the words a program kept of a publisher let go of is sent for
/// neither it nor the one in its place, and tells the stale handle, where one nobody subscribed to
/// tells nothing. Turned red by a handle read without the generation of its row, or by a put that
/// went nowhere answered as one its filter held back.
#[test]
fn a_handle_let_go_of_is_stale_and_leaves_the_one_in_its_place() {
    let world = World::new();
    let sending = world.listening();
    let answering = world.dialling();
    world.turns_to_rest();
    // SAFETY: sessions of the world's; every value is this frame's, and a copied handle is
    // loaned alone, while its session stands: it is let go of by the block it was copied from.
    unsafe {
        let zs = z_session_loan(sending.place());
        let mut publisher: z_owned_publisher_t = zeroed();
        let on = key("demo/state");
        assert_eq!(z_declare_publisher(zs, &mut publisher, &on, null()), Z_OK);
        let kept = ManuallyDrop::new(core::ptr::read(&publisher));
        z_publisher_drop(z_publisher_move(&mut publisher));
        let on = key("demo/other");
        assert_eq!(z_declare_publisher(zs, &mut publisher, &on, null()), Z_OK);

        let heard = Cell::new(0_usize);
        let subscribe = |at: &mut z_owned_subscriber_t| {
            let mut closure: z_owned_closure_sample_t = zeroed();
            let context = core::ptr::from_ref(&heard).cast_mut().cast();
            assert_eq!(
                z_closure_sample(&mut closure, Some(hears), None, context),
                Z_OK
            );
            let closure = z_closure_sample_move(&mut closure);
            let far = z_session_loan(answering.place());
            assert_eq!(
                z_declare_subscriber(far, at, &key("demo/**"), closure, null()),
                Z_OK
            );
        };
        let mut subscriber: z_owned_subscriber_t = zeroed();
        subscribe(&mut subscriber);
        let let_go = &mut subscriber;
        assert_eq!(z_undeclare_subscriber(z_subscriber_move(let_go)), Z_OK);
        let mut other: z_owned_subscriber_t = zeroed();
        subscribe(&mut other);
        let before = fail_for_a_key();
        let code = z_undeclare_subscriber(z_subscriber_move(let_go));
        assert_eq!(code, Z_ERR_ENTITY_UNKNOWN, "CONTROL: the old handle");
        assert_eq!(last(), next(before, code, LinkCauseKind::StaleHandle));

        world.turns_to_rest();
        let put = |from: &z_owned_publisher_t| {
            let mut bytes = one_byte();
            let code = z_publisher_put(z_publisher_loan(from), z_bytes_move(&mut bytes), null());
            world.turns_to_rest();
            (code, heard.get())
        };
        let before = fail_for_a_key();
        let (code, heard) = put(&kept);
        assert_eq!((code, heard), (Z_ERR_ENTITY_UNKNOWN, 0), "the old handle");
        assert_eq!(last(), next(before, code, LinkCauseKind::StaleHandle));
        let before = last();
        assert_eq!(put(&publisher), (Z_OK, 1), "the ones in their places stand");
        z_subscriber_drop(z_subscriber_move(&mut other));
        world.turns_to_rest();
        assert_eq!(
            put(&publisher),
            (Z_OK, 1),
            "CONTROL: nobody subscribes to it"
        );
        assert_eq!(last(), before);
        z_publisher_drop(z_publisher_move(&mut publisher));
    }
    world.end([answering, sending]);
}

/// A put on a session whose one link the network reset tells the reset and its number, as the
/// link's own end does, whether the put meets the link before the session read its end or after,
/// its dial refused since. The CONTROL is the put its link takes. Turned red by a put refused for
/// a link gone that is told as another failure with no number. A declaration made after the end was
/// read is told it too, whatever code its kind answers.
#[test]
fn a_put_after_its_link_was_reset_tells_the_reset() {
    let put = |zs| {
        // SAFETY: an open session of the world's; the payload is this frame's until the put takes
        // it.
        unsafe {
            let mut payload: z_owned_bytes_t = zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
            z_put(zs, &key("demo/reset"), z_bytes_move(&mut payload), null())
        }
    };
    for read_first in [false, true] {
        let world = World::new();
        let listening = world.listening();
        let client = world.dialling();
        // SAFETY: a session of the world's.
        let zs = unsafe { z_session_loan(client.place()) };
        world.turns_to_rest();
        assert_eq!(put(zs), Z_OK, "CONTROL: the link takes it");
        let before = fail_for_a_key();
        world.refuse_dials();
        world.fault(&client, Fault::Reset);
        if read_first {
            world.turns_to_rest();
        }
        let ended = |code| Failure {
            serial: last().serial,
            result: code,
            why: Why {
                kind: LinkCauseKind::Reset,
                native: 104,
                links_failed: 1,
                slot: LinkSlot::dial(0).map(LinkSlot::get),
            },
        };
        assert_eq!(put(zs), Z_ERR_TRANSPORT_TX_FAILED);
        assert_eq!(last().serial, before.serial.wrapping_add(1));
        assert_eq!(
            last(),
            ended(Z_ERR_TRANSPORT_TX_FAILED),
            "the end read first: {read_first}"
        );
        if read_first {
            for kind in KINDS {
                fail_for_a_key();
                // SAFETY: an open session of the world's, and nothing is made of a refused one.
                let (code, _) = unsafe { declare(kind, zs, "demo/lost") };
                assert!(code < 0, "{kind:?} with no link left: {code}");
                assert_eq!(last(), ended(code), "{kind:?} with no link left");
            }
        }
        world.end([client, listening]);
    }
}

/// While a session dials again after the network reset its one link, the stream made and nothing
/// answered on it, a put and every kind's declaration tell the reset and its number: no link came up
/// since. The CONTROL is the put the first link takes, and the dial begun anew. Turned red by
/// a call told of the link being made, which ended for nothing, or of no end.
#[test]
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
fn a_call_while_a_new_dial_goes_unanswered_tells_the_last_links_end() {
    let world = World::new();
    let listening = world.listening();
    let client = world.dialling();
    // SAFETY: a session of the world's.
    let zs = unsafe { z_session_loan(client.place()) };
    // SAFETY: as above; the put takes its payload.
    let put = || unsafe {
        let mut payload = one_byte();
        z_put(zs, &key("demo/again"), z_bytes_move(&mut payload), null())
    };
    world.turns_to_rest();
    assert_eq!(put(), Z_OK, "CONTROL: the link takes it");
    world.turns_to_rest();
    let dials = world.dials();
    world.fault(&client, Fault::Reset);
    world.lose_batch(0);
    world.turns_until("the dial again", || world.dials() > dials);
    world.turns_to_rest();
    let why = Why {
        kind: LinkCauseKind::Reset,
        native: 104,
        links_failed: 1,
        slot: LinkSlot::dial(0).map(LinkSlot::get),
    };
    let mut untold = Vec::new();
    for call in [None].into_iter().chain(KINDS.map(Some)) {
        let code = call.map_or_else(put, |kind| {
            // SAFETY: as above; a refused declaration makes nothing to let go of.
            unsafe { declare(kind, zs, "demo/again").0 }
        });
        if code == Z_OK || last().why != why {
            untold.push((call, code, last().why));
        }
    }
    world.end([client, listening]);
    assert_eq!(untold, []);
}

/// More bytes than one message carries, none of them written: the pages come zeroed from the
/// system. A 32-bit address space has no such slice.
#[cfg(all(
    not(wz_additional_apart),
    feature = "config-policy",
    target_pointer_width = "64"
))]
struct PastAMessage(*mut u8, std::alloc::Layout);

#[cfg(all(
    not(wz_additional_apart),
    feature = "config-policy",
    target_pointer_width = "64"
))]
impl PastAMessage {
    fn new() -> Self {
        use std::alloc::{GlobalAlloc, Layout, System};
        let layout = Layout::array::<u8>(u32::MAX as usize + 1).expect("a layout of 4 GiB");
        // SAFETY: the layout is not of size zero.
        let pages = unsafe { System.alloc_zeroed(layout) };
        assert!(!pages.is_null(), "4 GiB of address space");
        Self(pages, layout)
    }

    /// A payload that describes the pages where they lie.
    fn payload(&self) -> z_owned_bytes_t {
        // SAFETY: zero is a payload of nothing; the pages stand until the test ends, which no call
        // it makes keeps them past.
        unsafe {
            let mut payload: z_owned_bytes_t = zeroed();
            let made =
                crate::platform::z_bytes_from_static_buf(&mut payload, self.0, self.1.size());
            assert_eq!(made, Z_OK);
            payload
        }
    }
}

#[cfg(all(
    not(wz_additional_apart),
    feature = "config-policy",
    target_pointer_width = "64"
))]
impl Drop for PastAMessage {
    fn drop(&mut self) {
        use std::alloc::{GlobalAlloc, System};
        // SAFETY: the block taken under this layout, which nothing reads any more.
        unsafe { System.dealloc(self.0, self.1) }
    }
}

/// A put of more bytes than one message carries tells its length, of the session and of a
/// publisher. The CONTROL is the put of one byte. Turned red by one told as a failure of a cause
/// unknown.
#[test]
#[cfg(all(
    not(wz_additional_apart),
    feature = "config-policy",
    target_pointer_width = "64"
))]
fn a_put_past_what_a_message_carries_tells_its_length() {
    let past = PastAMessage::new();
    let world = World::new();
    let listening = world.listening();
    let client = world.dialling();
    let heard = Cell::new(0usize);
    // SAFETY: sessions of the world's; every value is this frame's until the call takes it.
    unsafe {
        // A publisher's put goes out only where a subscriber hears its key.
        let on = key("demo/long");
        let mut closure: z_owned_closure_sample_t = zeroed();
        let count = (&raw const heard).cast_mut().cast();
        assert_eq!(
            z_closure_sample(&mut closure, Some(hears), None, count),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = zeroed();
        let hearing = z_session_loan(listening.place());
        let closure = z_closure_sample_move(&mut closure);
        assert_eq!(
            z_declare_subscriber(hearing, &mut subscriber, &on, closure, null()),
            Z_OK
        );
        let zs = z_session_loan(client.place());
        let mut publisher: z_owned_publisher_t = zeroed();
        assert_eq!(z_declare_publisher(zs, &mut publisher, &on, null()), Z_OK);
        world.turns_to_rest();
        for by_publisher in [false, true] {
            let put = |mut payload: z_owned_bytes_t| {
                let payload = z_bytes_move(&mut payload);
                if by_publisher {
                    z_publisher_put(z_publisher_loan(&publisher), payload, null())
                } else {
                    z_put(zs, &on, payload, null())
                }
            };
            assert_eq!(put(one_byte()), Z_OK, "CONTROL: {by_publisher}");
            world.turns_to_rest();
            let before = fail_for_a_key();
            let code = put(past.payload());
            assert_eq!(code, Z_ERR_TRANSPORT_TX_FAILED);
            let told = Failure {
                why: Why {
                    links_failed: 1,
                    slot: LinkSlot::dial(0).map(LinkSlot::get),
                    ..Why::of(LinkCauseKind::TooLong)
                },
                ..next(before, code, LinkCauseKind::TooLong)
            };
            assert_eq!(last(), told, "by a publisher: {by_publisher}");
        }
        z_publisher_drop(z_publisher_move(&mut publisher));
        z_subscriber_drop(z_subscriber_move(&mut subscriber));
    }
    world.end([client, listening]);
    assert_eq!(heard.get(), 2, "the puts of one byte alone");
}

/// A call that has a message to send over the one link of its session.
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sends {
    /// The declaration of an entity.
    Declares(Kind),
    /// Its undeclaration.
    Undeclares(Kind),
    /// A get.
    Get,
    /// A querier's get.
    QuerierGet,
    /// A get of the tokens.
    LivelinessGet,
    /// The flush of a batch that holds a put.
    Flush,
}

/// A call whose message is the first over a link the network reset, before the session read the
/// link's end, tells the reset and its number, as a put does: every kind's declaration and
/// undeclaration, the gets, and the flush of a batch. The declarations made after it, before the
/// session read the link's end and once it has, tell the same end. The CONTROL is the same call
/// made before the reset, which the link takes. Turned red by a refusal that is told as another
/// failure with no number, or by one that says nothing of an end already told.
#[test]
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
fn a_call_that_meets_its_links_reset_tells_the_reset() {
    let undeclares = [
        Kind::Keyexpr,
        Kind::Subscriber,
        Kind::LivelinessSubscriber,
        Kind::Queryable,
        Kind::Token,
    ];
    let calls = KINDS
        .map(Sends::Declares)
        .into_iter()
        .chain(undeclares.map(Sends::Undeclares))
        .chain([
            Sends::Get,
            Sends::QuerierGet,
            Sends::LivelinessGet,
            Sends::Flush,
        ]);
    let mut untold = Vec::new();
    for call in calls {
        let world = World::new();
        let listening = world.listening();
        let client = world.dialling();
        world.turns_to_rest();
        // SAFETY: a session of the world's; every value is this frame's until the call takes it.
        let make = |of: Option<Declared>, on: &str| unsafe {
            let zs = z_session_loan(client.place());
            match (call, of) {
                (Sends::Declares(kind), _) => declare(kind, zs, on).0,
                (Sends::Undeclares(_), Some(made)) => made.undeclare(zs),
                (Sends::Flush, _) => zp_batch_flush(zs),
                (_, of) => {
                    let mut closure: z_owned_closure_reply_t = zeroed();
                    assert_eq!(z_closure_reply(&mut closure, None, None, null_mut()), Z_OK);
                    let closure = z_closure_reply_move(&mut closure);
                    match (call, of) {
                        (Sends::QuerierGet, Some(Declared::Querier(asks))) => {
                            let asks = z_querier_loan(&asks);
                            z_querier_get(asks, c"".as_ptr(), closure, null_mut())
                        }
                        (Sends::LivelinessGet, _) => {
                            z_liveliness_get(zs, &key(on), closure, null_mut())
                        }
                        _ => z_get(zs, &key(on), c"".as_ptr(), closure, null_mut()),
                    }
                }
            }
        };
        // SAFETY: as above.
        let held = |on: &str| match call {
            Sends::Undeclares(_) | Sends::QuerierGet => {
                let kind = match call {
                    Sends::Undeclares(kind) => kind,
                    _ => Kind::Querier,
                };
                let (code, made) = unsafe { declare(kind, z_session_loan(client.place()), on) };
                assert_eq!(code, Z_OK);
                Some(made)
            }
            Sends::Flush => {
                // SAFETY: as above; the put takes its payload.
                unsafe {
                    let zs = z_session_loan(client.place());
                    let mut payload = one_byte();
                    assert_eq!(zp_batch_start(zs), Z_OK);
                    let put = z_put(zs, &key(on), z_bytes_move(&mut payload), null());
                    assert_eq!(put, Z_OK);
                }
                None
            }
            _ => None,
        };
        // A querier's get goes out only where a queryable answers its key.
        let serves = (call == Sends::QuerierGet).then(|| {
            // SAFETY: a session of the world's.
            let zs = unsafe { z_session_loan(listening.place()) };
            let (code, made) = unsafe { declare(Kind::Queryable, zs, "demo/**") };
            assert_eq!(code, Z_OK);
            (zs, made)
        });
        let first = held("demo/first");
        world.turns_to_rest();
        assert_eq!(make(first, "demo/first"), Z_OK, "CONTROL: {call:?}");
        if call == Sends::Flush {
            // A flush leaves the window open, and one that stands open is started by no call.
            // SAFETY: a session of the world's.
            assert_eq!(
                unsafe { zp_batch_stop(z_session_loan(client.place())) },
                Z_OK
            );
        }
        let second = held("demo/second");
        world.turns_to_rest();
        world.refuse_dials();
        world.fault(&client, Fault::Reset);
        let before = fail_for_a_key();
        let code = make(second, "demo/second");
        let told = Failure {
            serial: before.serial.wrapping_add(1),
            result: code,
            why: Why {
                kind: LinkCauseKind::Reset,
                native: 104,
                links_failed: 1,
                slot: LinkSlot::dial(0).map(LinkSlot::get),
            },
        };
        if code == Z_OK || last() != told {
            untold.push((call, None, code, last().why));
        }
        for read in [false, true] {
            if read {
                world.turns_to_rest();
            }
            for kind in KINDS {
                // SAFETY: as above; a refused declaration makes nothing to let go of.
                let code = unsafe { declare(kind, z_session_loan(client.place()), "demo/after").0 };
                if code == Z_OK || last().why != told.why {
                    untold.push((call, Some((kind, read)), code, last().why));
                }
            }
        }
        if let Some((zs, made)) = serves {
            // SAFETY: declared above on `zs`, which stands.
            unsafe { made.let_go(zs) };
        }
        world.end([client, listening]);
    }
    assert_eq!(untold, []);
}

/// A key longer than the session holds is told as one, of every declaration and of every get that
/// states it. The CONTROL is the longest key the session holds, which each takes. Turned red by a
/// long key told as a failure of a cause unknown.
#[test]
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
fn a_key_past_what_the_session_holds_tells_its_length() {
    /// The longest key a session of this build holds.
    const MOST: usize = 256;
    let world = World::new();
    let listening = world.listening();
    let client = world.dialling();
    world.turns_to_rest();
    let mut untold = Vec::new();
    let calls = KINDS.map(Some).into_iter().chain([None]);
    for (call, tokens) in calls.flat_map(|call| [(call, false), (call, true)]) {
        if call.is_some() && tokens {
            continue;
        }
        // SAFETY: a session of the world's; every value is this frame's until the call takes it.
        let make = |bytes: usize| unsafe {
            let zs = z_session_loan(client.place());
            let text = "k".repeat(bytes);
            if let Some(kind) = call {
                let (code, made) = declare(kind, zs, &text);
                if code == Z_OK {
                    made.let_go(zs);
                }
                return code;
            }
            let mut closure: z_owned_closure_reply_t = zeroed();
            assert_eq!(z_closure_reply(&mut closure, None, None, null_mut()), Z_OK);
            let closure = z_closure_reply_move(&mut closure);
            if tokens {
                z_liveliness_get(zs, &key(&text), closure, null_mut())
            } else {
                z_get(zs, &key(&text), c"".as_ptr(), closure, null_mut())
            }
        };
        assert_eq!(make(MOST), Z_OK, "CONTROL: {call:?}, tokens {tokens}");
        world.turns_to_rest();
        let before = fail_for_a_key();
        let code = make(MOST + 1);
        let told = next(before, Z_ERR_SYSTEM_OUT_OF_MEMORY, LinkCauseKind::TooLong);
        if last() != told {
            untold.push((call, tokens, code, last().why));
        }
    }
    world.end([client, listening]);
    assert_eq!(untold, []);
}

/// Over a link whose peer reads nothing, a flush whose batch the link holds is late and no failure: it
/// answers as sent once its wait is spent and leaves no cause. The put the link then has no room for is
/// refused, and tells the want of room. The CONTROL is the flushes before. Turned red by a flush that
/// answers as refused what its link writes later, or by a put refused for a cause unknown.
#[test]
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
fn a_put_behind_a_late_flush_tells_the_room() {
    /// More flushes than a link of any test build holds unsent.
    const FILL_AT_MOST: usize = 5_000;
    /// How far the world's time moves at each look.
    const STEP_MS: u64 = 100;
    let world = World::moving(STEP_MS);
    let listening = world.listening();
    let client = world.dialling();
    world.turns_to_rest();
    world.stop_reading(&listening, 1);
    let before = fail_for_a_key();
    // SAFETY: a session of the world's; each payload is the put's.
    let (code, taken) = unsafe {
        let zs = z_session_loan(client.place());
        let mut taken = 0;
        assert_eq!(zp_batch_start(zs), Z_OK);
        loop {
            let mut payload: z_owned_bytes_t = zeroed();
            let bytes = [b'x'; 1000];
            let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
            assert_eq!(copied, Z_OK);
            let put = z_put(zs, &key("demo/full"), z_bytes_move(&mut payload), null());
            if put != Z_OK {
                break (put, taken);
            }
            assert_eq!(zp_batch_flush(zs), Z_OK, "late after {taken} taken");
            taken += 1;
            assert!(taken < FILL_AT_MOST, "the link fills");
        }
    };
    assert!(taken > 0, "CONTROL: a flush the link takes");
    assert_eq!(code, Z_ERR_TRANSPORT_TX_FAILED);
    // The first failure told since: no flush was one.
    let put = Failure {
        why: Why {
            links_failed: 1,
            slot: LinkSlot::dial(0).map(LinkSlot::get),
            ..Why::of(LinkCauseKind::SendRoom)
        },
        ..next(before, code, LinkCauseKind::SendRoom)
    };
    assert_eq!(last(), put);
    world.read_again();
    world.end([client, listening]);
}

/// Keep the query the callback is lent at `context`.
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
unsafe extern "C" fn keep_query(query: *const z_loaned_query_t, context: *mut c_void) {
    assert_eq!(z_query_clone(&mut *context.cast(), query), Z_OK);
}

/// What becomes of the link a query came by before the reply to it.
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Query {
    /// The network reset it, its end not read yet.
    Reset,
    /// The network reset it, and the session read its end.
    ResetRead,
    /// Its peer reads nothing.
    Full,
    /// Its session was closed.
    Closed,
    /// The reply is made inside the session's own send on it.
    InSend,
    /// It stands, and the reply is of more bytes than a message carries.
    #[cfg(target_pointer_width = "64")]
    Long,
}

/// A reply its query's link did not take tells why: the link's end, the want of room of one that
/// stands, the state of a session closed or in its own transport's send, or the reply's own length. The CONTROL is the reply
/// made before. Turned red by a refused reply told as a failure of a cause unknown.
#[test]
#[cfg(all(not(wz_additional_apart), feature = "config-policy"))]
fn a_reply_its_link_refuses_tells_why() {
    /// More replies than a link of any test build holds unsent.
    const FILL_AT_MOST: usize = 5_000;
    /// How far the world's time moves at each look.
    const STEP_MS: u64 = 100;
    let slot = LinkSlot::listener(0).map(LinkSlot::get);
    let link = |kind, native| Why {
        kind,
        native,
        links_failed: 1,
        slot,
    };
    let state = Why::of(LinkCauseKind::WrongState);
    let mut told = Vec::new();
    for (meets, why) in [
        (Query::Reset, link(LinkCauseKind::Reset, 104)),
        (Query::ResetRead, link(LinkCauseKind::Reset, 104)),
        (Query::Full, link(LinkCauseKind::SendRoom, 0)),
        (Query::Closed, state),
        (Query::InSend, state),
        #[cfg(target_pointer_width = "64")]
        (Query::Long, Why::of(LinkCauseKind::TooLong)),
    ] {
        let world = World::moving(STEP_MS);
        let mut serving = world.listening();
        let asking = world.dialling();
        // SAFETY: sessions of the world's; every value is this frame's, which outlives the callback.
        unsafe {
            let zs = z_session_loan(serving.place());
            let mut kept: z_owned_query_t = zeroed();
            let mut closure: z_owned_closure_query_t = zeroed();
            let at = (&raw mut kept).cast();
            assert_eq!(
                z_closure_query(&mut closure, Some(keep_query), None, at),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = zeroed();
            let answers = z_closure_query_move(&mut closure);
            let on = key("demo/reply");
            assert_eq!(
                z_declare_queryable(zs, &mut queryable, &on, answers, null()),
                Z_OK
            );
            world.turns_to_rest();
            let mut closure: z_owned_closure_reply_t = zeroed();
            assert_eq!(z_closure_reply(&mut closure, None, None, null_mut()), Z_OK);
            let closure = z_closure_reply_move(&mut closure);
            let far = z_session_loan(asking.place());
            assert_eq!(z_get(far, &on, c"".as_ptr(), closure, null_mut()), Z_OK);
            world.turns_until("the query", || {
                crate::query::z_internal_query_check(&raw const kept)
            });
            let query = SendPtr(z_query_loan(&raw const kept).cast_mut().cast());
            let reply = move || {
                let query = query;
                let mut payload: z_owned_bytes_t = zeroed();
                let bytes = [b'x'; 1000];
                let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
                assert_eq!(copied, Z_OK);
                let on = key("demo/reply");
                z_query_reply(query.0.cast(), &on, z_bytes_move(&mut payload), null())
            };
            assert_eq!(reply(), Z_OK, "CONTROL: {meets:?}");
            world.turns_to_rest();
            world.refuse_dials();
            let answered = match meets {
                Query::Reset | Query::ResetRead => {
                    world.fault(&serving, Fault::Reset);
                    if meets == Query::ResetRead {
                        world.turns_to_rest();
                    }
                    (reply(), last().why)
                }
                Query::Full => {
                    world.stop_reading(&asking, 0);
                    let refused = (0..FILL_AT_MOST)
                        .map(|_| reply())
                        .find(|code| *code != Z_OK);
                    (refused.expect("the link fills"), last().why)
                }
                Query::Closed => {
                    assert_eq!(world.close(&mut serving), Z_OK);
                    (reply(), last().why)
                }
                Query::InSend => {
                    let inside = std::sync::Arc::new(std::sync::Mutex::new(None));
                    let into = std::sync::Arc::clone(&inside);
                    world.call_inside_next_send(&serving, move || {
                        *into.lock().unwrap() = Some((reply(), last().why));
                    });
                    assert_eq!(reply(), Z_OK, "the reply the send is of");
                    let made = inside.lock().unwrap().take();
                    made.expect("the send was made")
                }
                #[cfg(target_pointer_width = "64")]
                Query::Long => {
                    let past = PastAMessage::new();
                    let mut payload = past.payload();
                    let payload = z_bytes_move(&mut payload);
                    let code = z_query_reply(z_query_loan(&raw const kept), &on, payload, null());
                    (code, last().why)
                }
            };
            let code = if meets == Query::Closed {
                Z_ERR_SESSION_CLOSED
            } else {
                Z_ERR_TRANSPORT_TX_FAILED
            };
            if answered != (code, why) {
                told.push((meets, answered));
            }
            world.read_again();
            z_query_drop(z_query_move(&mut kept));
            z_queryable_drop(z_queryable_move(&mut queryable));
        }
        world.end([asking, serving]);
    }
    assert_eq!(told, []);
}
