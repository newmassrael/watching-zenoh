// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A get addressed to one node through the C door (`zext_get`'s destination): a session that listens,
//! and two peers that dial it and each answer on the same key.
//!
//! What is held, on whichever engine the build runs: a plain `z_get` reaches both answering peers
//! (the control, without which a silent queryable would pass every arm below); with the
//! `targeted-query` policy on, a get addressed to one of them asks that one and not the other, and
//! one addressed to a node with no link asks nobody and completes; with the policy off, the door
//! answers `ZEXT_ERR_POLICY_OFF`, sends nothing, and has completed the get (the callback's drop
//! ran) before it returns.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "get-to-peer",
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_pico::get_end::{zext_get, zext_get_options_default, zext_get_options_t};
use wz_capi_pico::result::ZEXT_ERR_POLICY_OFF;
use wz_capi_pico::zid::{z_id_t, z_info_zid};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_query, z_closure_query_move, z_closure_reply,
    z_closure_reply_move, z_config_default, z_config_loan_mut, z_declare_queryable, z_get,
    z_get_options_default, z_get_options_t, z_loaned_query_t, z_loaned_reply_t, z_owned_config_t,
    z_owned_queryable_t, z_owned_session_t, z_query_keyexpr, z_query_reply, z_queryable_move,
    z_session_loan, z_undeclare_queryable, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, zp_config_insert, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_session_core::policy::SessionPolicy;

use crate::streams::Streams;
use crate::world::{Node, World};

const KEY: &CStr = c"demo/target/q";
/// How many plain gets may end before the control has reached every answering peer.
const ASKS: usize = 100;

/// How many queries one answering peer's queryable was asked.
unsafe extern "C" fn on_query(query: *const z_loaned_query_t, context: *mut c_void) {
    let asked = &*(context as *const AtomicUsize);
    asked.fetch_add(1, Ordering::SeqCst);
    let mut payload = std::mem::zeroed();
    if z_bytes_copy_from_str(&mut payload, c"answer".as_ptr()) == Z_OK {
        z_query_reply(
            query,
            z_query_keyexpr(query),
            z_bytes_move(&mut payload),
            std::ptr::null(),
        );
    }
}

unsafe extern "C" fn on_query_drop(context: *mut c_void) {
    drop(Arc::from_raw(context as *const AtomicUsize));
}

/// One get's replies, and whether it is over (its callback's drop ran).
#[derive(Clone, Default)]
struct Get {
    replies: Arc<AtomicUsize>,
    done: Arc<AtomicUsize>,
    /// Each end `ended` was told, in the order told.
    #[cfg(feature = "get-options")]
    ends: Arc<std::sync::Mutex<Vec<wz_capi_pico::get_end::zext_get_end_t>>>,
}

unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, context: *mut c_void) {
    (*(context as *const Get))
        .replies
        .fetch_add(1, Ordering::SeqCst);
}

/// The end a get stating `ended` was told.
#[cfg(feature = "get-options")]
unsafe extern "C" fn on_end(end: wz_capi_pico::get_end::zext_get_end_t, context: *mut c_void) {
    (*(context as *const Get)).ends.lock().unwrap().push(end);
}

unsafe extern "C" fn on_reply_drop(context: *mut c_void) {
    let get = Box::from_raw(context as *mut Get);
    get.done.fetch_add(1, Ordering::SeqCst);
}

/// A config of the `mode` it states, or of the defaults with `None`.
unsafe fn config(mode: Option<&CStr>) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    if let Some(mode) = mode {
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_MODE_KEY,
                mode.as_ptr()
            ),
            Z_OK
        );
    }
    cfg
}

/// [`config`], with its `targeted-query` policy stated on.
#[cfg(feature = "config-policy")]
unsafe fn config_targeted(mode: Option<&CStr>) -> z_owned_config_t {
    let mut cfg = config(mode);
    assert_eq!(
        wz_capi_pico::config_policy::zext_config_set_policy(
            z_config_loan_mut(&mut cfg),
            c"targeted-query".as_ptr(),
            c"on".as_ptr(),
        ),
        Z_OK,
        "the test build's domain of targeted-query holds on"
    );
    cfg
}

