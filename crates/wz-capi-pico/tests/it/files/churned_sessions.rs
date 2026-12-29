// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sessions of both modes that stay, and sessions that open and close over and over beside them,
//! dial one listener, as a long run of a program has them. The listener takes one handshake at a
//! time (`MAX_ACCEPT_PENDING=1`, the zenoh-pico preset's value) and holds as many faces as
//! zenoh-pico's peer does (`MAX_FACES=10`), fewer than the sessions that come: every open is
//! taken, so a handshake that ended and a session that left each gave its place back.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`). What a connection past the one handshake meets on a
//! host's port is the port's, and is read where the library holds the port
//! (`wz-capi-coop`, `tests::listen::a_connection_past_accept_pending_waits_on_its_port_until_a_handshake_ends`).

#![cfg(all(
    feature = "link-tcp",
    feature = "peer",
    feature = "liveliness",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::collections::BTreeMap;
use std::ffi::{c_void, CStr, CString};
use std::sync::{Arc, Mutex};

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::liveliness::{
    z_liveliness_declare_subscriber, z_liveliness_declare_token, z_liveliness_token_drop,
    z_liveliness_token_move, z_liveliness_undeclare_token, z_owned_liveliness_token_t,
};
use wz_capi_pico::{
    z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut,
    z_keyexpr_as_view_string, z_loaned_sample_t, z_owned_config_t, z_owned_subscriber_t,
    z_sample_keyexpr, z_sample_kind, z_session_loan, z_string_data, z_string_len,
    z_subscriber_drop, z_subscriber_move, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, z_view_string_loan, z_view_string_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_MODE_KEY, Z_OK, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};

use crate::streams::Streams;
use crate::world::{Node, World};

/// The sessions that stay open, clients and peers in turn.
const STABLE: usize = 4;

/// The sessions that come and go beside them at once: one leaves as the next comes, so the
/// listener reads a goodbye beside a handshake.
const CHURNING: usize = 2;

/// The sessions that come and go.
const CHURNED: usize = 24;

/// What the listener's liveliness subscriber hears: the churned sessions' tokens.
const TOKENS: &CStr = c"accept/churn/**";

/// The kinds the subscriber was handed for each key, in order.
type Heard = Mutex<BTreeMap<String, Vec<i32>>>;

unsafe extern "C" fn heard(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let mut view: z_view_string_t = std::mem::zeroed();
    assert_eq!(
        z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view),
        Z_OK
    );
    let key = z_view_string_loan(&view);
    let key = std::slice::from_raw_parts(z_string_data(key).cast::<u8>(), z_string_len(key));
    let key = String::from_utf8_lossy(key).into_owned();
    let heard = &*context.cast_const().cast::<Heard>();
    heard
        .lock()
        .unwrap()
        .entry(key)
        .or_default()
        .push(z_sample_kind(sample));
}

/// The mode of the session numbered `at`: odd ones clients, even ones peers.
fn mode(at: usize) -> &'static CStr {
    if at % 2 == 1 {
        c"client"
    } else {
        c"peer"
    }
}

/// A config of `mode`.
unsafe fn config(mode: &CStr) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_MODE_KEY,
            mode.as_ptr()
        ),
        Z_OK
    );
    cfg
}

/// A session of `mode` that dials the listener, once its link is up; `who` names it.
unsafe fn dialled(world: &World, streams: &Arc<Streams>, mode: &CStr, who: &str) -> Node {
    let mut cfg = config(mode);
    let opened = streams.open_with(world, &mut cfg, &[(Z_CONFIG_CONNECT_KEY, Streams::LOCATOR)]);
    let node = match opened {
        Ok(node) => node,
        Err(refused) => panic!("{who} ({mode:?}) opens: {refused}"),
    };
    world.until(&format!("the link of {who} ({mode:?})"), || {
        world.faces_up(&node) == 1
    });
    node
}

/// A session that comes and goes, with its token.
struct Churned {
    at: usize,
    node: Node,
    token: z_owned_liveliness_token_t,
}

