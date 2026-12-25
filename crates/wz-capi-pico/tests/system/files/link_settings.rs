// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One session over both stacks, each link on the one its endpoint states
//! (`zext_config_set_link_settings`): it dials its peer over the program's transport and listens on
//! the system's sockets, where a third session dials it. What the program's transport carries is the
//! streams of `tests/support/program_streams.rs`; the listener is the host's.

use std::ffi::CString;

use wz_capi_pico::link_settings::{ZEXT_LINK_CARRIER_CONFIG, ZEXT_LINK_CARRIER_SYSTEM};
use wz_capi_pico::{Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY};

use crate::port;
use crate::session::{a_put_reaches, peer, Opened, Subscriber};
use crate::streams::Streams;

/// Samples pass both ways over each of the session's two links, and the program was asked to dial
/// the one link and to listen on nothing. Turned red by an open refused for links on both stacks, a
/// listener opened over the program's transport, or a wait over both stacks that misses the input of
/// either.
#[test]
fn one_session_dials_over_the_programs_transport_and_listens_on_the_systems_sockets() {
    let _program = crate::programs::admit();
    let streams = Streams::new();
    let carried = |mut cfg| {
        // SAFETY: a config made here.
        unsafe { streams.carry(&mut cfg) };
        cfg
    };
    let far = Opened::of(
        carried(peer(&[(
            Z_CONFIG_LISTEN_KEY,
            Streams::LOCATOR,
            ZEXT_LINK_CARRIER_CONFIG,
        )])),
        "the peer over the program's transport",
    );
    let address = port::address();
    let own_at = CString::new(format!("tcp/{address}:0")).expect("a locator");
    let session = streams.next_session();
    let both = Opened::of(
        carried(peer(&[
            (
                Z_CONFIG_CONNECT_KEY,
                Streams::LOCATOR,
                ZEXT_LINK_CARRIER_CONFIG,
            ),
            (Z_CONFIG_LISTEN_KEY, &own_at, ZEXT_LINK_CARRIER_SYSTEM),
        ])),
        "the session over both stacks",
    );
    assert_eq!(
        (
            streams.dials(session, Streams::LOCATOR).len(),
            streams.listeners_of(session)
        ),
        (1, 0),
        "the dials and the listeners the program was asked for"
    );
    let port = port::of_listener_at(address);
    let bound = CString::new(format!("tcp/{address}:{port}")).expect("a locator");
    let near = Opened::of(
        peer(&[(Z_CONFIG_CONNECT_KEY, &bound, ZEXT_LINK_CARRIER_CONFIG)]),
        "the session that dials its listener",
    );

    let from_both = c"two-stacks/from-both";
    let far_hears = Subscriber::of(&far, from_both);
    let near_hears = Subscriber::of(&near, from_both);
    let both_hears_far = Subscriber::of(&both, c"two-stacks/from-far");
    let both_hears_near = Subscriber::of(&both, c"two-stacks/from-near");
    a_put_reaches(&both, from_both, &[&far_hears, &near_hears]);
    a_put_reaches(&far, c"two-stacks/from-far", &[&both_hears_far]);
    a_put_reaches(&near, c"two-stacks/from-near", &[&both_hears_near]);
}
