// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Round-2 acceptance gate for §5.27 api-compat-pico: the non-blocking,
//! multi-peer listener.
//!
//! Round 1's `z_open(listen)` awaited the first peer before returning, which
//! was both a divergence and an uncancellable hang, and its listener held one
//! peer. Real pico instead binds, spawns an accept task, and returns
//! immediately with zero peers (`~/zenoh-pico/src/api/api.c:882-942`,
//! `src/transport/manager.c:98-130`), supports declaring subscribers before any
//! peer connects (`src/transport/unicast/accept.c:148-149`), and holds multiple
//! concurrent inbound peers in the one session. (pico caps that at 10 and
//! refuses the 11th, `accept.c:85-92`; wz holds unbounded — a named divergence,
//! see the `faces` module doc. These tests exercise 2 concurrent peers.)
//!
//! These tests drive the exported `z_*` symbols exactly as a pico C program
//! would. Delivery is proven by one put made once the subscriber's declaration
//! has crossed the link, its arrival waited for in turns. NOTE: `z_put`'s `Z_OK`
//! return proves nothing about delivery (a put with zero faces is `Ok(0)`);
//! delivery is always asserted via a received-sample check, never a put return
//! code. Here every peer is a session of the simulated world, which listens and
//! dials over the program's transport, so the accept is the transport's and not
//! a task of the session's.

//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use std::collections::BTreeSet;
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_drop_callback_t, z_closure_sample,
    z_closure_sample_callback_t, z_closure_sample_move, z_config_default, z_config_loan_mut,
    z_config_move, z_declare_subscriber, z_keyexpr_as_view_string, z_loaned_sample_t,
    z_owned_config_t, z_owned_session_t, z_owned_subscriber_t, z_put, z_sample_keyexpr,
    z_session_loan, z_string_data, z_string_len, z_subscriber_move, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, z_view_string_loan,
    z_view_string_t, zp_config_insert, Z_EINVAL, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

// --- closure contexts ------------------------------------------------------

/// Records every delivered sample's keyexpr — used to prove that samples from
/// DISTINCT peers all reach the one C subscriber.
struct SetCtx {
    seen: Arc<Mutex<BTreeSet<String>>>,
}

/// Flags that a sample arrived — used per-dialer to prove a listener put fanned
/// out to every peer.
struct FlagCtx {
    flag: Arc<AtomicBool>,
}

unsafe extern "C" fn on_sample_record_keyexpr(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const SetCtx);
    let ke = z_sample_keyexpr(sample);
    let mut vs: z_view_string_t = std::mem::zeroed();
    if z_keyexpr_as_view_string(ke, &mut vs) == Z_OK {
        let ls = z_view_string_loan(&vs);
        let data = z_string_data(ls);
        let len = z_string_len(ls);
        if !data.is_null() {
            let bytes = std::slice::from_raw_parts(data as *const u8, len);
            if let Ok(s) = std::str::from_utf8(bytes) {
                ctx.seen.lock().unwrap().insert(s.to_owned());
            }
        }
    }
}

unsafe extern "C" fn on_drop_set(ctx: *mut c_void) {
    drop(Box::from_raw(ctx as *const SetCtx as *mut SetCtx));
}

unsafe extern "C" fn on_sample_flag(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const FlagCtx);
    ctx.flag.store(true, Ordering::SeqCst);
}

unsafe extern "C" fn on_drop_flag(ctx: *mut c_void) {
    drop(Box::from_raw(ctx as *const FlagCtx as *mut FlagCtx));
}

// --- helpers ---------------------------------------------------------------

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;

/// World time past a declaration by which the other sessions hold it: a few turns.
const DECLARED_MS: u64 = 100;

/// A config at its defaults, holding two subscribers at once, past what a session opens with.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            ZEXT_CONFIG_LIMITS_KEY,
            c"MAX_SUBSCRIPTIONS=2".as_ptr()
        ),
        Z_OK
    );
    cfg
}

