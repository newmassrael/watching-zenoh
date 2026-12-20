// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A reply names the session that answered it, and the querier reads it back
//! (`z_reply_replier_id`), between two sessions of this library, on whichever engine
//! the build runs: the answering session's zid with entity id 0, as zenoh-pico names itself on
//! every reply it sends. Held for a sample, a delete and an error answered inside the callback,
//! and for a sample answered later through a query the callback kept (`z_query_clone`), which
//! leaves on the kept query's route. The replier is never the asking session: a querier that
//! named itself, or read the sample's source, would read the asker's zid or none.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "unstable-api",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr};
use std::sync::{Arc, Mutex};

use wz_capi_pico::entity::z_entity_global_id_t;
use wz_capi_pico::zid::{z_id_t, z_info_zid};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_query, z_closure_query_move, z_closure_reply,
    z_closure_reply_move, z_config_default, z_declare_queryable, z_get, z_get_options_default,
    z_get_options_t, z_loaned_query_t, z_loaned_reply_t, z_owned_config_t, z_owned_query_t,
    z_owned_queryable_t, z_owned_session_t, z_query_clone, z_query_drop, z_query_keyexpr,
    z_query_loan, z_query_move, z_query_reply, z_query_reply_del, z_query_reply_err,
    z_queryable_move, z_reply_replier_id, z_session_loan, z_undeclare_queryable,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, Z_OK,
};

use crate::streams::Streams;
use crate::world::World;

const KEY: &CStr = c"demo/replier/q";
/// How many gets may complete empty before one reaches the queryable.
const ASKS: usize = 100;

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

// SAFETY: the kept query is an owned handle the ABI hands to any thread, as pico's
// `z_query_take_from_loaned` does; it is reached through the mutex alone.
unsafe impl Send for Answering {}
unsafe impl Sync for Answering {}

unsafe fn answer_sample(query: *const z_loaned_query_t) {
    let mut payload = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_str(&mut payload, c"answer".as_ptr()),
        Z_OK
    );
    assert_eq!(
        z_query_reply(
            query,
            z_query_keyexpr(query),
            z_bytes_move(&mut payload),
            std::ptr::null()
        ),
        Z_OK
    );
}

unsafe extern "C" fn on_query(query: *const z_loaned_query_t, context: *mut c_void) {
    let answering = &*(context as *const Answering);
    let arm = *answering.arm.lock().unwrap();
    match arm {
        Arm::Sample => answer_sample(query),
        Arm::Delete => {
            assert_eq!(
                z_query_reply_del(query, z_query_keyexpr(query), std::ptr::null()),
                Z_OK
            );
        }
        Arm::Error => {
            let mut payload = std::mem::zeroed();
            assert_eq!(
                z_bytes_copy_from_str(&mut payload, c"refused".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_query_reply_err(query, z_bytes_move(&mut payload), std::ptr::null()),
                Z_OK
            );
        }
        Arm::Kept => {
            let mut copy: z_owned_query_t = std::mem::zeroed();
            assert_eq!(z_query_clone(&mut copy, query), Z_OK);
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

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// Ask [`KEY`] from `session`; what the get's replies named, shared with its closure.
unsafe fn ask(session: &z_owned_session_t) -> Arc<Mutex<Asked>> {
    let asked = Arc::new(Mutex::new(Asked::default()));
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(
            &mut closure,
            Some(on_reply),
            Some(on_reply_drop),
            Arc::into_raw(Arc::clone(&asked)) as *mut c_void,
        ),
        Z_OK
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
            z_closure_reply_move(&mut closure),
            &mut options,
        ),
        Z_OK
    );
    asked
}

/// Turn the world until the get is over.
fn wait_done(world: &World, asked: &Mutex<Asked>, what: &str) {
    world.until(what, || asked.lock().unwrap().done);
}

#[test]
fn a_reply_names_the_session_that_answered_it() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: fresh configs, sessions and handles, each released before the test ends; the
    // queryable's context is freed once by its drop, each get's by its own.
    unsafe {
        let answering_session = streams.open_listening(&world, &mut config());
        let asker = streams.open_dialling(&world, &mut config());
        // A get from a session with no link up is refused.
        world.until("the asker's link to come up", || world.faces_up(&asker) > 0);
        let answering = Arc::new(Answering {
            arm: Mutex::new(Arm::Sample),
            kept: Mutex::new(None),
        });
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_query(
                &mut closure,
                Some(on_query),
                Some(on_query_drop),
                Arc::into_raw(Arc::clone(&answering)) as *mut c_void,
            ),
            Z_OK
        );
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*answering_session),
                &mut queryable,
                z_view_keyexpr_loan(&view),
                z_closure_query_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        let replier: z_id_t = z_info_zid(z_session_loan(&*answering_session));
        let asking: z_id_t = z_info_zid(z_session_loan(&*asker));
        assert_ne!(replier.id, asking.id, "CONTROL: two sessions, two zids");

        // Until the asker has heard the queryable, a get completes with no reply.
        let mut asks = 0;
        let first = loop {
            let asked = ask(&asker);
            wait_done(&world, &asked, "the get completes");
            if !asked.lock().unwrap().repliers.is_empty() {
                break asked;
            }
            asks += 1;
            assert!(asks < ASKS, "no get ever reached the queryable");
            world.for_ms(50);
        };
        let named = |asked: &Mutex<Asked>, arm: Arm| {
            let repliers = asked.lock().unwrap().repliers.clone();
            assert_eq!(repliers.len(), 1, "{arm:?}: one reply");
            let id = repliers[0].unwrap_or_else(|| panic!("{arm:?}: the reply names its replier"));
            assert_eq!(id.zid.id, replier.id, "{arm:?}: the answering session");
            assert_eq!(
                id.eid, 0,
                "{arm:?}: entity id 0, as zenoh-pico names itself"
            );
        };
        named(&first, Arm::Sample);

        for arm in [Arm::Delete, Arm::Error] {
            *answering.arm.lock().unwrap() = arm;
            let asked = ask(&asker);
            wait_done(&world, &asked, "the get completes");
            named(&asked, arm);
        }

        // A query the callback kept is answered later, on the kept query's route, and the get
        // ends when the copy is let go of.
        *answering.arm.lock().unwrap() = Arm::Kept;
        let asked = ask(&asker);
        world.until("the query reaches the queryable", || {
            answering.kept.lock().unwrap().is_some()
        });
        let mut copy = answering
            .kept
            .lock()
            .unwrap()
            .take()
            .expect("the kept query");
        // The get's default consolidation hands its replies over at its Final, which leaves when
        // the copy is let go of.
        answer_sample(z_query_loan(&copy));
        z_query_drop(z_query_move(&mut copy));
        wait_done(&world, &asked, "the kept query ends");
        named(&asked, Arm::Kept);

        z_undeclare_queryable(z_queryable_move(&mut queryable));
        world.close(asker);
        world.close(answering_session);
    }
}
