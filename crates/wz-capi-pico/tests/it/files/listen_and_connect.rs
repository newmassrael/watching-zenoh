// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A pico config that carries BOTH a `listen` and a `connect` endpoint opens one session that
//! listens AND dials.
//!
//! The real zenoh-pico accepts the pair: `_z_locators_by_config` refuses it only in a build with
//! `Z_FEATURE_UNICAST_PEER == 0`, and otherwise forces the mode to peer for any listen config and
//! goes on (`vendor/zenoh-pico/src/net/session.c` @
//! `static z_result_t _z_locators_by_config(`). This ABI refused it with `Z_EINVAL` and a
//! comment calling it a follow-up, though the core has run a session that listens and dials since
//! R3067; the refusal stood for want of a witness, not of a runtime.
//!
//! The rows where the real library is the oracle are in
//! `wz-integration-tests/tests/pico_listen_and_connect_twice_and_diff.rs`; this reads wz alone,
//! through the exported `z_*` symbols as a C program would, between sessions of the simulated
//! world (`crate::world`) over streams of the program's transport (`crate::streams`). Every
//! wait is a count of turns, so the outcome is the same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::collections::BTreeSet;
use std::ffi::{c_void, CStr};
use std::sync::{Arc, Mutex};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move, z_config_default,
    z_declare_subscriber, z_keyexpr_as_view_string, z_loaned_sample_t, z_owned_config_t,
    z_owned_subscriber_t, z_put, z_sample_keyexpr, z_session_loan, z_string_data, z_string_len,
    z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, z_view_string_loan, z_view_string_t, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_EINVAL, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

struct SetCtx {
    seen: Arc<Mutex<BTreeSet<String>>>,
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
    drop(Box::from_raw(ctx as *mut SetCtx));
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

unsafe fn put(session: &Node, keyexpr: &CStr, payload: &CStr) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, keyexpr.as_ptr()), Z_OK);
    let mut buf = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut buf, payload.as_ptr()), Z_OK);
    assert_eq!(
        z_put(
            z_session_loan(&**session),
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut buf),
            std::ptr::null(),
        ),
        Z_OK
    );
}

/// Put `key` from `from` every 20 ms of the program's time until `seen` holds it.
unsafe fn put_until_seen(
    world: &World,
    from: &Node,
    key: &CStr,
    seen: &Arc<Mutex<BTreeSet<String>>>,
    what: &str,
) {
    let wanted = key.to_str().unwrap();
    world.every_until(
        what,
        20,
        || put(from, key, c"payload"),
        || seen.lock().unwrap().contains(wanted),
    );
}

/// One session listens at one endpoint and dials another: it hears the peer it dialled, which is
/// a listener of its own, and the peer that dialled it. A session that did only one of the two
/// would leave one of the samples unheard, and the wait for it stalls.
#[test]
fn a_session_that_states_listen_and_connect_listens_and_dials() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let (listened, dialled_at) = (Streams::at(7448), Streams::at(7449));
    let seen = Arc::new(Mutex::new(BTreeSet::new()));
    // SAFETY: fresh configs and sessions, each closed before the function returns.
    unsafe {
        let dialled = streams
            .open_with(&world, &mut config(), &[(Z_CONFIG_LISTEN_KEY, &dialled_at)])
            .expect("the listener this session dials opens");
        let both = streams
            .open_with(
                &world,
                &mut config(),
                &[
                    (Z_CONFIG_LISTEN_KEY, &listened),
                    (Z_CONFIG_CONNECT_KEY, &dialled_at),
                ],
            )
            .unwrap_or_else(|rc| {
                panic!("a config with listen and connect fails the open with {rc} (Z_EINVAL is {Z_EINVAL})")
            });

        let ctx = Box::into_raw(Box::new(SetCtx { seen: seen.clone() })) as *mut c_void;
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_sample_record_keyexpr),
                Some(on_drop_set),
                ctx
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, c"demo/**".as_ptr()), Z_OK);
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*both),
                &mut sub,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let dialling_in = streams
            .open_with(&world, &mut config(), &[(Z_CONFIG_CONNECT_KEY, &listened)])
            .expect("a peer dials the listener of the session that states both");

        put_until_seen(
            &world,
            &dialled,
            c"demo/from-the-dialled",
            &seen,
            "a sample from the listener the session dialled: it does not dial",
        );
        put_until_seen(
            &world,
            &dialling_in,
            c"demo/from-the-dialling",
            &seen,
            "a sample from the peer that dialled the session: it does not listen",
        );

        z_undeclare_subscriber(z_subscriber_move(&mut sub));
        world.close(dialling_in);
        world.close(both);
        world.close(dialled);
    }
}
