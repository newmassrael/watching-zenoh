// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What every door that states a QoS option of a C enum does with a value the enum does not name,
//! through the exported `z_*` symbols: it refuses the call with `Z_EINVAL` and sends and declares
//! nothing, in every build and on every session. Each field is read once, where the call is made,
//! into the value it names; a publisher's are read where it is declared, so its puts read none.
//! The CONTROL of each door is its default options, which every session takes.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_int, c_void, CStr};
use std::sync::{Arc, Mutex};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_len, z_bytes_move, z_closure_sample, z_closure_sample_move,
    z_config_default, z_congestion_control_t, z_declare_publisher, z_declare_subscriber, z_delete,
    z_delete_options_default, z_delete_options_t, z_loaned_sample_t, z_owned_bytes_t,
    z_owned_config_t, z_owned_publisher_t, z_owned_session_t, z_owned_subscriber_t, z_priority_t,
    z_publisher_drop, z_publisher_move, z_publisher_options_default, z_publisher_options_t, z_put,
    z_put_options_default, z_put_options_t, z_sample_congestion_control, z_sample_payload,
    z_session_loan, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, ZResult, Z_EINVAL, Z_OK,
};

use crate::streams::Streams;
use crate::world::World;

/// Congestion controls zenoh-pico's enum does not name: it names DROP (0) and BLOCK (1)
/// (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @ `Z_CONGESTION_CONTROL_BLOCK = 1,`).
const CONGESTION: [z_congestion_control_t; 3] = [2, 3, 7];
/// Priorities zenoh-pico's enum does not name: it names 1 (real time) to 7 (background); 0 is
/// zenoh's own control traffic, which no option states.
const PRIORITY: [z_priority_t; 3] = [0, 8, 0x7f];
/// Reliabilities zenoh-pico's enum does not name: it names RELIABLE (0) and BEST_EFFORT (1).
#[cfg(feature = "unstable-api")]
const RELIABILITY: [wz_capi_pico::z_reliability_t; 2] = [2, 7];

const KEY: &CStr = c"demo/enum/options";

/// The key of every call here.
unsafe fn key() -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
    view
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// A put of `text` on [`KEY`] whose default options `change` changes.
unsafe fn put(
    session: &z_owned_session_t,
    change: &dyn Fn(&mut z_put_options_t),
    text: &CStr,
) -> ZResult {
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    change(&mut options);
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&key()),
        z_bytes_move(&mut payload),
        &options,
    )
}

/// A delete of [`KEY`] whose default options `change` changes.
unsafe fn delete(session: &z_owned_session_t, change: &dyn Fn(&mut z_delete_options_t)) -> ZResult {
    let mut options: z_delete_options_t = std::mem::zeroed();
    z_delete_options_default(&mut options);
    change(&mut options);
    z_delete(
        z_session_loan(session),
        z_view_keyexpr_loan(&key()),
        &options,
    )
}

/// A publisher declared with the default options `change` changes, and one put of it where it is
/// declared; let go of after the put.
unsafe fn publisher(
    session: &z_owned_session_t,
    change: &dyn Fn(&mut z_publisher_options_t),
) -> ZResult {
    use wz_capi_pico::{z_publisher_loan, z_publisher_put, z_publisher_put_options_default};
    let mut options: z_publisher_options_t = std::mem::zeroed();
    z_publisher_options_default(&mut options);
    change(&mut options);
    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
    let code = z_declare_publisher(
        z_session_loan(session),
        &mut publisher,
        z_view_keyexpr_loan(&key()),
        &options,
    );
    if code == Z_OK {
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut payload, c"p".as_ptr()), Z_OK);
        let mut put = std::mem::zeroed();
        z_publisher_put_options_default(&mut put);
        assert_eq!(
            z_publisher_put(
                z_publisher_loan(&publisher),
                z_bytes_move(&mut payload),
                &put
            ),
            Z_OK,
            "a declared publisher's put"
        );
        z_publisher_drop(z_publisher_move(&mut publisher));
    }
    code
}

#[cfg(feature = "query")]
unsafe extern "C" fn on_reply(_reply: *mut wz_capi_pico::z_loaned_reply_t, _context: *mut c_void) {}

/// A get whose default options `change` changes.
#[cfg(feature = "query")]
unsafe fn get(
    session: &z_owned_session_t,
    change: &dyn Fn(&mut wz_capi_pico::z_get_options_t),
) -> ZResult {
    use wz_capi_pico::{
        z_closure_reply, z_closure_reply_move, z_get, z_get_options_default, z_get_options_t,
        z_owned_closure_reply_t,
    };
    let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(&mut closure, Some(on_reply), None, std::ptr::null_mut()),
        Z_OK
    );
    let mut options: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut options);
    change(&mut options);
    z_get(
        z_session_loan(session),
        z_view_keyexpr_loan(&key()),
        std::ptr::null(),
        z_closure_reply_move(&mut closure),
        &mut options,
    )
}

