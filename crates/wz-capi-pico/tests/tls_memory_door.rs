// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(feature = "tls-mbedtls")]

//! The TLS library starts on the memory a program placed for it (`zext_tls_memory_place`), reached
//! through the exported `z_*` and `zext_tls_memory_*` symbols as a C program would reach them.
//!
//! The library starts once for the process, so the whole story is one test in a process of its
//! own: memory placed, a place over it and a release of none refused, memory given back and
//! placed again before the start; the start, on the memory placed; a place and a release after it
//! refused.
//!
//! RED reproduction: with the start taking the heap's block whatever was placed, the placed
//! memory keeps its fill and the assertion on its first bytes fails.

use wz_test_panics as _;

use std::ffi::{CStr, CString};

use base64::{engine::general_purpose, Engine};
use wz_capi_pico::result::{Z_EINVAL, Z_ERR_NULL};
use wz_capi_pico::tls_memory::{
    zext_tls_memory_place, zext_tls_memory_release, zext_tls_memory_storage_size,
};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move, zp_config_insert,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, Z_OK,
};
use wz_host_test_support::{free_port, localhost_cert_key_pem};

/// The bytes a program is told to place for one link, which hold the library's start and one
/// listener's identity.
fn told() -> usize {
    let mut bytes = 0;
    // SAFETY: `bytes` is live.
    assert_eq!(unsafe { zext_tls_memory_storage_size(1, &mut bytes) }, Z_OK);
    bytes
}

fn base64_of(pem: &str) -> CString {
    CString::new(general_purpose::STANDARD.encode(pem)).unwrap()
}

unsafe fn insert(cfg: &mut z_owned_config_t, key: u8, value: &CStr) {
    assert_eq!(
        zp_config_insert(z_config_loan_mut(cfg), key, value.as_ptr()),
        Z_OK
    );
}

/// A session that listens on `tls/127.0.0.1:port`, which starts the library as it opens.
unsafe fn listen(port: u16, cert: &str, key: &str) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    let endpoint = CString::new(format!("tls/127.0.0.1:{port}")).unwrap();
    insert(&mut cfg, Z_CONFIG_LISTEN_KEY, &endpoint);
    insert(
        &mut cfg,
        Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
        &base64_of(cert),
    );
    insert(
        &mut cfg,
        Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
        &base64_of(key),
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    assert_eq!(rc, Z_OK, "the listener opens on tls/127.0.0.1:{port}");
    session
}

/// Whether the first bytes of `memory` still hold `fill`, read as a C program reads memory it
/// handed over.
unsafe fn holds(memory: *const u8, fill: u8) -> bool {
    (0..64).all(|at| std::ptr::read_volatile(memory.add(at)) == fill)
}

#[test]
fn the_library_starts_on_the_placed_memory_and_keeps_it() {
    // SAFETY: each placed block is leaked, so it outlives the library that may keep it, and the
    // test reads it only through raw pointers, as the program that placed it would.
    unsafe {
        // What is placed may start anywhere: here a byte past where the allocation does.
        let len = told();
        let refused: &'static mut [u8] = vec![0x5Au8; len + 1].leak();
        let kept: &'static mut [u8] = vec![0xA5u8; len + 1].leak();
        let (refused, kept) = (refused.as_mut_ptr().add(1), kept.as_mut_ptr().add(1));

        // Refused before anything is taken.
        assert_eq!(zext_tls_memory_place(std::ptr::null_mut(), len), Z_ERR_NULL);
        assert_eq!(zext_tls_memory_place(kept.cast(), 0), Z_EINVAL);

        // Before the start: a place and its release are a pair.
        assert_eq!(zext_tls_memory_release(), Z_EINVAL, "nothing placed");
        assert_eq!(zext_tls_memory_place(kept.cast(), len), Z_OK);
        assert_eq!(
            zext_tls_memory_place(refused.cast(), len),
            Z_EINVAL,
            "a place over placed memory"
        );
        assert_eq!(zext_tls_memory_release(), Z_OK);
        assert_eq!(zext_tls_memory_release(), Z_EINVAL, "given back once");
        assert_eq!(zext_tls_memory_place(kept.cast(), len), Z_OK);
        assert!(holds(kept, 0xA5), "CONTROL: placed memory is untouched");

        // The start: the first tls/ link, on the memory placed last.
        let (cert, key) = localhost_cert_key_pem();
        let mut listener = listen(free_port(), &cert, &key);
        assert!(
            !holds(kept, 0xA5),
            "the library started on the placed memory"
        );
        assert!(
            holds(refused, 0x5A),
            "and not on the memory a place was refused"
        );

        // After the start: the memory is the library's.
        assert_eq!(zext_tls_memory_place(refused.cast(), len), Z_EINVAL);
        assert_eq!(zext_tls_memory_release(), Z_EINVAL);

        z_close(z_session_loan_mut(&mut listener), std::ptr::null());
        z_session_drop(z_session_move(&mut listener));
        assert_eq!(
            zext_tls_memory_release(),
            Z_EINVAL,
            "kept after the session closed"
        );
    }
}
