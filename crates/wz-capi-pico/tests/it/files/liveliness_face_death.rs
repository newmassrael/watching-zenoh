// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A dying face must UNDECLARE its remote liveliness tokens to the C
//! application.
//!
//! ## What this pins
//!
//! A C program declares `z_liveliness_declare_subscriber`, a peer connects and
//! declares a liveliness token, and the program's callback fires with a PUT.
//! Then the peer dies. The program must be told: a face that went down taking
//! its remote tokens with it in silence would leave the application believing
//! the token alive.
//!
//! No `UndeclToken` can rescue that: the link that would carry one is exactly
//! what died. Only the local teardown path can tell the application, which is
//! what pico does — it fires `_z_liveliness_subscription_undeclare_all` from
//! unicast transport FAILURE (`src/transport/unicast/lease.c:74-78` into
//! `src/session/liveliness.c:99-120`), drawing no dial/accept distinction.
//!
//! ## Why the link is CUT rather than the peer closed
//!
//! A peer that closes its session, or drops its token, says goodbye on the
//! link: an `UndeclToken` the C side would learn through the ORDINARY undeclare
//! path, and this test would pass while proving nothing about face death. So
//! the peer reaches the listener through a relay of this test's, and the death
//! is the relay shutting both sockets at once, as a killed process or a pulled
//! cable does: the C listener sees its link end with nothing said on it
//! (`crate::relay`).
//!
//! ## What keeps the assertion non-vacuous
//!
//! The PUT is asserted first, from the same sink. A test that only demanded a
//! Delete could pass on a session where the token never arrived at all.

#![cfg(all(feature = "peer", feature = "liveliness", feature = "multi-thread"))]

use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wz_capi_pico::liveliness::{
    z_liveliness_declare_subscriber, z_liveliness_declare_token,
    z_liveliness_subscriber_options_default, z_liveliness_subscriber_options_t,
    z_liveliness_token_move, z_liveliness_undeclare_token, z_owned_liveliness_token_t,
};
use wz_capi_pico::{
    z_close, z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut,
    z_config_move, z_keyexpr_as_view_string, z_loaned_sample_t, z_open, z_owned_closure_sample_t,
    z_owned_config_t, z_owned_session_t, z_owned_subscriber_t, z_sample_keyexpr, z_sample_kind,
    z_session_drop, z_session_loan, z_session_loan_mut, z_session_move, z_string_data,
    z_string_len, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    z_view_string_loan, z_view_string_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_OK, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};

const KEYEXPR: &str = "wz/live/peer1";
const PATTERN: &str = "wz/live/**";

type Captured = Arc<Mutex<Vec<(i32, String)>>>;

struct Ctx {
    captured: Captured,
}

/// The C liveliness callback: record `(kind, keyexpr)` for every sample.
///
/// # Safety
/// `sample` is a live borrowed sample for the call's duration and `ctx` is the
/// `Ctx` this test leaked into the closure.
unsafe extern "C" fn on_liveliness(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const Ctx);
    let kind = z_sample_kind(sample);
    let ke = z_sample_keyexpr(sample);
    // The view string aliases the sample's bytes, so copy it out before
    // returning. Same idiom as `pubsub_roundtrip.rs`'s sample callback.
    let mut text = String::new();
    let mut vs: z_view_string_t = std::mem::zeroed();
    if z_keyexpr_as_view_string(ke, &mut vs) == Z_OK {
        let ls = z_view_string_loan(&vs);
        let data = z_string_data(ls);
        let len = z_string_len(ls);
        if !data.is_null() {
            text = String::from_utf8_lossy(std::slice::from_raw_parts(data as *const u8, len))
                .into_owned();
        }
    }
    ctx.captured.lock().unwrap().push((kind, text));
}

use crate::relay::Relay;
use wz_runtime_tokio_test_support::free_port;

