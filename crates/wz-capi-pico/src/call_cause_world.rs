// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! Why a call of a session of the simulated world (`crate::sim_world`) failed (`call-cause`): a
//! declaration past the limit of its kind, on a session closed, and one whose key is none; and a put
//! whose link the network took. Each failure is the thread's next, told by its own code and kind,
//! whatever failed before it.

use core::mem::zeroed;
use core::ptr::{null, null_mut};

use wz_session_core::link::LinkCauseKind;

use crate::abi::{z_loaned_keyexpr_t, z_owned_keyexpr_t};
use crate::call_cause::{last, Failure, Why};
use crate::keyexpr::{
    z_declare_keyexpr, z_keyexpr_drop, z_keyexpr_from_str, z_keyexpr_move, z_undeclare_keyexpr,
};
use crate::liveliness::{
    z_liveliness_declare_subscriber, z_liveliness_declare_token, z_liveliness_token_drop,
    z_liveliness_token_move, z_owned_liveliness_token_t,
};
use crate::pubsub::{z_declare_publisher, z_owned_publisher_t, z_publisher_drop, z_publisher_move};
use crate::querier::{z_declare_querier, z_owned_querier_t, z_querier_drop, z_querier_move};
use crate::query::{
    z_closure_query, z_closure_query_move, z_declare_queryable, z_owned_closure_query_t,
    z_owned_queryable_t, z_queryable_drop, z_queryable_move,
};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_SESSION_CLOSED, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_ERR_TRANSPORT_TX_FAILED,
    Z_OK,
};
use crate::sim_world::{Fault, World};
use crate::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
    z_declare_subscriber, z_loaned_session_t, z_owned_bytes_t, z_owned_closure_sample_t,
    z_owned_subscriber_t, z_put, z_session_loan, z_subscriber_drop, z_subscriber_move,
};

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

/// A put on a session whose one link the network reset tells the reset and its number, as the
/// link's own end does, whether the put meets the link before the session read its end or after,
/// its dial refused since. The CONTROL is the put its link takes. Turned red by a put refused for
/// a link gone that is told as another failure with no number.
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
        assert_eq!(put(zs), Z_ERR_TRANSPORT_TX_FAILED);
        let told = last();
        assert_eq!(
            (told.serial, told.result, told.why.kind, told.why.native),
            (
                before.serial.wrapping_add(1),
                Z_ERR_TRANSPORT_TX_FAILED,
                LinkCauseKind::Reset,
                104
            ),
            "the end read first: {read_first}"
        );
        world.end([client, listening]);
    }
}
