// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A reply names the session and the queryable that answered it, and the querier reads them back
//! (`z_reply_replier_id`), between two sessions of this library: the answering session's zid and
//! the entity id `z_queryable_id` answers, as upstream's queryable names itself on every reply.
//! Held for a sample, a delete and an error answered inside the callback, and for a sample
//! answered later through a query the callback kept (`z_query_clone`), which leaves on the kept
//! query's route. The replier is never the asking session: a querier that named itself, or read
//! the sample's source, would read the asker's zid or none. The two sessions meet in the simulated
//! world behind this ABI (`crate::sim_world`), so each get is carried through before its replies
//! are read, with no wait on a clock. The non-default test legs of this crate filter on this
//! module's path.

use std::ffi::{c_void, CStr};
use std::sync::{Arc, Mutex};

use super::*;
use crate::abi::{
    z_loaned_query_t, z_loaned_reply_t, z_moved_bytes_t, z_moved_closure_query_t,
    z_moved_closure_reply_t, z_moved_query_t, z_moved_queryable_t, z_owned_bytes_t,
    z_owned_closure_query_t, z_owned_closure_reply_t, z_owned_query_t, z_owned_queryable_t,
    z_view_keyexpr_t,
};
use crate::bytes::z_bytes_copy_from_str;
use crate::entity::z_entity_global_id_t;
use crate::get::{
    z_closure_reply, z_get, z_get_options_default, z_get_options_t, z_reply_replier_id,
};
use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use crate::query::{
    z_closure_query, z_declare_queryable, z_query_clone, z_query_drop, z_query_keyexpr,
    z_query_loan, z_query_reply, z_query_reply_del, z_query_reply_err, z_queryable_id,
    z_queryable_loan, z_undeclare_queryable,
};
use crate::sim_world::World;
use crate::zid::{z_id_t, z_info_zid};

const KEY: &CStr = c"demo/replier/c";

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
    // Long past the test, so a get ends by its Final and never by its timeout.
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

/// Turned red by a reply that names no replier, names the asking session, or names an entity other
/// than the queryable that answered.
#[test]
fn a_reply_names_the_session_and_the_queryable_that_answered_it() {
    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let answering_session = world.opened(
        &[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", endpoint.clone()),
        ],
        "the answering session listens",
    );
    let asker = world.opened(
        &[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", endpoint),
        ],
        "the asking session dials it",
    );
    // SAFETY: every handle is a session of the world's or a local of the test's, used on this
    // thread and dropped by move; the queryable's context is freed once by its drop, each get's by
    // its own.
    unsafe {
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
                z_session_loan(&*answering_session),
                &mut queryable,
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut z_owned_closure_query_t).cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        // The link is up and the asker has heard the queryable.
        world.turns_to_rest();
        let replier: z_id_t = z_info_zid(z_session_loan(&*answering_session));
        let asking: z_id_t = z_info_zid(z_session_loan(&*asker));
        assert_ne!(replier.id, asking.id, "CONTROL: two sessions, two zids");
        let queryable_id = z_queryable_id(z_queryable_loan(&queryable));
        assert_eq!(
            queryable_id.zid.id, replier.id,
            "the queryable is the answering session's"
        );
        assert_ne!(queryable_id.eid, 0, "CONTROL: the queryable has an id");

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
        for arm in [Arm::Sample, Arm::Delete, Arm::Error] {
            *answering.arm.lock().unwrap() = arm;
            let asked = ask(&asker);
            world.turns_until("the get ends", || asked.lock().unwrap().done);
            named(&asked, arm);
        }

        // A query the callback kept is answered later, on the kept query's route, and the get
        // ends when the copy is let go of.
        *answering.arm.lock().unwrap() = Arm::Kept;
        let asked = ask(&asker);
        world.turns_to_rest();
        let mut copy = answering.kept.lock().unwrap().take().expect("a kept query");
        assert!(
            !asked.lock().unwrap().done,
            "CONTROL: the get waits for the kept query"
        );
        answer_sample(z_query_loan(&copy));
        z_query_drop((&mut copy as *mut z_owned_query_t).cast::<z_moved_query_t>());
        world.turns_until("the kept query ends", || asked.lock().unwrap().done);
        named(&asked, Arm::Kept);

        z_undeclare_queryable(
            (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>(),
        );
    }
    world.end([asker, answering_session]);
}
