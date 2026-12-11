// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A reply names the session and the queryable that answered it, and the querier reads them back
//! (`z_reply_replier_id`), between two sessions of this library over TCP: the answering
//! session's zid and the entity id `z_queryable_id` answers, as upstream's queryable names
//! itself on every reply. Held for a sample, a delete and an error answered inside the callback,
//! and for a sample answered later through a query the callback kept (`z_query_clone`), which
//! leaves on the kept query's route. The replier is never the asking session: a querier that
//! named itself, or read the sample's source, would read the asker's zid or none.

// `z_reply_replier_id`, `z_queryable_id` and `z_entity_global_id_t` are unstable upstream and
// here, so the no-unstable arm has nothing to drive.
#![cfg(not(feature = "zenoh-c-no-unstable-api"))]
#![cfg(all(feature = "peer", feature = "query", feature = "queryable"))]

use std::ffi::{c_void, CStr, CString};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_c::abi::{
    z_loaned_query_t, z_loaned_reply_t, z_moved_bytes_t, z_moved_closure_query_t,
    z_moved_closure_reply_t, z_moved_config_t, z_moved_query_t, z_moved_queryable_t,
    z_moved_session_t, z_owned_bytes_t, z_owned_closure_query_t, z_owned_closure_reply_t,
    z_owned_config_t, z_owned_query_t, z_owned_queryable_t, z_owned_session_t, z_view_keyexpr_t,
};
use wz_capi_c::bytes::z_bytes_copy_from_str;
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::entity::z_entity_global_id_t;
use wz_capi_c::get::{
    z_closure_reply, z_get, z_get_options_default, z_get_options_t, z_reply_replier_id,
};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::query::{
    z_closure_query, z_declare_queryable, z_query_clone, z_query_drop, z_query_keyexpr,
    z_query_loan, z_query_reply, z_query_reply_del, z_query_reply_err, z_queryable_id,
    z_queryable_loan, z_undeclare_queryable,
};
use wz_capi_c::result::Z_OK;
use wz_capi_c::session::{z_close, z_open, z_session_drop, z_session_loan, z_session_loan_mut};
use wz_capi_c::zid::{z_id_t, z_info_zid};
use wz_host_test_support::free_port;

const KEY: &CStr = c"demo/replier/c";
const BARRIER: Duration = Duration::from_secs(10);

/// How the queryable answers the next query.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Arm {
    Sample,
    Delete,
    Error,
    /// Keep the query and answer nothing inside the callback.
    Kept,
}

/// What the answering session's queryable does next, and the query it kept.
struct Answering {
    arm: Mutex<Arm>,
    kept: Mutex<Option<z_owned_query_t>>,
}

// SAFETY: the kept query is an owned handle the ABI hands to any thread, as zenoh-c's
// `z_query_clone` does; it is reached through the mutex alone.
unsafe impl Send for Answering {}
unsafe impl Sync for Answering {}

