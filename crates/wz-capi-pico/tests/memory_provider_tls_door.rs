// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory a program provides for the TLS library's arena (`zext_memory_provide`), reached
//! through the exported `z_*` and `zext_*` symbols as a C program would reach them.
//!
//! The library starts once for the process, so the whole story is one test in a process of its
//! own: memory provided, taken back and provided again before the start; the start, on what was
//! provided last; nothing provided after it.

#![cfg(all(feature = "memory-provider", feature = "tls-mbedtls"))]

use wz_test_panics as _;

use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicUsize, Ordering};

use base64::{engine::general_purpose, Engine};
use wz_capi_pico::memory_provider::{
    zext_memory_provide, zext_memory_t, ZEXT_MEMORY_ALIGN, ZEXT_MEMORY_TLS,
};
use wz_capi_pico::result::Z_EINVAL;
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move, zp_config_insert,
    ZResult, Z_CONFIG_LISTEN_KEY, Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, Z_OK,
};
use wz_host_test_support::{free_port, localhost_cert_key_pem};

/// What a start asks of a program's functions, as the header states it.
const ASKED: usize = 4 << 20;

/// A piece of memory on a block's alignment.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; 16]);

const _: () = assert!(std::mem::align_of::<Block>() == ZEXT_MEMORY_ALIGN);

/// At least `bytes` bytes, leaked so that they outlive the library that may keep them.
fn memory(bytes: usize) -> *mut u8 {
    vec![Block([0; 16]); bytes.div_ceil(16)]
        .leak()
        .as_mut_ptr()
        .cast()
}

/// The blocks a program's functions gave.
struct Given {
    blocks: AtomicUsize,
    bytes: AtomicUsize,
}

unsafe extern "C" fn reserve(bytes: usize, align: usize, context: *mut c_void) -> *mut c_void {
    assert!(align <= ZEXT_MEMORY_ALIGN);
    // SAFETY: the context is the test's, live for its process.
    let given = unsafe { &*context.cast::<Given>() };
    given.blocks.fetch_add(1, Ordering::SeqCst);
    given.bytes.store(bytes, Ordering::SeqCst);
    memory(bytes).cast()
}

const NOTHING: zext_memory_t = zext_memory_t {
    struct_size: std::mem::size_of::<zext_memory_t>(),
    base: std::ptr::null_mut(),
    len: 0,
    reserve: None,
    release: None,
    context: std::ptr::null_mut(),
};

fn provide(memory: Option<&zext_memory_t>) -> ZResult {
    let memory = memory.map_or(std::ptr::null(), std::ptr::from_ref);
    // SAFETY: the struct is null or live, and the memory it states is leaked.
    unsafe { zext_memory_provide(ZEXT_MEMORY_TLS, memory) }
}

unsafe fn insert(config: &mut z_owned_config_t, key: u8, value: &CStr) {
    assert_eq!(
        zp_config_insert(z_config_loan_mut(config), key, value.as_ptr()),
        Z_OK
    );
}

/// A session that listens on a `tls/` endpoint, which starts the library as it opens, opened and
/// closed.
unsafe fn listen() {
    let (cert, key) = localhost_cert_key_pem();
    let base64 = |pem: String| CString::new(general_purpose::STANDARD.encode(pem)).unwrap();
    let endpoint = CString::new(format!("tls/127.0.0.1:{}", free_port())).unwrap();
    let mut config: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut config), Z_OK);
    insert(&mut config, Z_CONFIG_LISTEN_KEY, &endpoint);
    insert(
        &mut config,
        Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
        &base64(cert),
    );
    insert(
        &mut config,
        Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
        &base64(key),
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    let opened = z_open(&mut session, z_config_move(&mut config), std::ptr::null());
    assert_eq!(opened, Z_OK, "the listener opens");
    z_close(z_session_loan_mut(&mut session), std::ptr::null());
    z_session_drop(z_session_move(&mut session));
}

/// What was provided last before the start is what the library starts on, asked of the program
/// once and kept by the library, and nothing is provided after. Turned red by a start on the
/// heap's block, or by a provide that takes the memory away from a started library.
#[test]
fn the_library_starts_on_the_memory_a_program_provides() {
    let given: &'static Given = Box::leak(Box::new(Given {
        blocks: AtomicUsize::new(0),
        bytes: AtomicUsize::new(0),
    }));
    let asked = zext_memory_t {
        reserve: Some(reserve),
        context: std::ptr::from_ref(given).cast_mut().cast(),
        ..NOTHING
    };
    let lent = zext_memory_t {
        base: memory(ASKED).cast(),
        len: ASKED,
        ..NOTHING
    };
    assert_eq!(provide(Some(&lent)), Z_OK);
    assert_eq!(provide(None), Z_OK);
    assert_eq!(provide(Some(&asked)), Z_OK);
    assert_eq!(given.blocks.load(Ordering::SeqCst), 0, "not started");
    // SAFETY: the listener's values are live in the call, and its objects its own.
    unsafe { listen() };
    assert_eq!(
        given.blocks.load(Ordering::SeqCst),
        1,
        "the library's start"
    );
    assert_eq!(given.bytes.load(Ordering::SeqCst), ASKED);
    assert_eq!(provide(Some(&lent)), Z_EINVAL);
    assert_eq!(provide(None), Z_EINVAL);
    assert_eq!(given.blocks.load(Ordering::SeqCst), 1, "asked once");
}
