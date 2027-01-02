// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! When the storage a program's time base and transport lie in is the program's again (STORAGE OF
//! THE PROGRAM'S in `wz_capi_c.h`): once its own handle went and the last holder's call returned,
//! for each thing that may hold one, whether the table has a drop or not. A read or a write of the
//! library's past that ends the test process (`LentStorage`).

#![cfg(all(feature = "app-transport", feature = "time-base", feature = "peer"))]

use crate::storage::*;
use wz_capi_c::abi::z_owned_config_t;
use wz_capi_c::config::{z_config_clone, z_config_loan, z_config_loan_mut};
use wz_capi_c::result::Z_OK;
use wz_capi_c::session::{z_close, z_session_loan_mut};

/// A config holds what it was given until it goes, and so does its clone. Turned red by a config or
/// a clone that takes no hold of its own, or one that keeps it past its drop.
#[test]
fn a_config_and_its_clone_hold_what_they_were_given() {
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let config = supplied.config(LISTEN);
        // SAFETY: a live config and a slot of this frame.
        let clone = unsafe {
            let mut clone: z_owned_config_t = core::mem::zeroed();
            z_config_clone(&mut clone, z_config_loan(&config));
            clone
        };
        supplied.let_go();
        supplied.are_held([true; 2], "by the config and its clone");
        drop_config(config);
        supplied.are_held([true; 2], "by the clone");
        drop_config(clone);
        supplied.are_free();
    }
}

/// An open that is refused leaves nothing held: its config went with it. Turned red by a failed open
/// that keeps the session it had begun.
#[test]
fn a_refused_open_leaves_nothing_held() {
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let mut config = supplied.config(REFUSED);
        // SAFETY: a config of this frame.
        unsafe {
            let config = z_config_loan_mut(&mut config);
            insert(config, "listen/timeout_ms", "0");
            insert(config, "listen/exit_on_failure", "true");
        }
        supplied.let_go();
        supplied.are_held([true; 2], "by the config");
        assert!(opened(config).is_err(), "the listener is refused");
        supplied.are_free();
    }
}

/// A session holds both until its drop returned: `z_close` ends no hold of the time base, and the
/// drop, called outside every callback, leaves none. Turned red by a thread of the session's that
/// reads the time or a link's close made after the drop returned.
#[test]
fn a_session_holds_them_until_its_drop() {
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let mut session = opened(supplied.config(LISTEN)).expect("the listener opens");
        supplied.let_go();
        supplied.are_held([true; 2], "by the session");
        // SAFETY: a live session.
        let closed = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null_mut()) };
        assert_eq!(closed, Z_OK);
        let [time, _] = &supplied.lent;
        time.check_held(true, "a closed session holds on");
        drop_session(session);
        supplied.are_free();
    }
}

/// The handle of what was declared on a session holds both past the session's drop, until its own.
/// Turned red by a handle that reads them unheld, or keeps them once it went.
#[test]
fn a_declared_handle_holds_them_past_its_sessions_drop() {
    use wz_capi_c::abi::{z_moved_publisher_t, z_owned_publisher_t, z_view_keyexpr_t};
    use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use wz_capi_c::publisher::{z_declare_publisher, z_publisher_drop};
    use wz_capi_c::session::z_session_loan;
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let session = opened(supplied.config(LISTEN)).expect("the listener opens");
        supplied.let_go();
        // SAFETY: every pointer is to a live value of this frame, of the kind its door names.
        unsafe {
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/storage/kept".as_ptr()),
                Z_OK
            );
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(&session),
                    &mut publisher,
                    z_view_keyexpr_loan(&key),
                    core::ptr::null_mut()
                ),
                Z_OK
            );
            drop_session(session);
            supplied.are_held([true; 2], "by the publisher");
            z_publisher_drop(core::ptr::from_mut(&mut publisher).cast::<z_moved_publisher_t>());
        }
        supplied.are_free();
    }
}

