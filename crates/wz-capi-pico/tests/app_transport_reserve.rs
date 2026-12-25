// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What sessions that listen over the program's transport reserve of the host at their open, at
//! the build's limits: the rows of their links' table and the queue of the first link, and none of a
//! further link. Each of those is given its queue once it takes its row, so the address space and,
//! on Windows, the commit charge an open takes do not grow with the faces and handshakes the limits
//! admit.
//!
//! [`SESSIONS`] sessions are opened at once, each listening on one endpoint the program answers
//! up; were each to reserve every admitted link's queues, together they would take more address
//! space than a 32-bit process has, and their opens would be refused for want of memory. On Linux
//! the address space the opens added is read from `/proc/self/status` (`VmSize`) and held to
//! `OPENS_ADD_AT_MOST`, with the allocator held to one arena (`one_allocator_arena`). A build of a
//! sanitizer (`wz_sanitized`, `build.rs`) opens the sessions and reads nothing: the allocator is the
//! sanitizer's, which reserves addresses of its own and takes no count of arenas. The form this
//! measures is the one whose tables are laid out at the open (the release's); a build whose tables
//! take their memory on use reserves no arena and passes as well. A test binary of its own, of one
//! test, so no other test maps memory while it reads.

#![cfg(all(feature = "app-transport", feature = "peer"))]

use std::ffi::{c_char, c_void, CStr};

use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
    zext_owned_transport_t, zext_transport_drop, zext_transport_loan, zext_transport_move,
    zext_transport_new, zext_transport_storage_t, zext_transport_t, ZEXT_LINK_CLOSED, ZEXT_LINK_OK,
    ZEXT_LINK_STREAM_LISTEN,
};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move, zp_config_insert,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};

/// The endpoint each session listens on. Synthetic: the program opens no socket for it.
const LISTEN: &CStr = c"tcp/192.0.2.100:7447";

/// The sessions opened at once. At the build's limits one listener that reserved every admitted
/// link's queues took about 577 MB of them alone, so eight took more than the 4 GiB a 32-bit
/// process addresses.
const SESSIONS: usize = 8;

/// The most address space the opens of [`SESSIONS`] listeners may add on Linux: each arena's
/// other tables and the stacks of the threads the opens start, with room to spare, and under one
/// listener's queues at the build's limits.
#[cfg(all(target_os = "linux", not(wz_sanitized)))]
const OPENS_ADD_AT_MOST: u64 = 512 << 20;

/// The program's `open`: a listener is up at once; nothing else is asked of it here.
unsafe extern "C" fn on_open(
    _context: *mut c_void,
    _link: zext_link_t,
    kind: zext_link_kind_t,
    _locator: *const c_char,
) -> zext_link_result_t {
    if kind == ZEXT_LINK_STREAM_LISTEN {
        ZEXT_LINK_OK
    } else {
        ZEXT_LINK_CLOSED
    }
}

/// The program's `send`: no link is accepted, so nothing is sent; a call would find none.
unsafe extern "C" fn on_send(
    _context: *mut c_void,
    _link: zext_link_t,
    _data: *const u8,
    _len: usize,
    _written: *mut usize,
) -> zext_link_result_t {
    ZEXT_LINK_CLOSED
}

unsafe extern "C" fn on_close(_context: *mut c_void, _link: zext_link_t) {}

unsafe extern "C" fn on_drained(_context: *mut c_void, _link: zext_link_t) {}

unsafe extern "C" fn on_drop(_context: *mut c_void) {}

/// Hold the C library's allocator to the arena it starts with. glibc gives a thread an arena of its
/// own, 64 MiB of addresses, while the process has fewer than its count of processors allows, so
/// the address space the opens add would otherwise be the host's processors' as much as the
/// library's. musl has no such arena.
#[cfg(all(target_os = "linux", not(wz_sanitized)))]
fn one_allocator_arena() {
    #[cfg(target_env = "gnu")]
    // SAFETY: called before the test opens a session or starts a thread; it changes how many
    // arenas the allocator makes and no block given out.
    let taken = unsafe { libc::mallopt(libc::M_ARENA_MAX, 1) };
    #[cfg(target_env = "gnu")]
    assert_eq!(taken, 1, "the allocator takes the count of its arenas");
}

/// The bytes of the process's address space now, `VmSize` of `/proc/self/status`.
#[cfg(all(target_os = "linux", not(wz_sanitized)))]
fn address_space() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").expect("the process's status");
    let kib = status
        .lines()
        .find_map(|line| line.strip_prefix("VmSize:"))
        .and_then(|value| value.trim().strip_suffix("kB"))
        .and_then(|kib| kib.trim().parse::<u64>().ok())
        .expect("a VmSize line in kB");
    kib << 10
}

/// A config of a peer listening on [`LISTEN`] over `transport`.
unsafe fn listening_over(transport: *mut zext_owned_transport_t) -> z_owned_config_t {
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
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_LISTEN_KEY,
            LISTEN.as_ptr()
        ),
        Z_OK
    );
    assert_eq!(
        zext_config_set_transport(z_config_loan_mut(&mut cfg), zext_transport_loan(transport)),
        Z_OK
    );
    cfg
}

/// Listeners at the build's limits over the program's transport all open, and on Linux their
/// opens add less address space than one listener's queues of every admitted link would. Turned
/// red by an open that reserves a queue for each link the limits admit
/// (`wz_capi_coop::arena::ArenaPlan::reserved_over` taking the queues on a host's pages).
#[test]
fn listeners_over_the_programs_transport_reserve_no_queue_of_a_link_not_given() {
    let calls = zext_transport_t {
        struct_size: core::mem::size_of::<zext_transport_t>(),
        context: std::ptr::null_mut(),
        open: Some(on_open),
        send: Some(on_send),
        close: Some(on_close),
        drained: Some(on_drained),
        drop: Some(on_drop),
        datagram_facts: 0,
        reserved: 0,
    };
    unsafe {
        let mut transport: zext_owned_transport_t = std::mem::zeroed();
        assert_eq!(
            zext_transport_new(
                &mut transport,
                Box::leak(Box::new(zext_transport_storage_t::new())),
                &calls
            ),
            Z_OK
        );
        #[cfg(all(target_os = "linux", not(wz_sanitized)))]
        one_allocator_arena();
        #[cfg(all(target_os = "linux", not(wz_sanitized)))]
        let before = address_space();
        let mut sessions: Vec<z_owned_session_t> = Vec::with_capacity(SESSIONS);
        for at in 0..SESSIONS {
            let mut session: z_owned_session_t = std::mem::zeroed();
            let mut cfg = listening_over(&mut transport);
            assert_eq!(
                z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
                Z_OK,
                "listener {at} of {SESSIONS} opens"
            );
            sessions.push(session);
        }
        #[cfg(all(target_os = "linux", not(wz_sanitized)))]
        {
            let added = address_space().saturating_sub(before);
            assert!(
                added <= OPENS_ADD_AT_MOST,
                "{SESSIONS} listeners added {added} bytes of address space, more than \
                 {OPENS_ADD_AT_MOST}"
            );
        }
        for mut session in sessions {
            assert_eq!(
                z_close(z_session_loan_mut(&mut session), std::ptr::null()),
                Z_OK
            );
            z_session_drop(z_session_move(&mut session));
        }
        zext_transport_drop(zext_transport_move(&mut transport));
    }
}