/// A querier declared with the default options `change` changes, let go of where it was declared.
#[cfg(feature = "query")]
unsafe fn querier(
    session: &z_owned_session_t,
    change: &dyn Fn(&mut wz_capi_pico::z_querier_options_t),
) -> ZResult {
    use wz_capi_pico::{
        z_declare_querier, z_owned_querier_t, z_querier_move, z_querier_options_default,
        z_querier_options_t, z_undeclare_querier,
    };
    let mut options: z_querier_options_t = std::mem::zeroed();
    z_querier_options_default(&mut options);
    change(&mut options);
    let mut querier: z_owned_querier_t = std::mem::zeroed();
    let code = z_declare_querier(
        z_session_loan(session),
        &mut querier,
        z_view_keyexpr_loan(&key()),
        &mut options,
    );
    if code == Z_OK {
        assert_eq!(z_undeclare_querier(z_querier_move(&mut querier)), Z_OK);
    }
    code
}

/// An advanced publisher with a cache declared with the default options `change` changes; let go
/// of where it was declared.
#[cfg(feature = "advanced")]
unsafe fn advanced(
    session: &z_owned_session_t,
    change: &dyn Fn(&mut wz_capi_pico::advanced::ze_advanced_publisher_options_t),
) -> ZResult {
    use wz_capi_pico::advanced::{
        ze_advanced_publisher_drop, ze_advanced_publisher_move,
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_declare_advanced_publisher, ze_owned_advanced_publisher_t,
    };
    let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    change(&mut options);
    let mut declared: ze_owned_advanced_publisher_t = std::mem::zeroed();
    let code = ze_declare_advanced_publisher(
        z_session_loan(session),
        &mut declared,
        z_view_keyexpr_loan(&key()),
        &options,
    );
    if code == Z_OK {
        ze_advanced_publisher_drop(ze_advanced_publisher_move(&mut declared));
    }
    code
}

/// Every door of the build answers each field it states, set to each value outside its enum, with
/// `Z_EINVAL`, and its default options, the CONTROL, with `Z_OK`.
unsafe fn every_door_refuses_what_no_enum_names(session: &z_owned_session_t) {
    assert_eq!(put(session, &|_| (), c"x"), Z_OK, "CONTROL: z_put");
    assert_eq!(delete(session, &|_| ()), Z_OK, "CONTROL: z_delete");
    assert_eq!(
        publisher(session, &|_| ()),
        Z_OK,
        "CONTROL: z_declare_publisher"
    );
    for value in CONGESTION {
        let want = (Z_EINVAL, value);
        assert_eq!(
            (put(session, &|o| o.congestion_control = value, c"x"), value),
            want,
            "z_put"
        );
        assert_eq!(
            (delete(session, &|o| o.congestion_control = value), value),
            want,
            "z_delete"
        );
        assert_eq!(
            (publisher(session, &|o| o.congestion_control = value), value),
            want,
            "z_declare_publisher"
        );
    }
    for value in PRIORITY {
        let want = (Z_EINVAL, value);
        assert_eq!(
            (put(session, &|o| o.priority = value, c"x"), value),
            want,
            "z_put"
        );
        assert_eq!(
            (delete(session, &|o| o.priority = value), value),
            want,
            "z_delete"
        );
        assert_eq!(
            (publisher(session, &|o| o.priority = value), value),
            want,
            "z_declare_publisher"
        );
    }
    #[cfg(feature = "unstable-api")]
    for value in RELIABILITY {
        let want = (Z_EINVAL, value);
        assert_eq!(
            (put(session, &|o| o.reliability = value, c"x"), value),
            want,
            "z_put"
        );
        assert_eq!(
            (delete(session, &|o| o.reliability = value), value),
            want,
            "z_delete"
        );
        assert_eq!(
            (publisher(session, &|o| o.reliability = value), value),
            want,
            "z_declare_publisher"
        );
    }
    #[cfg(feature = "query")]
    {
        assert_eq!(get(session, &|_| ()), Z_OK, "CONTROL: z_get");
        assert_eq!(
            querier(session, &|_| ()),
            Z_OK,
            "CONTROL: z_declare_querier"
        );
        for value in CONGESTION {
            let want = (Z_EINVAL, value);
            assert_eq!(
                (get(session, &|o| o.congestion_control = value), value),
                want,
                "z_get"
            );
            assert_eq!(
                (querier(session, &|o| o.congestion_control = value), value),
                want,
                "z_declare_querier"
            );
        }
        for value in PRIORITY {
            let want = (Z_EINVAL, value);
            assert_eq!(
                (get(session, &|o| o.priority = value), value),
                want,
                "z_get"
            );
            assert_eq!(
                (querier(session, &|o| o.priority = value), value),
                want,
                "z_declare_querier"
            );
        }
        // A target names BEST_MATCHING (0), ALL (1) and ALL_COMPLETE (2); a consolidation AUTO
        // (-1) to LATEST (2); the replies a query accepts ANY (0) and MATCHING_QUERY (1).
        assert_eq!(get(session, &|o| o.target = 3), Z_EINVAL, "z_get: target");
        assert_eq!(
            get(session, &|o| o.consolidation.mode = 3),
            Z_EINVAL,
            "z_get: consolidation"
        );
        assert_eq!(
            get(session, &|o| o.accept_replies = 2),
            Z_EINVAL,
            "z_get: accept_replies"
        );
        assert_eq!(
            querier(session, &|o| o.target = 3),
            Z_EINVAL,
            "z_declare_querier: target"
        );
        assert_eq!(
            querier(session, &|o| o.consolidation.mode = 3),
            Z_EINVAL,
            "z_declare_querier: consolidation"
        );
        assert_eq!(
            querier(session, &|o| o.accept_replies = 2),
            Z_EINVAL,
            "z_declare_querier: accept_replies"
        );
    }
    #[cfg(feature = "advanced")]
    {
        assert_eq!(
            advanced(session, &|_| ()),
            Z_OK,
            "CONTROL: ze_declare_advanced_publisher"
        );
        for value in CONGESTION {
            assert_eq!(
                advanced(session, &|o| o.publisher_options.congestion_control = value),
                Z_EINVAL,
                "ze_declare_advanced_publisher, its publisher: {value}"
            );
            assert_eq!(
                advanced(session, &|o| o.cache.congestion_control = value),
                Z_EINVAL,
                "ze_declare_advanced_publisher, its cache: {value}"
            );
        }
        for value in PRIORITY {
            assert_eq!(
                advanced(session, &|o| o.publisher_options.priority = value),
                Z_EINVAL,
                "ze_declare_advanced_publisher, its publisher: {value}"
            );
            assert_eq!(
                advanced(session, &|o| o.cache.priority = value),
                Z_EINVAL,
                "ze_declare_advanced_publisher, its cache: {value}"
            );
        }
    }
}