/// A bound transfer endpoint holds the time base it was given until its drop, whatever its session
/// runs on. Turned red by a binding that borrows it, or keeps it.
#[cfg(feature = "transfer-endpoint")]
#[test]
fn a_bound_transfer_endpoint_holds_its_time_base_until_its_drop() {
    #[cfg(feature = "transfer-endpoint")]
    use std::ffi::CStr;
    use wz_capi_c::session::z_session_loan;
    #[cfg(feature = "transfer-endpoint")]
    use wz_capi_c::time_base::wz_capi_c_time_base_loan;
    use wz_capi_c::transfer_endpoint::{
        wz_capi_c_owned_transfer_endpoint_t, wz_capi_c_transfer_binding_options_default,
        wz_capi_c_transfer_binding_options_t, wz_capi_c_transfer_endpoint_bind,
        wz_capi_c_transfer_endpoint_drive, wz_capi_c_transfer_endpoint_drop,
        wz_capi_c_transfer_endpoint_loan, wz_capi_c_transfer_endpoint_move,
        wz_capi_c_transfer_endpoint_new_in, wz_capi_c_transfer_endpoint_options_default,
        wz_capi_c_transfer_endpoint_options_t, wz_capi_c_transfer_endpoint_shape_t,
    };
    /// A protocol of pieces alone, put to the one key of its channel.
    const PROTOCOL: &CStr = cr#"{"name":"streamed","transfer":{
        "layouts":{"part":{"record":[{"name":"id","bytes":1},
            {"name":"bytes","bytes":4},{"name":"from","bytes":4}]}},
        "channels":{"parts":{"layout":"part","classes":{
            "piece":{"roles":{"id":"id","total":"bytes","offset":"from"}}}}}}}"#;
    const PLACE_BYTES: usize = 256;
    let session = opened(stating("listen/endpoints", "tcp/127.0.0.1:0")).expect("a session opens");
    for told in TOLD {
        let mut supplied = Supplied::new(told);
        let mut storage = [0u8; PLACE_BYTES];
        // SAFETY: a storage of this frame, which outlives the endpoint, zeroed structs their doors
        // fill or whose zeros are their defaults, and a live session.
        unsafe {
            let mut shape: wz_capi_c_transfer_endpoint_shape_t = core::mem::zeroed();
            shape.struct_size = size_of::<wz_capi_c_transfer_endpoint_shape_t>();
            shape.messages = 1;
            shape.receivers = 1;
            shape.places = 1;
            shape.place_bytes = PLACE_BYTES;
            let mut options: wz_capi_c_transfer_endpoint_options_t = core::mem::zeroed();
            options.struct_size = size_of::<wz_capi_c_transfer_endpoint_options_t>();
            wz_capi_c_transfer_endpoint_options_default(&mut options);
            options.me = 7;
            options.piece_bytes = 64;
            options.continues = 1;
            let mut endpoint: wz_capi_c_owned_transfer_endpoint_t = core::mem::zeroed();
            assert_eq!(
                wz_capi_c_transfer_endpoint_new_in(
                    &mut endpoint,
                    storage.as_mut_ptr(),
                    storage.len(),
                    &shape,
                    PROTOCOL.as_ptr(),
                    &options,
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
            let mut binding: wz_capi_c_transfer_binding_options_t = core::mem::zeroed();
            binding.struct_size = size_of::<wz_capi_c_transfer_binding_options_t>();
            wz_capi_c_transfer_binding_options_default(&mut binding);
            binding.time_base = wz_capi_c_time_base_loan(&supplied.time_base);
            let keys = [c"demo/storage/stream".as_ptr()];
            assert_eq!(
                wz_capi_c_transfer_endpoint_bind(
                    wz_capi_c_transfer_endpoint_loan(&endpoint),
                    z_session_loan(&session),
                    keys.as_ptr(),
                    keys.len(),
                    &binding,
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
            supplied.let_go();
            supplied.are_held([true, false], "by the binding");
            assert_eq!(
                wz_capi_c_transfer_endpoint_drive(
                    wz_capi_c_transfer_endpoint_loan(&endpoint),
                    core::ptr::null_mut()
                ),
                Z_OK
            );
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut endpoint));
        }
        supplied.are_free();
    }
    drop_session(session);
}
