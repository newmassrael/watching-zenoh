// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the tests of `storage_of_the_programs` open their sessions with: a program's tables, each
//! in storage of its own that says when it was let go. Both test executables take it: the unit one
//! and the system one (`docs/design/system-test-place.md`), for the test whose subject is a thread
//! of the library's.

#![cfg(all(feature = "app-transport", feature = "time-base", feature = "peer"))]

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{AtomicU64, Ordering};

use wz_capi_c::abi::{
    z_loaned_config_t, z_moved_config_t, z_moved_session_t, z_owned_config_t, z_owned_session_t,
};
use wz_capi_c::app_transport::{
    wz_capi_c_config_set_transport, wz_capi_c_link_kind_t, wz_capi_c_link_result_t,
    wz_capi_c_link_t, wz_capi_c_owned_transport_t, wz_capi_c_transport_drop,
    wz_capi_c_transport_loan, wz_capi_c_transport_move, wz_capi_c_transport_new_in,
    wz_capi_c_transport_storage_size, wz_capi_c_transport_t, WZ_CAPI_C_LINK_CLOSED,
    WZ_CAPI_C_LINK_OK,
};
use wz_capi_c::config::{
    z_config_default, z_config_drop, z_config_loan_mut, zc_config_insert_json5,
};
use wz_capi_c::result::{ZResult, Z_OK};
use wz_capi_c::session::{z_open, z_session_drop};
use wz_capi_c::time_base::{
    wz_capi_c_config_set_time_base, wz_capi_c_owned_time_base_t, wz_capi_c_time_base_drop,
    wz_capi_c_time_base_loan, wz_capi_c_time_base_move, wz_capi_c_time_base_new_in,
    wz_capi_c_time_base_storage_size, wz_capi_c_time_base_t,
};
use wz_host_test_support::program_storage::LentStorage;

/// Where a session listens over the program's transport, and the address that transport refuses.
pub(crate) const LISTEN: &str = "tcp/192.0.2.1:7447";
pub(crate) const REFUSED: &str = "tcp/192.0.2.1:7448";

/// Whether the program's tables have a drop: each test runs once of either.
pub(crate) const TOLD: [bool; 2] = [true, false];

/// The time every program of this file reads, which a test moves on where a session is to see it
/// pass.
pub(crate) static NOW_NS: AtomicU64 = AtomicU64::new(1_000_000_000);

pub(crate) unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
    // SAFETY: the table's context.
    unsafe { LentStorage::called(context) };
    NOW_NS.load(Ordering::SeqCst)
}

pub(crate) unsafe extern "C" fn on_open(
    context: *mut c_void,
    _link: wz_capi_c_link_t,
    _kind: wz_capi_c_link_kind_t,
    locator: *const c_char,
) -> wz_capi_c_link_result_t {
    // SAFETY: the table's context, and a C string valid for the call.
    let locator = unsafe {
        LentStorage::called(context);
        CStr::from_ptr(locator)
    };
    if locator.to_bytes() == REFUSED.as_bytes() {
        return WZ_CAPI_C_LINK_CLOSED;
    }
    WZ_CAPI_C_LINK_OK
}

pub(crate) unsafe extern "C" fn on_send(
    context: *mut c_void,
    _link: wz_capi_c_link_t,
    _data: *const u8,
    len: usize,
    written: *mut usize,
) -> wz_capi_c_link_result_t {
    // SAFETY: the table's context and the session's out-parameter.
    unsafe {
        LentStorage::called(context);
        *written = len;
    }
    WZ_CAPI_C_LINK_OK
}

pub(crate) unsafe extern "C" fn on_close(context: *mut c_void, _link: wz_capi_c_link_t) {
    // SAFETY: the table's context.
    unsafe { LentStorage::called(context) };
}

/// A program's time base and transport, each in storage of its own, and the program's own handles of
/// them.
pub(crate) struct Supplied {
    /// The storages of the time base and the transport, in that order.
    pub(crate) lent: [LentStorage; 2],
    pub(crate) time_base: wz_capi_c_owned_time_base_t,
    pub(crate) transport: wz_capi_c_owned_transport_t,
}

