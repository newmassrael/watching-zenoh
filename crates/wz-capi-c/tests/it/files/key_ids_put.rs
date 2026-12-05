// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session put names its key on a link as the link's key-wire form says. Two peer sessions over
//! TCP: a listener that holds no dictionary of key ids and subscribes under `lab/**`, and a dialler
//! that holds one and states a form for the endpoint between them. Under `shared` the dialler names
//! a key the dictionary covers by its id, which the listener was never declared and drops, and a
//! key the dictionary does not cover by its text, which the listener hears. Under `literal`, the
//! CONTROL, every key goes as its text and the listener hears all of them.
//!
//! Upstream's session put is named on each face by the best declaration that face holds and by
//! the whole key otherwise (`zenoh/src/net/routing/dispatcher/resource.rs` @
//! `pub fn get_best_key<'a>(&self, suffix: &'a str, sid: usize) -> WireExpr<'a> {`): the name is
//! the face's, not the put's. The ids and keys are synthetic.

// Two sessions that each listen or dial as a peer: a tokio build names `peer`, and the
// cooperative engine's peer listens and dials in any build.
#![cfg(all(feature = "shared-key-ids", any(feature = "peer", feature = "os-host")))]

use std::collections::BTreeSet;
use std::ffi::{c_void, CString};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_c::abi::{
    z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_sample_t, z_moved_config_t,
    z_moved_session_t, z_moved_subscriber_t, z_owned_bytes_t, z_owned_closure_sample_t,
    z_owned_config_t, z_owned_session_t, z_owned_subscriber_t, z_view_keyexpr_t, z_view_string_t,
};
use wz_capi_c::bytes::z_bytes_copy_from_buf;
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::put::z_put;
use wz_capi_c::result::Z_OK;
use wz_capi_c::sample::{z_keyexpr_as_view_string, z_sample_keyexpr};
use wz_capi_c::session::{z_close, z_open, z_session_drop, z_session_loan, z_session_loan_mut};
use wz_capi_c::string::{z_string_data, z_string_len, z_view_string_loan};
use wz_capi_c::sub::{z_closure_sample, z_declare_subscriber, z_undeclare_subscriber};
use wz_runtime_tokio_test_support::free_port;

/// The keys every leg puts: one the dictionary holds, one below an entry of it, one it does not
/// cover.
const KEYS: [&str; 3] = ["lab/rig/alpha", "lab/rig/gamma", "lab/mark"];

/// The key the dictionary does not cover, which every form names by its text.
const UNCOVERED: &str = "lab/mark";

unsafe fn open_with(entries: &[(&str, String)]) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in entries {
        let key = CString::new(*key).unwrap();
        let value = CString::new(value.as_str()).unwrap();
        assert_eq!(
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
            Z_OK,
            "{key:?}"
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(
        &mut session,
        (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
        std::ptr::null(),
    );
    assert_eq!(rc, Z_OK, "the session opens");
    session
}

unsafe fn close_session(mut session: z_owned_session_t) {
    let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
    z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
}

fn peer_entries(endpoint: &str, listen: bool) -> Vec<(&'static str, String)> {
    vec![
        ("scouting/multicast/enabled", "false".to_owned()),
        ("scouting/gossip/enabled", "false".to_owned()),
        ("mode", "\"peer\"".to_owned()),
        (
            if listen {
                "listen/endpoints"
            } else {
                "connect/endpoints"
            },
            format!("[\"{endpoint}\"]"),
        ),
    ]
}

/// The keys a subscriber heard.
type Heard = Arc<Mutex<BTreeSet<String>>>;

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let heard = &*(ctx as *const Heard);
    let mut view: z_view_string_t = std::mem::zeroed();
    z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view);
    let text = z_view_string_loan(&view);
    let (data, len) = (z_string_data(text), z_string_len(text));
    if data.is_null() {
        return;
    }
    if let Ok(key) = std::str::from_utf8(std::slice::from_raw_parts(data.cast::<u8>(), len)) {
        heard.lock().unwrap().insert(key.to_owned());
    }
}

unsafe extern "C" fn on_sample_drop(ctx: *mut c_void) {
    drop(Box::from_raw(ctx as *mut Heard));
}

/// A subscriber of `session` on `lab/**`, and the keys it hears.
unsafe fn hear(session: &z_owned_session_t) -> (z_owned_subscriber_t, Heard) {
    let heard: Heard = Arc::new(Mutex::new(BTreeSet::new()));
    let ctx = Box::into_raw(Box::new(heard.clone())) as *mut c_void;
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(&mut closure, Some(on_sample), Some(on_sample_drop), ctx);
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, c"lab/**".as_ptr()), Z_OK);
    let mut sub: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut sub,
            z_view_keyexpr_loan(&view),
            (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    (sub, heard)
}

unsafe fn put_each(session: &z_owned_session_t) {
    for key in KEYS {
        let key = CString::new(key).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_buf(&mut payload, b"x".as_ptr(), 1), Z_OK);
        assert_eq!(
            z_put(
                z_session_loan(session),
                z_view_keyexpr_loan(&view),
                (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
    }
}

/// What the listener hears of the dialler's puts on [`KEYS`] when the dialler holds a dictionary
/// covering the first two and states `form` for the endpoint between them: the puts are made
/// until `until` is heard, then a few rounds more, so that every key was put while the dialler
/// knew the listener's subscriber.
fn heard_under(form: &str, until: &[&str]) -> BTreeSet<String> {
    let endpoint = format!("tcp/127.0.0.1:{}", free_port());
    let key_ids = format!(
        r#"{{ dictionary: [ {{ id: 40, key: "lab/rig" }}, {{ id: 41, key: "lab/rig/alpha" }} ],
              links: [ {{ locator: "{endpoint}", form: "{form}" }} ] }}"#
    );
    // SAFETY: fresh sessions and a subscriber, all released before the function returns.
    unsafe {
        let listener = open_with(&peer_entries(&endpoint, true));
        let (mut sub, heard) = hear(&listener);
        let mut dialler_entries = peer_entries(&endpoint, false);
        dialler_entries.push(("zext/key-ids", key_ids));
        let dialler = open_with(&dialler_entries);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !until.iter().all(|key| heard.lock().unwrap().contains(*key)) {
            assert!(
                Instant::now() < deadline,
                "{until:?} never heard under {form}: {:?}",
                heard.lock().unwrap()
            );
            put_each(&dialler);
            std::thread::sleep(Duration::from_millis(20));
        }
        for _ in 0..5 {
            put_each(&dialler);
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(100));
        let _ = z_undeclare_subscriber(
            (&mut sub as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>(),
        );
        let heard = heard.lock().unwrap().clone();
        close_session(dialler);
        close_session(listener);
        heard
    }
}

/// Under `shared` the dialler names the two keys the dictionary covers by its ids, which the
/// listener holds no dictionary to read: it hears the uncovered key alone. Turned red by a put
/// that sends its key as the text whatever the link's form.
#[test]
fn a_put_names_a_covered_key_by_its_id_on_a_shared_link() {
    let heard = heard_under("shared", &[UNCOVERED]);
    assert_eq!(
        heard,
        BTreeSet::from([UNCOVERED.to_owned()]),
        "the covered keys went by their ids"
    );
}

/// CONTROL: under `literal` every key goes as its text and the listener hears all three, so the
/// silence above is the form's and not a harness that delivers nothing.
#[test]
fn a_put_names_every_key_by_its_text_on_a_literal_link() {
    let heard = heard_under("literal", &KEYS);
    assert_eq!(heard, KEYS.iter().map(|key| key.to_string()).collect());
}
