// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the tests of `storage_of_the_programs` open their sessions with: a program's tables, each
//! in storage of its own that says when it was let go. Both test executables take it: the unit one
//! and the system one (`docs/design/system-test-place.md`), for the test whose subject is a thread
//! of the library's.

#![cfg(all(
    feature = "app-transport",
    feature = "time-base",
    feature = "entropy-source",
    feature = "peer",
    feature = "link-tcp"
))]

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
    zext_owned_transport_t, zext_transport_drop, zext_transport_loan, zext_transport_move,
    zext_transport_new_in, zext_transport_storage_size, zext_transport_t, ZEXT_LINK_CLOSED,
    ZEXT_LINK_OK,
};
use wz_capi_pico::entropy::{
    zext_config_set_entropy, zext_entropy_drop, zext_entropy_loan, zext_entropy_move,
    zext_entropy_new_in, zext_entropy_storage_size, zext_entropy_t, zext_owned_entropy_t,
};
use wz_capi_pico::time_base::{
    zext_config_set_time_base, zext_loaned_time_base_t, zext_owned_time_base_t,
    zext_time_base_drop, zext_time_base_loan, zext_time_base_move, zext_time_base_new_in,
    zext_time_base_storage_size, zext_time_base_t,
};
use wz_capi_pico::{
    z_config_default, z_config_drop, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_move, zp_config_insert, ZResult,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::program_storage::LentStorage;

/// zenoh-pico's `Z_CONFIG_MULTICAST_SCOUTING_KEY`
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_MULTICAST_SCOUTING_KEY 0x45`).
pub(crate) const MULTICAST_SCOUTING_KEY: u8 = 0x45;

/// Where a session listens over the program's transport, and the port that transport refuses.
pub(crate) const LISTEN: &CStr = c"tcp/192.0.2.1:7447";
pub(crate) const REFUSED: &CStr = c"tcp/192.0.2.1:7448";

/// Whether the program's tables have a drop: each test runs once of either.
pub(crate) const TOLD: [bool; 2] = [true, false];

pub(crate) unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
    // SAFETY: the table's context.
    unsafe { LentStorage::called(context) };
    1_000_000_000
}

pub(crate) unsafe extern "C" fn fill(context: *mut c_void, buf: *mut u8, len: usize) -> ZResult {
    static DRAWN: AtomicU64 = AtomicU64::new(1);
    // SAFETY: the table's context, and `len` bytes at `buf` for the call.
    unsafe {
        LentStorage::called(context);
        for at in 0..len {
            // Each draw differs, so no two sessions of the process share a name.
            let drawn = DRAWN.fetch_add(1, Ordering::Relaxed);
            buf.add(at)
                .write((drawn.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as u8);
        }
    }
    Z_OK
}

/// The listener the program's transport was asked for last: the lent-place test accepts a stream on
/// it, inside its program's permit and on its own `Supplied`.
pub(crate) static LISTENERS: Mutex<Vec<(usize, zext_link_t)>> = Mutex::new(Vec::new());

pub(crate) unsafe extern "C" fn on_open(
    context: *mut c_void,
    link: zext_link_t,
    _kind: zext_link_kind_t,
    locator: *const c_char,
) -> zext_link_result_t {
    // SAFETY: the table's context, and a C string valid for the call.
    let locator = unsafe {
        LentStorage::called(context);
        CStr::from_ptr(locator)
    };
    if locator == REFUSED {
        return ZEXT_LINK_CLOSED;
    }
    LISTENERS.lock().unwrap().push((context as usize, link));
    ZEXT_LINK_OK
}

pub(crate) unsafe extern "C" fn on_send(
    context: *mut c_void,
    _link: zext_link_t,
    _data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t {
    // SAFETY: the table's context and the session's out-parameter.
    unsafe {
        LentStorage::called(context);
        *written = len;
    }
    ZEXT_LINK_OK
}

pub(crate) unsafe extern "C" fn on_close(context: *mut c_void, _link: zext_link_t) {
    // SAFETY: the table's context.
    unsafe { LentStorage::called(context) };
}

/// A program's time base, entropy source and transport, each in storage of its own, and the
/// program's own handles of them.
pub(crate) struct Supplied {
    /// The storages of the time base, the entropy source and the transport, in that order.
    pub(crate) lent: [LentStorage; 3],
    pub(crate) time_base: zext_owned_time_base_t,
    pub(crate) source: zext_owned_entropy_t,
    pub(crate) transport: zext_owned_transport_t,
}

impl Supplied {
    /// The three objects, boxed as their tables' contexts point into them.
    pub(crate) fn new(told: bool) -> Box<Self> {
        // SAFETY: a zeroed handle is the gravestone, which each door overwrites; each table is
        // copied, and its storage and context stand until the box goes.
        unsafe {
            let mut this = Box::new(Self {
                lent: [
                    LentStorage::new(zext_time_base_storage_size, told),
                    LentStorage::new(zext_entropy_storage_size, told),
                    LentStorage::new(zext_transport_storage_size, told),
                ],
                time_base: core::mem::zeroed(),
                source: core::mem::zeroed(),
                transport: core::mem::zeroed(),
            });
            let Self {
                lent: [time, source, links],
                ..
            } = &*this;
            let time_calls = zext_time_base_t {
                struct_size: size_of::<zext_time_base_t>(),
                context: time.context(),
                now_ns: Some(now_ns),
                drop: time.drop_call(),
            };
            let source_calls = zext_entropy_t {
                struct_size: size_of::<zext_entropy_t>(),
                context: source.context(),
                fill: Some(fill),
                drop: source.drop_call(),
            };
            let link_calls = zext_transport_t {
                struct_size: size_of::<zext_transport_t>(),
                context: links.context(),
                open: Some(on_open),
                send: Some(on_send),
                close: Some(on_close),
                drained: None,
                drop: links.drop_call(),
                datagram_facts: 0,
                reserved: [0; core::mem::size_of::<usize>() - 4],
            };
            let [time, source, links] = [time, source, links].map(LentStorage::place);
            assert_eq!(
                zext_time_base_new_in(&mut this.time_base, time.0, time.1, &time_calls),
                Z_OK
            );
            assert_eq!(
                zext_entropy_new_in(&mut this.source, source.0, source.1, &source_calls),
                Z_OK
            );
            assert_eq!(
                zext_transport_new_in(&mut this.transport, links.0, links.1, &link_calls),
                Z_OK
            );
            this
        }
    }

    /// The loan of the time base, for what is handed one beside a config.
    pub(crate) fn time(&self) -> *const zext_loaned_time_base_t {
        // SAFETY: this program's own handle, live until `let_go`.
        unsafe { zext_time_base_loan(&self.time_base) }
    }

    /// The config of a peer that listens at `locator` and scouts for nobody, given the three objects.
    pub(crate) fn config(&self, locator: &CStr) -> z_owned_config_t {
        let mut config = self.config_on_the_host(locator);
        // SAFETY: a config of this frame and a live handle.
        let given = unsafe {
            zext_config_set_transport(
                z_config_loan_mut(&mut config),
                zext_transport_loan(&self.transport),
            )
        };
        assert_eq!(given, Z_OK);
        config
    }

    /// The config of a peer that listens at `locator` of the host's own links, given the time base and
    /// the entropy source.
    pub(crate) fn config_on_the_host(&self, locator: &CStr) -> z_owned_config_t {
        let mut config = listening(locator);
        // SAFETY: a config of this frame and live handles.
        unsafe {
            let loaned = z_config_loan_mut(&mut config);
            assert_eq!(zext_config_set_time_base(loaned, self.time()), Z_OK);
            assert_eq!(
                zext_config_set_entropy(loaned, zext_entropy_loan(&self.source)),
                Z_OK
            );
        }
        config
    }

    /// A session opened from [`Self::config`].
    pub(crate) fn session(&self) -> z_owned_session_t {
        opened(self.config(LISTEN)).expect("a listener over the program's transport opens")
    }

    /// The program's own handles go.
    pub(crate) fn let_go(&mut self) {
        // SAFETY: each handle dropped once.
        unsafe {
            zext_time_base_drop(zext_time_base_move(&mut self.time_base));
            zext_entropy_drop(zext_entropy_move(&mut self.source));
            zext_transport_drop(zext_transport_move(&mut self.transport));
        }
    }

    /// Of a program that is told, exactly the objects `held` names are held still.
    pub(crate) fn are_held(&self, held: [bool; 3], when: &str) {
        for (at, (lent, held)) in self.lent.iter().zip(held).enumerate() {
            lent.check_held(held, &format!("object {at}, {when}"));
        }
    }

    /// Every storage is the program's: it was told so once, by this thread and so inside the call
    /// that let go last, or it takes it now, having no drop to be told by.
    pub(crate) fn are_free(&self) {
        for lent in &self.lent {
            // SAFETY: the calls the header names returned, which is what the test asks.
            unsafe { lent.check_free() };
        }
    }
}

/// The config of a peer that listens at `locator` and scouts for nobody.
pub(crate) fn listening(locator: &CStr) -> z_owned_config_t {
    // SAFETY: a config of this frame, written by its door before it is read.
    unsafe {
        let mut config: z_owned_config_t = core::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        for (key, value) in [
            (Z_CONFIG_MODE_KEY, c"peer"),
            (MULTICAST_SCOUTING_KEY, c"false"),
            (Z_CONFIG_LISTEN_KEY, locator),
        ] {
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut config), key, value.as_ptr()),
                Z_OK
            );
        }
        config
    }
}

/// The session `config` opens, or what the open answered.
pub(crate) fn opened(mut config: z_owned_config_t) -> Result<z_owned_session_t, ZResult> {
    // SAFETY: a config the open takes and a session of this frame.
    unsafe {
        let mut session: z_owned_session_t = core::mem::zeroed();
        match z_open(&mut session, z_config_move(&mut config), core::ptr::null()) {
            Z_OK => Ok(session),
            refused => Err(refused),
        }
    }
}

/// A port of the loopback the test keeps, and its locator.
#[cfg(any(
    feature = "multi-thread",
    all(feature = "session-step", feature = "config-drive")
))]
// Each executable calls it in the builds of its own tests, not in all of them.
#[allow(dead_code)]
pub(crate) fn on_the_loopback() -> (wz_host_test_support::kept_port::KeptPort, std::ffi::CString) {
    let port = wz_host_test_support::kept_port::KeptPort::take();
    let locator = std::ffi::CString::new(format!("tcp/127.0.0.1:{}", port.port()));
    (port, locator.expect("a locator of no NUL"))
}

pub(crate) fn drop_config(mut config: z_owned_config_t) {
    // SAFETY: a config of this frame, dropped once.
    unsafe { z_config_drop(z_config_move(&mut config)) };
}

pub(crate) fn drop_session(mut session: z_owned_session_t) {
    // SAFETY: a session of this frame, dropped once.
    unsafe { z_session_drop(z_session_move(&mut session)) };
}
