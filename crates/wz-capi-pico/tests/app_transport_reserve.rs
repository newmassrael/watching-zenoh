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
//! up, and on Linux as many again that listen on the host's sockets, which have no queue of the
//! library's. The rest of a session's block is the same in both, however large the build's limits
//! make it, so what the first add of address space (`VmSize` of `/proc/self/status`) past what the
//! second add is the program's links' alone, and it is held to `OVER_A_HOST_LISTENER` a session. No
//! session starts a task, the allocator is held to one arena that gives back what it is given
//! (`plain_allocator`), and both kinds are opened and closed once before either is read, so
//! neither reading holds a thread's stack or what the process sets up once. A build of a sanitizer
//! (`wz_sanitized`, `build.rs`) and one without the host's TCP listener open the sessions of the
//! program's transport and read nothing: a sanitizer's allocator reserves addresses of its own. A
//! test binary of its own, of one test, so no other test maps memory while it reads.

#![cfg(all(feature = "app-transport", feature = "peer"))]

use wz_test_panics as _;

use std::ffi::{c_char, c_void, CStr};

use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
    zext_owned_transport_t, zext_transport_drop, zext_transport_loan, zext_transport_move,
    zext_transport_new_in, zext_transport_storage_size, zext_transport_t, ZEXT_LINK_CLOSED,
    ZEXT_LINK_OK, ZEXT_LINK_STREAM_LISTEN,
};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_open_options_default,
    z_open_options_t, z_owned_config_t, z_owned_session_t, z_session_drop, z_session_loan_mut,
    z_session_move, zp_config_insert, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::program_storage::ProgramStorage;
#[cfg(all(target_os = "linux", not(wz_sanitized), feature = "link-tcp"))]
use {std::ffi::CString, wz_host_test_support::kept_port::KeptPort, wz_session_core::caps};

/// The endpoint each session listens on over the program's transport. Synthetic: the program opens
/// no socket for it.
const LISTEN: &CStr = c"tcp/192.0.2.100:7447";

/// The sessions opened at once.
const SESSIONS: usize = 8;

/// The most address space a listener over the program's transport may add past what one on the
/// host's sockets adds: its first link's queue, two pages for the links' rows and what lies unused
/// beside them, and half of the queues of the further links the limits admit, which an open that
/// reserves them goes past.
#[cfg(all(target_os = "linux", not(wz_sanitized), feature = "link-tcp"))]
const OVER_A_HOST_LISTENER: u64 = {
    let further = caps::MAX_FACES + caps::MAX_ACCEPT_PENDING - 1;
    (caps::APP_LINK_QUEUE_BYTES + 2 * 4096 + further * caps::APP_LINK_QUEUE_BYTES / 2) as u64
};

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

/// Hold the C library's allocator to the arena it starts with, and to giving each block's pages
/// back as it is freed. glibc gives a thread an arena of its own, 64 MiB of addresses, while the
/// process has fewer than its count of processors allows, and keeps freed addresses at the end of
/// one, so the address space the opens add would otherwise be the allocator's as much as the
/// library's. musl does neither.
#[cfg(all(target_os = "linux", not(wz_sanitized), feature = "link-tcp"))]
fn plain_allocator() {
    #[cfg(target_env = "gnu")]
    for (parameter, value) in [
        (libc::M_ARENA_MAX, 1),
        (libc::M_TOP_PAD, 0),
        (libc::M_TRIM_THRESHOLD, 0),
    ] {
        // SAFETY: called before the test opens a session or starts a thread; it changes how the
        // allocator takes memory and no block given out.
        let taken = unsafe { libc::mallopt(parameter, value) };
        assert_eq!(taken, 1, "the allocator takes the parameter {parameter}");
    }
}

/// The bytes of the process's address space now, `VmSize` of `/proc/self/status`.
#[cfg(all(target_os = "linux", not(wz_sanitized), feature = "link-tcp"))]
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

