// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sessions of this library on the host's network, driven through its doors as a C program drives
//! them: what the files of `files/` share.

use std::ffi::{c_void, CString};
use std::sync::{Arc, Mutex};

use wz_capi_c::abi::{
    z_loaned_sample_t, z_loaned_session_t, z_moved_bytes_t, z_moved_closure_sample_t,
    z_moved_config_t, z_moved_subscriber_t, z_owned_bytes_t, z_owned_closure_sample_t,
    z_owned_config_t, z_owned_session_t, z_owned_subscriber_t, z_view_keyexpr_t,
};
use wz_capi_c::bytes::{z_bytes_copy_from_str, z_bytes_len};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::publisher::{z_congestion_control_t, Z_CONGESTION_CONTROL_DROP};
use wz_capi_c::put::{z_put, z_put_options_default, z_put_options_t};
use wz_capi_c::result::{ZResult, Z_OK};
use wz_capi_c::sample::z_sample_payload;
use wz_capi_c::session::{info_locators, z_open, z_session_loan};
use wz_capi_c::sub::{z_closure_sample, z_declare_subscriber, z_undeclare_subscriber};
use wz_capi_c::zid::{
    z_closure_zid, z_id_t, z_info_peers_zid, z_info_routers_zid, z_info_zid, z_moved_closure_zid_t,
    z_owned_closure_zid_t,
};
use wz_host_test_support::stall::until;

use crate::opened::Opened;

/// The bounds a session holds its handshakes and its links to, each so long that a host that stands
/// still for a while changes no answer: the session's own are its product's, and are judged on a
/// clock the test moves.
pub(crate) const PATIENT: [&str; 3] = [
    "transport/unicast/open_timeout",
    "transport/unicast/accept_timeout",
    "transport/link/tx/lease",
];

/// An hour, in milliseconds.
pub(crate) const HOUR_MS: &str = "3600000";

/// What `z_open` answers for a config that states `entries`, each a key and its JSON5 value, and the
/// session it wrote. The session scouts nothing unless an entry says otherwise: the tests of this
/// executable run at once, and one that answered the default group would be found by another.
pub(crate) fn open(entries: &[(&str, String)]) -> (ZResult, Opened) {
    let patient = PATIENT.map(|key| (key, HOUR_MS.to_owned()));
    let stated = [("scouting/multicast/enabled", "false".to_owned())];
    // SAFETY: the config and the session are locals of this function's, handed on by move; every
    // text is NUL-terminated and stands for its call.
    unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        for (key, value) in stated.iter().chain(&patient).chain(entries) {
            let name = CString::new(*key).unwrap();
            let text = CString::new(value.as_str()).unwrap();
            let into = z_config_loan_mut(&mut config);
            let taken = zc_config_insert_json5(into, name.as_ptr(), text.as_ptr());
            assert_eq!(taken, Z_OK, "{key} takes {value}");
        }
        let mut session: z_owned_session_t = std::mem::zeroed();
        let code = z_open(
            &mut session,
            (&mut config as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            std::ptr::null(),
        );
        (code, Opened::new(session))
    }
}

/// A peer that listens on `endpoint`, stating `more` besides, once it does: a session binds its
/// listeners behind its open.
pub(crate) fn listening(endpoint: &str, more: &[(&str, String)]) -> Opened {
    let mut entries = vec![
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", format!("[{endpoint:?}]")),
    ];
    entries.extend_from_slice(more);
    let (code, session) = open(&entries);
    assert_eq!(code, Z_OK, "a peer listens on {endpoint}");
    locator_of(&session);
    session
}

/// What the open of a client that dials `endpoint`, stating `more` besides, answers.
pub(crate) fn dialling(endpoint: &str, more: &[(&str, String)]) -> (ZResult, Opened) {
    let mut entries = vec![
        ("mode", "\"client\"".to_owned()),
        ("connect/endpoints", format!("[{endpoint:?}]")),
    ];
    entries.extend_from_slice(more);
    open(&entries)
}

/// The client [`dialling`] opens, which reached `endpoint`.
pub(crate) fn dialled(endpoint: &str, more: &[(&str, String)]) -> Opened {
    let (code, session) = dialling(endpoint, more);
    assert_eq!(code, Z_OK, "a client reaches {endpoint}");
    session
}

/// Where the first listener of `session` can be dialled, once it is bound.
pub(crate) fn locator_of(session: &z_owned_session_t) -> String {
    until("a listener of the session", || {
        // SAFETY: the session is live for the call.
        let listens = unsafe { info_locators(z_session_loan(session)) };
        listens.expect("a live session").into_iter().next()
    })
}

/// The port the host gave the first listener of `session`.
pub(crate) fn port_of(session: &z_owned_session_t) -> u16 {
    let locator = locator_of(session);
    let port = locator.rsplit(':').next().unwrap();
    let digits = port.split(|c: char| !c.is_ascii_digit()).next().unwrap();
    digits
        .parse()
        .unwrap_or_else(|_| panic!("a port in {locator}"))
}

/// The length of each payload a callback was handed, in the order it was handed them.
#[derive(Default)]
pub(crate) struct Heard(Arc<Mutex<Vec<usize>>>);

impl Heard {
    pub(crate) fn lens(&self) -> Vec<usize> {
        self.0.lock().unwrap().clone()
    }