impl Churned {
    fn key(at: usize) -> String {
        format!("accept/churn/s{at}")
    }

    unsafe fn comes(world: &World, streams: &Arc<Streams>, at: usize) -> Self {
        let node = dialled(world, streams, mode(at), &format!("churned session {at}"));
        let key = CString::new(Self::key(at)).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_token(
                z_session_loan(&*node),
                &mut token,
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
            ),
            Z_OK,
            "a token on a fresh session"
        );
        Self { at, node, token }
    }

    /// The session closes, its token undeclared before it or let go of after, in turn.
    unsafe fn goes(mut self, world: &World) {
        if self.at % 4 < 2 {
            assert_eq!(
                z_liveliness_undeclare_token(z_liveliness_token_move(&mut self.token)),
                Z_OK
            );
            world.close(self.node);
        } else {
            world.close(self.node);
            z_liveliness_token_drop(z_liveliness_token_move(&mut self.token));
        }
    }
}

/// Every open is taken, the listener ends holding the sessions that stay and no other, each of
/// them holding the listener, and it was told of each churned session's token once and of its end
/// once, whether the token was undeclared or went with its session. Turned red by a listener whose
/// ended handshake keeps its place, one whose lost face keeps its own, or a token told of twice or
/// never let go.
#[test]
fn sessions_that_stay_and_sessions_that_come_and_go_are_all_taken() {
    let _program = crate::programs::admit_sessions(1 + STABLE + CHURNING);
    let world = World::new();
    let streams = Streams::new();
    let told: Heard = Mutex::default();
    // SAFETY: each session, token and subscriber is made here and let go of once; `told` outlives
    // the subscriber.
    unsafe {
        let mut cfg = config(c"peer");
        // A build that does not read the key gives every session the build's bound.
        if cfg!(feature = "config-limits") {
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    ZEXT_CONFIG_LIMITS_KEY,
                    c"MAX_ACCEPT_PENDING=1,MAX_FACES=10".as_ptr()
                ),
                Z_OK
            );
        }
        let listener = streams.open_listening(&world, &mut cfg);
        let mut closure = std::mem::zeroed();
        let context = core::ptr::from_ref(&told).cast_mut().cast();
        assert_eq!(
            z_closure_sample(&mut closure, Some(heard), None, context),
            Z_OK
        );
        let mut tokens: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut tokens, TOKENS.as_ptr()), Z_OK);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_subscriber(
                z_session_loan(&*listener),
                &mut subscriber,
                z_view_keyexpr_loan(&tokens),
                z_closure_sample_move(&mut closure),
                std::ptr::null_mut(),
            ),
            Z_OK
        );

        let mut stable = Vec::new();
        let mut churning: Vec<Churned> = Vec::new();
        for at in 0..CHURNED {
            if at < STABLE {
                stable.push(dialled(
                    &world,
                    &streams,
                    mode(at),
                    &format!("stable session {at}"),
                ));
            }
            if churning.len() == CHURNING {
                churning.remove(0).goes(&world);
            }
            churning.push(Churned::comes(&world, &streams, at));
            // The lives of the sessions are of unlike lengths, so each leaves at another point of
            // the next one's.
            world.for_ms((at * 13 % 40) as u64);
        }
        for last in churning {
            last.goes(&world);
        }

        world.until("the listener to hold the sessions that stay alone", || {
            usize::from(world.faces_up(&listener)) == STABLE
        });
        for (at, node) in stable.iter().enumerate() {
            assert_eq!(
                world.faces_up(node),
                1,
                "stable session {at} holds the listener"
            );
        }
        let expected: BTreeMap<_, _> = (0..CHURNED)
            .map(|at| {
                let kinds = vec![Z_SAMPLE_KIND_PUT, Z_SAMPLE_KIND_DELETE];
                (Churned::key(at), kinds)
            })
            .collect();
        assert_eq!(*told.lock().unwrap(), expected);

        z_subscriber_drop(z_subscriber_move(&mut subscriber));
        for node in stable {
            world.close(node);
        }
        world.close(listener);
    }
}