/// Open a listener of `world`. Returns at once — no peer needed.
unsafe fn open_listen(world: &World, streams: &Arc<Streams>) -> Node {
    streams.open_listening(world, &mut config())
}

/// Dial the listener, and return with the link up.
#[cfg(feature = "link-tcp")]
unsafe fn open_connect(world: &World, streams: &Arc<Streams>) -> Node {
    let dialer = streams.open_dialling(world, &mut config());
    world.until("the dialer's link to come up", || {
        world.faces_up(&dialer) > 0
    });
    dialer
}

unsafe fn declare_sub(
    session: &z_owned_session_t,
    keyexpr: &CStr,
    call: z_closure_sample_callback_t,
    dropfn: z_closure_drop_callback_t,
    ctx: *mut c_void,
) -> z_owned_subscriber_t {
    let mut closure = std::mem::zeroed();
    assert_eq!(z_closure_sample(&mut closure, call, dropfn, ctx), Z_OK);
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, keyexpr.as_ptr()), Z_OK);
    let mut sub: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut sub,
            z_view_keyexpr_loan(&ke),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK,
        "z_declare_subscriber failed"
    );
    sub
}

/// One put, which the session sends: one thread drives every session of the world, so no other
/// send holds a face's transmit lock when it is made.
unsafe fn put(session: &z_owned_session_t, keyexpr: &CStr, payload: &CStr) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, keyexpr.as_ptr()), Z_OK);
    let mut buf = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut buf, payload.as_ptr()), Z_OK);
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut buf),
            std::ptr::null(),
        ),
        Z_OK,
        "a put on {keyexpr:?}"
    );
}

/// Whether `seen` holds every key of `keys`.
fn saw(seen: &Mutex<BTreeSet<String>>, keys: &[&str]) -> bool {
    let seen = seen.lock().unwrap();
    keys.iter().all(|key| seen.contains(*key))
}

// --- tests -----------------------------------------------------------------

#[test]
fn listen_open_returns_and_closes_with_no_peer_ever_connected() {
    let _program = crate::programs::admit();
    // Guards BOTH Round-1 listener divergences. R1's `z_open(listen)` awaited
    // the first peer, so with no dialer it blocked forever — and because no
    // session handle existed yet, `z_close` could not interrupt it (the
    // uncancellable hang). pico binds, spawns its accept task, and returns with
    // zero peers and no error.
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: a fresh config, consumed by the open; the session is closed and let go of once.
    unsafe {
        let mut config = config();
        let mut listener = streams
            .open_with(
                &world,
                &mut config,
                &[(wz_capi_pico::Z_CONFIG_LISTEN_KEY, Streams::LOCATOR)],
            )
            .expect("z_open(listen) must succeed with zero peers");
        assert_eq!(world.faces_up(&listener), 0, "no peer is connected");
        // Close a listener that never saw a peer.
        assert_eq!(world.close_keeping(&mut listener), Z_OK);
        World::release(listener);
    }
}

#[test]
#[cfg(feature = "link-tcp")]
fn declare_before_peer_is_replayed_when_a_peer_connects() {
    let _program = crate::programs::admit();
    // pico supports declaring subscribers before any peer exists: declarations
    // live in the session's local tables and are pushed to each peer as it
    // connects. Here the listener subscribes with ZERO peers and only then does
    // a dialer connect and publish — so the sample can arrive only if the
    // subscription was recorded in the session's SSOT and replayed onto the new
    // face.
    let world = World::new();
    let streams = Streams::new();
    let seen = Arc::new(Mutex::new(BTreeSet::new()));

    unsafe {
        let listener = open_listen(&world, &streams);

        // Subscribe BEFORE any peer connects.
        let ctx = Box::into_raw(Box::new(SetCtx { seen: seen.clone() })) as *mut c_void;
        let mut sub = declare_sub(
            &listener,
            c"demo/**",
            Some(on_sample_record_keyexpr),
            Some(on_drop_set),
            ctx,
        );

        let dialer = open_connect(&world, &streams);
        world.for_ms(DECLARED_MS);
        put(&dialer, c"demo/a", c"payload");
        world.until(
            "the put reaches a subscription declared BEFORE the peer connected",
            || saw(&seen, &["demo/a"]),
        );

        z_undeclare_subscriber(z_subscriber_move(&mut sub));
        world.close(dialer);
        world.close(listener);
    }
}

