// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Publish and subscribe through the exported `z_*` C ABI symbols end-to-end,
//! exactly as a pico C program would: an acceptor session and a dialer session,
//! the dialer declaring a subscriber and the acceptor publishing, asserting the
//! C-style closure receives the payload; and a callback that publishes from
//! within its own delivery, as a pico program answering a sample does.
//!
//! Owned/view structs are created with `zeroed()` — the null state every type
//! reads as "empty" — mirroring a C program's uninitialised stack allocation.
//! Each put is made once the subscriber's declaration has crossed the link, and
//! its arrival is waited for in turns.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "peer",
    feature = "advanced",
    feature = "query",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_to_slice, z_closure_sample, z_config_default,
    z_declare_subscriber, z_keyexpr_as_view_string, z_loaned_bytes_t, z_loaned_sample_t,
    z_loaned_session_t, z_owned_config_t, z_owned_session_t, z_owned_slice_t, z_owned_subscriber_t,
    z_put, z_sample_keyexpr, z_sample_payload, z_session_loan, z_slice_data, z_slice_drop,
    z_slice_len, z_slice_loan, z_slice_move, z_string_data, z_string_len, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, z_view_string_loan,
    z_view_string_t, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

/// World time past a declaration by which the other session holds it: a few turns.
const DECLARED_MS: u64 = 100;

const PAYLOAD: &[u8] = b"hello-wz-capi-pico";

/// Shared context the subscriber closure writes into.
struct Ctx {
    received: Arc<AtomicBool>,
    payload: Arc<Mutex<Vec<u8>>>,
    keyexpr: Arc<Mutex<String>>,
}

/// The C subscriber callback: read the delivered sample the pico way and
/// record it. Runs in the dialer's step.
unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const Ctx);

    // Payload: z_sample_payload -> z_bytes_to_slice -> z_slice_data/len.
    let payload: *const z_loaned_bytes_t = z_sample_payload(sample);
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    if z_bytes_to_slice(payload, &mut slice) == Z_OK {
        let loaned = z_slice_loan(&slice);
        let data = z_slice_data(loaned);
        let len = z_slice_len(loaned);
        if !data.is_null() {
            let bytes = std::slice::from_raw_parts(data, len).to_vec();
            *ctx.payload.lock().unwrap() = bytes;
        }
        z_slice_drop(z_slice_move(&mut slice));
    }

    // Keyexpr: z_sample_keyexpr -> z_keyexpr_as_view_string -> z_string_data/len.
    let ke = z_sample_keyexpr(sample);
    let mut vs: z_view_string_t = std::mem::zeroed();
    if z_keyexpr_as_view_string(ke, &mut vs) == Z_OK {
        let ls = z_view_string_loan(&vs);
        let kdata = z_string_data(ls);
        let klen = z_string_len(ls);
        if !kdata.is_null() {
            let kbytes = std::slice::from_raw_parts(kdata as *const u8, klen);
            if let Ok(s) = std::str::from_utf8(kbytes) {
                *ctx.keyexpr.lock().unwrap() = s.to_owned();
            }
        }
    }

    ctx.received.store(true, Ordering::SeqCst);
}

/// The C drop callback: free the boxed context.
unsafe extern "C" fn on_drop(ctx: *mut c_void) {
    drop(Box::from_raw(ctx as *const Ctx as *mut Ctx));
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// An acceptor and a dialer of `world`, the dialer's link up.
#[cfg(feature = "link-tcp")]
unsafe fn pair(world: &World, streams: &Arc<Streams>) -> (Node, Node) {
    let acceptor = streams.open_listening(world, &mut config());
    let dialer = streams.open_dialling(world, &mut config());
    world.until("the dialer's link to come up", || {
        world.faces_up(&dialer) > 0
    });
    (acceptor, dialer)
}

/// One put of `payload` on `keyexpr` from `session`, which the session sends.
unsafe fn put(session: &z_owned_session_t, keyexpr: &std::ffi::CStr, payload: &std::ffi::CStr) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, keyexpr.as_ptr()), Z_OK);
    let mut bytes = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut bytes, payload.as_ptr()), Z_OK);
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            wz_capi_pico::z_bytes_move(&mut bytes),
            std::ptr::null(),
        ),
        Z_OK
    );
}

/// A subscriber of `session` on `keyexpr` over `call` and `dropper` with `ctx`.
unsafe fn subscribe(
    session: &z_owned_session_t,
    keyexpr: &std::ffi::CStr,
    call: wz_capi_pico::z_closure_sample_callback_t,
    dropper: wz_capi_pico::z_closure_drop_callback_t,
    ctx: *mut c_void,
) -> z_owned_subscriber_t {
    let mut closure = std::mem::zeroed();
    assert_eq!(z_closure_sample(&mut closure, call, dropper, ctx), Z_OK);
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, keyexpr.as_ptr()), Z_OK);
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut subscriber,
            z_view_keyexpr_loan(&ke),
            wz_capi_pico::z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK,
        "z_declare_subscriber failed"
    );
    subscriber
}

