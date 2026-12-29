// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Queries and queryables through the doors, on sessions of this library that meet in the simulated
//! world (`crate::sim_world`): each get is asked once the world rests, so the queryable it asks has
//! been heard of, and carried through to its end with no wait on the host's clock.

#[cfg(feature = "query")]
use super::pair::{across, on_key, querier_of, undeclare_querier, undeclare_queryable};
use super::*;
use crate::sim_world::World;
#[cfg(feature = "query")]
use std::sync::atomic::Ordering::SeqCst;

/// The key the gets here ask.
#[cfg(feature = "query")]
const ON: &str = "wz/coop/asking";

/// A queryable is declared on a session of the cooperative engine through the port: the
/// declaration answers `Z_OK` with a queryable that names its key, and its undeclaration
/// `Z_OK` with the handle left in its gravestone state; the key it names lies where the engine's
/// record keeps it, not in the caller's text. Turned red by a declaration that does not reach
/// the engine's rows (a refusal), a queryable that keeps no key, or one that names the
/// caller's text.
#[test]
fn a_queryable_is_declared_and_undeclared_on_a_session_of_the_engine() {
    use crate::abi::{
        z_moved_closure_query_t, z_moved_queryable_t, z_owned_queryable_t, z_view_keyexpr_t,
    };
    use crate::keyexpr::{keyexpr_str, z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::query::{
        z_declare_queryable, z_internal_queryable_check, z_queryable_keyexpr, z_queryable_loan,
        z_undeclare_queryable,
    };

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let dropped: &'static std::sync::atomic::AtomicUsize = Box::leak(Box::default());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ],
            "the peer listens",
        );
        world.turns_to_rest();
        let key = CString::new("wz/coop/answers").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);

        let mut closure = query_closure(dropped);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*peer),
                &mut queryable,
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut crate::abi::z_owned_closure_query_t)
                    .cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        assert!(z_internal_queryable_check(&queryable));
        let named = keyexpr_str(z_queryable_keyexpr(z_queryable_loan(&queryable)));
        assert_eq!(named, Some("wz/coop/answers"));
        assert_ne!(
            named.map(str::as_ptr),
            Some(key.as_ptr().cast::<u8>()),
            "the record's text, not the caller's"
        );
        assert_eq!(
            z_undeclare_queryable(
                (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
            ),
            Z_OK
        );
        assert!(!z_internal_queryable_check(&queryable), "a gravestone");
        world.end([peer]);
    }
}

/// A queryable's closure is let go of at its session's close, and its key is lent past the
/// close where the close keeps its record (`closed-entity-key` = `keep`, zenoh-c's, which the
/// build's zenoh-session-rules carry), until its undeclaration lets the record go; where the
/// close takes the record the key is null past it.
///
/// Turned red by a close that keeps the closure ("at the close"), one that lets go of a record
/// it keeps ("where it lay"), or a closure let go of twice ("let go of once").
#[test]
fn a_queryables_key_past_the_close_is_lent_until_its_undeclaration() {
    use crate::abi::{
        z_moved_closure_query_t, z_moved_queryable_t, z_owned_queryable_t, z_view_keyexpr_t,
    };
    use crate::keyexpr::{keyexpr_str, z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::query::{
        z_declare_queryable, z_queryable_keyexpr, z_queryable_loan, z_undeclare_queryable,
    };
    use std::sync::atomic::Ordering;

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let dropped: &'static std::sync::atomic::AtomicUsize = Box::leak(Box::default());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let mut peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ],
            "the peer listens",
        );
        world.turns_to_rest();
        let key = CString::new("wz/coop/kept").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut closure = query_closure(dropped);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*peer),
                &mut queryable,
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut crate::abi::z_owned_closure_query_t)
                    .cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        let lent =
            || keyexpr_str(z_queryable_keyexpr(z_queryable_loan(&queryable))).map(str::as_ptr);
        let before = lent();
        assert!(before.is_some(), "CONTROL: lent while the session is open");
        assert_eq!(world.close(&mut peer), Z_OK);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the closure goes at the close"
        );
        if cfg!(feature = "zenoh-session-rules") {
            assert_eq!(lent(), before, "the record's key, where it lay");
        } else {
            assert_eq!(lent(), None, "no key past the close");
        }
        assert_eq!(
            z_undeclare_queryable(
                (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
            ),
            Z_OK
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "let go of once");
        world.end([peer]);
    }
}