/// A peer of `world` that dials the listener of `streams` and answers on [`KEY`], counting the
/// queries into `asked`.
#[cfg(feature = "link-tcp")]
unsafe fn answering_peer(
    world: &World,
    streams: &Arc<Streams>,
    asked: &Arc<AtomicUsize>,
) -> (Node, z_owned_queryable_t) {
    let session = streams.open_dialling(world, &mut config(Some(c"peer")));
    let queryable = answer(&session, asked);
    (session, queryable)
}

/// A queryable of `session` that answers on [`KEY`], counting the queries into `asked`.
unsafe fn answer(session: &z_owned_session_t, asked: &Arc<AtomicUsize>) -> z_owned_queryable_t {
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_query(
            &mut closure,
            Some(on_query),
            Some(on_query_drop),
            Arc::into_raw(Arc::clone(asked)) as *mut c_void,
        ),
        Z_OK
    );
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    assert_eq!(
        z_declare_queryable(
            z_session_loan(session),
            &mut queryable,
            z_view_keyexpr_loan(&view),
            z_closure_query_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK
    );
    queryable
}

/// `zext_get`'s options of this build's size, addressed to `peer` and stating nothing else.
fn addressed_to(peer: &z_id_t) -> zext_get_options_t {
    // SAFETY: all-zero bytes are options; the door writes their defaults over them.
    let mut ext: zext_get_options_t = unsafe { std::mem::zeroed() };
    ext.struct_size = std::mem::size_of::<zext_get_options_t>();
    // SAFETY: `ext` holds its `struct_size` bytes.
    unsafe { zext_get_options_default(&mut ext) };
    ext.destination = peer;
    ext
}

/// Ask [`KEY`] from `session`, addressed to `peer` through the door or, with `None`, through
/// `z_get`; the code the call answered and the get's counters.
unsafe fn ask(session: &z_owned_session_t, peer: Option<&z_id_t>) -> (i8, Get) {
    ask_with(session, peer, false)
}

/// [`ask`], the door's options stating `ended` as well where `told` says and the build tells a
/// get's end (`get-options`).
unsafe fn ask_with(session: &z_owned_session_t, peer: Option<&z_id_t>, told: bool) -> (i8, Get) {
    let get = Get::default();
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(
            &mut closure,
            Some(on_reply),
            Some(on_reply_drop),
            Box::into_raw(Box::new(get.clone())).cast::<c_void>(),
        ),
        Z_OK
    );
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
    let mut options: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut options);
    let rc = match peer {
        Some(peer) => {
            #[cfg_attr(not(feature = "get-options"), allow(unused_mut))]
            let mut ext = addressed_to(peer);
            #[cfg(feature = "get-options")]
            if told {
                ext.ended = Some(on_end);
            }
            #[cfg(not(feature = "get-options"))]
            let _ = told;
            zext_get(
                z_session_loan(session),
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
                z_closure_reply_move(&mut closure),
                &mut options,
                &ext,
            )
        }
        None => z_get(
            z_session_loan(session),
            z_view_keyexpr_loan(&view),
            std::ptr::null(),
            z_closure_reply_move(&mut closure),
            &mut options,
        ),
    };
    (rc, get)
}

/// Turn `world` until the get is over: its callback's drop ran.
fn finished(world: &World, get: &Get) {
    world.until("the get completes", || get.done.load(Ordering::SeqCst) > 0);
}

/// Ask [`KEY`] from `asker` with plain gets, each ended before the next, until every counter of
/// `asked` has been asked: the control, without which a silent queryable passes every arm.
unsafe fn control(world: &World, asker: &z_owned_session_t, asked: &[&AtomicUsize], what: &str) {
    for _ in 0..ASKS {
        let (rc, get) = ask(asker, None);
        assert_eq!(rc, Z_OK);
        finished(world, &get);
        if asked.iter().all(|asked| asked.load(Ordering::SeqCst) > 0) {
            return;
        }
        world.for_ms(50);
    }
    panic!("CONTROL: {what}");
}

