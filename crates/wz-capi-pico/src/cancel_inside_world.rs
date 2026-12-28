// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Gets of a session of the simulated world (`crate::sim_world`) cancelled from inside its own
//! calls, every call on the one thread that steps the world: in the single-threaded arm the only
//! thread there is, so a cancel that waits there stops the program. What the same cancels do on the
//! threads of the multi-threaded arm is `tests/model_sessions.rs`' subject.

use core::ffi::c_void;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::ffi::CStr;
use std::time::Duration;

use crate::cancellation::{
    z_cancellation_token_cancel, z_cancellation_token_clone, z_cancellation_token_drop,
    z_cancellation_token_loan, z_cancellation_token_loan_mut, z_cancellation_token_move,
    z_cancellation_token_new, z_owned_cancellation_token_t,
};
use crate::liveliness::{
    z_liveliness_declare_token, z_liveliness_get, z_liveliness_get_options_default,
    z_liveliness_get_options_t, z_liveliness_token_drop, z_liveliness_token_move,
    z_owned_liveliness_token_t,
};
use crate::query::{
    z_closure_query, z_closure_query_move, z_declare_queryable, z_loaned_query_t,
    z_owned_closure_query_t, z_owned_query_t, z_owned_queryable_t, z_query_clone, z_query_drop,
    z_query_move, z_query_reply, z_queryable_drop, z_queryable_move,
};
use crate::result::Z_OK;
use crate::sim_world::{Node, World};
use crate::{
    z_closure_reply, z_closure_reply_move, z_get, z_get_options_default, z_get_options_t,
    z_loaned_reply_t, z_owned_closure_reply_t, z_session_loan, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t,
};

/// How long the host may take over a scenario before the test says it stopped: read only where a
/// cancel never returned.
const STOPPED: Duration = Duration::from_secs(120);

/// What a get asks.
#[derive(Clone, Copy, Debug)]
enum Of {
    /// `z_get` of a key the peer answers twice.
    Query,
    /// `z_get` of a key whose query the peer keeps unanswered.
    Unanswered,
    /// `z_liveliness_get` of the two tokens the asking session itself holds.
    Tokens,
}

/// One get's token and what its calls saw and made.
struct Get {
    token: z_owned_cancellation_token_t,
    /// The gets its first reply and its drop cancel, or null.
    cancels: AtomicPtr<Get>,
    drop_cancels: AtomicPtr<Get>,
    replies: AtomicUsize,
    /// How many of its replies' calls run, and how many drops ran inside one.
    running: AtomicUsize,
    drops_inside: AtomicUsize,
    drops: AtomicUsize,
    /// The cancels its calls made that answered `Z_OK`.
    cancelled: AtomicUsize,
}

impl Get {
    fn new() -> Self {
        // SAFETY: all-zero bytes are a null token.
        let mut token: z_owned_cancellation_token_t = unsafe { core::mem::zeroed() };
        // SAFETY: a local handle.
        assert_eq!(unsafe { z_cancellation_token_new(&mut token) }, Z_OK);
        Self {
            token,
            cancels: AtomicPtr::default(),
            drop_cancels: AtomicPtr::default(),
            replies: AtomicUsize::new(0),
            running: AtomicUsize::new(0),
            drops_inside: AtomicUsize::new(0),
            drops: AtomicUsize::new(0),
            cancelled: AtomicUsize::new(0),
        }
    }

    /// The replies handed out, the drops, the drops inside a reply's call and the cancels made.
    fn counts(&self) -> [usize; 4] {
        [
            &self.replies,
            &self.drops,
            &self.drops_inside,
            &self.cancelled,
        ]
        .map(|count| count.load(Ordering::SeqCst))
    }

