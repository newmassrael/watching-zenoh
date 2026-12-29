// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The object pools of a build whose config cannot state the values a program holds apart from any
//! session (no `config-limits`): an open asks the build's held values, and pools a program reserved
//! below them refuse it as out of memory. A config that states the limits key, which no open of
//! such a build reads, is refused for the key.
//!
//! A process of its own, as the pools are the process's. `object_pool_doors` holds the same
//! reservation where the key is read and an open that states the reserved counts is admitted.
//!
//! The open is a session of a simulated world (`world`) over streams of the program's transport
//! (`streams`): the pools are the subject, and no socket of the host is opened.

#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "object-pool",
    feature = "peer",
    not(feature = "config-limits"),
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use wz_test_panics as _;

#[path = "support/program_streams.rs"]
mod streams;
#[path = "support/program_world.rs"]
mod world;

use std::ffi::CString;

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::object_pool::{
    zext_object_pool_class_t, zext_object_pool_counts_t, zext_object_pool_get_class,
    zext_object_pool_get_kind, zext_object_pool_kind_t, zext_object_pool_release,
    zext_object_pool_reserve, ZEXT_OBJECT_POOL_CLASSES, ZEXT_OBJECT_POOL_KIND_PAYLOAD,
};
use wz_capi_pico::result::{ZEXT_ERR_UNSUPPORTED, Z_ERR_SYSTEM_OUT_OF_MEMORY};
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_owned_config_t, zp_config_insert, Z_CONFIG_LISTEN_KEY,
    Z_OK,
};

use streams::Streams;
use world::World;

/// Every pool as `zext_object_pool_get_class` reports it.
fn classes() -> Vec<zext_object_pool_class_t> {
    (0..ZEXT_OBJECT_POOL_CLASSES)
        .map(|class| {
            let mut out = zext_object_pool_class_t::default();
            // SAFETY: `out` is a live struct.
            assert_eq!(unsafe { zext_object_pool_get_class(class, &mut out) }, Z_OK);
            out
        })
        .collect()
}

fn slots() -> usize {
    classes().iter().map(|class| class.slots).sum()
}

/// The bytes reserved for the payload arena, which no size class reports.
fn arena_bytes() -> usize {
    let mut out = zext_object_pool_kind_t::default();
    // SAFETY: `out` is a live struct.
    let code = unsafe { zext_object_pool_get_kind(ZEXT_OBJECT_POOL_KIND_PAYLOAD, &mut out) };
    assert_eq!(code, Z_OK);
    out.slots
}

fn in_use() -> usize {
    classes().iter().map(|class| class.in_use).sum()
}

fn refused() -> usize {
    classes().iter().map(|class| class.refused).sum()
}

/// An open over pools reserved with a payload arena of 4,096 bytes is refused before it dials as out
/// of memory: it asks what a build whose memory is taken whole holds, which is more. The refusal is
/// counted, the config is consumed, nothing is taken, and the pools are given up after. One whose
/// config states the held values the reservation holds through the limits key is refused for the
/// key, before the pools are asked. Turned red by a build without the key that opens past it, by an
/// open that asks nothing when its config states none, or by a refusal that takes a slot or goes
/// uncounted.
#[test]
fn an_open_that_cannot_state_its_held_values_is_refused_below_the_builds() {
    let counts = zext_object_pool_counts_t {
        sessions: 1,
        publishers: 1,
        subscribers: 1,
        queryables: 1,
        liveliness_tokens: 1,
        liveliness_subscribers: 1,
        bytes: 2,
        configs: 1,
        payload_bytes: 4096,
        queriers: 1,
        keyexprs: 1,
        ..Default::default()
    };
    assert!(
        wz_session_core::caps::HELD_PAYLOAD_BYTES > counts.payload_bytes,
        "CONTROL: the build holds more payload bytes than the program reserves"
    );
    // SAFETY: every owned value below is made and dropped through the library's own doors, once.
    unsafe {
        assert_eq!(zext_object_pool_reserve(&counts), Z_OK);
        assert_eq!(
            arena_bytes(),
            counts.payload_bytes,
            "the program's pools are reserved"
        );
        let world = World::new();
        let streams = Streams::new();
        let listening = || {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            streams.carry(&mut cfg);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    Z_CONFIG_LISTEN_KEY,
                    Streams::LOCATOR.as_ptr()
                ),
                Z_OK
            );
            cfg
        };
        let mut cfg = listening();
        let stated = CString::new(format!("HELD_PAYLOAD_BYTES={}", counts.payload_bytes))
            .expect("a statement");
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                ZEXT_CONFIG_LIMITS_KEY,
                stated.as_ptr()
            ),
            Z_OK,
            "the insert records it"
        );
        assert_eq!(world.open(&mut cfg).err(), Some(ZEXT_ERR_UNSUPPORTED));
        assert_eq!((in_use(), refused()), (0, 0), "the pools were not asked");
        let mut cfg = listening();
        assert_eq!(world.open(&mut cfg).err(), Some(Z_ERR_SYSTEM_OUT_OF_MEMORY));
        assert_eq!((in_use(), refused()), (0, 1), "counted, and nothing taken");
        drop(streams);
        drop(world);
        assert_eq!(zext_object_pool_release(), Z_OK);
        assert_eq!((slots(), arena_bytes()), (0, 0));
    }
}
