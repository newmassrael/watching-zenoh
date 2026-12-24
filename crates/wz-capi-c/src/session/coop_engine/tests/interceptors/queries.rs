// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The query half of the policy: a `query` and a `reply` are messages an access-control rule
//! governs as much as a `put` is, in both directions. A query takes different code from a put at
//! both ends (a request is handed to a queryable, not a subscriber, and a reply is made by its call
//! and sent back), so a policy that holds for puts says nothing of these.

use super::super::pair::on_key;
use super::*;
use std::sync::atomic::AtomicUsize;

use crate::abi::{
    z_loaned_query_t, z_moved_bytes_t, z_moved_closure_query_t, z_moved_closure_reply_t,
    z_moved_queryable_t, z_owned_bytes_t, z_owned_closure_query_t, z_owned_closure_reply_t,
    z_owned_queryable_t,
};

/// Count the query in `context`, then answer it on its own key.
unsafe extern "C" fn count_and_answer(
    query: *mut z_loaned_query_t,
    context: *mut std::ffi::c_void,
) {
    let mut payload = payload_of(3);
    // SAFETY: the context is a leaked counter of the test's; the query is live for the call.
    unsafe {
        (*(context as *const AtomicUsize)).fetch_add(1, SeqCst);
        // A reply refused is no reply, which the asking side's count reads.
        let _ = crate::query::z_query_reply(
            query,
            crate::query::z_query_keyexpr(query),
            (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
            std::ptr::null_mut(),
        );
    }
}

/// A queryable of `key` on `session` that answers each query `handled` counts.
fn queryable_of(
    session: &z_owned_session_t,
    key: &str,
    handled: &'static AtomicUsize,
) -> z_owned_queryable_t {
    on_key(key, |ke| {
        // SAFETY: the closure and the queryable are locals handed on; the context is 'static, and
        // the session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_query_t = std::mem::zeroed();
            crate::query::z_closure_query(
                &mut closure,
                Some(count_and_answer),
                None,
                (handled as *const AtomicUsize).cast_mut().cast(),
            );
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                crate::query::z_declare_queryable(
                    z_session_loan(session),
                    &mut queryable,
                    ke,
                    (&mut closure as *mut z_owned_closure_query_t)
                        .cast::<z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            queryable
        }
    })
}

/// A get of `key` on `session` whose replies `answered` counts.
fn ask(session: &z_owned_session_t, key: &str, answered: &'static Answered) {
    let asked = on_key(key, |ke| {
        let mut closure = reply_closure(answered);
        // SAFETY: the closure is a local moved in; the session and the key stand for the call.
        unsafe {
            crate::get::z_get(
                z_session_loan(session),
                ke,
                std::ptr::null(),
                (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
                std::ptr::null_mut(),
            )
        }
    });
    assert_eq!(asked, Z_OK, "the get of {key}");
}

/// How many queries a queryable handled, and how many replies its asker was handed.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    handled: usize,
    replies: usize,
}

/// What comes of a client's get of the governed key, and of one of the free key, each answered by
/// a queryable of the listener.
fn asked(at_listener: &Entries, at_client: &Entries) -> [Asked; 2] {
    let (world, listener, client) = met(at_listener, at_client);
    let handled: [&'static AtomicUsize; 2] = std::array::from_fn(|_| &*Box::leak(Box::default()));
    let queryables = [
        queryable_of(&listener, ALL_GOVERNED, handled[0]),
        queryable_of(&listener, ALL_FREE, handled[1]),
    ];
    world.turns_to_rest();
    let answered: [&'static Answered; 2] = std::array::from_fn(|_| &*Box::leak(Box::default()));
    ask(&client, GOVERNED, answered[0]);
    ask(&client, FREE, answered[1]);
    world.turns_to_rest();
    let came = std::array::from_fn(|at| Asked {
        handled: handled[at].load(SeqCst),
        replies: answered[at].replies.load(SeqCst),
    });
    for mut queryable in queryables {
        // SAFETY: a queryable the listener declared, moved in.
        let undeclared = unsafe {
            crate::query::z_undeclare_queryable(
                (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>(),
            )
        };
        assert_eq!(undeclared, Z_OK);
    }
    world.end([client, listener]);
    came
}

/// A query denied where it is sent or where it is taken in reaches no queryable, and a reply denied
/// where it is made or where it comes back is handed to no asker though its query was handled. The
/// CONTROL is the same two gets with no policy, and the free key's get answered under each. Turned
/// red by a request or a reply that no rule is asked about at the end the leg names.
#[test]
fn a_query_and_a_reply_are_each_denied_at_the_end_the_rules_name() {
    for (at_listener, at_client, governed, what) in [
        (Vec::new(), Vec::new(), (1, 1), "CONTROL: no policy"),
        (
            denying("query", "ingress", ""),
            Vec::new(),
            (0, 0),
            "a query, by the listener's ingress rules",
        ),
        (
            Vec::new(),
            denying("query", "egress", ""),
            (0, 0),
            "a query, by the client's egress rules",
        ),
        (
            denying("reply", "egress", ""),
            Vec::new(),
            (1, 0),
            "a reply, by the listener's egress rules",
        ),
        (
            Vec::new(),
            denying("reply", "ingress", ""),
            (1, 0),
            "a reply, by the client's ingress rules",
        ),
    ] {
        let (handled, replies) = governed;
        assert_eq!(
            asked(&at_listener, &at_client),
            [
                Asked { handled, replies },
                Asked {
                    handled: 1,
                    replies: 1
                }
            ],
            "{what}"
        );
    }
}
