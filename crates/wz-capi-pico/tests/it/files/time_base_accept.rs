// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A listening session of this ABI gives an inbound link as long as the build states for
//! zenoh-pico's `Z_TRANSPORT_ACCEPT_TIMEOUT` to complete its handshake, and drops it when that has
//! passed: one second by default (`vendor/zenoh-pico/cmake/feature_config.cmake` @
//! `set(Z_TRANSPORT_ACCEPT_TIMEOUT 1000`). On a session opened on a time base the program supplies
//! (`zext_time_base_*`) that second is the PROGRAM's, so it is read here off the program's time and
//! no other clock.
//!
//! The peer is the test's end of a stream of the program's transport (`crate::streams`), which
//! dials and says nothing, so what is observed is when the session closes the link and not a value
//! it reports of itself.

#![cfg(all(
    feature = "link-tcp",
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    any(feature = "multi-thread", feature = "single-thread")
))]

use wz_capi_pico::{z_config_default, z_owned_config_t, Z_OK};
use wz_session_core::caps::PICO_ACCEPT_TIMEOUT_MS;

use crate::streams::{Handed, Streams};
use crate::world::{World, TURN_MS};

/// A link that never speaks is kept while the program's time is short of the bound the build
/// states, counted from the session's first turn on it, and closed in the turn after the time
/// passed it, the program stepping the session again at once while its report says something is due.
/// Turned red by a bound of another length, such as zenoh's ten seconds, by one read off another
/// clock, by a listener that lets such a link stand, or by a step that leaves the link's first turn
/// or its close behind and reports nothing due.
#[test]
fn a_silent_link_is_dropped_when_the_programs_time_passes_the_accept_timeout() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: a config of this frame, filled by the door, which the open consumes.
    let listener = unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        streams.record_next();
        streams.open_listening(&world, &mut config)
    };
    let bound = PICO_ACCEPT_TIMEOUT_MS as u64;
    let link = streams.dial_bare(&[]);
    let closed = || streams.handed().contains(&(link, Handed::Closed));

    let dialled = world.now_ms();
    world.until_settled("the listener to let the silent link go", closed);
    let kept = world.now_ms() - dialled;
    assert!(
        (bound..=bound + TURN_MS).contains(&kept),
        "the silent link was kept {kept} ms of the program's time, for the {bound} ms the build \
         states"
    );
    world.close(listener);
}
