// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one test of the programs' storage whose subject is a thread of the library's: a session
//! dropped inside a callback of its own, on that thread.

#![cfg(all(feature = "app-transport", feature = "time-base", feature = "peer"))]

use std::ffi::c_void;
use std::sync::atomic::Ordering;

use crate::storage::*;
use wz_capi_c::abi::z_owned_session_t;
use wz_capi_c::result::Z_OK;
use wz_capi_c::time_base::wz_capi_c_time_base_loan;
use wz_host_test_support::program_storage::LentStorage;

/// A session dropped inside a callback of its own, on a thread of the library's, holds what it ran on
/// until that thread left the session, which tells the program by the table's drop alone, on that
/// thread. Turned red by a drop there that lets go at once, under the thread that reads by it, or
/// one that never lets go.
#[test]
fn a_session_dropped_in_its_own_callback_holds_them_until_its_thread_left() {
    use std::sync::Mutex;

    use wz_capi_c::abi::{
        z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_sample_t, z_owned_bytes_t,
        z_owned_closure_sample_t, z_view_keyexpr_t,
    };
    use wz_capi_c::bytes::z_bytes_copy_from_str;
    use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use wz_capi_c::put::z_put;
    use wz_capi_c::session::z_session_loan;
    use wz_capi_c::sub::{z_closure_sample, z_declare_background_subscriber};
    use wz_capi_c::time_base::wz_capi_c_time_base_advanced;
    use wz_host_test_support::stall::until;
    /// How far the program's time moves on with each put, in nanoseconds: no faster than the host's,
    /// which the other session keeps its peer's lease by.
    const STEP_NS: u64 = 1_000_000;
    /// What the callback saw.
    #[derive(Default)]
    struct Seen {
        heard: bool,
        /// How often the time base's storage went back by the end of the drop in the callback.
        inside: Option<usize>,
    }
    struct Ends {
        /// The session, once a callback is to drop it.
        session: Mutex<Option<z_owned_session_t>>,
        time: *const LentStorage,
        seen: Mutex<Seen>,
    }
    unsafe extern "C" fn end(_: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the test's own, which outlives the session's threads.
        let ends = unsafe { &*context.cast_const().cast::<Ends>() };
        let session = ends.session.lock().unwrap().take();
        let inside = session.map(|session| {
            drop_session(session);
            // SAFETY: as above; the storage is the test's until it saw it go back.
            unsafe { &*ends.time }.backs()
        });
        let mut seen = ends.seen.lock().unwrap();
        seen.heard = true;
        seen.inside = seen.inside.or(inside);
    }
    let port = wz_host_test_support::kept_port::KeptPort::take();
    let locator = format!("tcp/127.0.0.1:{}", port.port());
    let mut supplied = Supplied::new(true);
    let session = opened(supplied.config_on_the_host(&locator)).expect("the listener opens");
    let other = opened(stating("connect/endpoints", &locator)).expect("the dialler opens");
    // SAFETY: every pointer is to a live value of this frame, of the kind its door names.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/storage/ends".as_ptr()),
            Z_OK
        );
        let ends = Ends {
            session: Mutex::new(None),
            time: &supplied.lent[0],
            seen: Mutex::new(Seen::default()),
        };
        let mut hears: z_owned_closure_sample_t = core::mem::zeroed();
        z_closure_sample(
            &mut hears,
            Some(end),
            None,
            core::ptr::from_ref(&ends).cast_mut().cast(),
        );
        // In the background: a handle of the subscriber's would hold the time base too.
        assert_eq!(
            z_declare_background_subscriber(
                z_session_loan(&session),
                z_view_keyexpr_loan(&key),
                core::ptr::from_mut(&mut hears).cast::<z_moved_closure_sample_t>(),
                core::ptr::null_mut()
            ),
            Z_OK
        );
        // The other session puts, and the program's time moves on by `moves`.
        let put = |moves: &dyn Fn()| {
            let mut payload: z_owned_bytes_t = core::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"end".as_ptr()), Z_OK);
            // A put after the listener's end finds no peer, and says so or not.
            let _ = z_put(
                z_session_loan(&other),
                z_view_keyexpr_loan(&key),
                core::ptr::from_mut(&mut payload).cast::<z_moved_bytes_t>(),
                core::ptr::null_mut(),
            );
            moves();
        };
        until("the other session's put", || {
            put(&|| {
                NOW_NS.fetch_add(STEP_NS, Ordering::SeqCst);
                let told =
                    wz_capi_c_time_base_advanced(wz_capi_c_time_base_loan(&supplied.time_base));
                assert_eq!(told, Z_OK);
            });
            ends.seen.lock().unwrap().heard
        });
        supplied.let_go();
        *ends.session.lock().unwrap() = Some(session);
        let inside = until("the session's drop in its callback", || {
            put(&|| ());
            ends.seen.lock().unwrap().inside
        });
        assert_eq!(inside, 0, "held by the thread in the callback");
        let here = std::thread::current().id();
        assert_ne!(
            supplied.lent[0].went_back(),
            here,
            "told on the session's thread"
        );
    }
    drop_session(other);
    drop(port);
}