#[test]
#[cfg(feature = "link-tcp")]
fn a_get_addressed_to_one_peer_asks_that_peer_alone_or_is_refused_while_the_policy_is_off() {
    let _program = crate::programs::admit();
    let policy_on = SessionPolicy::from_build().targeted_query();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: fresh configs, sessions and handles, each closed before the test ends; every
    // context is freed once by its drop.
    unsafe {
        let asker = streams.open_listening(&world, &mut config(None));
        let (asked_a, asked_b) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (a, mut qbl_a) = answering_peer(&world, &streams, &asked_a);
        let (b, mut qbl_b) = answering_peer(&world, &streams, &asked_b);
        // A get from a session with no link up is refused.
        world.until("both peers' links to come up", || {
            world.faces_up(&asker) >= 2
        });
        let zid_a = z_info_zid(z_session_loan(&*a));

        // The control: once both queryables are heard, a plain get reaches both peers.
        control(
            &world,
            &asker,
            &[&*asked_a, &*asked_b],
            "a plain get never reached both peers",
        );
        let (before_a, before_b) = (
            asked_a.load(Ordering::SeqCst),
            asked_b.load(Ordering::SeqCst),
        );

        let (rc, get) = ask(&asker, Some(&zid_a));
        if policy_on {
            assert_eq!(rc, Z_OK);
            finished(&world, &get);
            assert!(
                asked_a.load(Ordering::SeqCst) > before_a,
                "the named peer was asked"
            );
            assert!(get.replies.load(Ordering::SeqCst) > 0, "and answered");
            assert_eq!(
                asked_b.load(Ordering::SeqCst),
                before_b,
                "the other peer was not asked"
            );

            // A node the session has no link to is asked by nobody, and the get still completes.
            let nobody = z_id_t { id: [0xee; 16] };
            let (before_a, before_b) = (
                asked_a.load(Ordering::SeqCst),
                asked_b.load(Ordering::SeqCst),
            );
            let (rc, get) = ask(&asker, Some(&nobody));
            assert_eq!(rc, Z_OK);
            finished(&world, &get);
            assert_eq!(get.replies.load(Ordering::SeqCst), 0);
            assert_eq!(asked_a.load(Ordering::SeqCst), before_a);
            assert_eq!(asked_b.load(Ordering::SeqCst), before_b);
        } else {
            assert_eq!(
                rc, ZEXT_ERR_POLICY_OFF,
                "refused by name with the policy off"
            );
            assert_eq!(
                get.done.load(Ordering::SeqCst),
                1,
                "the get was reported over before the door returned"
            );
            world.for_ms(500);
            assert_eq!(get.replies.load(Ordering::SeqCst), 0);
            assert_eq!(
                (
                    asked_a.load(Ordering::SeqCst),
                    asked_b.load(Ordering::SeqCst)
                ),
                (before_a, before_b),
                "nothing was sent to either peer"
            );
        }

        z_undeclare_queryable(z_queryable_move(&mut qbl_a));
        z_undeclare_queryable(z_queryable_move(&mut qbl_b));
        world.close(a);
        world.close(b);
        world.close(asker);
    }
}

