// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one test of the programs' storage whose subject is a thread of the library's: a session
//! dropped inside a callback of its own, on that thread.

#![cfg(all(
    feature = "app-transport",
    feature = "time-base",
    feature = "entropy-source",
    feature = "peer",
    feature = "link-tcp",
    feature = "multi-thread"
))]

use std::ffi::c_void;
use std::sync::Mutex;

use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_owned_config_t, z_owned_session_t, zp_config_insert,
    Z_OK,
};
use wz_host_test_support::program_storage::LentStorage;

use crate::storage::*;
use wz_host_test_support::stall::until;

/// A session dropped inside a callback of its own, on a thread of the library's, holds what it ran on
/// until that thread left the session, which tells the program by the tables' drops alone, on that
/// thread. Turned red by a drop there that lets go at once, under the thread that reads by it, or
/// one that never lets go.
#[test]
fn a_session_dropped_in_its_own_callback_holds_them_until_its_thread_left() {
    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
        z_declare_subscriber, z_loaned_sample_t, z_owned_bytes_t, z_owned_subscriber_t, z_put,
        z_session_loan, z_subscriber_drop, z_subscriber_move, z_view_keyexpr_from_str,
        z_view_keyexpr_loan, z_view_keyexpr_t, Z_CONFIG_CONNECT_KEY,
    };
    struct Ends {
        session: Mutex<Option<z_owned_session_t>>,
        supplied: *const Supplied,
        /// How often each storage went back by the end of the drop in the callback.
        inside: Mutex<Option<[usize; 3]>>,
    }
    unsafe extern "C" fn end(_: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the test's own, which outlives the subscriber.
        let ends = unsafe { &*context.cast_const().cast::<Ends>() };
        let Some(session) = ends.session.lock().unwrap().take() else {
            return;
        };
        drop_session(session);
        // SAFETY: as above; the storages are the test's until it saw all three go back.
        let backs = unsafe { &(*ends.supplied).lent }
            .each_ref()
            .map(LentStorage::backs);
        *ends.inside.lock().unwrap() = Some(backs);
    }
    let _program = crate::programs::admit();
    let (port, locator) = on_the_loopback();
    let mut supplied = Supplied::new(true);
    // SAFETY: every pointer is to a live value of this frame, of the kind its door names.
    unsafe {
        let session = opened(supplied.config_on_the_host(&locator)).expect("the listener opens");
        let mut dials: z_owned_config_t = core::mem::zeroed();
        assert_eq!(z_config_default(&mut dials), Z_OK);
        for (key, value) in [
            (MULTICAST_SCOUTING_KEY, c"false"),
            (Z_CONFIG_CONNECT_KEY, locator.as_c_str()),
        ] {
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut dials), key, value.as_ptr()),
                Z_OK
            );
        }
        let other = opened(dials).expect("the dialler opens");
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/storage/ends".as_ptr()),
            Z_OK
        );
        let ends = Ends {
            session: Mutex::new(None),
            supplied: &*supplied,
            inside: Mutex::new(None),
        };
        let mut hears = core::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut hears,
                Some(end),
                None,
                core::ptr::from_ref(&ends).cast_mut().cast()
            ),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&session),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut hears),
                core::ptr::null()
            ),
            Z_OK
        );
        *ends.session.lock().unwrap() = Some(session);
        supplied.let_go();
        // The other session puts until the callback ran.
        let [time, source, _] = until("the session's drop in its callback", || {
            let mut payload: z_owned_bytes_t = core::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"end".as_ptr()), Z_OK);
            // A put after the listener's end finds no peer, and says so or not.
            let _ = z_put(
                z_session_loan(&other),
                z_view_keyexpr_loan(&key),
                z_bytes_move(&mut payload),
                core::ptr::null(),
            );
            *ends.inside.lock().unwrap()
        });
        assert_eq!([time, source], [0, 0], "held by the thread in the callback");
        let here = std::thread::current().id();
        let [time, source, _] = &supplied.lent;
        assert_ne!(time.went_back(), here, "told on the session's thread");
        assert_ne!(source.went_back(), here, "told on the session's thread");
        z_subscriber_drop(z_subscriber_move(&mut subscriber));
        drop_session(other);
    }
    drop(port);
}