/// Two sessions that meet carry a query each way through the doors: the `z_get` of one, and a
/// querier it declares, reach the other's queryable, each answered with its payload whole and each
/// get ended by its closure's `drop`; the querier names its key and its session. Turned red by a
/// door that asks or answers beside the port (a get that reaches no face, a reply that is not sent
/// back).
#[cfg(feature = "query")]
#[test]
fn a_query_crosses_two_sessions_of_the_engine_each_way() {
    use crate::querier::{z_querier_keyexpr, z_querier_loan};

    static LEN: usize = 6;
    across(|world, asking, answering| {
        let queryable = on_key(ON, |ke| {
            // SAFETY: the session and the key stand for the call, and the length is 'static.
            unsafe { answer_on(answering, ke, &LEN) }
        });
        let querier = querier_of(asking, ON);
        world.turns_to_rest();
        assert!(on_key(ON, |ke| {
            // SAFETY: the querier is live, and the key stands for the call.
            unsafe {
                crate::keyexpr::z_keyexpr_equals(z_querier_keyexpr(z_querier_loan(&querier)), ke)
            }
        }));
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        // SAFETY: the querier and its session are live.
        unsafe {
            assert_eq!(
                crate::querier::z_querier_id(z_querier_loan(&querier))
                    .zid
                    .id,
                crate::zid::z_info_zid(z_session_loan(asking)).id
            );
        }
        for by_querier in [false, true] {
            let answered: &'static Answered = Box::leak(Box::default());
            let asked = if by_querier {
                ask(&querier, reply_closure(answered))
            } else {
                get(asking, reply_closure(answered), |_| ())
            };
            assert_eq!(asked, Z_OK);
            world.turns_until("the get ends", || answered.ended.load(SeqCst) == 1);
            assert_eq!(
                (answered.replies.load(SeqCst), answered.bytes.load(SeqCst)),
                (1, LEN),
                "asked by a querier: {by_querier}"
            );
        }
        undeclare_querier(querier);
        undeclare_queryable(queryable);
    });
}

/// A get of [`ON`] on `session` with the options `state` states over the defaults, whose replies and
/// end `closure` is told.
#[cfg(feature = "query")]
fn get(
    session: &z_owned_session_t,
    mut closure: crate::abi::z_owned_closure_reply_t,
    state: impl FnOnce(&mut crate::get::z_get_options_t),
) -> ZResult {
    on_key(ON, |ke| {
        // SAFETY: the options are a local the default writes whole, the closure a local moved in,
        // and the session and the key stand for the call.
        unsafe {
            let mut options: crate::get::z_get_options_t = std::mem::zeroed();
            crate::get::z_get_options_default(&mut options);
            options.timeout_ms = GET_TIMEOUT_MS;
            state(&mut options);
            crate::get::z_get(
                z_session_loan(session),
                ke,
                std::ptr::null(),
                (&mut closure as *mut crate::abi::z_owned_closure_reply_t)
                    .cast::<crate::abi::z_moved_closure_reply_t>(),
                &mut options,
            )
        }
    })
}

/// A get of `querier`'s, whose replies and end `closure` is told.
#[cfg(feature = "query")]
fn ask(
    querier: &crate::abi::z_owned_querier_t,
    mut closure: crate::abi::z_owned_closure_reply_t,
) -> ZResult {
    // SAFETY: the querier is live; the closure is a local moved in.
    unsafe {
        crate::querier::z_querier_get(
            crate::querier::z_querier_loan(querier),
            std::ptr::null(),
            (&mut closure as *mut crate::abi::z_owned_closure_reply_t)
                .cast::<crate::abi::z_moved_closure_reply_t>(),
            std::ptr::null_mut(),
        )
    }
}

/// The queries a queryable keeps, each unanswered and so under way until it is let go of.
#[cfg(feature = "query")]
type Kept = wz_host_sync::Mutex<Vec<crate::abi::z_owned_query_t>>;

#[cfg(feature = "query")]
unsafe extern "C" fn keep(
    query: *mut crate::abi::z_loaned_query_t,
    context: *mut std::ffi::c_void,
) {
    // SAFETY: the context is a leaked `Kept` of the test's; the query is the door's, live for the
    // call, and its clone a local handed on.
    unsafe {
        let mut kept: crate::abi::z_owned_query_t = std::mem::zeroed();
        crate::query::z_query_clone(&mut kept, query);
        (*context.cast::<Kept>()).lock().push(kept);
    }
}

