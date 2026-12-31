// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! When the storage a program's time base and transport lie in is the program's again (STORAGE OF
//! THE PROGRAM'S in `wz_capi_c.h`): once its own handle went and the last holder's call returned,
//! for each thing that may hold one, whether the table has a drop or not. A read or a write of the
//! library's past that ends the test process (`LentStorage`).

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
    z_config_clone, z_config_default, z_config_drop, z_config_loan, z_config_loan_mut,
    zc_config_insert_json5,
};
use wz_capi_c::result::{ZResult, Z_OK};
use wz_capi_c::session::{z_close, z_open, z_session_drop, z_session_loan_mut};
use wz_capi_c::time_base::{
    wz_capi_c_config_set_time_base, wz_capi_c_owned_time_base_t, wz_capi_c_time_base_drop,
    wz_capi_c_time_base_loan, wz_capi_c_time_base_move, wz_capi_c_time_base_new_in,
    wz_capi_c_time_base_storage_size, wz_capi_c_time_base_t,
};
use wz_host_test_support::program_storage::LentStorage;

/// Where a session listens over the program's transport, and the address that transport refuses.
const LISTEN: &str = "tcp/192.0.2.1:7447";
const REFUSED: &str = "tcp/192.0.2.1:7448";

/// Whether the program's tables have a drop: each test runs once of either.
const TOLD: [bool; 2] = [true, false];

/// The time every program of this file reads, which a test moves on where a session is to see it
/// pass.
static NOW_NS: AtomicU64 = AtomicU64::new(1_000_000_000);

unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
    // SAFETY: the table's context.
    unsafe { LentStorage::called(context) };
    NOW_NS.load(Ordering::SeqCst)
}

unsafe extern "C" fn on_open(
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

unsafe extern "C" fn on_send(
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

unsafe extern "C" fn on_close(context: *mut c_void, _link: wz_capi_c_link_t) {
    // SAFETY: the table's context.
    unsafe { LentStorage::called(context) };
}

/// A program's time base and transport, each in storage of its own, and the program's own handles of
/// them.
struct Supplied {
    /// The storages of the time base and the transport, in that order.
    lent: [LentStorage; 2],
    time_base: wz_capi_c_owned_time_base_t,
    transport: wz_capi_c_owned_transport_t,
}

impl Supplied {
    /// The two objects, boxed as their tables' contexts point into them.
    fn new(told: bool) -> Box<Self> {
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
    fn config_on_the_host(&self, locator: &str) -> z_owned_config_t {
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
    fn config(&self, locator: &str) -> z_owned_config_t {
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
    fn let_go(&mut self) {
        // SAFETY: each handle dropped once.
        unsafe {
            wz_capi_c_time_base_drop(wz_capi_c_time_base_move(&mut self.time_base));
            wz_capi_c_transport_drop(wz_capi_c_transport_move(&mut self.transport));
        }
    }

    /// Of a program that is told, exactly the objects `held` names are held still.
    fn are_held(&self, held: [bool; 2], when: &str) {
        for (at, (lent, held)) in self.lent.iter().zip(held).enumerate() {
            lent.check_held(held, &format!("object {at}, {when}"));
        }
    }

    /// Every storage is the program's.
    fn are_free(&self) {
        for lent in &self.lent {
            // SAFETY: the calls the header names returned, which is what the test asks.
            unsafe { lent.check_free() };
        }
    }
}

/// The config of a peer that scouts for nobody and states `locator` under `key`.
fn stating(key: &str, locator: &str) -> z_owned_config_t {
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
unsafe fn insert(config: *mut z_loaned_config_t, key: &str, value: &str) {
    let (name, value) = (CString::new(key).unwrap(), CString::new(value).unwrap());
    // SAFETY: the caller's, and two C strings of this frame.
    let stated = unsafe { zc_config_insert_json5(config, name.as_ptr(), value.as_ptr()) };
    assert_eq!(stated, Z_OK, "{key}");
}

/// The session `config` opens, or what the open answered.
fn opened(mut config: z_owned_config_t) -> Result<z_owned_session_t, ZResult> {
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

fn drop_config(mut config: z_owned_config_t) {
    // SAFETY: a config of this frame, dropped once.
    unsafe { z_config_drop(core::ptr::from_mut(&mut config).cast::<z_moved_config_t>()) };
}

fn drop_session(mut session: z_owned_session_t) {
    // SAFETY: a session of this frame, dropped once.
    unsafe { z_session_drop(core::ptr::from_mut(&mut session).cast::<z_moved_session_t>()) };
}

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

/// A session dropped inside a callback of its own, on a thread of the library's, holds what it ran on
/// until that thread left the session, which tells the program by the table's drop alone, on that
/// thread. Turned red by a drop there that lets go at once, under the thread that reads by it, or
/// one that never lets go.
#[test]
fn a_session_dropped_in_its_own_callback_holds_them_until_its_thread_left() {
    use std::sync::{Condvar, Mutex};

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
    /// How often the other session puts until it is heard, in milliseconds.
    const AGAIN_MS: u64 = 10;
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
        ran: Condvar,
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
        ends.ran.notify_all();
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
            ran: Condvar::new(),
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
        // The other session puts until the callback saw what `done` asks, the program's time moving
        // on by `moves` meanwhile.
        let put_until = |done: fn(&Seen) -> bool, moves: &dyn Fn()| {
            let mut seen = ends.seen.lock().unwrap();
            while !done(&seen) {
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
                let again = std::time::Duration::from_millis(AGAIN_MS);
                seen = ends.ran.wait_timeout(seen, again).unwrap().0;
            }
            seen.inside
        };
        put_until(|seen| seen.heard, &|| {
            NOW_NS.fetch_add(AGAIN_MS * 1_000_000, Ordering::SeqCst);
            let told = wz_capi_c_time_base_advanced(wz_capi_c_time_base_loan(&supplied.time_base));
            assert_eq!(told, Z_OK);
        });
        supplied.let_go();
        *ends.session.lock().unwrap() = Some(session);
        let inside = put_until(|seen| seen.inside.is_some(), &|| ());
        assert_eq!(inside, Some(0), "held by the thread in the callback");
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

/// A bound transfer endpoint holds the time base it was given until its drop, whatever its session
/// runs on. Turned red by a binding that borrows it, or keeps it.
#[cfg(feature = "transfer-endpoint")]
#[test]
fn a_bound_transfer_endpoint_holds_its_time_base_until_its_drop() {
    use wz_capi_c::session::z_session_loan;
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
