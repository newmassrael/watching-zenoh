// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer sees of the library's defaults, where they are zenoh-pico's and not zenoh's: a
//! session whose program states no policy.
//!
//! - A connection whose handshake fails is closed with nothing written on it, as zenoh-pico's
//!   accept task closes it (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
//!   `_Z_INFO("Connection accept handshake failed with error %d", ret);`), where zenoh writes a
//!   Close that says why (the policy `establishment-failure`).
//! - A group to listen on that names no interface is refused, as zenoh-pico's listen has no link
//!   for it (`vendor/zenoh-pico/src/link/multicast/udp.c` @ `if (iface == NULL) {`), where zenoh
//!   joins it (the policy `multicast-link-requires-iface`).
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the program's
//! transport (`crate::streams`), so what a listener writes on a link is what its program is handed,
//! the same on every host. No socket is opened.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_owned_config_t, zp_config_insert, Z_CONFIG_MODE_KEY,
    Z_OK,
};

use crate::streams::{Handed, Streams};
use crate::world::World;

/// A peer's config that states nothing else.
fn peer() -> z_owned_config_t {
    // SAFETY: the config is made here; the value is a C string.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_MODE_KEY,
                c"peer".as_ptr()
            ),
            Z_OK
        );
        cfg
    }
}

/// A bare peer sends an OpenSyn where the listener awaits an InitSyn: the listener lets go of the
/// link and that is all its program is handed on it, no byte before the close. Turned red by a
/// listener whose sessions open at zenoh's value, which writes a Close with the reason INVALID
/// first.
#[test]
fn a_connection_whose_handshake_fails_is_closed_with_nothing_written_on_it() {
    /// An OpenSyn of a cookie one byte long, behind the two bytes a stream gives its length.
    const OPEN_SYN: [u8; 7] = [5, 0, 0x02, 0x0a, 0x00, 0x01, 0x5a];
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    streams.record_next();
    // SAFETY: a fresh config, which the open consumes.
    let listener = unsafe { streams.open_listening(&world, &mut peer()) };

    let refused = streams.dial_bare(&OPEN_SYN);
    let handed = || -> Vec<Handed> {
        let all = streams.handed().into_iter();
        all.filter_map(|(link, what)| (link == refused).then_some(what))
            .collect()
    };
    world.until("the listener lets the refused link go", || {
        handed().contains(&Handed::Closed)
    });
    assert_eq!(handed(), [Handed::Closed], "what the refused peer was told");

    world.close(listener);
}

/// A session told to listen on a group whose locator names no interface is refused with the code
/// zenoh-pico's listen answers a locator it has no link for. The CONTROL is the same group with an
/// interface named, which is past that judgement: its open asks the program for the link, which
/// these streams refuse. Turned red by a library whose sessions open at zenoh's value, which asks
/// for a link of the first group too.
#[cfg(feature = "multicast-transport")]
#[test]
fn a_group_to_listen_on_that_names_no_interface_is_no_link() {
    use wz_capi_pico::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;
    use wz_capi_pico::Z_CONFIG_LISTEN_KEY;

    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let refused = |group| {
        // SAFETY: a fresh config, which the open consumes.
        unsafe { streams.open_with(&world, &mut peer(), &[(Z_CONFIG_LISTEN_KEY, group)]) }
            .err()
            .expect("no session of these streams joins a group")
    };
    assert_eq!(
        refused(c"udp/224.0.0.224:7447"),
        Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
    );
    assert_ne!(
        refused(c"udp/224.0.0.224:7447#iface=lan7"),
        Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
        "CONTROL: a group on an interface is one the session has a link for"
    );
}