#[test]
#[cfg(feature = "link-tcp")]
fn listener_holds_two_concurrent_peers_and_fans_out() {
    let _program = crate::programs::admit();
    // pico's listener holds multiple concurrent inbound peers in the ONE
    // session. A single-peer listener would leave the second dialer permanently
    // unserved.
    //
    // Both directions are proven:
    //  - listener -> N: ONE put of the listener reaches BOTH dialer faces
    //    (publish fan-out across concurrent faces);
    //  - N -> listener: each dialer's put reaches the listener's ONE subscriber
    //    (per-face inbound dispatch into the single C session).
    let world = World::new();
    let streams = Streams::new();
    let seen = Arc::new(Mutex::new(BTreeSet::new()));
    let got_one = Arc::new(AtomicBool::new(false));
    let got_two = Arc::new(AtomicBool::new(false));

    unsafe {
        let listener = open_listen(&world, &streams);
        let lctx = Box::into_raw(Box::new(SetCtx { seen: seen.clone() })) as *mut c_void;
        let mut lsub = declare_sub(
            &listener,
            c"demo/**",
            Some(on_sample_record_keyexpr),
            Some(on_drop_set),
            lctx,
        );

        // BOTH dialers connect and STAY up — concurrently, not sequentially.
        let dialer_one = open_connect(&world, &streams);
        let dialer_two = open_connect(&world, &streams);

        let ctx_one = Box::into_raw(Box::new(FlagCtx {
            flag: got_one.clone(),
        })) as *mut c_void;
        let ctx_two = Box::into_raw(Box::new(FlagCtx {
            flag: got_two.clone(),
        })) as *mut c_void;
        let mut sub_one = declare_sub(
            &dialer_one,
            c"fan/**",
            Some(on_sample_flag),
            Some(on_drop_flag),
            ctx_one,
        );
        let mut sub_two = declare_sub(
            &dialer_two,
            c"fan/**",
            Some(on_sample_flag),
            Some(on_drop_flag),
            ctx_two,
        );
        world.for_ms(DECLARED_MS);

        // listener -> both peers, with one put.
        put(&listener, c"fan/x", c"fan-payload");
        world.until("one listener z_put to reach BOTH peers", || {
            got_one.load(Ordering::SeqCst) && got_two.load(Ordering::SeqCst)
        });

        // both peers -> listener.
        put(&dialer_one, c"demo/one", c"from-one");
        put(&dialer_two, c"demo/two", c"from-two");
        world.until("the listener's subscriber to see BOTH peers' puts", || {
            saw(&seen, &["demo/one", "demo/two"])
        });

        z_undeclare_subscriber(z_subscriber_move(&mut sub_one));
        z_undeclare_subscriber(z_subscriber_move(&mut sub_two));
        z_undeclare_subscriber(z_subscriber_move(&mut lsub));
        world.close(dialer_one);
        world.close(dialer_two);
        world.close(listener);
    }
}

/// Records how many times the C `drop(context)` fired — the exactly-once
/// invariant of a subscription that fans out to N per-face callbacks.
struct DropCountCtx {
    drops: Arc<AtomicUsize>,
}

unsafe extern "C" fn on_sample_noop(_sample: *const z_loaned_sample_t, _ctx: *mut c_void) {}

unsafe extern "C" fn on_drop_count(ctx: *mut c_void) {
    let ctx = Box::from_raw(ctx as *mut DropCountCtx);
    ctx.drops.fetch_add(1, Ordering::SeqCst);
}