/// With the `targeted-query` policy on for the asking session, whichever engine runs it: a get
/// addressed to one of two answering peers asks that peer alone, each in turn, and one addressed
/// to a node no link reaches asks nobody and completes with no reply. The CONTROL is a plain get,
/// which reaches both peers first. Turned red by an engine that refuses the addressed get (the
/// cooperative engine's `ZEXT_ERR_UNSUPPORTED`), that asks it on every link, or that widens a get
/// to a node with no link to the others.
#[cfg(feature = "config-policy")]
#[test]
#[cfg(feature = "link-tcp")]
fn with_the_policy_on_a_get_to_one_peer_asks_that_peer_alone() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: fresh configs, sessions and handles, each closed before the test ends; every
    // context is freed once by its drop.
    unsafe {
        let asker = streams.open_listening(&world, &mut config_targeted(None));
        let (asked_a, asked_b) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (a, mut qbl_a) = answering_peer(&world, &streams, &asked_a);
        let (b, mut qbl_b) = answering_peer(&world, &streams, &asked_b);
        world.until("both peers' links to come up", || {
            world.faces_up(&asker) >= 2
        });
        let (zid_a, zid_b) = (
            z_info_zid(z_session_loan(&*a)),
            z_info_zid(z_session_loan(&*b)),
        );

        control(
            &world,
            &asker,
            &[&*asked_a, &*asked_b],
            "a plain get never reached both peers",
        );

        for (named, asked_named, asked_other) in
            [(&zid_a, &asked_a, &asked_b), (&zid_b, &asked_b, &asked_a)]
        {
            let (before_named, before_other) = (
                asked_named.load(Ordering::SeqCst),
                asked_other.load(Ordering::SeqCst),
            );
            let (rc, get) = ask(&asker, Some(named));
            assert_eq!(rc, Z_OK, "the engine addresses the get");
            finished(&world, &get);
            assert_eq!(
                asked_named.load(Ordering::SeqCst),
                before_named + 1,
                "the named peer was asked once"
            );
            assert_eq!(get.replies.load(Ordering::SeqCst), 1, "and answered");
            assert_eq!(
                asked_other.load(Ordering::SeqCst),
                before_other,
                "the other peer was not asked"
            );
        }

        let nobody = z_id_t { id: [0xee; 16] };
        let (before_a, before_b) = (
            asked_a.load(Ordering::SeqCst),
            asked_b.load(Ordering::SeqCst),
        );
        let (rc, get) = ask(&asker, Some(&nobody));
        assert_eq!(rc, Z_OK);
        finished(&world, &get);
        assert_eq!(get.replies.load(Ordering::SeqCst), 0);
        assert_eq!(
            (
                asked_a.load(Ordering::SeqCst),
                asked_b.load(Ordering::SeqCst)
            ),
            (before_a, before_b),
            "a node with no link is asked by nobody"
        );

        z_undeclare_queryable(z_queryable_move(&mut qbl_a));
        z_undeclare_queryable(z_queryable_move(&mut qbl_b));
        world.close(a);
        world.close(b);
        world.close(asker);
    }
}