/// What a subscriber heard: each sample's payload length and congestion control, the context of
/// its closure.
type Heard = Mutex<Vec<(usize, c_int)>>;

/// zenoh-pico's BLOCK as a sample's accessor answers it.
const BLOCK: c_int = 1;

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let heard = &*context.cast::<Heard>();
    heard.lock().unwrap().push((
        z_bytes_len(z_sample_payload(sample)),
        z_sample_congestion_control(sample),
    ));
}

/// Each door of a session refuses every field set to a value outside its enum, and takes its
/// default options. Turned red by a field read through a conversion that takes every value, as
/// zenoh-pico's own does (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_qos_t qos = _z_n_qos_make(is_express, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK, priority);`).
#[test]
fn every_door_refuses_an_option_outside_its_enum() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: a fresh config, which the open consumes.
    let session = unsafe { streams.open_listening(&world, &mut config()) };
    // SAFETY: a session open until its close below.
    unsafe { every_door_refuses_what_no_enum_names(&session) };
    world.close(session);
}

/// A put or a delete refused for an option outside its enum reaches no subscriber across the link,
/// and the BLOCK put after them, the CONTROL, does, as it was stated. Turned red by a refusal made
/// once the write is sent, or a value sent in the place of one the enum names.
#[test]
fn a_write_refused_for_its_options_is_not_sent() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: fresh configs, which the opens consume; every pointer is live for its call.
    unsafe {
        let listener = streams.open_listening(&world, &mut config());
        let heard = Arc::new(Heard::default());
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_sample),
                None,
                Arc::as_ptr(&heard).cast_mut().cast(),
            ),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*listener),
                &mut subscriber,
                z_view_keyexpr_loan(&key()),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        let writer = streams.open_dialling(&world, &mut config());
        world.until("the writer's link is up", || world.faces_up(&writer) == 1);

        for value in CONGESTION {
            assert_eq!(
                put(&writer, &|o| o.congestion_control = value, c"xx"),
                Z_EINVAL
            );
            assert_eq!(delete(&writer, &|o| o.congestion_control = value), Z_EINVAL);
            world.for_ms(20);
        }
        for value in PRIORITY {
            assert_eq!(put(&writer, &|o| o.priority = value, c"xxx"), Z_EINVAL);
            assert_eq!(delete(&writer, &|o| o.priority = value), Z_EINVAL);
            world.for_ms(20);
        }
        assert_eq!(
            put(&writer, &|o| o.congestion_control = BLOCK as _, c"x"),
            Z_OK,
            "CONTROL"
        );
        world.until("the CONTROL is heard", || {
            heard.lock().unwrap().iter().any(|(len, _)| *len == 1)
        });
        assert_eq!(*heard.lock().unwrap(), vec![(1, BLOCK)]);

        assert_eq!(
            z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
            Z_OK
        );
        world.close(writer);
        world.close(listener);
    }
}