/// A config of a peer listening on `endpoint`.
unsafe fn listening_on(endpoint: &CStr) -> z_owned_config_t {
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
            endpoint.as_ptr()
        ),
        Z_OK
    );
    cfg
}

/// A config of a peer listening on [`LISTEN`] over `transport`.
unsafe fn listening_over(transport: *mut zext_owned_transport_t) -> z_owned_config_t {
    let mut cfg = listening_on(LISTEN);
    assert_eq!(
        zext_config_set_transport(z_config_loan_mut(&mut cfg), zext_transport_loan(transport)),
        Z_OK
    );
    cfg
}

/// Opens [`SESSIONS`] sessions, each of the config `config` makes for its number and none with a
/// task of its own, reads `read` while all are open, and closes them.
unsafe fn with_listeners<T>(
    mut config: impl FnMut(usize) -> z_owned_config_t,
    read: impl FnOnce() -> T,
) -> T {
    let mut sessions: Vec<z_owned_session_t> = Vec::with_capacity(SESSIONS);
    for at in 0..SESSIONS {
        let mut session: z_owned_session_t = std::mem::zeroed();
        let mut cfg = config(at);
        let mut options: z_open_options_t = std::mem::zeroed();
        z_open_options_default(&mut options);
        #[cfg(feature = "multi-thread")]
        {
            options.auto_start_read_task = false;
        }
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), &options),
            Z_OK,
            "listener {at} of {SESSIONS} opens"
        );
        sessions.push(session);
    }
    let read = read();
    for mut session in sessions {
        assert_eq!(
            z_close(z_session_loan_mut(&mut session), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut session));
    }
    read
}

/// The address space [`SESSIONS`] listeners of `config` add while they are open.
#[cfg(all(target_os = "linux", not(wz_sanitized), feature = "link-tcp"))]
unsafe fn added_by(config: impl FnMut(usize) -> z_owned_config_t) -> u64 {
    let before = address_space();
    with_listeners(config, address_space).saturating_sub(before)
}

/// Listeners at the build's limits over the program's transport all open, and on Linux their
/// opens add no more address space past what listeners on the host's sockets add than the queue of
/// each one's first link and a part of the further links'. Turned red by an open that reserves a
/// queue for each link the limits admit (`wz_capi_coop::arena::ArenaPlan::reserved_over` taking
/// the queues on a host's pages).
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
        reserved: [0; core::mem::size_of::<usize>() - 4],
    };
    unsafe {
        let mut transport: zext_owned_transport_t = std::mem::zeroed();
        let storage = ProgramStorage::leaked(zext_transport_storage_size);
        assert_eq!(
            zext_transport_new_in(&mut transport, storage.at(), storage.bytes(), &calls),
            Z_OK
        );
        #[cfg(all(target_os = "linux", not(wz_sanitized), feature = "link-tcp"))]
        {
            plain_allocator();
            let ports: [KeptPort; SESSIONS] = std::array::from_fn(|_| KeptPort::take());
            let endpoints = ports.each_ref().map(|port| {
                CString::new(format!("tcp/127.0.0.1:{}", port.port())).expect("a locator")
            });
            with_listeners(|_| listening_over(&mut transport), || ());
            with_listeners(|at| listening_on(&endpoints[at]), || ());
            let host = added_by(|at| listening_on(&endpoints[at]));
            let program = added_by(|_| listening_over(&mut transport));
            eprintln!("{SESSIONS} listeners added {program} bytes, on the host's sockets {host}");
            let over = program.saturating_sub(host);
            let most = SESSIONS as u64 * OVER_A_HOST_LISTENER;
            assert!(
                over <= most,
                "{SESSIONS} listeners over the program's transport added {over} bytes of address \
                 space past the {host} of as many on the host's sockets, more than {most}"
            );
        }
        #[cfg(not(all(target_os = "linux", not(wz_sanitized), feature = "link-tcp")))]
        with_listeners(|_| listening_over(&mut transport), || ());
        zext_transport_drop(zext_transport_move(&mut transport));
    }
}
