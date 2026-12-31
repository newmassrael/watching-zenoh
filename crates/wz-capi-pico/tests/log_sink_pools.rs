// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The object pools released beside the library's own log (`zext_object_pool_release`,
//! `zext_log_set_callback`): the pools hold the log while the program's sink is set on it.
//!
//! One test, in a process of its own: whether the pools can be released is the process's, so an
//! object or a session any other test holds, or left as it failed, would answer in its place.

use wz_test_panics as _;

use std::ffi::{c_void, CStr};
use std::sync::{Mutex, PoisonError};

use wz_capi_pico::log_sink::{
    zext_log_record_t, zext_log_set_callback, zext_log_set_level, zext_log_sink_t,
    ZEXT_LOG_LEVEL_WARN,
};
use wz_capi_pico::object_pool::zext_object_pool_release;
use wz_capi_pico::result::{Z_EINVAL, Z_OK};

/// The target the test writes its own records to.
const TARGET: &str = "sink-test";

/// The messages of the test's own records handed to a sink.
type Kept = Mutex<Vec<String>>;

/// The sink's `write`: keep the message of a record of the test's own.
unsafe extern "C" fn keep(context: *mut c_void, record: *const zext_log_record_t) {
    // SAFETY: the context is a `Kept` of the test's, which outlives its sink, and the record the
    // library's for the call, its texts NUL-terminated.
    let (kept, module, message) = unsafe {
        let record = &*record;
        (
            &*context.cast_const().cast::<Kept>(),
            CStr::from_ptr(record.module),
            CStr::from_ptr(record.message),
        )
    };
    if module.to_bytes() == TARGET.as_bytes() {
        let message = message.to_string_lossy().into_owned();
        kept.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(message);
    }
}

/// Set a sink that keeps its records in `kept`, or none.
fn set(kept: Option<&'static Kept>) {
    let sink = kept.map(|kept| zext_log_sink_t {
        struct_size: size_of::<zext_log_sink_t>(),
        context: std::ptr::from_ref(kept).cast_mut().cast(),
        write: Some(keep),
        drop: None,
    });
    let at = sink.as_ref().map_or(std::ptr::null(), std::ptr::from_ref);
    // SAFETY: a table of its size, whose context stands for the process, or no sink.
    assert_eq!(unsafe { zext_log_set_callback(at) }, Z_OK);
}

/// Write `says` to the log, hand the log on, and read what `kept` holds then.
fn told(kept: &Kept, says: &str) -> Vec<String> {
    wz_session_core::diag_warn!(target: TARGET, "{says}");
    wz_session_core::diag::flush();
    kept.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The library's context holds the log: a release of the pools is refused while a sink is set on
/// it, records still reach the sink after the refusal, and once the sink is unset the release
/// gives the context up, the next sink reserving one again and reaching it. The CONTROL is a
/// release with no sink set. Turned red by a release that lets the log's memory go under its sink,
/// or a sink set after a release that reaches no log.
#[test]
fn the_pools_are_kept_while_a_sink_is_set_on_the_log_they_hold() {
    static KEPT: [Kept; 2] = [const { Mutex::new(Vec::new()) }; 2];
    let [first, again] = &KEPT;
    assert_eq!(zext_object_pool_release(), Z_OK, "CONTROL: nothing is held");
    set(Some(first));
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    assert_eq!(zext_object_pool_release(), Z_EINVAL, "a sink is set");
    assert_eq!(told(first, "after the refusal"), ["after the refusal"]);
    set(None);
    assert_eq!(zext_object_pool_release(), Z_OK, "no sink is set");
    set(Some(again));
    assert_eq!(told(again, "in the next context"), ["in the next context"]);
    set(None);
}