/// A queryable of [`ON`] on `session` that puts each query it is asked in `kept`.
#[cfg(feature = "query")]
fn keeping(session: &z_owned_session_t, kept: &'static Kept) -> crate::abi::z_owned_queryable_t {
    on_key(ON, |ke| {
        // SAFETY: the closure and the queryable are locals handed on; the context is 'static, and
        // the session and the key stand for the call.
        unsafe {
            let mut closure: crate::abi::z_owned_closure_query_t = std::mem::zeroed();
            crate::query::z_closure_query(
                &mut closure,
                Some(keep),
                None,
                (kept as *const Kept).cast_mut().cast(),
            );
            let mut queryable: crate::abi::z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                crate::query::z_declare_queryable(
                    z_session_loan(session),
                    &mut queryable,
                    ke,
                    (&mut closure as *mut crate::abi::z_owned_closure_query_t)
                        .cast::<crate::abi::z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            queryable
        }
    })
}

/// Let go of the queries in `kept`.
#[cfg(feature = "query")]
fn let_go_of(kept: &Kept) {
    for mut query in kept.lock().drain(..) {
        // SAFETY: a query the callback kept, let go of once.
        unsafe {
            crate::query::z_query_drop(
                (&mut query as *mut crate::abi::z_owned_query_t)
                    .cast::<crate::abi::z_moved_query_t>(),
            );
        }
    }
}

/// What a get is under way in: `run` is handed the session that asks, its querier of [`ON`], and how
/// a get it is given is brought to the other session's queryable, which keeps the query.
#[cfg(feature = "query")]
fn with_a_query_kept(
    run: impl Fn(&z_owned_session_t, crate::abi::z_owned_querier_t, &dyn Fn(ZResult)),
) {
    across(|world, asking, answering| {
        let kept: &'static Kept = Box::leak(Box::default());
        let queryable = keeping(answering, kept);
        let querier = querier_of(asking, ON);
        world.turns_to_rest();
        run(asking, querier, &|asked| {
            assert_eq!(asked, Z_OK);
            world.turns_until("the query is kept", || kept.lock().len() == 1);
        });
        let_go_of(kept);
        undeclare_queryable(queryable);
    });
}

/// A get whose call states no timeout ends when the `queries_default_timeout` its session's
/// configuration states has passed, to the millisecond of the world's time, and after upstream's ten
/// seconds where it states none (the CONTROL): the queryable that was asked keeps the query, so
/// nothing but the timeout ends the get. Turned red by an open that leaves the key out of the
/// session's defaults, or a get that times itself by another.
#[cfg(all(feature = "query", feature = "time-base"))]
#[test]
fn a_get_that_states_no_timeout_waits_as_long_as_its_session_states() {
    for (stated, ms) in [(Some(1_234), 1_234), (None, 10_000)] {
        let entries: Vec<_> = stated
            .iter()
            .map(|ms: &u64| ("queries_default_timeout", ms.to_string()))
            .collect();
        let (world, answering, asking) = super::pair::met(&[], &entries);
        let kept: &'static Kept = Box::leak(Box::default());
        let queryable = keeping(&answering, kept);
        world.turns_to_rest();
        let answered: &'static Answered = Box::leak(Box::default());
        let asked_at = world.now_ms();
        assert_eq!(
            get(&asking, reply_closure(answered), |options| {
                options.timeout_ms = 0;
            }),
            Z_OK
        );
        world.turns_until("the get ends", || answered.ended.load(SeqCst) == 1);
        assert_eq!(
            kept.lock().len(),
            1,
            "CONTROL: the query was asked and kept"
        );
        assert_eq!(world.now_ms() - asked_at, ms, "{stated:?}");
        let_go_of(kept);
        undeclare_queryable(queryable);
        world.end([asking, answering]);
    }
}

/// The undeclaration of a querier ends the gets it asked that are under way, as upstream's removes
/// its querier's pending queries: the get's closure is let go of once the call returns, while the
/// other session still keeps the query, and nothing replied. Turned red by a querier's get not asked
/// for its querier (`querier::owner_of`), or an undeclaration that ends none of its gets.
#[cfg(feature = "query")]
#[test]
fn a_queriers_undeclaration_ends_the_gets_it_asked() {
    with_a_query_kept(|_, querier, brought| {
        let answered: &'static Answered = Box::leak(Box::default());
        brought(ask(&querier, reply_closure(answered)));
        assert_eq!(answered.ended.load(SeqCst), 0, "CONTROL: under way");
        undeclare_querier(querier);
        assert_eq!(answered.ended.load(SeqCst), 1);
        assert_eq!(answered.replies.load(SeqCst), 0);
    });
}

/// A get is ended by the token it was made with: the cancel lets its closure go before it returns,
/// while the other session still keeps the query, and nothing replied. Turned red by a get that
/// takes its token and does not end with it.
#[cfg(all(feature = "query", not(feature = "zenoh-c-no-unstable-api")))]
#[test]
fn a_get_is_ended_by_the_cancel_of_its_token() {
    use crate::cancellation::*;

    with_a_query_kept(|asking, querier, brought| {
        let answered: &'static Answered = Box::leak(Box::default());
        // SAFETY: the tokens are locals the calls overwrite, the first moved into the get, whose
        // flag the clone shares.
        unsafe {
            let mut token: z_owned_cancellation_token_t = std::mem::zeroed();
            assert_eq!(z_cancellation_token_new(&mut token), Z_OK);
            let mut kept: z_owned_cancellation_token_t = std::mem::zeroed();
            z_cancellation_token_clone(&mut kept, z_cancellation_token_loan(&token));
            brought(get(asking, reply_closure(answered), |options| {
                options.cancellation_token = (&mut token as *mut z_owned_cancellation_token_t)
                    .cast::<z_moved_cancellation_token_t>();
            }));
            assert_eq!(answered.ended.load(SeqCst), 0, "CONTROL: under way");
            assert_eq!(
                z_cancellation_token_cancel(z_cancellation_token_loan_mut(&mut kept)),
                Z_OK
            );
            assert_eq!(answered.ended.load(SeqCst), 1);
            assert_eq!(answered.replies.load(SeqCst), 0);
            z_cancellation_token_drop(
                (&mut kept as *mut z_owned_cancellation_token_t)
                    .cast::<z_moved_cancellation_token_t>(),
            );
        }
        undeclare_querier(querier);
    });
}

/// An undeclaration made on the thread of the simulation from inside what waits for it. Not in a
/// build with shared memory, whose sessions keep a thread of their own beside that one.
#[cfg(all(feature = "query", not(feature = "zenoh-c-shared-memory")))]
mod inside_its_own_reply {
    use super::*;

    /// A reply's call that undeclares the querier whose get it answers.
    #[derive(Default)]
    struct Undeclares {
        querier: wz_host_sync::Mutex<Option<crate::abi::z_owned_querier_t>>,
        returned: std::sync::atomic::AtomicUsize,
        ended: std::sync::atomic::AtomicUsize,
    }

    unsafe extern "C" fn undeclare_in_reply(
        _reply: *mut crate::abi::z_loaned_reply_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked `Undeclares` of the test's.
        let own = unsafe { &*context.cast::<Undeclares>() };
        let querier = own.querier.lock().take();
        undeclare_querier(querier.expect("the get is answered once"));
        own.returned.fetch_add(1, SeqCst);
    }

    unsafe extern "C" fn end_undeclared(context: *mut std::ffi::c_void) {
        // SAFETY: as `undeclare_in_reply`.
        unsafe { &*context.cast::<Undeclares>() }
            .ended
            .fetch_add(1, SeqCst);
    }

    /// A querier undeclared from inside a reply of its own get ends that get without waiting for the
    /// call it is made from, which is the one call that waits for it: the undeclaration returns, and
    /// the get's closure is let go of once. The threads are the model's, so a wait on itself is told as
    /// one nothing can end. Turned red by an undeclaration that waits on its own reply's call (the
    /// engine's `delivers_here` reading another thread's mark, or none).
    #[test]
    fn a_querier_undeclared_inside_its_own_gets_reply_does_not_wait_on_itself() {
        static LEN: usize = 6;
        wz_host_sync::model::simulate(|| {
            across(|world, asking, answering| {
                let own: &'static Undeclares = Box::leak(Box::default());
                let queryable = on_key(ON, |ke| {
                    // SAFETY: the session and the key stand for the call; the length is 'static.
                    unsafe { answer_on(answering, ke, &LEN) }
                });
                let querier = querier_of(asking, ON);
                world.turns_to_rest();
                // SAFETY: the closure is a local handed on, and its context is 'static.
                let closure = unsafe {
                    let mut closure: crate::abi::z_owned_closure_reply_t = std::mem::zeroed();
                    crate::get::z_closure_reply(
                        &mut closure,
                        Some(undeclare_in_reply),
                        Some(end_undeclared),
                        (own as *const Undeclares).cast_mut().cast(),
                    );
                    closure
                };
                assert_eq!(ask(&querier, closure), Z_OK);
                *own.querier.lock() = Some(querier);
                world.turns_until("the get ends", || own.ended.load(SeqCst) == 1);
                assert_eq!(own.returned.load(SeqCst), 1);
                undeclare_queryable(queryable);
            });
        });
    }
    /// A reply's call that cancels the token its get was made with.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[derive(Default)]
    struct Cancels {
        token: wz_host_sync::Mutex<Option<crate::cancellation::z_owned_cancellation_token_t>>,
        returned: std::sync::atomic::AtomicUsize,
        ended: std::sync::atomic::AtomicUsize,
    }

    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    unsafe extern "C" fn cancel_in_reply(
        _reply: *mut crate::abi::z_loaned_reply_t,
        context: *mut std::ffi::c_void,
    ) {
        use crate::cancellation::{z_cancellation_token_cancel, z_cancellation_token_loan_mut};
        // SAFETY: the context is a leaked `Cancels` of the test's.
        let own = unsafe { &*context.cast::<Cancels>() };
        let mut token = own.token.lock().take().expect("the get is answered once");
        // SAFETY: a live token of this frame.
        let code =
            unsafe { z_cancellation_token_cancel(z_cancellation_token_loan_mut(&mut token)) };
        assert_eq!(code, Z_OK);
        assert_eq!(own.ended.load(SeqCst), 0, "let go of after the call");
        *own.token.lock() = Some(token);
        own.returned.fetch_add(1, SeqCst);
    }

    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    unsafe extern "C" fn end_cancelled(context: *mut std::ffi::c_void) {
        // SAFETY: as `cancel_in_reply`.
        unsafe { &*context.cast::<Cancels>() }
            .ended
            .fetch_add(1, SeqCst);
    }

    /// A get cancelled by its token from inside its own reply ends without the cancel waiting for the
    /// call it is made from: it answers `Z_OK` there, and the get's closure is let go of once, after
    /// the call. Turned red by a cancel that waits in every case
    /// (`CancellationToken::cancel_unless_inside` asked nothing), told as a wait nothing can end.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[test]
    fn a_get_cancelled_inside_its_own_reply_does_not_wait_on_itself() {
        use crate::cancellation::{
            z_cancellation_token_clone, z_cancellation_token_drop, z_cancellation_token_loan,
            z_cancellation_token_new, z_moved_cancellation_token_t, z_owned_cancellation_token_t,
        };
        static LEN: usize = 6;
        wz_host_sync::model::simulate(|| {
            across(|world, asking, answering| {
                let own: &'static Cancels = Box::leak(Box::default());
                let queryable = on_key(ON, |ke| {
                    // SAFETY: the session and the key stand for the call; the length is 'static.
                    unsafe { answer_on(answering, ke, &LEN) }
                });
                world.turns_to_rest();
                // SAFETY: the tokens and the closure are locals, each handed on or let go of once;
                // the closure's context is 'static.
                unsafe {
                    let mut token: z_owned_cancellation_token_t = std::mem::zeroed();
                    assert_eq!(z_cancellation_token_new(&mut token), Z_OK);
                    let mut given: z_owned_cancellation_token_t = std::mem::zeroed();
                    z_cancellation_token_clone(&mut given, z_cancellation_token_loan(&token));
                    *own.token.lock() = Some(token);
                    let mut closure: crate::abi::z_owned_closure_reply_t = std::mem::zeroed();
                    crate::get::z_closure_reply(
                        &mut closure,
                        Some(cancel_in_reply),
                        Some(end_cancelled),
                        (own as *const Cancels).cast_mut().cast(),
                    );
                    let asked = get(asking, closure, |options| {
                        options.cancellation_token = (&mut given
                            as *mut z_owned_cancellation_token_t)
                            .cast::<z_moved_cancellation_token_t>();
                    });
                    assert_eq!(asked, Z_OK);
                    world.turns_until("the get ends", || own.ended.load(SeqCst) == 1);
                    assert_eq!(own.returned.load(SeqCst), 1);
                    let mut token = own.token.lock().take().expect("put back by the reply");
                    z_cancellation_token_drop(
                        (&mut token as *mut z_owned_cancellation_token_t)
                            .cast::<z_moved_cancellation_token_t>(),
                    );
                }
                undeclare_queryable(queryable);
            });
        });
    }
}
