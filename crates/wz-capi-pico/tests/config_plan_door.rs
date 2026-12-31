// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(
    feature = "config-plan",
    feature = "object-pool-region",
    feature = "app-transport",
    feature = "link-tcp",
    feature = "peer",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

//! The plan of an open (`zext_config_get_plan`), held to the open it plans, through the exported
//! symbols as a C program reaches them.
//!
//! What is held: a region of exactly the bytes a plan states holds the session and one a byte
//! short does not; a plan takes nothing (the config, its region, the locator it names and the
//! process's runtime limits are the program's after it); and the values the program holds past the
//! pools it reserved are the plan's violations, where `z_open` refuses the config.
//!
//! One test, in a process of its own, as the pools and the runtime limits are the process's. Each
//! session listens in the simulated world (`world`) over streams of the program's transport
//! (`streams`): no socket of the host is opened.

use wz_test_panics as _;

#[path = "support/program_streams.rs"]
mod streams;
#[path = "support/program_world.rs"]
mod world;

use std::ffi::CStr;
use std::sync::Arc;

use wz_capi_pico::config_plan::{
    zext_config_get_plan, zext_config_plan_t, ZEXT_CONFIG_PLAN_VIOLATIONS,
};
use wz_capi_pico::object_pool::{
    zext_object_pool_counts_t, zext_object_pool_release, zext_object_pool_reserve,
};
use wz_capi_pico::result::Z_EINVAL;
use wz_capi_pico::session_region::{
    zext_config_get_session_region_size, zext_config_set_session_region,
    zext_session_region_get_state, zext_session_region_state_t, ZEXT_SESSION_REGION_ALIGN,
};
use wz_capi_pico::{
    z_config_default, z_config_drop, z_config_loan, z_config_loan_mut, z_config_move,
    z_owned_config_t, zp_config_insert, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_session_core::caps;

use streams::Streams;
use world::World;

/// A block of a region, aligned as a region's base is.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; 16]);

/// A region of at least `bytes`, zero, leaked so that it outlives any session laid in it.
fn region(bytes: usize) -> *mut u8 {
    let blocks = vec![Block([0; 16]); bytes.div_ceil(16)].leak();
    blocks.as_mut_ptr().cast()
}

/// What a session holds of the region at `base`.
unsafe fn held(base: *const u8) -> usize {
    let mut out = zext_session_region_state_t {
        struct_size: std::mem::size_of::<zext_session_region_state_t>(),
        ..Default::default()
    };
    assert_eq!(zext_session_region_get_state(base.cast(), &mut out), Z_OK);
    out.held_bytes
}

/// A config that listens on `endpoint` of `streams`, its session over the `len` bytes at `base`
/// where that is a region.
unsafe fn listening(
    streams: &Arc<Streams>,
    endpoint: &CStr,
    base: *mut u8,
    len: usize,
) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    let loaned = z_config_loan_mut(&mut cfg);
    assert_eq!(
        zp_config_insert(loaned, Z_CONFIG_LISTEN_KEY, endpoint.as_ptr()),
        Z_OK
    );
    if !base.is_null() {
        assert_eq!(
            zext_config_set_session_region(loaned, base.cast(), len),
            Z_OK
        );
    }
    streams.carry(&mut cfg);
    cfg
}

/// The plan of `cfg`, which the library plans the same twice over.
unsafe fn planned(cfg: &z_owned_config_t) -> zext_config_plan_t {
    let mut plans = [std::mem::zeroed::<zext_config_plan_t>(); 2];
    for plan in &mut plans {
        plan.struct_size = std::mem::size_of::<zext_config_plan_t>();
        assert_eq!(zext_config_get_plan(z_config_loan(cfg), plan), Z_OK);
    }
    let [first, second] = plans;
    assert_eq!(first, second, "asked twice");
    first
}

/// The violations of `plan`, each by its id, what was stated and the most held.
fn violations(plan: &zext_config_plan_t) -> Vec<(String, usize, usize)> {
    assert!(plan.violations <= ZEXT_CONFIG_PLAN_VIOLATIONS);
    plan.violation[..plan.violations]
        .iter()
        .map(|row| {
            // SAFETY: the id is NUL-terminated within its field.
            let id = unsafe { CStr::from_ptr(row.limit.as_ptr()) };
            let id = id.to_str().expect("an id is ASCII").to_owned();
            (id, row.stated, row.bound)
        })
        .collect()
}