/// A session that dials the one answering peer, in either role that dials, with its
/// `targeted-query` policy stated on: a get addressed to that peer asks it and is answered, and one
/// addressed to a node no link reaches asks nobody and completes, each answering `Z_OK`. Where the
/// build tells a get's end (`get-options`) the addressed get states `ended` too and is told it
/// was answered. The CONTROL is a plain get, which reaches the peer first. Turned red by a door or
/// an engine that refuses the addressed get of a session that dials (`ZEXT_ERR_UNSUPPORTED`), or
/// that asks the peer for a node it does not name.
#[cfg(feature = "config-policy")]
#[test]
#[cfg(feature = "link-tcp")]
fn a_dialling_session_asks_the_one_node_its_get_is_addressed_to() {
    let _program = crate::programs::admit();
    for mode in [c"peer", c"client"] {
        let world = World::new();
        let streams = Streams::new();
        // SAFETY: fresh configs, sessions and handles, each closed before the round ends; every
        // context is freed once by its drop.
        unsafe {
            let asked = Arc::new(AtomicUsize::new(0));
            let peer = streams.open_listening(&world, &mut config(Some(c"peer")));
            let mut qbl = answer(&peer, &asked);
            let asker = streams.open_dialling(&world, &mut config_targeted(Some(mode)));
            world.until("the asker's link to come up", || world.faces_up(&asker) > 0);
            let zid = z_info_zid(z_session_loan(&*peer));

            control(
                &world,
                &asker,
                &[&*asked],
                &format!("a plain get of a {mode:?} never reached the peer"),
            );

            let before = asked.load(Ordering::SeqCst);
            let (rc, get) = ask_with(&asker, Some(&zid), true);
            assert_eq!(rc, Z_OK, "a {mode:?} addresses the get");
            finished(&world, &get);
            assert_eq!(
                asked.load(Ordering::SeqCst),
                before + 1,
                "the named peer was asked once by a {mode:?}"
            );
            assert_eq!(get.replies.load(Ordering::SeqCst), 1, "and answered");
            #[cfg(feature = "get-options")]
            assert_eq!(
                *get.ends.lock().unwrap(),
                [wz_capi_pico::get_end::ZEXT_GET_ANSWERED],
                "the end was told once"
            );

            let nobody = z_id_t { id: [0xee; 16] };
            let before = asked.load(Ordering::SeqCst);
            let (rc, get) = ask(&asker, Some(&nobody));
            assert_eq!(rc, Z_OK);
            finished(&world, &get);
            assert_eq!(get.replies.load(Ordering::SeqCst), 0);
            assert_eq!(
                asked.load(Ordering::SeqCst),
                before,
                "a node with no link is asked by nobody"
            );

            z_undeclare_queryable(z_queryable_move(&mut qbl));
            world.close(asker);
            world.close(peer);
        }
    }
}

/// Options short of their base are refused, their destination unread, and the get's callback is
/// consumed all the same.
#[test]
fn a_get_with_options_short_of_their_base_is_refused_and_consumes_its_callback() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: as the test above.
    unsafe {
        let asker = streams.open_listening(&world, &mut config(None));
        let get = Get::default();
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(
                &mut closure,
                Some(on_reply),
                Some(on_reply_drop),
                Box::into_raw(Box::new(get.clone())).cast::<c_void>(),
            ),
            Z_OK
        );
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
        let node = z_id_t { id: [7; 16] };
        let short = zext_get_options_t {
            struct_size: std::mem::size_of::<usize>(),
            ..addressed_to(&node)
        };
        assert_eq!(
            zext_get(
                z_session_loan(&*asker),
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
                z_closure_reply_move(&mut closure),
                std::ptr::null_mut(),
                &short,
            ),
            wz_capi_pico::Z_EINVAL
        );
        assert_eq!(
            get.done.load(Ordering::SeqCst),
            1,
            "the callback was consumed"
        );
        world.close(asker);
    }
}

/// Ask for the tokens alive under `demo/target/alive` from `session`, addressed to `peer` or to every
/// node, with the `fallback` the options state.
#[cfg(all(
    feature = "config-policy",
    feature = "get-options",
    feature = "link-tcp",
    feature = "liveliness",
    feature = "liveliness-get"
))]
unsafe fn ask_tokens(
    session: &z_owned_session_t,
    peer: Option<&z_id_t>,
    fallback: u8,
) -> (i8, Get) {
    use wz_capi_pico::get_end::{
        zext_liveliness_get, zext_liveliness_get_options_default, zext_liveliness_get_options_t,
    };
    let get = Get::default();
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(
            &mut closure,
            Some(on_reply),
            Some(on_reply_drop),
            Box::into_raw(Box::new(get.clone())).cast::<c_void>(),
        ),
        Z_OK
    );
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(
        z_view_keyexpr_from_str(&mut view, c"demo/target/alive/**".as_ptr()),
        Z_OK
    );
    let mut ext: zext_liveliness_get_options_t = std::mem::zeroed();
    ext.struct_size = std::mem::size_of::<zext_liveliness_get_options_t>();
    zext_liveliness_get_options_default(&mut ext);
    ext.ended = Some(on_end);
    ext.destination = peer.map_or(std::ptr::null(), std::ptr::from_ref);
    ext.fallback = fallback;
    let rc = zext_liveliness_get(
        z_session_loan(session),
        z_view_keyexpr_loan(&view),
        z_closure_reply_move(&mut closure),
        std::ptr::null_mut(),
        &ext,
    );
    (rc, get)
}

