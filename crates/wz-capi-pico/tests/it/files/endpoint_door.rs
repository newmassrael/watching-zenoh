// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What a session says of each of its endpoints through the C door (`zext_session_get_endpoint`),
//! between sessions of the simulated world (`crate::world`) over streams of the program's transport
//! (`crate::streams`): the endpoint a node listens on and the one nobody does, asked of the session
//! that dials both, and the port asked of the one that listens. Every wait is a count of turns, so
//! the outcome is the same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "call-cause",
    feature = "peer",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use wz_capi_pico::link_cause::{ZEXT_LINK_CAUSE_REFUSED, ZEXT_LINK_CAUSE_UNSTATED};
use wz_capi_pico::result::{ZResult, ZEXT_ERR_NOT_FOUND, Z_ERR_SESSION_CLOSED};
use wz_capi_pico::session_endpoint::{zext_endpoint_facts_t, zext_session_get_endpoint};
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_owned_config_t, z_owned_session_t, z_session_loan,
    zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_session_core::link_restriction::LinkSlot;

use crate::streams::Streams;
use crate::world::World;

/// What the door writes nothing over where it refuses.
const UNWRITTEN: zext_endpoint_facts_t = zext_endpoint_facts_t {
    struct_size: size_of::<zext_endpoint_facts_t>(),
    reserved_size: [0; 8 - size_of::<usize>()],
    tries: 0xA5A5,
    failed: 0xA5A5,
    native: 0x5A5A,
    kind: 0xA5,
    up: false,
    reserved: [0xA5; 2],
};

/// The door's answer for `slot` of `session`, and what it left in the struct.
fn asked(session: &z_owned_session_t, slot: u8) -> (ZResult, zext_endpoint_facts_t) {
    let mut out = UNWRITTEN;
    // SAFETY: a session of this test's and a local struct.
    let code = unsafe { zext_session_get_endpoint(z_session_loan(session), slot, &mut out) };
    (code, out)
}

/// The slot of the dial, the port or the group a config lists first.
fn number(slot: Option<LinkSlot>) -> u8 {
    slot.expect("a slot of the build's").get()
}

/// The config of a peer.
fn peer() -> z_owned_config_t {
    // SAFETY: a zeroed owned config is the gravestone, which the door overwrites.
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

/// Of two endpoints a peer dials, the one a node listens on reads up with no failed try, and the one
/// nobody does reads refused, its tries counted; the listener's port reads up. A slot of no endpoint
/// is not found and a closed session answers its code, with nothing written. Turned red by a door
/// that answers one endpoint's record for another's, or writes before it knows the endpoint.
#[test]
fn each_endpoint_is_told_apart_by_its_slot() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let nobody = Streams::at(7999);
    // SAFETY: local configs, consumed by the opens.
    let (listener, mut dialler) = unsafe {
        let listener = streams
            .open_with(
                &world,
                &mut peer(),
                &[(Z_CONFIG_LISTEN_KEY, Streams::LOCATOR)],
            )
            .expect("the listener opens");
        let dialler = streams
            .open_with(
                &world,
                &mut peer(),
                &[
                    (Z_CONFIG_CONNECT_KEY, Streams::LOCATOR),
                    (Z_CONFIG_CONNECT_KEY, nobody.as_c_str()),
                ],
            )
            .expect("a peer opens on the endpoint that answers");
        (listener, dialler)
    };
    let (answers, refuses) = (number(LinkSlot::dial(0)), number(LinkSlot::dial(1)));
    let port = number(LinkSlot::listener(0));

    world.for_ms(1_000);
    eprintln!(
        "{:?} {:?} {:?}",
        asked(&dialler, answers),
        asked(&dialler, refuses),
        asked(&listener, port)
    );
    world.until("the endpoint that answers to be up", || {
        asked(&dialler, answers).1.up
    });
    world.until("the endpoint nobody listens on to be tried", || {
        asked(&dialler, refuses).1.failed > 0
    });
    let (code, up) = asked(&dialler, answers);
    assert_eq!(code, Z_OK);
    assert!(up.tries >= 1);
    assert_eq!(
        (up.failed, up.native, up.kind),
        (0, 0, ZEXT_LINK_CAUSE_UNSTATED)
    );
    assert_eq!(up.reserved, [0; 2]);

    let (code, refused) = asked(&dialler, refuses);
    assert_eq!(code, Z_OK);
    assert!(!refused.up);
    assert_eq!(refused.kind, ZEXT_LINK_CAUSE_REFUSED);
    assert_eq!(refused.failed, refused.tries, "none of its tries was taken");

    let (code, listens) = asked(&listener, port);
    assert_eq!((code, listens.up, listens.failed), (Z_OK, true, 0));

    for (session, slot) in [
        (&listener, answers),
        (&dialler, port),
        (&dialler, u8::MAX),
        (&dialler, number(LinkSlot::group(0))),
    ] {
        assert_eq!(
            asked(session, slot),
            (ZEXT_ERR_NOT_FOUND, UNWRITTEN),
            "slot {slot}"
        );
    }

    assert_eq!(world.close_keeping(&mut dialler), Z_OK);
    assert_eq!(
        asked(&dialler, answers),
        (Z_ERR_SESSION_CLOSED, UNWRITTEN),
        "a closed session"
    );
    World::release(dialler);
    world.close(listener);
}