unsafe fn answer_sample(query: *const z_loaned_query_t) {
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_str(&mut payload, c"answer".as_ptr()),
        Z_OK
    );
    assert_eq!(
        z_query_reply(
            query,
            z_query_keyexpr(query),
            (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
}

unsafe extern "C" fn on_query(query: *mut z_loaned_query_t, context: *mut c_void) {
    let answering = &*(context as *const Answering);
    let arm = *answering.arm.lock().unwrap();
    match arm {
        Arm::Sample => answer_sample(query),
        Arm::Delete => {
            assert_eq!(
                z_query_reply_del(query, z_query_keyexpr(query), std::ptr::null_mut()),
                Z_OK
            );
        }
        Arm::Error => {
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(
                z_bytes_copy_from_str(&mut payload, c"refused".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_query_reply_err(
                    query,
                    (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
        }
        Arm::Kept => {
            let mut copy: z_owned_query_t = std::mem::zeroed();
            z_query_clone(&mut copy, query);
            assert!(!z_query_loan(&copy).is_null(), "the query is kept");
            *answering.kept.lock().unwrap() = Some(copy);
        }
    }
}

unsafe extern "C" fn on_query_drop(context: *mut c_void) {
    drop(Arc::from_raw(context as *const Answering));
}

/// What one get's replies named as their repliers (`None` for a reply that named none), and
/// whether the get is over.
#[derive(Default)]
struct Asked {
    repliers: Vec<Option<z_entity_global_id_t>>,
    done: bool,
}

unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    let asked = &*(context as *const Mutex<Asked>);
    let mut id: z_entity_global_id_t = std::mem::zeroed();
    let named = z_reply_replier_id(reply, &mut id);
    asked.lock().unwrap().repliers.push(named.then_some(id));
}

unsafe extern "C" fn on_reply_drop(context: *mut c_void) {
    let asked = Arc::from_raw(context as *const Mutex<Asked>);
    asked.lock().unwrap().done = true;
}

/// A session that listens on or connects to `endpoint` (`role` is the config key), with
/// multicast scouting off so it talks only to the other session of the test.
unsafe fn open(role: &str, endpoint: &str) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in [
        ("scouting/multicast/enabled".to_owned(), "false".to_owned()),
        (role.to_owned(), format!("[\"{endpoint}\"]")),
    ] {
        let key = CString::new(key).unwrap();
        let value = CString::new(value).unwrap();
        assert_eq!(
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(
            &mut session,
            (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            std::ptr::null(),
        ),
        Z_OK
    );
    session
}

unsafe fn close(session: &mut z_owned_session_t) {
    z_close(z_session_loan_mut(session), std::ptr::null_mut());
    z_session_drop((session as *mut z_owned_session_t).cast::<z_moved_session_t>());
}

/// Ask [`KEY`] from `session`; what the get's replies named, shared with its closure.
unsafe fn ask(session: &z_owned_session_t) -> Arc<Mutex<Asked>> {
    let asked = Arc::new(Mutex::new(Asked::default()));
    let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
    z_closure_reply(
        &mut closure,
        Some(on_reply),
        Some(on_reply_drop),
        Arc::into_raw(Arc::clone(&asked)) as *mut c_void,
    );
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
    let mut options: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut options);
    // Past every wait below, so a get ends by its Final and never by its timeout.
    options.timeout_ms = 60_000;
    assert_eq!(
        z_get(
            z_session_loan(session),
            z_view_keyexpr_loan(&view),
            std::ptr::null(),
            (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
            &mut options,
        ),
        Z_OK
    );
    asked
}

/// Wait until `ready` holds of what the get's replies named.
fn wait_for(asked: &Mutex<Asked>, what: &str, ready: impl Fn(&Asked) -> bool) {
    let deadline = Instant::now() + BARRIER;
    while !ready(&asked.lock().unwrap()) {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_reply_names_the_session_and_the_queryable_that_answered_it() {
    let endpoint = format!("tcp/127.0.0.1:{}", free_port());
    // SAFETY: fresh configs, sessions and handles, each released before the test ends; the
    // queryable's context is freed once by its drop, each get's by its own.
    unsafe {
        let mut answering_session = open("listen/endpoints", &endpoint);
        let mut asker = open("connect/endpoints", &endpoint);
        let answering = Arc::new(Answering {
            arm: Mutex::new(Arm::Sample),
            kept: Mutex::new(None),
        });
        let mut closure: z_owned_closure_query_t = std::mem::zeroed();
        z_closure_query(
            &mut closure,
            Some(on_query),
            Some(on_query_drop),
            Arc::into_raw(Arc::clone(&answering)) as *mut c_void,
        );
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&answering_session),
                &mut queryable,
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut z_owned_closure_query_t).cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        let replier: z_id_t = z_info_zid(z_session_loan(&answering_session));
        let asking: z_id_t = z_info_zid(z_session_loan(&asker));
        assert_ne!(replier.id, asking.id, "CONTROL: two sessions, two zids");
        let queryable_id = z_queryable_id(z_queryable_loan(&queryable));
        assert_eq!(
            queryable_id.zid.id, replier.id,
            "the queryable is the answering session's"
        );

        // Until the asker has heard the queryable, a get completes with no reply.
        let deadline = Instant::now() + BARRIER;
        let first = loop {
            let asked = ask(&asker);
            wait_for(&asked, "the get never completed", |asked| asked.done);
            if !asked.lock().unwrap().repliers.is_empty() {
                break asked;
            }
            assert!(
                Instant::now() < deadline,
                "no get ever reached the queryable"
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        let named = |asked: &Mutex<Asked>, arm: Arm| {
            let repliers = asked.lock().unwrap().repliers.clone();
            assert_eq!(repliers.len(), 1, "{arm:?}: one reply");
            let id = repliers[0].unwrap_or_else(|| panic!("{arm:?}: the reply names its replier"));
            assert_eq!(id.zid.id, replier.id, "{arm:?}: the answering session");
            assert_eq!(
                id.eid, queryable_id.eid,
                "{arm:?}: the entity id z_queryable_id answers"
            );
        };
        named(&first, Arm::Sample);

        for arm in [Arm::Delete, Arm::Error] {
            *answering.arm.lock().unwrap() = arm;
            let asked = ask(&asker);
            wait_for(&asked, "the get never completed", |asked| asked.done);
            named(&asked, arm);
        }

        // A query the callback kept is answered later, on the kept query's route, and the get
        // ends when the copy is let go of.
        *answering.arm.lock().unwrap() = Arm::Kept;
        let asked = ask(&asker);
        let deadline = Instant::now() + BARRIER;
        let mut copy = loop {
            if let Some(copy) = answering.kept.lock().unwrap().take() {
                break copy;
            }
            assert!(
                Instant::now() < deadline,
                "the query never reached the queryable"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        answer_sample(z_query_loan(&copy));
        z_query_drop((&mut copy as *mut z_owned_query_t).cast::<z_moved_query_t>());
        wait_for(&asked, "the kept query never ended", |asked| asked.done);
        named(&asked, Arm::Kept);

        z_undeclare_queryable(
            (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>(),
        );
        close(&mut asker);
        close(&mut answering_session);
    }
}