/// State the process's runtime limits as the build has them: `Z_OK` until a machine of the process
/// takes them, which a session is.
#[cfg(all(
    feature = "config-document",
    not(feature = "event-ring"),
    not(feature = "clock-source")
))]
unsafe fn states_the_runtime_limits() -> bool {
    wz_capi_pico::config_policy::zext_runtime_limits_apply_document(
        c"{ zext: { limits: {} } }".as_ptr(),
    ) == Z_OK
}

/// Turned red by a plan whose bytes are not the open's own (a second reckoning of them, or the
/// build's memory asked in place of the measure), by one that opens, claims or consumes what the
/// config names, and by one that lists no held value its open is refused for.
#[test]
fn a_plan_states_what_its_open_takes_and_takes_nothing() {
    // SAFETY: every region is leaked and handed to the library through its door; every owned
    // value is made and dropped or consumed through the library's own doors, once.
    unsafe {
        let streams = Streams::new();
        let endpoint = Streams::at(7447);
        let none = std::ptr::null_mut();

        // The program's pools hold fewer payload bytes than a config holds that states nothing:
        // the plan sizes the session, and names the value.
        let counts = zext_object_pool_counts_t {
            sessions: 1,
            configs: 1,
            payload_bytes: 4096,
            ..Default::default()
        };
        assert!(
            caps::HELD_PAYLOAD_BYTES > counts.payload_bytes,
            "CONTROL: the build holds more than the program reserves"
        );
        assert_eq!(zext_object_pool_reserve(&counts), Z_OK);
        let mut cfg = listening(&streams, &endpoint, none, 0);
        let short = planned(&cfg);
        let past = violations(&short);
        assert!(
            past.iter().any(|(id, stated, bound)| {
                id == "HELD_PAYLOAD_BYTES"
                    && *bound == counts.payload_bytes
                    && (counts.payload_bytes + 1..=caps::HELD_PAYLOAD_BYTES).contains(stated)
            }),
            "{past:?}"
        );
        assert!(short.session_bytes > 0);
        assert!(short.object_pool_bytes > 0);
        z_config_drop(z_config_move(&mut cfg));
        assert_eq!(zext_object_pool_release(), Z_OK);

        // The build's pools hold what the config states: nothing refuses it.
        #[cfg(all(
            feature = "config-document",
            not(feature = "event-ring"),
            not(feature = "clock-source")
        ))]
        assert!(states_the_runtime_limits(), "CONTROL: none is taken yet");
        let mut cfg = listening(&streams, &endpoint, none, 0);
        let plan = planned(&cfg);
        assert_eq!(violations(&plan), []);
        assert_eq!(
            (plan.session_bytes, plan.session_align),
            (short.session_bytes, short.session_align),
            "the pools size no session"
        );
        assert_eq!(plan.region_align, ZEXT_SESSION_REGION_ALIGN);
        let mut region_bytes = 0;
        assert_eq!(
            zext_config_get_session_region_size(z_config_loan(&cfg), &mut region_bytes),
            Z_OK
        );
        assert_eq!(region_bytes, plan.region_bytes, "one size, by either door");
        z_config_drop(z_config_move(&mut cfg));
        #[cfg(all(
            feature = "config-document",
            not(feature = "event-ring"),
            not(feature = "clock-source")
        ))]
        assert!(
            states_the_runtime_limits(),
            "a plan leaves the runtime limits to be stated"
        );

        // A region a byte short of the plan's refuses the open, and one of it holds the session,
        // on the locator the plans named and none of them bound.
        let world = World::new();
        let base = region(plan.region_bytes);
        let mut cfg = listening(&streams, &endpoint, base, plan.region_bytes - 1);
        let code = world.open(&mut cfg).err();
        assert_eq!(code, Some(Z_EINVAL));
        let mut cfg = listening(&streams, &endpoint, base, plan.region_bytes);
        assert_eq!(planned(&cfg), plan, "a region named and free");
        assert_eq!(held(base), 0, "a plan claims no region");
        let session = match world.open(&mut cfg) {
            Ok(session) => session,
            Err(code) => panic!("an open over the plan's bytes answered {code}"),
        };
        assert_eq!(held(base), plan.region_bytes);
        #[cfg(all(
            feature = "config-document",
            not(feature = "event-ring"),
            not(feature = "clock-source")
        ))]
        assert!(
            !states_the_runtime_limits(),
            "CONTROL: a session takes the runtime limits"
        );

        // A session holds the region: another open is refused it, and its plan is the same.
        let mut cfg = listening(&streams, &endpoint, base, plan.region_bytes);
        assert_eq!(planned(&cfg), plan, "a region a session holds");
        let code = world.open(&mut cfg).err();
        assert_eq!(code, Some(Z_EINVAL));
        world.close(session);
    }
}