    /// Ask `of` on `node`'s session with the get's token.
    fn ask(&self, node: &Node, of: Of) {
        // SAFETY: the get outlives the world's sessions; every other pointer is to a live value of
        // this frame.
        unsafe {
            let context = core::ptr::from_ref(self).cast_mut().cast::<c_void>();
            let session = z_session_loan(node.place());
            let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(&mut closure, Some(on_reply), Some(on_drop), context),
                Z_OK
            );
            let mut given: z_owned_cancellation_token_t = core::mem::zeroed();
            assert_eq!(
                z_cancellation_token_clone(&mut given, z_cancellation_token_loan(&self.token)),
                Z_OK
            );
            let asked = match of {
                Of::Tokens => {
                    let key = key(c"demo/alive/*");
                    let mut options: z_liveliness_get_options_t = core::mem::zeroed();
                    assert_eq!(z_liveliness_get_options_default(&mut options), Z_OK);
                    options.cancellation_token = z_cancellation_token_move(&mut given);
                    z_liveliness_get(
                        session,
                        z_view_keyexpr_loan(&key),
                        z_closure_reply_move(&mut closure),
                        &mut options,
                    )
                }
                Of::Query | Of::Unanswered => {
                    let key = key(if matches!(of, Of::Query) {
                        c"demo/answered"
                    } else {
                        c"demo/kept"
                    });
                    let mut options: z_get_options_t = core::mem::zeroed();
                    z_get_options_default(&mut options);
                    // Each reply is handed out as it comes.
                    options.consolidation = crate::get::z_query_consolidation_none();
                    options.cancellation_token = z_cancellation_token_move(&mut given);
                    z_get(
                        session,
                        z_view_keyexpr_loan(&key),
                        core::ptr::null(),
                        z_closure_reply_move(&mut closure),
                        &mut options,
                    )
                }
            };
            assert_eq!(asked, Z_OK, "{of:?}");
        }
    }

    /// Cancel `target`'s token from inside a call of this get's.
    fn cancel(&self, target: *mut Self) {
        // SAFETY: a get of the scenario's, which outlives the calls, or null.
        let Some(target) = (unsafe { target.as_ref() }) else {
            return;
        };
        let token = core::ptr::from_ref(&target.token).cast_mut();
        // SAFETY: the target's own handle, live until the scenario lets go of it.
        let code = unsafe { z_cancellation_token_cancel(z_cancellation_token_loan_mut(token)) };
        self.cancelled
            .fetch_add(usize::from(code == Z_OK), Ordering::SeqCst);
    }
}

unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, context: *mut c_void) {
    // SAFETY: the get's own record, which outlives its calls.
    let get = unsafe { &*context.cast::<Get>() };
    get.running.fetch_add(1, Ordering::SeqCst);
    if get.replies.fetch_add(1, Ordering::SeqCst) == 0 {
        get.cancel(get.cancels.load(Ordering::SeqCst));
    }
    get.running.fetch_sub(1, Ordering::SeqCst);
}

unsafe extern "C" fn on_drop(context: *mut c_void) {
    // SAFETY: as above.
    let get = unsafe { &*context.cast::<Get>() };
    let inside = get.running.load(Ordering::SeqCst) != 0;
    get.drops_inside
        .fetch_add(usize::from(inside), Ordering::SeqCst);
    get.drops.fetch_add(1, Ordering::SeqCst);
    get.cancel(get.drop_cancels.load(Ordering::SeqCst));
}

/// The peer's answer: two replies on the key the query asks.
unsafe extern "C" fn answer_twice(query: *const z_loaned_query_t, _context: *mut c_void) {
    for _ in 0..2 {
        let mut payload = crate::abi::z_owned_bytes_t::null_value();
        // SAFETY: the query is the call's, and the payload this frame's.
        unsafe {
            let _ = crate::bytes::z_bytes_copy_from_str(&mut payload, c"answer".as_ptr());
            let _ = z_query_reply(
                query,
                crate::lent_query::z_query_keyexpr(query),
                crate::bytes::z_bytes_move(&mut payload),
                core::ptr::null(),
            );
        }
    }
}

/// Keep the query in the place `context` names, unanswered.
unsafe extern "C" fn keep(query: *const z_loaned_query_t, context: *mut c_void) {
    // SAFETY: a null query of the scenario's, which outlives the queryable; it is asked once.
    unsafe { z_query_clone(&mut *context.cast::<z_owned_query_t>(), query) };
}

/// A view of `text`.
fn key(text: &'static CStr) -> z_view_keyexpr_t {
    // SAFETY: a zeroed view is null, and the text is static.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, text.as_ptr()), Z_OK);
        key
    }
}

/// A queryable of `text` on `node`'s session.
fn queryable(
    node: &Node,
    text: &'static CStr,
    call: unsafe extern "C" fn(*const z_loaned_query_t, *mut c_void),
    context: *mut c_void,
) -> z_owned_queryable_t {
    // SAFETY: every pointer is to a live value of this frame or the node's session; the context
    // outlives the queryable.
    unsafe {
        let mut closure: z_owned_closure_query_t = core::mem::zeroed();
        assert_eq!(
            z_closure_query(&mut closure, Some(call), None, context),
            Z_OK
        );
        let mut queryable: z_owned_queryable_t = core::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(node.place()),
                &mut queryable,
                z_view_keyexpr_loan(&key(text)),
                z_closure_query_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        queryable
    }
}

