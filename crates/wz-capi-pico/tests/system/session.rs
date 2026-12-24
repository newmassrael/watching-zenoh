// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sessions of this library on the host's network, driven through its doors as a C program drives
//! them: what the files of `files/` share.

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_pico::config_policy::zext_config_set_policy;
use wz_capi_pico::link_settings::{
    zext_config_set_link_settings, zext_link_carrier_t, zext_link_settings_default,
    zext_link_settings_t,
};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
    z_config_default, z_config_loan_mut, z_config_move, z_declare_subscriber, z_loaned_sample_t,
    z_open, z_owned_bytes_t, z_owned_config_t, z_owned_session_t, z_owned_subscriber_t, z_put,
    z_session_drop, z_session_loan, z_session_loan_mut, z_session_move, z_subscriber_move,
    z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_config_insert, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::stall::until;

/// The lease every link of a test states: an hour, so a host that stands still for a while ends no
/// link. The lease is judged on a clock the test moves.
const LEASE_MS: u64 = 3_600_000;

/// A peer's config of `endpoints`, each a key and its locator with the stack that carries it, a
/// listener's port 0 the kernel's to choose.
pub(crate) fn peer(endpoints: &[(u8, &CStr, zext_link_carrier_t)]) -> z_owned_config_t {
    // SAFETY: a config made here, C strings, and a whole statement for each endpoint.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        let loan = z_config_loan_mut(&mut cfg);
        let mode = zp_config_insert(loan, Z_CONFIG_MODE_KEY, c"peer".as_ptr());
        assert_eq!(mode, Z_OK);
        assert_eq!(
            zext_config_set_policy(loan, c"listen-port-zero".as_ptr(), c"on".as_ptr()),
            Z_OK
        );
        for (key, locator, carrier) in endpoints {
            assert_eq!(zp_config_insert(loan, *key, locator.as_ptr()), Z_OK);
            let mut settings: zext_link_settings_t = std::mem::zeroed();
            settings.struct_size = std::mem::size_of::<zext_link_settings_t>();
            zext_link_settings_default(&mut settings);
            settings.carrier = *carrier;
            settings.lease_ms = LEASE_MS;
            assert_eq!(
                zext_config_set_link_settings(loan, locator.as_ptr(), &settings),
                Z_OK
            );
        }
        cfg
    }
}

/// A session, closed when this is dropped.
pub(crate) struct Opened(z_owned_session_t);

impl Opened {
    /// The session `cfg` opens, which is `what`.
    pub(crate) fn of(mut cfg: z_owned_config_t, what: &str) -> Self {
        // SAFETY: a config of the caller's, which the open consumes.
        unsafe {
            let mut session: z_owned_session_t = std::mem::zeroed();
            let code = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
            assert_eq!(code, Z_OK, "{what} opens");
            Self(session)
        }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: the session this owns, closed and let go of once.
        unsafe {
            z_close(z_session_loan_mut(&mut self.0), std::ptr::null());
            z_session_drop(z_session_move(&mut self.0));
        }
    }
}

unsafe extern "C" fn count_sample(_sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the counter the closure holds.
    unsafe { &*context.cast_const().cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn let_go(context: *mut c_void) {
    // SAFETY: the closure's own count of the `Arc`, given back once.
    drop(unsafe { Arc::from_raw(context.cast_const().cast::<AtomicUsize>()) });
}

/// The view of `key`, which stands while the text does.
unsafe fn view(key: &CStr) -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
    view
}

/// A subscriber that counts what it is handed, undeclared when this is dropped, before its session.
pub(crate) struct Subscriber<'session> {
    heard: Arc<AtomicUsize>,
    declared: z_owned_subscriber_t,
    _of: &'session Opened,
}

impl<'session> Subscriber<'session> {
    pub(crate) fn of(session: &'session Opened, key: &CStr) -> Self {
        let heard = Arc::new(AtomicUsize::new(0));
        // SAFETY: the closure and the subscriber are locals handed on by move, and the session and
        // the key stand for the call.
        unsafe {
            let mut closure = std::mem::zeroed();
            let context = Arc::into_raw(heard.clone()).cast_mut().cast();
            assert_eq!(
                z_closure_sample(&mut closure, Some(count_sample), Some(let_go), context),
                Z_OK
            );
            let mut declared: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&session.0),
                    &mut declared,
                    z_view_keyexpr_loan(&view(key)),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            Self {
                heard,
                declared,
                _of: session,
            }
        }
    }

    fn heard(&self) -> bool {
        self.heard.load(Ordering::SeqCst) > 0
    }
}

impl Drop for Subscriber<'_> {
    fn drop(&mut self) {
        // SAFETY: the subscriber this owns, undeclared once.
        unsafe { z_undeclare_subscriber(z_subscriber_move(&mut self.declared)) };
    }
}

/// A put on `key` of `session` reaches every one of `subscribers`. It is made until it does: the
/// session hears of a subscriber behind its declaration, and routes a put it made before that to no
/// one.
pub(crate) fn a_put_reaches(session: &Opened, key: &CStr, subscribers: &[&Subscriber<'_>]) {
    until(format_args!("the put on {key:?}"), || {
        // SAFETY: the payload is a local moved in, and the session and the key stand for the calls.
        unsafe {
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"put".as_ptr()), Z_OK);
            let put = z_put(
                z_session_loan(&session.0),
                z_view_keyexpr_loan(&view(key)),
                z_bytes_move(&mut payload),
                std::ptr::null(),
            );
            assert_eq!(put, Z_OK, "a put on {key:?}");
        }
        subscribers.iter().all(|one| one.heard())
    });
}