/// The peer: a session of this library that dials `port` (the relay) and declares ONE liveliness
/// token. Returned open, with its token, so the test decides how it dies.
///
/// # Safety
/// The returned session and token must be let go of by the caller.
unsafe fn open_peer_with_token(port: u16) -> (z_owned_session_t, z_owned_liveliness_token_t) {
    let connect = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let mut session: Option<z_owned_session_t> = None;
    for _ in 0..250 {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_CONNECT_KEY,
                connect.as_ptr()
            ),
            Z_OK
        );
        let mut opened: z_owned_session_t = std::mem::zeroed();
        if z_open(&mut opened, z_config_move(&mut cfg), std::ptr::null()) == Z_OK {
            session = Some(opened);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let session = session.expect("the peer never opened");
    let key = std::ffi::CString::new(KEYEXPR).unwrap();
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
    assert_eq!(
        z_liveliness_declare_token(
            z_session_loan(&session),
            &mut token,
            z_view_keyexpr_loan(&ke),
            std::ptr::null(),
        ),
        Z_OK,
        "the peer's liveliness token was not declared"
    );
    (session, token)
}

/// # Safety
/// The returned session must be closed + dropped by the caller.
unsafe fn open_c_listener(port: u16) -> z_owned_session_t {
    let listen = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_LISTEN_KEY,
            listen.as_ptr()
        ),
        Z_OK
    );
    let mut zs: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut zs, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK
    );
    zs
}

fn wait_for<F: Fn() -> bool>(cond: F, budget: Duration) -> bool {
    let deadline = std::time::Instant::now() + budget;
    while std::time::Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn a_dying_face_undeclares_its_remote_liveliness_tokens_to_the_c_app() {
    let _program = crate::programs::admit();
    let port = free_port();
    let captured: Captured = Arc::new(Mutex::new(Vec::new()));
    let ctx = Box::into_raw(Box::new(Ctx {
        captured: captured.clone(),
    }));

    let mut session = unsafe { open_c_listener(port) };

    let mut sub: z_owned_subscriber_t = unsafe { std::mem::zeroed() };
    unsafe {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        let pattern = std::ffi::CString::new(PATTERN).unwrap();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, pattern.as_ptr()),
            Z_OK,
            "the liveliness pattern did not parse"
        );
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        z_closure_sample(&mut closure, Some(on_liveliness), None, ctx as *mut c_void);
        let mut opts: z_liveliness_subscriber_options_t = std::mem::zeroed();
        z_liveliness_subscriber_options_default(&mut opts);
        assert_eq!(
            z_liveliness_declare_subscriber(
                z_session_loan(&session),
                &mut sub,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                &mut opts,
            ),
            Z_OK,
            "the C liveliness subscriber was not declared"
        );
    }

    let relay = Relay::to(port);
    // SAFETY: the peer's session and token are let go of once, below.
    let (mut peer, mut token) = unsafe { open_peer_with_token(relay.port) };

    // PRECONDITION, asserted rather than assumed: the token arrived as a PUT.
    // Without this leg the Delete assertion could pass on a session where the
    // token never propagated at all.
    let saw_put = wait_for(
        || {
            captured
                .lock()
                .unwrap()
                .iter()
                .any(|(k, ke)| *k == Z_SAMPLE_KIND_PUT && ke == KEYEXPR)
        },
        Duration::from_secs(10),
    );
    assert!(
        saw_put,
        "the C liveliness subscriber never saw the peer's token as a PUT, so the \
         Delete leg below would be testing nothing. captured: {:?}",
        captured.lock().unwrap()
    );

    // Kill the peer: its link ends with nothing said on it.
    relay.cut();

    // THE GATE.
    let saw_delete = wait_for(
        || {
            captured
                .lock()
                .unwrap()
                .iter()
                .any(|(k, ke)| *k == Z_SAMPLE_KIND_DELETE && ke == KEYEXPR)
        },
        Duration::from_secs(15),
    );
    let final_capture = captured.lock().unwrap().clone();
    // SAFETY: each handle was made above and is let go of once.
    unsafe {
        let _ = z_liveliness_undeclare_token(z_liveliness_token_move(&mut token));
        z_close(z_session_loan_mut(&mut peer), std::ptr::null());
        z_session_drop(z_session_move(&mut peer));
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
        drop(Box::from_raw(ctx));
    }
    assert!(
        saw_delete,
        "the peer that declared {KEYEXPR} vanished and the C application was \
         never told: no DELETE reached its liveliness subscriber. No UndeclToken \
         can arrive either — the link that would carry one is what died — so the \
         application is left believing a dead peer's token is alive. \
         captured: {final_capture:?}"
    );
}
