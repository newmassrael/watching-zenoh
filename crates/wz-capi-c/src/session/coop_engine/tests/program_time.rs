// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The calls that wait on the caller's thread, of a session the library drives and of a scout,
//! measure what they wait for on the time base the program states
//! (`wz_capi_c_config_set_time_base`).
//!
//! The world's time is moved by the calls' own looks at it and by nothing else
//! (`World::timed_by_looks`), so the time a call returned at says which clock it read: one that
//! waited its span out on the program's returns at its end, and one that read the host's instead
//! returns with the program's hardly moved, however long the host took.

use super::connect_set::at;
use super::*;
use std::ops::Range;

use crate::result::Z_ENETWORK;
use crate::sim_world::World;

/// The span each call here is to wait, in milliseconds.
const SPAN_MS: u64 = 400;

/// How far a look moves the time on: far less than the span, and far more than a call's looks
/// beside its wait add up to.
const LOOK_MS: u64 = 10;

/// The times a call that waited its span and no longer returns at.
const WAITED: Range<u64> = SPAN_MS..2 * SPAN_MS;

/// The entries that hold an open `scouting/delay` long.
fn delayed(more: &[(&'static str, String)]) -> Vec<(&'static str, String)> {
    let mut entries = vec![("scouting/delay", SPAN_MS.to_string())];
    entries.extend_from_slice(more);
    entries
}

/// A router's open is held `scouting/delay` whatever it found, as zenoh's ends
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `tokio::time::sleep(delay).await;`). Turned red by an
/// open that is not held, held another span, or held on the host's clock.
#[cfg(feature = "router-node")]
#[test]
fn a_routers_open_is_held_for_its_delay() {
    let world = World::timed_by_looks(LOOK_MS);
    let (code, router) = world.open_threaded(&delayed(&[
        ("mode", "\"router\"".to_owned()),
        ("listen/endpoints", format!("{:?}", [at(0)])),
    ]));
    assert_eq!(code, Z_OK);
    let returned = world.now_ms();
    assert!(WAITED.contains(&returned), "at {returned}");
    world.end([router]);
}

/// A peer's open waits for the endpoint it dials up to `scouting/delay`, and not at all where the
/// config takes the wait out of what the open returns on. Turned red by a peer that fails for an
/// endpoint that does not answer, one whose wait has no end or another, and a condition that is not
/// read.
#[test]
fn a_peers_open_waits_for_an_endpoint_no_longer_than_its_delay() {
    let opens = |more: &[(&'static str, String)]| {
        let world = World::timed_by_looks(LOOK_MS);
        let mut entries = delayed(&[
            ("mode", "\"peer\"".to_owned()),
            ("connect/endpoints", format!("{:?}", [at(0)])),
        ]);
        entries.extend_from_slice(more);
        let (code, peer) = world.open_threaded(&entries);
        assert_eq!(code, Z_OK);
        let returned = world.now_ms();
        assert!(world.dials(0) >= 1, "CONTROL: its endpoint was dialled");
        world.end([peer]);
        returned
    };
    let waited = opens(&[]);
    assert!(WAITED.contains(&waited), "at {waited}");
    let unheld = opens(&[("open/return_conditions/connect_scouted", "false".to_owned())]);
    assert!(unheld < SPAN_MS, "at {unheld}");
}

/// A peer's open returns as the endpoint it dials is up, with none of its delay passed. Turned red
/// by a wait that only its delay ends, which stalls here: the time stands still.
#[test]
fn a_peers_open_returns_as_its_endpoint_is_up() {
    let world = World::timed_by_looks(0);
    let (code, listener) = world.open_threaded(&[
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", format!("{:?}", [at(0)])),
    ]);
    assert_eq!(code, Z_OK);
    let (code, dialler) = world.open_threaded(&delayed(&[
        ("mode", "\"peer\"".to_owned()),
        ("connect/endpoints", format!("{:?}", [at(0)])),
    ]));
    assert_eq!(code, Z_OK);
    assert_eq!(world.streams(), (1, 1));
    world.end([dialler, listener]);
}

/// A client's open whose endpoint refuses it dials it again until its budget is spent, and is
/// refused then. Turned red by a budget that is not read, or one measured on the host's clock.
#[test]
fn a_clients_open_is_refused_once_its_budget_is_spent() {
    let world = World::timed_by_looks(LOOK_MS);
    let (code, refused) = world.open_threaded(&[
        ("mode", "\"client\"".to_owned()),
        ("connect/endpoints", format!("{:?}", [at(0)])),
        ("connect/timeout_ms", SPAN_MS.to_string()),
        (
            "connect/retry",
            "{period_init_ms:100,period_max_ms:100}".to_owned(),
        ),
    ]);
    assert_eq!(code, Z_ENETWORK);
    let returned = world.now_ms();
    assert!(WAITED.contains(&returned), "at {returned}");
    assert!(world.dials(0) >= 3, "dialled {} times", world.dials(0));
    world.end([refused]);
}

/// A peer that names nobody, and asks for one on an interface no host has, opens once
/// `scouting/delay` has passed, alone, as zenoh's does. Turned red by a peer refused for want of
/// anyone, or one whose open does not wait, or waits another span.
#[cfg(feature = "scout")]
#[test]
fn a_peer_that_scouts_and_finds_nobody_opens_after_its_delay() {
    let world = World::timed_by_looks(LOOK_MS);
    let (code, peer) = world.open_apart(&delayed(&[
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", "[]".to_owned()),
        ("scouting/multicast/enabled", "true".to_owned()),
        (
            "scouting/multicast/interface",
            "\"no-such-interface\"".to_owned(),
        ),
    ]));
    assert_eq!(code, Z_OK);
    let returned = world.now_ms();
    assert!(WAITED.contains(&returned), "at {returned}");
    world.end([peer]);
}

/// A scout surveys for its budget of the time base its config states. The host's time is the
/// model's here, and with no interface to ask by nothing but the survey's rests moves it: a survey
/// that read it would end in one rest, with the program's time hardly moved. Turned red by a scout
/// timed by the host's clock.
#[cfg(all(feature = "scout", feature = "os-host"))]
#[test]
fn a_scout_surveys_for_its_budget_of_the_time_base() {
    wz_host_sync::model::simulate(|| {
        use crate::abi::{
            z_moved_closure_hello_t, z_moved_config_t, z_owned_closure_hello_t, z_owned_config_t,
        };
        use crate::scout::{z_closure_hello, z_scout, z_scout_options_t, Z_WHATAMI_PEER};

        let world = World::timed_by_looks(LOOK_MS);
        // SAFETY: zeroed handles are the gravestones the doors overwrite, and the texts and the
        // options stand for the calls; the config and the closure are moved into the scout.
        let code = unsafe {
            let mut config: z_owned_config_t = std::mem::zeroed();
            assert_eq!(crate::config::z_config_default(&mut config), Z_OK);
            assert_eq!(
                crate::config::zc_config_insert_json5(
                    crate::config::z_config_loan_mut(&mut config),
                    c"scouting/multicast/interface".as_ptr(),
                    c"\"no-such-interface\"".as_ptr(),
                ),
                Z_OK
            );
            world.times(&mut config);
            let mut callback: z_owned_closure_hello_t = std::mem::zeroed();
            z_closure_hello(&mut callback, None, None, std::ptr::null_mut());
            z_scout(
                (&mut config as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                (&mut callback as *mut z_owned_closure_hello_t).cast::<z_moved_closure_hello_t>(),
                &z_scout_options_t {
                    timeout_ms: SPAN_MS,
                    what: Z_WHATAMI_PEER,
                },
            )
        };
        assert_eq!(code, Z_OK);
        let returned = world.now_ms();
        assert!(WAITED.contains(&returned), "at {returned}");
        world.end([]);
    });
}