    /// A closure whose call is heard here.
    pub(crate) fn closure(&self) -> z_owned_closure_sample_t {
        let context = Arc::into_raw(self.0.clone()).cast_mut().cast();
        // SAFETY: the closure is a local the door writes, and its context is its own until `let_go`.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            z_closure_sample(&mut closure, Some(hear), Some(let_go), context);
            closure
        }
    }
}

unsafe extern "C" fn hear(sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the context is the lengths `Heard::closure` handed the closure, which `let_go` alone
    // gives back; the sample is live for the call.
    unsafe {
        let len = z_bytes_len(z_sample_payload(sample));
        let lens = &*context.cast::<Mutex<Vec<usize>>>();
        lens.lock().unwrap().push(len);
    }
}

unsafe extern "C" fn let_go(context: *mut c_void) {
    // SAFETY: the closure's own count of the `Arc`, given back once.
    drop(unsafe { Arc::from_raw(context.cast_const().cast::<Mutex<Vec<usize>>>()) });
}

/// A subscriber, undeclared when this is dropped.
pub(crate) struct Subscriber {
    heard: Heard,
    declared: z_owned_subscriber_t,
}

impl Subscriber {
    /// The length of each payload it was handed.
    pub(crate) fn lens(&self) -> Vec<usize> {
        self.heard.lens()
    }
}

/// A subscriber of `key` on `session`.
pub(crate) fn subscriber(session: &z_owned_session_t, key: &str) -> Subscriber {
    let heard = Heard::default();
    let mut closure = heard.closure();
    let name = CString::new(key).unwrap();
    // SAFETY: the closure and the subscriber are locals handed on by move, and the session and the
    // key stand for the call.
    unsafe {
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, name.as_ptr()), Z_OK);
        let mut declared: z_owned_subscriber_t = std::mem::zeroed();
        let answered = z_declare_subscriber(
            z_session_loan(session),
            &mut declared,
            z_view_keyexpr_loan(&view),
            (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
            std::ptr::null_mut(),
        );
        assert_eq!(answered, Z_OK, "a subscriber of {key}");
        Subscriber { heard, declared }
    }
}

impl Drop for Subscriber {
    fn drop(&mut self) {
        // SAFETY: the subscriber this owns, undeclared once.
        unsafe {
            z_undeclare_subscriber(
                (&mut self.declared as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>(),
            )
        };
    }
}

/// Put `len` bytes on `key` from `session`.
pub(crate) fn put(session: &z_owned_session_t, key: &str, len: usize) {
    put_under(session, key, len, Z_CONGESTION_CONTROL_DROP);
}

/// [`put`], and what becomes of it while the link is behind.
pub(crate) fn put_under(
    session: &z_owned_session_t,
    key: &str,
    len: usize,
    congestion: z_congestion_control_t,
) {
    let (name, text) = (
        CString::new(key).unwrap(),
        CString::new("p".repeat(len)).unwrap(),
    );
    // SAFETY: the payload is a local moved in, and the session and the texts stand for the calls.
    unsafe {
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, name.as_ptr()), Z_OK);
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
        let mut options: z_put_options_t = std::mem::zeroed();
        z_put_options_default(&mut options);
        options.congestion_control = congestion;
        let answered = z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&view),
            (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
            &mut options,
        );
        assert_eq!(answered, Z_OK, "a put on {key}");
    }
}

/// A put of `len` bytes on `key` from `from` reaches a subscriber of `to` whole. It is made until
/// it does: `from` hears of the subscriber behind its declaration, and routes a put it made before
/// that to no one.
pub(crate) fn a_put_crosses(
    from: &z_owned_session_t,
    to: &z_owned_session_t,
    key: &str,
    len: usize,
) {
    let subscriber = subscriber(to, key);
    let heard = until(format_args!("the put on {key}"), || {
        put(from, key, len);
        subscriber.lens().first().copied()
    });
    assert_eq!(heard, len, "the put on {key} arrives whole");
}

/// The id of a node.
pub(crate) type Zid = [u8; 16];

/// The id `session` announces.
// Which files of this executable ask it depends on the build's links.
#[allow(dead_code)]
pub(crate) fn zid_of(session: &z_owned_session_t) -> Zid {
    // SAFETY: the session is live for the call.
    unsafe { z_info_zid(z_session_loan(session)) }.id
}

unsafe extern "C" fn keep_zid(zid: *const z_id_t, context: *mut c_void) {
    // SAFETY: the context is the ids `links_of` hands the closure, which outlive its call.
    unsafe { (*context.cast::<Vec<Zid>>()).push((*zid).id) };
}

/// The nodes `session` holds a link to: the routers, and the others.
// As `zid_of`.
#[allow(dead_code)]
pub(crate) fn links_of(session: &z_owned_session_t) -> [Vec<Zid>; 2] {
    type Door =
        unsafe extern "C" fn(*const z_loaned_session_t, *mut z_moved_closure_zid_t) -> ZResult;
    let doors: [Door; 2] = [z_info_routers_zid, z_info_peers_zid];
    doors.map(|door| {
        let mut held: Vec<Zid> = Vec::new();
        // SAFETY: the closure is a local handed on by move, called within the call alone, and the
        // session is live for it.
        unsafe {
            let mut closure: z_owned_closure_zid_t = std::mem::zeroed();
            z_closure_zid(&mut closure, Some(keep_zid), None, (&raw mut held).cast());
            let moved = (&raw mut closure).cast::<z_moved_closure_zid_t>();
            assert_eq!(door(z_session_loan(session), moved), Z_OK);
        }
        held
    })
}
