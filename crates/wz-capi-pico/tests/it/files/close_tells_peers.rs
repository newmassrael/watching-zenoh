// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What a session's close hands the peer of each of its links, through the exported `z_*`
//! symbols: a session whose `close-tells-peers` policy is on writes a Close on every link before
//! the link is let go, as zenoh's close tells every link; one at off, zenoh-pico's and the value a
//! session opens at, writes nothing, as zenoh-pico's close writes nothing on its transport. Only a
//! build with the capability of the same name admits on, so one build opens a session of each. The sessions are sessions of the simulated world (`crate::world`) over streams of
//! the program's transport (`crate::streams`), whose program records what the closing session's
//! transport is handed, so the outcome is the same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

#[cfg(feature = "config-policy")]
use std::ffi::CStr;

use wz_capi_pico::app_transport::zext_link_t;
use wz_capi_pico::{z_config_default, z_owned_config_t, Z_OK};
use wz_codecs::wire_const::T_MID_CLOSE;

use crate::streams::{Handed, Streams};
use crate::world::World;

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// A config at its defaults that states `close-tells-peers` at `value`, which the API layer
/// answers with `rc`.
#[cfg(feature = "config-policy")]
unsafe fn config_stating(value: &CStr, rc: wz_capi_pico::result::ZResult) -> z_owned_config_t {
    let mut cfg = config();
    assert_eq!(
        wz_capi_pico::config_policy::zext_config_set_policy(
            wz_capi_pico::z_config_loan_mut(&mut cfg),
            c"close-tells-peers".as_ptr(),
            value.as_ptr(),
        ),
        rc,
        "close-tells-peers = {value:?}"
    );
    cfg
}

/// The id of the first message of each batch `bytes` carry, a stream's batches one after the
/// other, each behind its length in two bytes, little-endian: a transport message's id is the low
/// five bits of its header.
fn batch_heads(bytes: &[u8]) -> Vec<u8> {
    let mut heads = Vec::new();
    let mut rest = bytes;
    while let [low, high, tail @ ..] = rest {
        let length = usize::from(u16::from_le_bytes([*low, *high]));
        let (batch, after) = tail.split_at(length.min(tail.len()));
        if let Some(head) = batch.first() {
            heads.push(head & 0x1f);
        }
        rest = after;
    }
    heads
}

/// The listener of `listener_config`, which two sessions dialled, closes: each of its two links is
/// let go, and where `tells` the last batch the link carried before it went is a Close, where
/// otherwise the link carries no Close at all. The CONTROL is what the links carried before the
/// close, the two handshakes, which names the links the close is read on.
unsafe fn close_is_told(listener_config: &mut z_owned_config_t, tells: bool) {
    let world = World::new();
    let streams = Streams::new();
    streams.record_next();
    let listener = streams.open_listening(&world, listener_config);
    let first = streams.open_dialling(&world, &mut config());
    let second = streams.open_dialling(&world, &mut config());
    world.until("the listener holds a link to each dialler", || {
        world.faces_up(&listener) == 2
    });
    let before = streams.handed();
    let mut links: Vec<zext_link_t> = Vec::new();
    for (link, what) in &before {
        if matches!(what, Handed::Bytes(_)) && !links.contains(link) {
            links.push(*link);
        }
    }
    assert_eq!(
        links.len(),
        2,
        "CONTROL: each of the listener's links carried its handshake"
    );

    world.close(listener);
    let after = streams.handed().split_off(before.len());
    for link in links {
        let on_link: Vec<&Handed> = after
            .iter()
            .filter(|(at, _)| *at == link)
            .map(|(_, what)| what)
            .collect();
        assert_eq!(
            on_link.last(),
            Some(&&Handed::Closed),
            "the close lets link {link} go: {on_link:?}"
        );
        let carried: Vec<u8> = on_link
            .iter()
            .filter_map(|what| match what {
                Handed::Bytes(bytes) => Some(bytes.as_slice()),
                Handed::Closed => None,
            })
            .flatten()
            .copied()
            .collect();
        let heads = batch_heads(&carried);
        if tells {
            assert_eq!(
                heads.last(),
                Some(&T_MID_CLOSE),
                "link {link} is told the close before it goes: {heads:?}"
            );
        } else {
            assert!(
                !heads.contains(&T_MID_CLOSE),
                "link {link} is told nothing of the close: {heads:?}"
            );
        }
    }

    world.close(first);
    world.close(second);
}

/// A session that states nothing of the policy opens at zenoh-pico's `off` in every build, the
/// capability's too, and its close tells no link. Turned red by a close that tells the peers
/// wherever the build carries the capability (`pico_link_policy` in `src/session.rs`), and by one
/// that leaves a link held.
#[test]
fn a_session_that_states_nothing_closes_telling_no_link() {
    let _program = crate::programs::admit();
    // SAFETY: a fresh config, which the open consumes.
    unsafe { close_is_told(&mut config(), false) };
}

/// In a build with the capability, a session that states the policy `on` tells each link its
/// close, while one of the same build at `off` tells none: the value is the session's. Turned red
/// by a policy the API layer refuses, or a close that reads the build and not the session's value
/// (`pico_link_policy` in `src/session.rs`).
#[cfg(all(feature = "config-policy", feature = "close-tells-peers"))]
#[test]
fn each_session_of_one_build_tells_its_close_as_its_own_policy_says() {
    let _program = crate::programs::admit();
    // SAFETY: fresh configs, which the opens consume.
    unsafe {
        close_is_told(&mut config_stating(c"on", Z_OK), true);
        close_is_told(&mut config_stating(c"off", Z_OK), false);
    }
}

/// In a build without the capability the policy's domain is `off` alone: a statement of `on` is
/// refused and the config is left as it was, so the session opens telling no link. Turned red by a
/// domain that admits `on` where the build carries no code for it.
#[cfg(all(feature = "config-policy", not(feature = "close-tells-peers")))]
#[test]
fn a_build_without_the_capability_refuses_a_session_that_tells_its_close() {
    let _program = crate::programs::admit();
    // SAFETY: a fresh config, which the open consumes.
    unsafe {
        close_is_told(
            &mut config_stating(c"on", wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE),
            false,
        )
    };
}
