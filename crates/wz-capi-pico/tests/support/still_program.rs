// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A program whose transport opens every listener asked of it, takes every send and carries none,
//! for the files that read what a session leaves with the transport it listened over.
#![allow(dead_code)]

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
    zext_owned_transport_t, zext_transport_accepted, zext_transport_loan, zext_transport_new_in,
    zext_transport_t, ZEXT_LINK_OK,
};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_open_options_default,
    z_open_options_t, z_owned_config_t, z_owned_session_t, z_session_drop, z_session_loan_mut,
    z_session_move, zp_config_insert, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::program_storage::ProgramStorage;

/// zenoh-pico's `Z_CONFIG_MULTICAST_SCOUTING_KEY`
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_MULTICAST_SCOUTING_KEY 0x45`).
const MULTICAST_SCOUTING_KEY: u8 = 0x45;

/// What the program keeps of its transport's calls.
#[derive(Default)]
pub(crate) struct Program {
    /// The listeners opened, in order.
    listeners: Mutex<Vec<zext_link_t>>,
    dropped: AtomicUsize,
}

impl Program {
    /// How many times the transport's `drop` ran.
    pub(crate) fn dropped(&self) -> usize {
        self.dropped.load(Ordering::SeqCst)
    }

    /// Hand `transport` a stream accepted on the listener opened `nth` over it.
    ///
    /// # Safety
    /// `transport` is an open transport of this program's.
    pub(crate) unsafe fn accept(
        &self,
        transport: &zext_owned_transport_t,
        nth: usize,
    ) -> zext_link_t {
        let listeners = self
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let listener = listeners[nth];
        drop(listeners);
        let mut link: zext_link_t = 0;
        // SAFETY: the caller's transport, and a link of this frame.
        let accepted = unsafe {
            zext_transport_accepted(
                zext_transport_loan(transport),
                listener,
                c"tcp/192.0.2.2:41000".as_ptr(),
                &mut link,
            )
        };
        assert_eq!(accepted, Z_OK, "a listener takes a stream");
        link
    }
}

unsafe extern "C" fn on_open(
    context: *mut c_void,
    link: zext_link_t,
    _kind: zext_link_kind_t,
    _locator: *const c_char,
) -> zext_link_result_t {
    // SAFETY: the test's program, which outlives its transport.
    let program = unsafe { &*context.cast::<Program>() };
    let mut listeners = program
        .listeners
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    listeners.push(link);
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
pub(crate) unsafe fn over(program: &Program, storage: &ProgramStorage) -> zext_owned_transport_t {
    let calls = zext_transport_t {
        struct_size: size_of::<zext_transport_t>(),
        context: std::ptr::from_ref(program).cast_mut().cast(),
        open: Some(on_open),
        send: Some(on_send),
        close: Some(on_close),
        drained: None,
        drop: Some(on_drop),
        datagram_facts: 0,
        reserved: [0; core::mem::size_of::<usize>() - 4],
    };
    // SAFETY: a zeroed transport is the gravestone, which the door overwrites; the calls are copied.
    unsafe {
        let mut transport: zext_owned_transport_t = std::mem::zeroed();
        let made = zext_transport_new_in(&mut transport, storage.at(), storage.bytes(), &calls);
        assert_eq!(made, Z_OK);
        transport
    }
}

/// A config of a peer that scouts for nobody.
pub(crate) fn config() -> z_owned_config_t {
    // SAFETY: a config of this frame, written by its door before it is read.
    unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        let loaned = z_config_loan_mut(&mut config);
        for (key, value) in [
            (Z_CONFIG_MODE_KEY, c"peer"),
            (MULTICAST_SCOUTING_KEY, c"false"),
        ] {
            assert_eq!(zp_config_insert(loaned, key, value.as_ptr()), Z_OK);
        }
        config
    }
}

/// A session that listens on `locator` over `transport`, which its caller steps: no read task of the
/// library's runs beside it.
///
/// # Safety
/// `transport` is an open transport of the program's.
pub(crate) unsafe fn listening(
    transport: &zext_owned_transport_t,
    locator: &CStr,
) -> z_owned_session_t {
    let mut config = config();
    // SAFETY: the config above, given to the open, and a session of this frame.
    unsafe {
        let loaned = z_config_loan_mut(&mut config);
        assert_eq!(
            zp_config_insert(loaned, Z_CONFIG_LISTEN_KEY, locator.as_ptr()),
            Z_OK
        );
        assert_eq!(
            zext_config_set_transport(loaned, zext_transport_loan(transport)),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        let mut options: z_open_options_t = std::mem::zeroed();
        z_open_options_default(&mut options);
        #[cfg(feature = "multi-thread")]
        {
            options.auto_start_read_task = false;
        }
        let opened = z_open(&mut session, z_config_move(&mut config), &options);
        assert_eq!(opened, Z_OK, "the session opens");
        session
    }
}

/// Close `session` and let it go.
pub(crate) fn end(mut session: z_owned_session_t) {
    // SAFETY: an open session, closed and let go of once.
    unsafe {
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }
}