#[test]
#[cfg(feature = "link-tcp")]
fn subscription_c_drop_fires_exactly_once_across_faces() {
    let _program = crate::programs::admit();
    // One C subscription declared on the listener fans out to a wz subscriber
    // PER connected peer, each capturing a clone of the SAME `Arc<CClosure>`.
    // The C `drop(context)` must fire exactly ONCE — never per-face (a
    // use-after-free / double-free of the C context) and never zero (a leak) —
    // when the subscription is undeclared and every per-face callback has
    // released the shared closure. This asserts that crux invariant rather than
    // arguing it from the `Arc` refcount.
    let world = World::new();
    let streams = Streams::new();
    let drops = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(Mutex::new(BTreeSet::new()));

    unsafe {
        let listener = open_listen(&world, &streams);

        // Declare the drop-counting subscription BEFORE peers, so it is replayed
        // onto each of the two faces (SSOT entry + 2 per-face subscribers = 3
        // shared references to the one closure).
        let ctx = Box::into_raw(Box::new(DropCountCtx {
            drops: drops.clone(),
        })) as *mut c_void;
        let mut sub = declare_sub(
            &listener,
            c"demo/**",
            Some(on_sample_noop),
            Some(on_drop_count),
            ctx,
        );

        let dialer_one = open_connect(&world, &streams);
        let dialer_two = open_connect(&world, &streams);

        // Both faces up + the replay onto each: a separate listener subscriber
        // records both dialers' puts, so once both keyexprs are seen the
        // drop-counting subscription has been replayed onto both faces too.
        let wctx = Box::into_raw(Box::new(SetCtx { seen: seen.clone() })) as *mut c_void;
        let mut witness = declare_sub(
            &listener,
            c"demo/**",
            Some(on_sample_record_keyexpr),
            Some(on_drop_set),
            wctx,
        );
        world.for_ms(DECLARED_MS);
        put(&dialer_one, c"demo/one", c"x");
        put(&dialer_two, c"demo/two", c"x");
        world.until("both faces to deliver, the precondition", || {
            saw(&seen, &["demo/one", "demo/two"])
        });

        assert_eq!(
            drops.load(Ordering::SeqCst),
            0,
            "C drop fired before the subscription was undeclared"
        );

        // Undeclare the drop-counting subscription: SSOT entry + both per-face
        // subscribers released → last `Arc` drop → C drop ONCE.
        z_undeclare_subscriber(z_subscriber_move(&mut sub));
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "C drop must fire exactly once across N faces, saw {}",
            drops.load(Ordering::SeqCst)
        );

        z_undeclare_subscriber(z_subscriber_move(&mut witness));
        world.close(dialer_one);
        world.close(dialer_two);
        world.close(listener);

        // Teardown must not fire it again (undeclare already released it).
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "C drop fired again at session teardown (double drop)"
        );
    }
}

#[test]
#[cfg(feature = "link-tcp")]
fn listener_survives_a_peer_disconnect_and_keeps_accepting() {
    let _program = crate::programs::admit();
    // A peer that connects and then closes takes its face down. The listener
    // (and its subscription SSOT) must survive, and a subsequently-connecting
    // peer must still be accepted and served — proving the face's going down
    // does not tear down the C session.
    let world = World::new();
    let streams = Streams::new();
    let seen = Arc::new(Mutex::new(BTreeSet::new()));

    unsafe {
        let listener = open_listen(&world, &streams);
        let lctx = Box::into_raw(Box::new(SetCtx { seen: seen.clone() })) as *mut c_void;
        let mut lsub = declare_sub(
            &listener,
            c"demo/**",
            Some(on_sample_record_keyexpr),
            Some(on_drop_set),
            lctx,
        );

        // Peer 1 connects and delivers, then disconnects.
        let dialer_one = open_connect(&world, &streams);
        world.for_ms(DECLARED_MS);
        put(&dialer_one, c"demo/before", c"1");
        world.until("peer 1 to deliver", || saw(&seen, &["demo/before"]));
        world.close(dialer_one);
        world.until("the listener to see peer 1 leave", || {
            world.faces_up(&listener) == 0
        });

        // Peer 2 connects AFTER peer 1 left and must still be served.
        let dialer_two = open_connect(&world, &streams);
        world.for_ms(DECLARED_MS);
        put(&dialer_two, c"demo/after", c"2");
        world.until(
            "the listener to serve a peer that connected after another left",
            || saw(&seen, &["demo/after"]),
        );

        z_undeclare_subscriber(z_subscriber_move(&mut lsub));
        world.close(dialer_two);
        world.close(listener);
    }
}

