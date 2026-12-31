// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program declares in the background, by every door that hands no handle back, on a session
//! of the simulated world (`crate::sim_world`) driven by the test: the session's drop ends it, and
//! nothing of it keeps the session's engine. The C ABI of zenoh-c asks the same of its own doors
//! (`wz-capi-c`, `src/session/coop_engine/tests/background.rs`).

use core::ffi::c_void;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::session::{engine_held, session_handle, EngineHold};
use crate::sim_world::World;
use crate::{
    z_closure_sample, z_declare_background_subscriber, z_loaned_keyexpr_t, z_loaned_session_t,
    z_session_loan, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, ZResult, Z_OK,
};

unsafe extern "C" fn count_drop(context: *mut c_void) {
    // SAFETY: a counter of the test's, which outlives every closure over it.
    unsafe { &*context.cast_const().cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

/// A closure made by its door, `$make`, whose drop `$drops` counts, moved into `$call`.
macro_rules! moved {
    ($make:path, $drops:expr, |$moved:ident| $call:expr) => {{
        let mut closure = core::mem::zeroed();
        let context = core::ptr::from_ref::<AtomicUsize>($drops).cast_mut().cast();
        assert_eq!($make(&mut closure, None, Some(count_drop), context), Z_OK);
        let $moved = core::ptr::from_mut(&mut closure).cast();
        $call
    }};
}

/// A door that declares in the background, on a session and a key, a closure whose drop is counted.
///
/// # Safety
/// The session and the key are live, and the count outlives the session.
type Door =
    unsafe fn(*const z_loaned_session_t, *const z_loaned_keyexpr_t, &AtomicUsize) -> ZResult;

unsafe fn subscriber(
    session: *const z_loaned_session_t,
    key: *const z_loaned_keyexpr_t,
    drops: &AtomicUsize,
) -> ZResult {
    // SAFETY: the caller's session and key, and a closure of this frame, moved in; null options are
    // the defaults.
    unsafe {
        moved!(z_closure_sample, drops, |moved| {
            z_declare_background_subscriber(session, key, moved, core::ptr::null())
        })
    }
}

#[cfg(feature = "queryable")]
unsafe fn queryable(
    session: *const z_loaned_session_t,
    key: *const z_loaned_keyexpr_t,
    drops: &AtomicUsize,
) -> ZResult {
    // SAFETY: as `subscriber`'s.
    unsafe {
        moved!(crate::query::z_closure_query, drops, |moved| {
            crate::query::z_declare_background_queryable(session, key, moved, core::ptr::null())
        })
    }
}

#[cfg(feature = "liveliness")]
unsafe fn liveliness(
    session: *const z_loaned_session_t,
    key: *const z_loaned_keyexpr_t,
    drops: &AtomicUsize,
) -> ZResult {
    // SAFETY: as `subscriber`'s.
    unsafe {
        moved!(z_closure_sample, drops, |moved| {
            crate::liveliness::z_liveliness_declare_background_subscriber(
                session,
                key,
                moved,
                core::ptr::null_mut(),
            )
        })
    }
}

unsafe fn link_events(
    session: *const z_loaned_session_t,
    _: *const z_loaned_keyexpr_t,
    drops: &AtomicUsize,
) -> ZResult {
    // SAFETY: as `subscriber`'s.
    unsafe {
        moved!(crate::connectivity::z_closure_link_event, drops, |moved| {
            crate::connectivity::z_declare_background_link_events_listener(
                session,
                moved,
                core::ptr::null_mut(),
            )
        })
    }
}

unsafe fn transport_events(
    session: *const z_loaned_session_t,
    _: *const z_loaned_keyexpr_t,
    drops: &AtomicUsize,
) -> ZResult {
    // SAFETY: as `subscriber`'s.
    unsafe {
        moved!(
            crate::connectivity::z_closure_transport_event,
            drops,
            |moved| {
                crate::connectivity::z_declare_background_transport_events_listener(
                    session,
                    moved,
                    core::ptr::null(),
                )
            }
        )
    }
}

#[cfg(feature = "advanced")]
unsafe fn advanced(
    session: *const z_loaned_session_t,
    key: *const z_loaned_keyexpr_t,
    drops: &AtomicUsize,
) -> ZResult {
    // SAFETY: as `subscriber`'s.
    unsafe {
        moved!(z_closure_sample, drops, |moved| {
            crate::advanced::ze_declare_background_advanced_subscriber(
                session,
                key,
                moved,
                core::ptr::null_mut(),
            )
        })
    }
}

/// The detection of publishers, declared through an advanced subscriber that goes before it.
#[cfg(feature = "advanced")]
unsafe fn detection(
    session: *const z_loaned_session_t,
    key: *const z_loaned_keyexpr_t,
    drops: &AtomicUsize,
) -> ZResult {
    use crate::advanced::*;
    let own = AtomicUsize::new(0);
    // SAFETY: as `subscriber`'s; the advanced subscriber is of this frame, let go of once.
    unsafe {
        let mut subscriber = ze_owned_advanced_subscriber_t::null_value();
        let declared = moved!(z_closure_sample, &own, |moved| {
            ze_declare_advanced_subscriber(
                session,
                &mut subscriber,
                key,
                moved,
                core::ptr::null_mut(),
            )
        });
        assert_eq!(declared, Z_OK);
        let code = moved!(z_closure_sample, drops, |moved| {
            ze_advanced_subscriber_detect_publishers_background(
                ze_advanced_subscriber_loan(&subscriber),
                moved,
                core::ptr::null_mut(),
            )
        });
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
        assert_eq!(own.load(Ordering::SeqCst), 1, "the subscriber went");
        code
    }
}

/// Every door that declares on a session in the background.
const DOORS: &[(&str, Door)] = &[
    ("a subscriber", subscriber),
    #[cfg(feature = "queryable")]
    ("a queryable", queryable),
    #[cfg(feature = "liveliness")]
    ("a liveliness subscriber", liveliness),
    ("a link listener", link_events),
    ("a transport listener", transport_events),
    #[cfg(feature = "advanced")]
    ("an advanced subscriber", advanced),
    #[cfg(feature = "advanced")]
    ("a detection of publishers", detection),
];

/// A declaration made in the background stands while its session does and goes with it: its closure
/// is dropped once, and the last holder of the engine lets go of it, which gives back what the
/// session took. Turned red by a door whose declaration keeps a count of the engine past the close,
/// which no program can give back, or retracts itself as the door returns.
#[test]
fn a_background_declaration_ends_with_its_session() {
    // SAFETY: a zeroed view is null, and the text is static.
    let key = unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
        key
    };
    let mut kept = Vec::new();
    for (name, declare) in DOORS {
        let world = World::new();
        let session = world.listening();
        let drops = AtomicUsize::new(0);
        // SAFETY: the node's session is live, the view outlives the call, and the count the session.
        let (engine, declared) = unsafe {
            let loaned = z_session_loan(session.place());
            let handle = session_handle(loaned).expect("an open session has its handle");
            let engine = EngineHold::weak(engine_held(handle));
            (engine, declare(loaned, z_view_keyexpr_loan(&key), &drops))
        };
        assert_eq!(declared, Z_OK, "{name}");
        world.turns_to_rest();
        let read = || drops.load(Ordering::SeqCst);
        assert_eq!(read(), 0, "{name} stands while its session does");
        world.end([session]);
        assert_eq!(read(), 1, "{name}'s closure went, once");
        if engine.hold().is_some() {
            kept.push(*name);
        }
    }
    assert!(kept.is_empty(), "the session's engine is kept by {kept:?}");
}
