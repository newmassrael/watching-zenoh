// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What every door that states a congestion control does with a value zenoh-pico's enum does not
//! name, through the exported `z_*` symbols. zenoh-pico judges none: it sends every value but
//! `Z_CONGESTION_CONTROL_BLOCK` as DROP (`vendor/zenoh-pico/src/net/primitives.c` @
//! `_z_qos_t qos = _z_n_qos_make(is_express, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK, priority);`).
//! A session whose `congestion-control-check` policy is off, the value a session opens at, takes
//! them as zenoh-pico does; one at on, which only a build with the capability of the same name
//! admits, refuses the call with `Z_EINVAL` and sends and declares nothing. The CONTROL of each
//! door is zenoh-pico's two values, which every session takes.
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
    z_owned_config_t, z_owned_publisher_t, z_owned_session_t, z_owned_subscriber_t,
    z_publisher_drop, z_publisher_move, z_publisher_options_default, z_publisher_options_t, z_put,
    z_put_options_default, z_put_options_t, z_sample_congestion_control, z_sample_payload,
    z_session_loan, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, ZResult, Z_EINVAL, Z_OK,
};

use crate::streams::Streams;
use crate::world::World;

/// zenoh-pico's `Z_CONGESTION_CONTROL_DROP` and `Z_CONGESTION_CONTROL_BLOCK`
/// (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @ `Z_CONGESTION_CONTROL_BLOCK = 1,`).
const NAMED: [z_congestion_control_t; 2] = [0, 1];
/// Values zenoh-pico's enum does not name.
const UNNAMED: [z_congestion_control_t; 3] = [2, 3, 7];

const KEY: &CStr = c"demo/congestion/check";

/// The key of every call here.
unsafe fn key() -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
    view
}

/// A config at its defaults, which state `congestion-control-check` off.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// A config at its defaults that states `congestion-control-check` at `value`, which the API layer
/// answers with `rc`.
#[cfg(feature = "config-policy")]
unsafe fn config_stating(value: &CStr, rc: ZResult) -> z_owned_config_t {
    let mut cfg = config();
    assert_eq!(
        wz_capi_pico::config_policy::zext_config_set_policy(
            wz_capi_pico::z_config_loan_mut(&mut cfg),
            c"congestion-control-check".as_ptr(),
            value.as_ptr(),
        ),
        rc,
        "congestion-control-check = {value:?}"
    );
    cfg
}

/// A put of `text` on [`KEY`] that states `congestion`.
unsafe fn put(
    session: &z_owned_session_t,
    congestion: z_congestion_control_t,
    text: &CStr,
) -> ZResult {
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.congestion_control = congestion;
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&key()),
        z_bytes_move(&mut payload),
        &options,
    )
}

/// A delete of [`KEY`] that states `congestion`.
unsafe fn delete(session: &z_owned_session_t, congestion: z_congestion_control_t) -> ZResult {
    let mut options: z_delete_options_t = std::mem::zeroed();
    z_delete_options_default(&mut options);
    options.congestion_control = congestion;
    z_delete(
        z_session_loan(session),
        z_view_keyexpr_loan(&key()),
        &options,
    )
}

/// A publisher declared with `congestion`, let go of where it was declared.
unsafe fn publisher(session: &z_owned_session_t, congestion: z_congestion_control_t) -> ZResult {
    let mut options: z_publisher_options_t = std::mem::zeroed();
    z_publisher_options_default(&mut options);
    options.congestion_control = congestion;
    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
    let code = z_declare_publisher(
        z_session_loan(session),
        &mut publisher,
        z_view_keyexpr_loan(&key()),
        &options,
    );
    if code == Z_OK {
        z_publisher_drop(z_publisher_move(&mut publisher));
    }
    code
}

#[cfg(feature = "query")]
unsafe extern "C" fn on_reply(_reply: *mut wz_capi_pico::z_loaned_reply_t, _context: *mut c_void) {}