/// A liveliness get through the C door addressed to one of two peers, clients that dialled the
/// asking session and told it their tokens unasked, is handed that peer's tokens alone, each in
/// turn, one holding one token and the other two, and one addressed to a node no link reaches is
/// handed none and completes; each is told it was answered. A fallback is refused with a
/// destination, and a session whose `targeted-query` policy is off refuses the destination by name. The CONTROL is the same get addressed to nobody, handed all three tokens. Turned red by a
/// door that drops the destination (the get handed every token) or refuses it, or by one that
/// reads the policy of another member.
#[cfg(all(
    feature = "config-policy",
    feature = "get-options",
    feature = "link-tcp",
    feature = "liveliness",
    feature = "liveliness-get"
))]
#[test]
fn a_liveliness_get_to_one_peer_is_handed_that_peers_tokens_alone() {
    use wz_capi_pico::get_end::{ZEXT_GET_ANSWERED, ZEXT_GET_FALLBACK_GROUP};
    use wz_capi_pico::liveliness::{z_liveliness_declare_token, z_owned_liveliness_token_t};
    use wz_capi_pico::result::ZEXT_ERR_UNSUPPORTED;

    let _program = crate::programs::admit();

    unsafe fn alive(session: &z_owned_session_t, key: &CStr) -> z_owned_liveliness_token_t {
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_token(
                z_session_loan(session),
                &mut token,
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
            ),
            Z_OK
        );
        token
    }

    let world = World::new();
    let streams = Streams::new();
    // SAFETY: fresh configs, sessions and handles, each closed before the test ends; every
    // context is freed once by its drop. A token goes with its session's close.
    unsafe {
        let asker = streams.open_listening(&world, &mut config_targeted(None));
        let [a, b] = [(); 2].map(|()| {
            let mut client = config(Some(c"client"));
            streams.open_dialling(&world, &mut client)
        });
        let _tokens = [
            alive(&a, c"demo/target/alive/a"),
            alive(&b, c"demo/target/alive/b"),
            alive(&b, c"demo/target/alive/also-b"),
        ];
        world.until("both peers' links to come up", || {
            world.faces_up(&asker) >= 2
        });
        let handed = |to: Option<&z_id_t>| {
            let (rc, get) = ask_tokens(&asker, to, 0);
            assert_eq!(rc, Z_OK);
            finished(&world, &get);
            assert_eq!(*get.ends.lock().unwrap(), [ZEXT_GET_ANSWERED]);
            get.replies.load(Ordering::SeqCst)
        };
        let mut asks = 0;
        while handed(None) != 3 {
            asks += 1;
            assert!(
                asks < ASKS,
                "CONTROL: a plain liveliness get never found every token"
            );
            world.for_ms(50);
        }
        for (session, tokens) in [(&a, 1), (&b, 2)] {
            let zid = z_info_zid(z_session_loan(&**session));
            assert_eq!(handed(Some(&zid)), tokens, "the named peer's alone");
        }
        assert_eq!(handed(Some(&z_id_t { id: [0xee; 16] })), 0);

        let zid = z_info_zid(z_session_loan(&*a));
        let (rc, get) = ask_tokens(&asker, Some(&zid), ZEXT_GET_FALLBACK_GROUP);
        assert_eq!(rc, ZEXT_ERR_UNSUPPORTED, "no group is asked for tokens");
        assert_eq!(get.done.load(Ordering::SeqCst), 1);
        if !SessionPolicy::from_build().targeted_query() {
            let (rc, get) = ask_tokens(&a, Some(&zid), 0);
            assert_eq!(rc, ZEXT_ERR_POLICY_OFF);
            assert_eq!(get.done.load(Ordering::SeqCst), 1);
        }
        world.close(a);
        world.close(b);
        world.close(asker);
    }
}