/// Run `scenario` on the session that asks, in a world whose peer answers one key and keeps the
/// queries of another, on a thread of its own: a cancel that never returns fails the test. What
/// `gets` holds stands past every call of the sessions.
fn scene(scenario: fn(&World, &Node, &[Get; 2], Of), of: Of) {
    // The gets' tokens lie in the process's pool, which another test counts or fills.
    #[cfg(feature = "object-pool")]
    let held = crate::cancellation::pool_of_tokens_held();
    #[cfg(feature = "object-pool")]
    let inside = held.on_a_thread_of_the_test();
    let (ended, told) = std::sync::mpsc::channel();
    let running = std::thread::spawn(move || {
        #[cfg(feature = "object-pool")]
        inside();
        let gets = [Get::new(), Get::new()];
        // SAFETY: a zeroed query is the null one.
        let mut kept: z_owned_query_t = unsafe { core::mem::zeroed() };
        let world = World::new();
        let listening = world.listening();
        let place = core::ptr::from_mut(&mut kept).cast::<c_void>();
        let mut queryables = [
            queryable(
                &listening,
                c"demo/answered",
                answer_twice,
                core::ptr::null_mut(),
            ),
            queryable(&listening, c"demo/kept", keep, place),
        ];
        let asking = world.dialling();
        let mut tokens: Vec<z_owned_liveliness_token_t> = Vec::new();
        for text in [c"demo/alive/1", c"demo/alive/2"] {
            // SAFETY: every pointer is to a live value of this frame or the asking session.
            unsafe {
                let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
                let session = z_session_loan(asking.place());
                let key = key(text);
                let on = z_view_keyexpr_loan(&key);
                assert_eq!(
                    z_liveliness_declare_token(session, &mut token, on, core::ptr::null()),
                    Z_OK
                );
                tokens.push(token);
            }
        }
        world.turns_to_rest();
        scenario(&world, &asking, &gets, of);
        // SAFETY: each is this frame's, let go of once, before the sessions end.
        unsafe {
            for token in &mut tokens {
                z_liveliness_token_drop(z_liveliness_token_move(token));
            }
            z_query_drop(z_query_move(&raw mut kept));
            for queryable in &mut queryables {
                z_queryable_drop(z_queryable_move(queryable));
            }
        }
        world.end([asking, listening]);
        for mut get in gets {
            assert_eq!(get.drops.load(Ordering::SeqCst), 1, "one drop, for good");
            // SAFETY: the handle is the get's, let go of once.
            unsafe { z_cancellation_token_drop(z_cancellation_token_move(&mut get.token)) };
        }
        let _ = ended.send(());
    });
    if told.recv_timeout(STOPPED) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
        panic!("{of:?}: a cancel made inside a callback never returned");
    }
    running.join().expect("the scenario holds");
}

/// Two gets, each cancelled by its own first reply's callback: the cancel answers `Z_OK` inside the
/// call, the second reply is not handed out, and the closure is let go of once, after the call.
/// Turned red by a cancel that waits for the callback it is made in (`Session::is_in_any_call` of
/// one thread answering `false`), and by a drop inside the call.
#[test]
fn a_get_is_cancelled_from_inside_its_own_callback() {
    for of in [Of::Query, Of::Tokens] {
        scene(
            |world, asking, gets, of| {
                for get in gets {
                    get.cancels
                        .store(core::ptr::from_ref(get).cast_mut(), Ordering::SeqCst);
                    get.ask(asking, of);
                    world.turns_to_rest();
                    assert_eq!(get.counts(), [1, 1, 0, 1], "{of:?}");
                }
            },
            of,
        );
    }
}

/// A get's first reply's callback cancels an unanswered get, whose drop, run by that cancel,
/// cancels the first: both cancels answer `Z_OK` and each get is let go of once, the first after its
/// callback. Turned red by a cancel in the drop that waits for the callback below it.
#[test]
fn a_get_is_cancelled_by_the_drop_of_one_its_callback_cancels() {
    for of in [Of::Query, Of::Tokens] {
        scene(
            |world, asking, [first, unanswered], of| {
                first
                    .cancels
                    .store(core::ptr::from_ref(unanswered).cast_mut(), Ordering::SeqCst);
                unanswered
                    .drop_cancels
                    .store(core::ptr::from_ref(first).cast_mut(), Ordering::SeqCst);
                unanswered.ask(asking, Of::Unanswered);
                world.turns_to_rest();
                assert_eq!(unanswered.counts(), [0; 4], "CONTROL: under way");
                first.ask(asking, of);
                world.turns_to_rest();
                assert_eq!(unanswered.counts(), [0, 1, 0, 1], "{of:?}: unanswered");
                assert_eq!(first.counts(), [1, 1, 0, 1], "{of:?}: the first");
            },
            of,
        );
    }
}