/// A session of `world` that listens under `outbound-key-canon = canon`; `None` when the
/// build's domain of the policy does not hold the value. A build without the doors that state a
/// policy opens its sessions under the build's default alone.
unsafe fn open_listen_under(world: &World, streams: &Arc<Streams>, canon: bool) -> Option<Node> {
    let mut cfg = config();
    // A build that does not carry the gate has no such policy to state, and `off` alone.
    #[cfg(all(feature = "config-policy", feature = "outbound-key-canon"))]
    let stated = wz_capi_pico::config_policy::zext_config_set_policy(
        z_config_loan_mut(&mut cfg),
        c"outbound-key-canon".as_ptr(),
        if canon { c"on" } else { c"off" }.as_ptr(),
    ) == Z_OK;
    #[cfg(not(all(feature = "config-policy", feature = "outbound-key-canon")))]
    let stated = canon == wz_session_core::policy::SessionPolicy::defaults().outbound_key_canon();
    if !stated {
        wz_capi_pico::z_config_drop(z_config_move(&mut cfg));
        return None;
    }
    Some(streams.open_listening(world, &mut cfg))
}

#[test]
fn declare_subscriber_rejects_a_pico_unsafe_keyexpr() {
    let _program = crate::programs::admit();
    // A non-canonical / pico-unsafe keyexpr (the `**/c/*` three-family bug) must be rejected
    // with Z_EINVAL up front by a session whose `outbound-key-canon` policy is on — NOT
    // silently recorded as a dead subscription that never matches yet reports Z_OK. The moved
    // closure must still be consumed on the error path (its C drop runs), per pico's z_move
    // consume-on-all-paths contract. A session whose policy is off, and every session of a build
    // without the outbound key gate, declares the key as it is held, as zenoh-pico does, and its
    // session sends it: the subscriber holds the closure until it is undeclared.
    let mut opened = 0;
    for canon in [false, true] {
        let world = World::new();
        let streams = Streams::new();
        let dropped = Arc::new(AtomicUsize::new(0));

        unsafe {
            let Some(listener) = open_listen_under(&world, &streams, canon) else {
                continue;
            };
            opened += 1;

            let ctx = Box::into_raw(Box::new(DropCountCtx {
                drops: dropped.clone(),
            })) as *mut c_void;
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(on_sample_noop), Some(on_drop_count), ctx),
                Z_OK
            );
            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut ke, c"**/c/*".as_ptr()), Z_OK);
            let mut sub: z_owned_subscriber_t = std::mem::zeroed();
            let rc = z_declare_subscriber(
                z_session_loan(&*listener),
                &mut sub,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            );
            let gated = canon && cfg!(feature = "outbound-key-canon");
            assert_eq!(
                rc,
                if gated { Z_EINVAL } else { Z_OK },
                "outbound-key-canon {canon}: a pico-unsafe keyexpr must be rejected under the gate"
            );
            if !gated {
                assert_eq!(z_undeclare_subscriber(z_subscriber_move(&mut sub)), Z_OK);
            }
            assert_eq!(
                dropped.load(Ordering::SeqCst),
                1,
                "the moved closure must be consumed (C drop runs) on the reject path"
            );

            world.close(listener);
        }
    }
    assert!(opened >= 1, "the build's default opens");
}
