// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The last commit of a receive a program's stack was lent a place for, made on a thread of the
//! program's own in a build of one thread (`single-thread`), while the thread that calls the library
//! is in it: the commit gives back the memory of a session dropped before it, beside the library's
//! own takes of memory. The two threads and the locks between them are the model checker's
//! (`wz_host_sync::model`).

// The session is driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport-lend",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "single-thread",
    feature = "model"
))]

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
    zext_owned_transport_t, zext_transport_accepted, zext_transport_drop, zext_transport_loan,
    zext_transport_move, zext_transport_new, zext_transport_storage_t, zext_transport_t,
    ZEXT_LINK_OK,
};
use wz_capi_pico::receive_place::{
    zext_receive_place_t, zext_transport_receive_commit, zext_transport_receive_lend,
};
use wz_capi_pico::{
    z_close, z_config_drop, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move, zp_config_insert,
    Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_host_sync::model::{check_with, scope, Search, STUCK};

use crate::heard_publisher::config;

/// Every schedule that switches away from a thread that could go on at most once: a run opens and
/// closes two sessions, so a second switch is a search of many times the runs.
const SEARCH: Search = Search {
    preemptions: 1,
    runs: 100_000,
    stuck: STUCK,
    sampled: None,
    bounded: true,
};

/// What the program keeps of its transport's calls.
#[derive(Default)]
struct Program {
    listener: AtomicU64,
    dropped: AtomicUsize,
}

unsafe extern "C" fn on_open(
    context: *mut c_void,
    link: zext_link_t,
    _kind: zext_link_kind_t,
    _locator: *const c_char,
) -> zext_link_result_t {
    // SAFETY: the run's program, which outlives its transport.
    let program = unsafe { &*context.cast::<Program>() };
    program.listener.store(link, Ordering::SeqCst);
    ZEXT_LINK_OK
}

unsafe extern "C" fn on_send(
    _context: *mut c_void,
    _link: zext_link_t,
    _data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t {
    // SAFETY: the library's out-parameter.
    unsafe { *written = len };
    ZEXT_LINK_OK
}

unsafe extern "C" fn on_close(_context: *mut c_void, _link: zext_link_t) {}

unsafe extern "C" fn on_drop(context: *mut c_void) {
    // SAFETY: as in `on_open`.
    let program = unsafe { &*context.cast::<Program>() };
    program.dropped.fetch_add(1, Ordering::SeqCst);
}

/// A transport of `program`'s, lying in `storage`.
///
/// # Safety
/// `program` and `storage` outlive the transport.
unsafe fn over(
    program: &Program,
    storage: &mut zext_transport_storage_t,
) -> zext_owned_transport_t {
    let calls = zext_transport_t {
        struct_size: size_of::<zext_transport_t>(),
        context: std::ptr::from_ref(program).cast_mut().cast(),
        open: Some(on_open),
        send: Some(on_send),
        close: Some(on_close),
        drained: None,
        drop: Some(on_drop),
        datagram_facts: 0,
        reserved: 0,
    };
    // SAFETY: a zeroed transport is the gravestone, which the door overwrites; the calls are copied.
    unsafe {
        let mut transport: zext_owned_transport_t = std::mem::zeroed();
        assert_eq!(zext_transport_new(&mut transport, storage, &calls), Z_OK);
        transport
    }
}

/// A config that listens over `transport`.
///
/// # Safety
/// `transport` is an open transport of the program's.
unsafe fn listens(transport: &zext_owned_transport_t) -> z_owned_config_t {
    // SAFETY: a config of this frame, written by its door before it is read.
    unsafe {
        let mut config = config();
        let loaned = z_config_loan_mut(&mut config);
        let locator = c"tcp/192.0.2.1:7447";
        assert_eq!(
            zp_config_insert(loaned, Z_CONFIG_LISTEN_KEY, locator.as_ptr()),
            Z_OK
        );
        assert_eq!(
            zext_config_set_transport(loaned, zext_transport_loan(transport)),
            Z_OK
        );
        config
    }
}

/// A session of `config`.
///
/// # Safety
/// `config` is an owned config, given away here.
unsafe fn open(mut config: z_owned_config_t) -> z_owned_session_t {
    // SAFETY: the caller's config, and a session of this frame.
    unsafe {
        let mut session: z_owned_session_t = std::mem::zeroed();
        let opened = z_open(&mut session, z_config_move(&mut config), std::ptr::null());
        assert_eq!(opened, Z_OK, "the session opens");
        session
    }
}

/// Close `session` and let it go.
fn end(mut session: z_owned_session_t) {
    // SAFETY: an open session, closed and let go of once.
    unsafe {
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }
}

/// The last commit gives back a dropped session's memory and the transport, on the thread that makes
/// it, while the library's own thread takes memory and gives it back: a config made and dropped, and
/// a session's end. Wherever in those the commit falls, both sides are done and the transport went
/// once. Turned red by the memory of the process or of its sessions behind the build's own lock
/// (`process_pool`, `memory_provider`), a flag there, whose take fails while the other thread holds
/// it.
#[test]
fn a_last_commit_gives_back_beside_a_call_of_the_library() {
    let _program = crate::programs::admit();
    let runs = check_with(SEARCH, || {
        let (program, other) = (Program::default(), Program::default());
        let (mut storage, mut others) = (
            zext_transport_storage_t::new(),
            zext_transport_storage_t::new(),
        );
        // SAFETY: each slot is this run's, and the storages and the programs outlive their
        // transports.
        let (mut place, beside) = unsafe {
            let mut transport = over(&program, &mut storage);
            let lent = open(listens(&transport));
            let mut link: zext_link_t = 0;
            assert_eq!(
                zext_transport_accepted(
                    zext_transport_loan(&transport),
                    program.listener.load(Ordering::SeqCst),
                    c"tcp/192.0.2.2:41000".as_ptr(),
                    &mut link,
                ),
                Z_OK
            );
            let mut place: zext_receive_place_t = std::mem::zeroed();
            place.struct_size = size_of::<zext_receive_place_t>();
            assert_eq!(
                zext_transport_receive_lend(zext_transport_loan(&transport), link, &mut place),
                Z_OK
            );
            zext_transport_drop(zext_transport_move(&mut transport));
            end(lent);
            let mut transport = over(&other, &mut others);
            let beside = open(listens(&transport));
            zext_transport_drop(zext_transport_move(&mut transport));
            (place, beside)
        };
        assert_eq!(
            program.dropped.load(Ordering::SeqCst),
            0,
            "CONTROL: the loan is out"
        );
        /// The place, for the thread of the program's that commits it.
        struct Handed(zext_receive_place_t);
        // SAFETY: the loan's own words, which the thread that holds the place alone reads.
        unsafe impl Send for Handed {}
        place.struct_size = size_of::<zext_receive_place_t>();
        let handed = Handed(place);
        scope(|threads| {
            threads.spawn(move || {
                let mut handed = handed;
                // SAFETY: a place lent and not committed, given back with nothing received.
                let code = unsafe { zext_transport_receive_commit(&mut handed.0, 0) };
                assert_eq!(code, Z_OK);
            });
            // SAFETY: a config of this frame, dropped once.
            unsafe {
                let mut made = config();
                z_config_drop(z_config_move(&mut made));
            }
            end(beside);
        });
        assert_eq!(
            program.dropped.load(Ordering::SeqCst),
            1,
            "the transport went with the last commit"
        );
        assert_eq!(
            other.dropped.load(Ordering::SeqCst),
            1,
            "and the other's with its session"
        );
    });
    assert!(
        runs > 1,
        "CONTROL: the commit falls in more places than one"
    );
}
