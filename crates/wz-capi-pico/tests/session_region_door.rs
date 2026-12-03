// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(feature = "object-pool-region", not(feature = "engine-tokio")))]

//! A session's arena over a region of the program's memory (`zext_config_set_session_region`),
//! reached through the exported `z_*` and `zext_*` symbols as a C program would reach them.
//!
//! What is held: an open over a region too short is refused as out of memory with what it asked
//! recorded; a region of exactly that many bytes holds the arena; a region a session holds refuses
//! a second open; the region is the program's again once the session is dropped, and opens again.
//!
//! RED reproduction: with the open reserving the build's memory whatever the config names, the
//! short region's open succeeds and the record holds nothing.

use std::ffi::CString;

use wz_capi_pico::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
use wz_capi_pico::session_region::{
    zext_config_set_session_region, zext_session_region_get_state, zext_session_region_state_t,
    ZEXT_SESSION_REGION_HEAD_BYTES,
};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move, zp_config_insert,
    Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_runtime_tokio_test_support::free_port;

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

/// Open a session listening on `endpoint` with its arena in the `len` bytes at `base`: the code
/// `z_open` answered, and the session.
unsafe fn open_over(endpoint: &CString, base: *mut u8, len: usize) -> (i8, z_owned_session_t) {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_LISTEN_KEY,
            endpoint.as_ptr()
        ),
        Z_OK
    );
    assert_eq!(
        zext_config_set_session_region(z_config_loan_mut(&mut cfg), base.cast(), len),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    let code = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    (code, session)
}

unsafe fn close(mut session: z_owned_session_t) {
    z_close(z_session_loan_mut(&mut session), std::ptr::null());
    z_session_drop(z_session_move(&mut session));
}

#[test]
fn a_sessions_arena_lies_in_the_region_its_config_names() {
    // SAFETY: every region is leaked and handed to the library through its door; every owned
    // value is made and dropped through the library's own doors, once.
    unsafe {
        let endpoint = CString::new(format!("tcp/127.0.0.1:{}", free_port())).expect("a locator");

        // Too short: refused before anything is bound, what it asked recorded.
        let short_len = ZEXT_SESSION_REGION_HEAD_BYTES + 1024;
        let short = region(short_len);
        let (code, _) = open_over(&endpoint, short, short_len);
        assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        let asked = state(short).asked_bytes;
        assert!(asked > short_len, "the open asked for more: {asked}");
        assert_eq!(state(short).held_bytes, 0);

        // One byte short of what it asked: refused alike. The region has room for twice that, for
        // the open after the session below, whose endpoint differs.
        let exact = region(2 * asked);
        let (code, _) = open_over(&endpoint, exact, asked - 1);
        assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(
            state(exact).asked_bytes,
            asked,
            "the same open asks the same"
        );

        // Exactly what it asked: the arena lies there.
        let (code, session) = open_over(&endpoint, exact, asked);
        assert_eq!(code, Z_OK);
        assert_eq!(state(exact).held_bytes, asked);

        // Held: a second open over it is refused, and the first keeps it.
        let other = CString::new(format!("tcp/127.0.0.1:{}", free_port())).expect("a locator");
        let (code, _) = open_over(&other, exact, asked);
        assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(state(exact).held_bytes, asked);

        // Dropped, the region is the program's again, and opens again.
        close(session);
        assert_eq!(state(exact).held_bytes, 0);
        let (code, session) = open_over(&other, exact, 2 * asked);
        assert_eq!(code, Z_OK);
        let again = state(exact);
        assert!(again.held_bytes > ZEXT_SESSION_REGION_HEAD_BYTES);
        assert_eq!(again.held_bytes, again.asked_bytes);
        close(session);
        assert_eq!(state(exact).held_bytes, 0);
    }
}
