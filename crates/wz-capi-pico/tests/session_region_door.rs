// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(
    feature = "object-pool-region",
    feature = "app-transport",
    feature = "link-tcp",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

//! A session's arena over a region of the program's memory (`zext_config_set_session_region`),
//! reached through the exported `z_*` and `zext_*` symbols as a C program would reach them.
//!
//! What is held: an open over a region too short is refused as out of memory with what it asked
//! recorded; a region of exactly that many bytes holds the arena; a region a session holds refuses
//! a second open; the region is the program's again once the session is dropped, and opens again.
//!
//! RED reproduction: with the open reserving the build's memory whatever the config names, the
//! short region's open succeeds and the record holds nothing.
//!
//! Each session listens in the simulated world (`world`) over streams of the program's transport
//! (`streams`), at a locator of its own: the arena is the subject, and no socket of the host is
//! opened.

#[path = "support/program_streams.rs"]
mod streams;
#[path = "support/program_world.rs"]
mod world;

use std::ffi::CStr;
use std::sync::Arc;

use wz_capi_pico::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
use wz_capi_pico::session_region::{
    zext_config_set_session_region, zext_session_region_get_state, zext_session_region_state_t,
    ZEXT_SESSION_REGION_HEAD_BYTES,
};
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_owned_config_t, ZResult, Z_CONFIG_LISTEN_KEY, Z_OK,
};

use streams::Streams;
use world::{Node, World};

/// A block of a region, aligned as a region's base is.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; 16]);

/// A region of at least `bytes`, zero, leaked so that it outlives any arena laid in it.
fn region(bytes: usize) -> *mut u8 {
    let blocks = vec![Block([0; 16]); bytes.div_ceil(16)].leak();
    blocks.as_mut_ptr().cast()
}

fn state(base: *const u8) -> zext_session_region_state_t {
    let mut out = zext_session_region_state_t {
        struct_size: std::mem::size_of::<zext_session_region_state_t>(),
        ..Default::default()
    };
    // SAFETY: `base` is a region a config was handed, `out` a live struct.
    assert_eq!(
        unsafe { zext_session_region_get_state(base.cast(), &mut out) },
        Z_OK
    );
    out
}

/// Open a session of `world` listening on `endpoint` of `streams` with its arena in the `len`
/// bytes at `base`: the session, or the code `z_open` answered.
unsafe fn open_over(
    world: &World,
    streams: &Arc<Streams>,
    endpoint: &CStr,
    base: *mut u8,
    len: usize,
) -> Result<Node, ZResult> {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zext_config_set_session_region(z_config_loan_mut(&mut cfg), base.cast(), len),
        Z_OK
    );
    streams.carry(&mut cfg);
    streams.open_with(world, &mut cfg, &[(Z_CONFIG_LISTEN_KEY, endpoint)])
}

/// The code an open that was to be refused answered.
fn refusal(opened: Result<Node, ZResult>) -> ZResult {
    match opened {
        Ok(_) => panic!("the open was to be refused"),
        Err(code) => code,
    }
}

#[test]
fn a_sessions_arena_lies_in_the_region_its_config_names() {
    // SAFETY: every region is leaked and handed to the library through its door; every owned
    // value is made and dropped through the library's own doors, once.
    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let endpoint = Streams::at(7447);

        // Too short: refused before anything is bound, what it asked recorded.
        let short_len = ZEXT_SESSION_REGION_HEAD_BYTES + 1024;
        let short = region(short_len);
        let code = refusal(open_over(&world, &streams, &endpoint, short, short_len));
        assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        let asked = state(short).asked_bytes;
        assert!(asked > short_len, "the open asked for more: {asked}");
        assert_eq!(state(short).held_bytes, 0);

        // One byte short of what it asked: refused alike. The region has room for twice that, for
        // the open after the session below, whose endpoint differs.
        let exact = region(2 * asked);
        let code = refusal(open_over(&world, &streams, &endpoint, exact, asked - 1));
        assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(
            state(exact).asked_bytes,
            asked,
            "the same open asks the same"
        );

        // Exactly what it asked: the arena lies there.
        let session = open_over(&world, &streams, &endpoint, exact, asked)
            .expect("an open over exactly what it asked");
        assert_eq!(state(exact).held_bytes, asked);

        // Held: a second open over it is refused, and the first keeps it.
        let other = Streams::at(7448);
        let code = refusal(open_over(&world, &streams, &other, exact, asked));
        assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(state(exact).held_bytes, asked);

        // Dropped, the region is the program's again, and opens again.
        world.close(session);
        assert_eq!(state(exact).held_bytes, 0);
        let session =
            open_over(&world, &streams, &other, exact, 2 * asked).expect("the region opens again");
        let again = state(exact);
        assert!(again.held_bytes > ZEXT_SESSION_REGION_HEAD_BYTES);
        assert_eq!(again.held_bytes, again.asked_bytes);
        world.close(session);
        assert_eq!(state(exact).held_bytes, 0);
    }
}
