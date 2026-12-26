// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One session over both stacks, each link on the one its endpoint states
//! (`zext_config_set_link_settings`): it dials its peer over the program's transport and listens on
//! the system's sockets, where a third session dials it. What the program's transport carries is the
//! streams of `tests/support/program_streams.rs`; the listener is the host's.

use std::ffi::{CStr, CString};

use wz_capi_pico::link_settings::{
    zext_config_set_link_settings, zext_link_carrier_t, zext_link_settings_default,
    zext_link_settings_t, ZEXT_LINK_CARRIER_CONFIG, ZEXT_LINK_CARRIER_SYSTEM,
};
use wz_capi_pico::{
    z_config_loan_mut, z_owned_config_t, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::kept_port::KeptPort;

use crate::links::program_time::ProgramTime;
use crate::links::session::{a_put_reaches, config, Opened, Subscriber};
use crate::links::streams::Streams;

/// A peer's config of `endpoints`, each a key and its locator with the stack that carries it.
fn peer(time: &ProgramTime, endpoints: &[(u8, &CStr, zext_link_carrier_t)]) -> z_owned_config_t {
    let mut entries = vec![(Z_CONFIG_MODE_KEY, c"peer".to_owned())];
    entries.extend(
        endpoints
            .iter()
            .map(|(key, at, _)| (*key, (*at).to_owned())),
    );
    let mut cfg = config(time, &entries);
    // SAFETY: a config made here, C strings, and a whole statement for each endpoint.
    unsafe {
        for (_, locator, carrier) in endpoints {
            let mut settings: zext_link_settings_t = std::mem::zeroed();
            settings.struct_size = std::mem::size_of::<zext_link_settings_t>();
            zext_link_settings_default(&mut settings);
            settings.carrier = *carrier;
            let loan = z_config_loan_mut(&mut cfg);
            let stated = zext_config_set_link_settings(loan, locator.as_ptr(), &settings);
            assert_eq!(stated, Z_OK, "{locator:?}");
        }
    }
    cfg
}

/// Samples pass both ways over each of the session's two links, and the program was asked to dial
/// the one link and to listen on nothing. Turned red by an open refused for links on both stacks, a
/// listener opened over the program's transport, or a wait over both stacks that misses the input of
/// either.
#[test]
fn one_session_dials_over_the_programs_transport_and_listens_on_the_systems_sockets() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let streams = Streams::new();
    let carried = |mut cfg| {
        // SAFETY: a config made here.
        unsafe { streams.carry(&mut cfg) };
        cfg
    };
    let far = Opened::of(
        carried(peer(
            &time,
            &[(
                Z_CONFIG_LISTEN_KEY,
                Streams::LOCATOR,
                ZEXT_LINK_CARRIER_CONFIG,
            )],
        )),
        "the peer over the program's transport",
    );
    let port = KeptPort::take();
    let own_at = CString::new(format!("tcp/127.0.0.1:{}", port.port())).expect("a locator");
    let session = streams.next_session();
    let both = Opened::of(
        carried(peer(
            &time,
            &[
                (
                    Z_CONFIG_CONNECT_KEY,
                    Streams::LOCATOR,
                    ZEXT_LINK_CARRIER_CONFIG,
                ),
                (Z_CONFIG_LISTEN_KEY, &own_at, ZEXT_LINK_CARRIER_SYSTEM),
            ],
        )),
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
    let near = Opened::of(
        peer(
            &time,
            &[(Z_CONFIG_CONNECT_KEY, &own_at, ZEXT_LINK_CARRIER_CONFIG)],
        ),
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
