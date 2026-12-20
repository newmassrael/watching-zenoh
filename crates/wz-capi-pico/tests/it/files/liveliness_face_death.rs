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
//! the death is the program's transport ending the stream at both ends at once,
//! as a killed process or a pulled cable does: the C listener sees its link end
//! with nothing said on it (`Streams::cut`).
//!
//! ## What keeps the assertion non-vacuous
//!
//! The PUT is asserted first, from the same sink. A test that only demanded a
//! Delete could pass on a session where the token never arrived at all.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "liveliness",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use wz_capi_pico::liveliness::{
    z_liveliness_declare_subscriber, z_liveliness_declare_token,
    z_liveliness_subscriber_options_default, z_liveliness_subscriber_options_t,
    z_liveliness_token_move, z_liveliness_undeclare_token, z_owned_liveliness_token_t,
};
use wz_capi_pico::{
    z_closure_sample, z_closure_sample_move, z_config_default, z_keyexpr_as_view_string,
    z_loaned_sample_t, z_owned_closure_sample_t, z_owned_config_t, z_owned_session_t,
    z_owned_subscriber_t, z_sample_keyexpr, z_sample_kind, z_session_loan, z_string_data,
    z_string_len, z_subscriber_drop, z_subscriber_move, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, z_view_string_loan, z_view_string_t, Z_OK,
    Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};

use crate::streams::Streams;
use crate::world::World;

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
    // returning. Same idiom as `pubsub_delivery.rs`'s sample callback.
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

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// ONE liveliness token of `session` on [`KEYEXPR`].
///
/// # Safety
/// `session` is open; the token must be let go of by the caller.
unsafe fn declare_token(session: &z_owned_session_t) -> z_owned_liveliness_token_t {
    let key = std::ffi::CString::new(KEYEXPR).unwrap();
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
    assert_eq!(
        z_liveliness_declare_token(
            z_session_loan(session),
            &mut token,
            z_view_keyexpr_loan(&ke),
            std::ptr::null(),
        ),
        Z_OK,
        "the peer's liveliness token was not declared"
    );
    token
}

/// Whether `captured` holds a sample of `kind` on [`KEYEXPR`].
fn holds(captured: &Captured, kind: i32) -> bool {
    captured
        .lock()
        .unwrap()
        .iter()
        .any(|(k, ke)| *k == kind && ke == KEYEXPR)
}

#[test]
fn a_dying_face_undeclares_its_remote_liveliness_tokens_to_the_c_app() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let captured: Captured = Arc::new(Mutex::new(Vec::new()));
    let ctx = Box::into_raw(Box::new(Ctx {
        captured: captured.clone(),
    }));

    // SAFETY: each handle is made here and let go of once, below; `ctx` outlives the subscriber,
    // which is dropped before it.
    unsafe {
        let listener = streams.open_listening(&world, &mut config());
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
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_subscriber(
                z_session_loan(&*listener),
                &mut sub,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                &mut opts,
            ),
            Z_OK,
            "the C liveliness subscriber was not declared"
        );

        let peer = streams.open_dialling(&world, &mut config());
        world.until("the peer's link to come up", || world.faces_up(&peer) > 0);
        let mut token = declare_token(&peer);

        // PRECONDITION, asserted rather than assumed: the token arrived as a PUT.
        // Without this leg the Delete assertion could pass on a session where the
        // token never propagated at all.
        world.until(
            "the C liveliness subscriber to see the peer's token as a PUT, without which the \
             Delete leg below would be testing nothing",
            || holds(&captured, Z_SAMPLE_KIND_PUT),
        );

        // Kill the peer: its link ends with nothing said on it.
        streams.cut();

        // THE GATE. No UndeclToken can arrive either -- the link that would carry one is what
        // died -- so a listener that does not tell it leaves the application believing a dead
        // peer's token is alive.
        world.until(
            "the C application to be told the peer that declared the token vanished: a DELETE \
             at its liveliness subscriber",
            || holds(&captured, Z_SAMPLE_KIND_DELETE),
        );

        let _ = z_liveliness_undeclare_token(z_liveliness_token_move(&mut token));
        z_subscriber_drop(z_subscriber_move(&mut sub));
        world.close(peer);
        world.close(listener);
        drop(Box::from_raw(ctx));
    }
}