#[test]
#[cfg(feature = "link-tcp")]
fn subscriber_receives_publish() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let received = Arc::new(AtomicBool::new(false));
    let payload_store = Arc::new(Mutex::new(Vec::new()));
    let keyexpr_store = Arc::new(Mutex::new(String::new()));

    unsafe {
        let (acceptor, dialer) = pair(&world, &streams);

        // Declare a subscriber over `demo/**` with the C closure.
        let ctx = Box::into_raw(Box::new(Ctx {
            received: received.clone(),
            payload: payload_store.clone(),
            keyexpr: keyexpr_store.clone(),
        })) as *mut c_void;
        let mut subscriber = subscribe(&dialer, c"demo/**", Some(on_sample), Some(on_drop), ctx);
        // The subscriber lends the key it was declared on, which its settled declaration holds:
        // an empty loan here is a declaration the settle did not keep.
        let declared =
            wz_capi_pico::z_subscriber_keyexpr(wz_capi_pico::z_subscriber_loan(&subscriber));
        let mut held: z_view_string_t = std::mem::zeroed();
        assert_eq!(z_keyexpr_as_view_string(declared, &mut held), Z_OK);
        let held = z_view_string_loan(&held);
        assert_eq!(
            std::slice::from_raw_parts(z_string_data(held).cast::<u8>(), z_string_len(held)),
            b"demo/**",
            "the subscriber lends the key it was declared on"
        );

        world.for_ms(DECLARED_MS);
        put(&acceptor, c"demo/a", c"hello-wz-capi-pico");
        world.until("the subscriber to receive the published sample", || {
            received.load(Ordering::SeqCst)
        });

        assert_eq!(&*payload_store.lock().unwrap(), PAYLOAD, "payload mismatch");
        assert_eq!(
            &*keyexpr_store.lock().unwrap(),
            "demo/a",
            "keyexpr mismatch"
        );

        // Teardown: undeclare (runs the C drop), close, drop.
        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        world.close(dialer);
        world.close(acceptor);
    }
}

// --- publish-from-callback (echo) --------------------------------------------
// A subscriber callback runs inside the session's step. A common pico pattern
// is to publish in response to a received sample. This test asserts that
// `z_put` from inside `on_sample` delivers (i.e. does NOT panic / poison /
// kill the session's step).

/// Dialer context: publish an echo back from inside the callback.
struct EchoDialerCtx {
    session: *const z_loaned_session_t,
    got: Arc<AtomicBool>,
}

/// Acceptor context: record that the echo arrived.
struct FlagCtx {
    flag: Arc<AtomicBool>,
}

unsafe extern "C" fn on_sample_echo(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const EchoDialerCtx);
    // Publish an echo from WITHIN the callback, inside the session's step.
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    if z_view_keyexpr_from_str(&mut ke, c"echo/reply".as_ptr()) == Z_OK {
        let mut payload = std::mem::zeroed();
        if z_bytes_copy_from_str(&mut payload, c"echo-back".as_ptr()) == Z_OK {
            let _ = z_put(
                ctx.session,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_bytes_move(&mut payload),
                std::ptr::null(),
            );
        }
    }
    ctx.got.store(true, Ordering::SeqCst);
}

unsafe extern "C" fn on_echo_at_acceptor(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const FlagCtx);
    ctx.flag.store(true, Ordering::SeqCst);
}

unsafe extern "C" fn on_drop_echo(ctx: *mut c_void) {
    drop(Box::from_raw(
        ctx as *const EchoDialerCtx as *mut EchoDialerCtx,
    ));
}
unsafe extern "C" fn on_drop_flag(ctx: *mut c_void) {
    drop(Box::from_raw(ctx as *const FlagCtx as *mut FlagCtx));
}

#[test]
#[cfg(feature = "link-tcp")]
fn publish_from_subscriber_callback_delivers_echo() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let echo_received = Arc::new(AtomicBool::new(false));
    let got = Arc::new(AtomicBool::new(false));

    unsafe {
        let (acceptor, dialer) = pair(&world, &streams);

        // The acceptor subscribes for the echo the dialer's callback will publish.
        let flag = Box::into_raw(Box::new(FlagCtx {
            flag: echo_received.clone(),
        })) as *mut c_void;
        let mut echo_sub = subscribe(
            &acceptor,
            c"echo/**",
            Some(on_echo_at_acceptor),
            Some(on_drop_flag),
            flag,
        );

        let ctx = Box::into_raw(Box::new(EchoDialerCtx {
            session: z_session_loan(&*dialer),
            got: got.clone(),
        })) as *mut c_void;
        let mut subscriber = subscribe(
            &dialer,
            c"demo/**",
            Some(on_sample_echo),
            Some(on_drop_echo),
            ctx,
        );

        world.for_ms(DECLARED_MS);
        put(&acceptor, c"demo/a", c"trigger");
        // The acceptor's flag is set only if the dialer's callback z_put actually delivered the
        // echo -- i.e. publish-from-callback worked.
        world.until(
            "the echo from the subscriber callback to reach the acceptor",
            || echo_received.load(Ordering::SeqCst),
        );
        assert!(got.load(Ordering::SeqCst), "dialer callback never fired");

        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut echo_sub));
        world.close(dialer);
        world.close(acceptor);
    }
}