impl Supplied {
    /// The two objects, boxed as their tables' contexts point into them.
    pub(crate) fn new(told: bool) -> Box<Self> {
        // SAFETY: a zeroed handle is the gravestone, which each door overwrites; each table is
        // copied, and its storage and context stand until the box goes.
        unsafe {
            let mut this = Box::new(Self {
                lent: [
                    LentStorage::new(wz_capi_c_time_base_storage_size, told),
                    LentStorage::new(wz_capi_c_transport_storage_size, told),
                ],
                time_base: core::mem::zeroed(),
                transport: core::mem::zeroed(),
            });
            let [time, links] = &this.lent;
            let time_calls = wz_capi_c_time_base_t {
                struct_size: size_of::<wz_capi_c_time_base_t>(),
                context: time.context(),
                now_ns: Some(now_ns),
                drop: time.drop_call(),
            };
            let link_calls = wz_capi_c_transport_t {
                struct_size: size_of::<wz_capi_c_transport_t>(),
                context: links.context(),
                open: Some(on_open),
                send: Some(on_send),
                close: Some(on_close),
                drained: None,
                drop: links.drop_call(),
                datagram_facts: 0,
                reserved: Default::default(),
            };
            let [time, links] = [time, links].map(LentStorage::place);
            assert_eq!(
                wz_capi_c_time_base_new_in(&mut this.time_base, time.0, time.1, &time_calls),
                Z_OK
            );
            assert_eq!(
                wz_capi_c_transport_new_in(&mut this.transport, links.0, links.1, &link_calls),
                Z_OK
            );
            this
        }
    }

    /// The config of a peer that listens at `locator` and scouts for nobody, given the time base.
    pub(crate) fn config_on_the_host(&self, locator: &str) -> z_owned_config_t {
        let mut config = stating("listen/endpoints", locator);
        // SAFETY: a config of this frame and a live handle.
        let given = unsafe {
            wz_capi_c_config_set_time_base(
                z_config_loan_mut(&mut config),
                wz_capi_c_time_base_loan(&self.time_base),
            )
        };
        assert_eq!(given, Z_OK);
        config
    }

    /// [`Self::config_on_the_host`] over the program's transport.
    pub(crate) fn config(&self, locator: &str) -> z_owned_config_t {
        let mut config = self.config_on_the_host(locator);
        // SAFETY: a config of this frame and a live handle.
        let given = unsafe {
            wz_capi_c_config_set_transport(
                z_config_loan_mut(&mut config),
                wz_capi_c_transport_loan(&self.transport),
            )
        };
        assert_eq!(given, Z_OK);
        config
    }

    /// The program's own handles go.
    pub(crate) fn let_go(&mut self) {
        // SAFETY: each handle dropped once.
        unsafe {
            wz_capi_c_time_base_drop(wz_capi_c_time_base_move(&mut self.time_base));
            wz_capi_c_transport_drop(wz_capi_c_transport_move(&mut self.transport));
        }
    }

    /// Of a program that is told, exactly the objects `held` names are held still.
    pub(crate) fn are_held(&self, held: [bool; 2], when: &str) {
        for (at, (lent, held)) in self.lent.iter().zip(held).enumerate() {
            lent.check_held(held, &format!("object {at}, {when}"));
        }
    }

    /// Every storage is the program's.
    pub(crate) fn are_free(&self) {
        for lent in &self.lent {
            // SAFETY: the calls the header names returned, which is what the test asks.
            unsafe { lent.check_free() };
        }
    }
}

/// The config of a peer that scouts for nobody and states `locator` under `key`.
pub(crate) fn stating(key: &str, locator: &str) -> z_owned_config_t {
    // SAFETY: a config of this frame, written by its door before it is read.
    unsafe {
        let mut config: z_owned_config_t = core::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        insert(z_config_loan_mut(&mut config), "listen/endpoints", "[]");
        for (key, value) in [
            ("mode", "\"peer\"".to_owned()),
            ("scouting/multicast/enabled", "false".to_owned()),
            (key, format!("[\"{locator}\"]")),
        ] {
            insert(z_config_loan_mut(&mut config), key, &value);
        }
        config
    }
}

/// # Safety
/// `config` is a loan of a live config.
pub(crate) unsafe fn insert(config: *mut z_loaned_config_t, key: &str, value: &str) {
    let (name, value) = (CString::new(key).unwrap(), CString::new(value).unwrap());
    // SAFETY: the caller's, and two C strings of this frame.
    let stated = unsafe { zc_config_insert_json5(config, name.as_ptr(), value.as_ptr()) };
    assert_eq!(stated, Z_OK, "{key}");
}

/// The session `config` opens, or what the open answered.
pub(crate) fn opened(mut config: z_owned_config_t) -> Result<z_owned_session_t, ZResult> {
    // SAFETY: a config the open takes and a session of this frame.
    unsafe {
        let mut session: z_owned_session_t = core::mem::zeroed();
        let config = core::ptr::from_mut(&mut config).cast::<z_moved_config_t>();
        match z_open(&mut session, config, core::ptr::null()) {
            Z_OK => Ok(session),
            refused => Err(refused),
        }
    }
}

pub(crate) fn drop_config(mut config: z_owned_config_t) {
    // SAFETY: a config of this frame, dropped once.
    unsafe { z_config_drop(core::ptr::from_mut(&mut config).cast::<z_moved_config_t>()) };
}

pub(crate) fn drop_session(mut session: z_owned_session_t) {
    // SAFETY: a session of this frame, dropped once.
    unsafe { z_session_drop(core::ptr::from_mut(&mut session).cast::<z_moved_session_t>()) };
}