/// A get that states `congestion`.
#[cfg(feature = "query")]
unsafe fn get(session: &z_owned_session_t, congestion: z_congestion_control_t) -> ZResult {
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
    options.congestion_control = congestion;
    z_get(
        z_session_loan(session),
        z_view_keyexpr_loan(&key()),
        std::ptr::null(),
        z_closure_reply_move(&mut closure),
        &mut options,
    )
}

/// A querier declared with `congestion`, let go of where it was declared.
#[cfg(feature = "query")]
unsafe fn querier(session: &z_owned_session_t, congestion: z_congestion_control_t) -> ZResult {
    use wz_capi_pico::{
        z_declare_querier, z_owned_querier_t, z_querier_move, z_querier_options_default,
        z_querier_options_t, z_undeclare_querier,
    };
    let mut options: z_querier_options_t = std::mem::zeroed();
    z_querier_options_default(&mut options);
    options.congestion_control = congestion;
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

/// An advanced publisher declared with `publisher` for its writes and, where `cache` is some, a
/// cache whose replies state it; let go of where it was declared.
#[cfg(feature = "advanced")]
unsafe fn advanced(
    session: &z_owned_session_t,
    publisher: z_congestion_control_t,
    cache: Option<z_congestion_control_t>,
) -> ZResult {
    use wz_capi_pico::advanced::{
        ze_advanced_publisher_drop, ze_advanced_publisher_move,
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_declare_advanced_publisher, ze_owned_advanced_publisher_t,
    };
    let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.publisher_options.congestion_control = publisher;
    if let Some(cache) = cache {
        options.cache.is_enabled = true;
        options.cache.congestion_control = cache;
    }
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

/// Every door of the build that states a congestion control, asked with `congestion`, answers
/// `want`.
unsafe fn every_door_answers(
    session: &z_owned_session_t,
    congestion: z_congestion_control_t,
    want: ZResult,
) {
    assert_eq!(put(session, congestion, c"x"), want, "z_put: {congestion}");
    assert_eq!(delete(session, congestion), want, "z_delete: {congestion}");
    assert_eq!(
        publisher(session, congestion),
        want,
        "z_declare_publisher: {congestion}"
    );
    #[cfg(feature = "query")]
    {
        assert_eq!(get(session, congestion), want, "z_get: {congestion}");
        assert_eq!(
            querier(session, congestion),
            want,
            "z_declare_querier: {congestion}"
        );
    }
    #[cfg(feature = "advanced")]
    {
        assert_eq!(
            advanced(session, congestion, None),
            want,
            "ze_declare_advanced_publisher: {congestion}"
        );
        assert_eq!(
            advanced(session, NAMED[0], Some(congestion)),
            want,
            "ze_declare_advanced_publisher, its cache: {congestion}"
        );
    }
}

/// On a session of `cfg`, every door takes zenoh-pico's two values and answers `want` for the
/// ones its enum does not name.
unsafe fn doors_of_a_session_answer(cfg: &mut z_owned_config_t, want: ZResult) {
    let world = World::new();
    let streams = Streams::new();
    let session = streams.open_listening(&world, cfg);
    for congestion in NAMED {
        every_door_answers(&session, congestion, Z_OK);
    }
    for congestion in UNNAMED {
        every_door_answers(&session, congestion, want);
    }
    world.close(session);
}

/// What a subscriber heard: each sample's payload length and congestion control, the context of
/// its closure.
type Heard = Mutex<Vec<(usize, c_int)>>;

/// zenoh-pico's two values as a sample's accessor answers them ([`NAMED`]).
const DROP: c_int = 0;
const BLOCK: c_int = 1;

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let heard = &*context.cast::<Heard>();
    heard.lock().unwrap().push((
        z_bytes_len(z_sample_payload(sample)),
        z_sample_congestion_control(sample),
    ));
}

/// A session of `writer` puts once with each value zenoh-pico's enum does not name, each put's
/// payload a length of its own, then the CONTROL, a BLOCK put of one byte: a subscriber across the
/// link hears the CONTROL, and before it each of the others as DROP where `sent`, and none of them
/// otherwise.
unsafe fn a_subscriber_hears(writer: &mut z_owned_config_t, sent: bool) {
    let world = World::new();
    let streams = Streams::new();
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
    let writer = streams.open_dialling(&world, writer);
    world.until("the writer's link is up", || world.faces_up(&writer) == 1);

    let want = if sent { Z_OK } else { Z_EINVAL };
    for (congestion, text) in UNNAMED.into_iter().zip([c"xx", c"xxx", c"xxxx"]) {
        assert_eq!(put(&writer, congestion, text), want, "{congestion}");
        world.for_ms(20);
    }
    assert_eq!(put(&writer, NAMED[1], c"x"), Z_OK, "CONTROL");
    world.until("the CONTROL is heard", || {
        heard.lock().unwrap().iter().any(|(len, _)| *len == 1)
    });
    let mut expected: Vec<(usize, c_int)> = Vec::new();
    if sent {
        expected.extend([(2, DROP), (3, DROP), (4, DROP)]);
    }
    expected.push((1, BLOCK));
    assert_eq!(*heard.lock().unwrap(), expected);

    assert_eq!(
        z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
        Z_OK
    );
    world.close(writer);
    world.close(listener);
}

/// A session that states nothing of the policy opens at zenoh-pico's `off` in every build, the
/// capability's too: each door takes a value zenoh-pico's enum does not name. Turned red by a check
/// that follows the build and not the session's policy (`congestion_admitted` in `src/qos.rs`).
#[test]
fn every_door_takes_an_unnamed_congestion_control_as_zenoh_pico_does() {
    let _program = crate::programs::admit();
    // SAFETY: a fresh config, which the open consumes.
    unsafe { doors_of_a_session_answer(&mut config(), Z_OK) };
}

/// A put of a value zenoh-pico's enum does not name is heard across the link as DROP. Turned red
/// by a value sent as BLOCK (`congestion_from_pico` in `src/qos.rs`), or one refused.
#[test]
fn an_unnamed_congestion_control_is_heard_as_drop() {
    let _program = crate::programs::admit();
    // SAFETY: a fresh config, which the open consumes.
    unsafe { a_subscriber_hears(&mut config(), true) };
}

/// In a build with the capability, each door of a session that states the policy `on` refuses a
/// value zenoh-pico's enum does not name and takes its two, while a session of the same build at
/// `off` takes every one. Turned red by a door that does not ask `congestion_admitted`
/// (`src/qos.rs`), or a check that ignores the session's policy.
#[cfg(all(feature = "config-policy", feature = "congestion-control-check"))]
#[test]
fn every_door_of_a_session_that_checks_refuses_an_unnamed_congestion_control() {
    let _program = crate::programs::admit();
    // SAFETY: fresh configs, which the opens consume.
    unsafe {
        doors_of_a_session_answer(&mut config_stating(c"on", Z_OK), Z_EINVAL);
        doors_of_a_session_answer(&mut config_stating(c"off", Z_OK), Z_OK);
    }
}

/// A put a session that states the policy `on` refuses reaches no subscriber, and the put after it
/// does. Turned red by a check made once the write is sent (`send_on_session` in
/// `src/pubsub.rs`).
#[cfg(all(feature = "config-policy", feature = "congestion-control-check"))]
#[test]
fn a_put_refused_for_its_congestion_control_is_not_sent() {
    let _program = crate::programs::admit();
    // SAFETY: a fresh config, which the open consumes.
    unsafe { a_subscriber_hears(&mut config_stating(c"on", Z_OK), false) };
}

/// In a build without the capability the policy's domain is `off` alone: a statement of `on` is
/// refused. Turned red by a domain that admits `on` where the build carries no code for it.
#[cfg(all(feature = "config-policy", not(feature = "congestion-control-check")))]
#[test]
fn a_build_without_the_capability_refuses_a_session_that_checks() {
    let _program = crate::programs::admit();
    // SAFETY: a fresh config, let go of here.
    unsafe {
        let mut cfg = config_stating(c"on", wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE);
        wz_capi_pico::z_config_drop(wz_capi_pico::z_config_move(&mut cfg));
    }
}
