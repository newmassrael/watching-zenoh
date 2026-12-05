// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put's or a delete's bounded retry for links that have no room for it (policy
//! `publisher-admission-retry`), stated as the `retry` bundle of a write door's options
//! (`crate::publication`, rule N1 of `docs/design/zext-conventions.md`).
//!
//! The retry is a value of two members, [`zext_retry_t`], whose zero is no retry, which makes
//! the write its upstream twin's. The engine offers the frame to its links without waiting for
//! room, and when none took it waits `delay_ms` and offers it again to those that had none, up to
//! `attempts` further passes; a publish that found no room on its last pass reached no link and
//! answers `Z_OK`, as a congestion drop does.
//!
//! The order of the refusals is the link-set doors' (`crate::link_sets`): the value first,
//! whatever the session (`attempts` or `delay_ms` zero or past its range, the other set, is
//! `Z_EINVAL`); then a session that is not there is `Z_ERR_NULL`; then the retry is
//! admitted by the session's own policy, as its open resolved it, and with the policy off the
//! door answers `ZEXT_ERR_POLICY_OFF`. An engine that cannot carry a retry out answers
//! `ZEXT_ERR_UNSUPPORTED`. Each refusal sends nothing, and what the call moved in (a payload,
//! the options' moved values) is consumed on every path, as the upstream call consumes it.
//!
//! A publisher's doors keep the same order, the publisher in the session's place: its handle
//! reaches the engine and not the session, so the publisher keeps, from its declaration, whether
//! its session's policy lets a publish state a retry (`PublisherBits`), the policy standing for the
//! session's life. A null publisher is `Z_ERR_NULL`, as its upstream twin answers it.
//!
//! A put the engine would send as a chain of fragments longer than a link's queue is one no send
//! that may not wait begins: a retry would reach that link only by waiting for room, so the engine
//! refuses it there by name and the door answers `ZEXT_ERR_UNSUPPORTED`, the links offered the put
//! before it in the same pass keeping what they took.

use wz_session_core::admission_retry::{self, AdmissionRetry, AdmissionRetryError};

use crate::door_links::DoorRetry;
use crate::publication::zext_retry_t;
use crate::result::{ZResult, ZEXT_ERR_POLICY_OFF, Z_EINVAL, Z_ERR_NULL};
use crate::session::z_loaned_session_t;

/// The retry `retry` states: none for its zero; `Z_EINVAL` for a member zero or past its range
/// beside one that is set.
pub(crate) fn retry_of(retry: zext_retry_t) -> Result<Option<AdmissionRetry>, ZResult> {
    if retry == zext_retry_t::default() {
        return Ok(None);
    }
    let attempts = u8::try_from(retry.attempts).map_err(|_| Z_EINVAL)?;
    let delay_ms = u16::try_from(retry.delay_ms).map_err(|_| Z_EINVAL)?;
    AdmissionRetry::new(attempts, delay_ms)
        .map(Some)
        .map_err(refusal)
}

/// The code a refused retry answers.
fn refusal(refused: AdmissionRetryError) -> ZResult {
    match refused {
        AdmissionRetryError::PolicyOff => ZEXT_ERR_POLICY_OFF,
        AdmissionRetryError::ZeroAttempts | AdmissionRetryError::ZeroDelay => Z_EINVAL,
    }
}

/// What `retry` states, admitted on the session `zs` names (see the module doc for the order),
/// as the door hands it to the body it shares with its upstream twin. No retry is the upstream
/// call's, which reads the session itself.
///
/// # Safety
/// `zs` must be null or a live loaned session.
pub(crate) unsafe fn admitted_on(zs: *const z_loaned_session_t, retry: zext_retry_t) -> DoorRetry {
    DoorRetry::of(retry_of(retry).and_then(|stated| {
        let Some(retry) = stated else {
            return Ok(None);
        };
        // SAFETY: the caller's.
        match unsafe { crate::session::session_handle(zs) } {
            Some(handle) => admission_retry::admit_by(Some(retry), &handle.ext.policy)
                .map(|()| Some(retry))
                .map_err(refusal),
            None => Err(Z_ERR_NULL),
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::publication::{zext_publisher_delete, zext_publisher_delete_options_t};
    use crate::pubsub::{z_loaned_publisher_t, z_publisher_delete_options_t};

    /// A retry of `attempts` further passes `delay_ms` apart.
    fn retry(attempts: u32, delay_ms: u32) -> zext_retry_t {
        zext_retry_t { attempts, delay_ms }
    }

    /// `zext_publisher_delete` with the retry at `retry` alone, NULL options for a null one.
    unsafe fn publisher_delete_retried(
        publisher: *const z_loaned_publisher_t,
        options: *const z_publisher_delete_options_t,
        retry: *const zext_retry_t,
    ) -> ZResult {
        let ext = retry.as_ref().map(|retry| zext_publisher_delete_options_t {
            retry: *retry,
            ..zext_publisher_delete_options_t::default()
        });
        let ext = ext.as_ref().map_or(core::ptr::null(), core::ptr::from_ref);
        zext_publisher_delete(publisher, options, ext)
    }

    /// The members are judged before anything else: each zero beside one set, and each past its
    /// range, is `Z_EINVAL`; the ends of each range are taken; both zero states no retry. Turned
    /// red by a member narrowed without a check (a 256 read as 0), or a zero taken as a retry.
    #[test]
    fn each_member_is_held_to_its_range() {
        assert_eq!(retry_of(retry(0, 0)), Ok(None), "no retry");
        for (attempts, delay_ms) in [(0, 5), (3, 0), (256, 5), (3, 65_536), (u32::MAX, 5)] {
            assert_eq!(
                retry_of(retry(attempts, delay_ms)),
                Err(Z_EINVAL),
                "attempts {attempts}, delay {delay_ms}"
            );
        }
        for (attempts, delay_ms) in [(1, 1), (255, 65_535)] {
            assert_eq!(
                retry_of(retry(attempts, delay_ms)),
                Ok(Some(
                    AdmissionRetry::new(attempts as u8, delay_ms as u16).expect("a retry in range")
                )),
                "attempts {attempts}, delay {delay_ms}"
            );
        }
    }

    /// A value the door refuses is refused before the session is read, a missing session after it,
    /// and no retry is handed on whatever the session, which the upstream body judges. Turned red
    /// by an admission that reads the session first, or one that refuses no retry.
    #[test]
    fn a_retry_is_judged_before_the_session_and_a_missing_session_after() {
        // SAFETY: no session is read but for null.
        unsafe {
            assert_eq!(
                admitted_on(core::ptr::null(), retry(0, 5)).admitted(),
                Err(Z_EINVAL)
            );
            assert_eq!(
                admitted_on(core::ptr::null(), retry(3, 5)).admitted(),
                Err(Z_ERR_NULL)
            );
            assert_eq!(
                admitted_on(core::ptr::null(), retry(0, 0)).admitted(),
                Ok(None)
            );
        }
        assert_eq!(refusal(AdmissionRetryError::PolicyOff), ZEXT_ERR_POLICY_OFF);
        assert_eq!(refusal(AdmissionRetryError::ZeroDelay), Z_EINVAL);
    }

    /// A publisher's door judges the value before the publisher, as a session's door judges it
    /// before the session: a value out of range is `Z_EINVAL` on a null publisher, and a
    /// valid one or none is the null publisher's `Z_ERR_NULL`, which `z_publisher_delete`
    /// answers too (CONTROL). Turned red by a door that looks at the publisher first
    /// (`publisher_write`'s `stated.err()`), or one that refuses no retry.
    #[test]
    fn a_publishers_retry_is_judged_before_the_publisher() {
        // SAFETY: every pointer is null or to a live value of this frame.
        unsafe {
            let null = core::ptr::null();
            assert_eq!(
                publisher_delete_retried(null, core::ptr::null(), &retry(0, 5)),
                Z_EINVAL
            );
            assert_eq!(
                publisher_delete_retried(null, core::ptr::null(), &retry(3, 5)),
                Z_ERR_NULL
            );
            assert_eq!(
                publisher_delete_retried(null, core::ptr::null(), core::ptr::null()),
                crate::pubsub::z_publisher_delete(null, core::ptr::null()),
                "CONTROL: no retry is z_publisher_delete"
            );
        }
    }

    /// The doors over sessions of the cooperative engine, opened from configs that state the
    /// session's `publisher-admission-retry`.
    #[cfg(all(
        not(feature = "engine-tokio"),
        feature = "peer",
        feature = "config-policy"
    ))]
    mod sessions {
        use core::ffi::{c_void, CStr};
        use core::sync::atomic::{AtomicUsize, Ordering};
        use std::ffi::CString;
        use std::time::{Duration, Instant};

        use super::*;
        use crate::abi::{z_loaned_keyexpr_t, z_moved_bytes_t};
        use crate::config_policy::zext_config_set_policy;
        use crate::publication::{
            zext_delete, zext_delete_options_t, zext_publisher_put, zext_publisher_put_options_t,
            zext_put, zext_put_options_t,
        };
        use crate::pubsub::{
            z_declare_publisher, z_delete, z_delete_options_t, z_owned_publisher_t,
            z_owned_subscriber_t, z_publisher_delete, z_publisher_loan, z_publisher_move,
            z_publisher_put, z_publisher_put_options_t, z_put_options_t, z_undeclare_publisher,
        };
        use crate::result::{ZEXT_ERR_UNSUPPORTED, Z_ERR_TRANSPORT_NOT_AVAILABLE, Z_OK};
        use crate::{
            z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
            z_config_default, z_config_loan_mut, z_config_move, z_declare_subscriber, z_open,
            z_owned_bytes_t, z_owned_closure_sample_t, z_owned_config_t, z_owned_session_t, z_put,
            z_session_drop, z_session_loan, z_session_loan_mut, z_session_move, z_subscriber_drop,
            z_subscriber_move, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
        };

        /// `zext_put` with the retry at `retry` alone, NULL options for a null one.
        unsafe fn put_retried(
            zs: *const z_loaned_session_t,
            keyexpr: *const z_loaned_keyexpr_t,
            payload: *mut z_moved_bytes_t,
            options: *const z_put_options_t,
            retry: *const zext_retry_t,
        ) -> ZResult {
            let ext = retry.as_ref().map(|retry| zext_put_options_t {
                retry: *retry,
                ..zext_put_options_t::default()
            });
            let ext = ext.as_ref().map_or(core::ptr::null(), core::ptr::from_ref);
            zext_put(zs, keyexpr, payload, options, ext)
        }

        /// `zext_delete` with the retry at `retry` alone, NULL options for a null one.
        unsafe fn delete_retried(
            zs: *const z_loaned_session_t,
            keyexpr: *const z_loaned_keyexpr_t,
            options: *const z_delete_options_t,
            retry: *const zext_retry_t,
        ) -> ZResult {
            let ext = retry.as_ref().map(|retry| zext_delete_options_t {
                retry: *retry,
                ..zext_delete_options_t::default()
            });
            let ext = ext.as_ref().map_or(core::ptr::null(), core::ptr::from_ref);
            zext_delete(zs, keyexpr, options, ext)
        }

        /// `zext_publisher_put` with the retry at `retry` alone, NULL options for a null one.
        unsafe fn publisher_put_retried(
            publisher: *const z_loaned_publisher_t,
            payload: *mut z_moved_bytes_t,
            options: *const z_publisher_put_options_t,
            retry: *const zext_retry_t,
        ) -> ZResult {
            let ext = retry.as_ref().map(|retry| zext_publisher_put_options_t {
                retry: *retry,
                ..zext_publisher_put_options_t::default()
            });
            let ext = ext.as_ref().map_or(core::ptr::null(), core::ptr::from_ref);
            zext_publisher_put(publisher, payload, options, ext)
        }

        /// A session opened from a config that names `locator` under `key`, its
        /// `publisher-admission-retry` stated `value`, which the test build's domain holds both
        /// values of.
        unsafe fn open(key: u8, locator: &str, value: &CStr) -> z_owned_session_t {
            let locator = CString::new(locator).expect("a locator");
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut config), key, locator.as_ptr()),
                Z_OK
            );
            assert_eq!(
                zext_config_set_policy(
                    z_config_loan_mut(&mut config),
                    c"publisher-admission-retry".as_ptr(),
                    value.as_ptr(),
                ),
                Z_OK,
                "the test build's domain of publisher-admission-retry holds {value:?}"
            );
            let mut session: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut config), core::ptr::null()),
                Z_OK
            );
            session
        }

        unsafe fn close(mut session: z_owned_session_t) {
            z_close(z_session_loan_mut(&mut session), core::ptr::null());
            z_session_drop(z_session_move(&mut session));
        }

        fn listen_locator() -> String {
            format!(
                "tcp/127.0.0.1:{}",
                wz_runtime_tokio_test_support::free_port()
            )
        }

        unsafe extern "C" fn count_sample(
            _sample: *const crate::z_loaned_sample_t,
            context: *mut c_void,
        ) {
            (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
        }

        fn key(text: &'static str) -> z_loaned_keyexpr_t {
            z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len())
        }

        /// A payload of one byte, moved into the call that takes it.
        unsafe fn payload() -> z_owned_bytes_t {
            let mut payload: z_owned_bytes_t = core::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
            payload
        }

        /// Wait until `done`, for at most five seconds, each session stepped by its read task.
        fn until(what: &str, mut done: impl FnMut() -> bool) {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !done() {
                assert!(Instant::now() < deadline, "timed out waiting for {what}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        /// On a session whose `publisher-admission-retry` is off both doors refuse a retry by
        /// name (`ZEXT_ERR_POLICY_OFF`), and a value out of range is `Z_EINVAL` before the
        /// policy is read. The CONTROL is the put door handed no retry, which answers as `z_put`
        /// answers on the same session. Turned red by a door that reads no admission
        /// (`admitted_on`), or one that refuses no retry.
        #[test]
        fn both_doors_refuse_a_retry_while_the_policy_is_off() {
            // SAFETY: every pointer is to a live value of this frame; each owned block starts null.
            unsafe {
                let session = open(Z_CONFIG_LISTEN_KEY, &listen_locator(), c"off");
                let zs = z_session_loan(&session);
                let key = key("demo/retry/off");
                let stated = retry(3, 5);
                let mut moved = payload();
                assert_eq!(
                    put_retried(
                        zs,
                        &key,
                        z_bytes_move(&mut moved),
                        core::ptr::null(),
                        &stated
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert_eq!(
                    delete_retried(zs, &key, core::ptr::null(), &stated),
                    ZEXT_ERR_POLICY_OFF
                );
                let mut moved = payload();
                assert_eq!(
                    put_retried(
                        zs,
                        &key,
                        z_bytes_move(&mut moved),
                        core::ptr::null(),
                        &retry(0, 5)
                    ),
                    Z_EINVAL,
                    "a value out of range, whatever the policy"
                );
                let mut upstream = payload();
                let answered = z_put(zs, &key, z_bytes_move(&mut upstream), core::ptr::null());
                let mut moved = payload();
                assert_eq!(
                    put_retried(
                        zs,
                        &key,
                        z_bytes_move(&mut moved),
                        core::ptr::null(),
                        core::ptr::null()
                    ),
                    answered,
                    "CONTROL: no retry is z_put"
                );
                assert_eq!(
                    delete_retried(zs, &key, core::ptr::null(), core::ptr::null()),
                    z_delete(zs, &key, core::ptr::null()),
                    "CONTROL: no retry is z_delete"
                );
                close(session);
            }
        }

        /// A publisher declared on `session` on `text`.
        unsafe fn publisher_on(
            session: &z_owned_session_t,
            text: &'static str,
        ) -> z_owned_publisher_t {
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(session),
                    &mut publisher,
                    &key(text),
                    core::ptr::null()
                ),
                Z_OK
            );
            publisher
        }

        /// On a session whose `publisher-admission-retry` is off, a publisher's doors refuse a
        /// retry by name (`ZEXT_ERR_POLICY_OFF`), which the publisher kept from its session as it
        /// was declared, and a value out of range is `Z_EINVAL` before the policy is read.
        /// The CONTROL is each door handed no retry, which answers as its upstream twin answers
        /// on the same publisher. Turned red by a publisher that keeps no policy
        /// (`PlainPublisher::admitting_retry` at its declaration), or a door that reads none.
        #[test]
        fn a_publishers_doors_refuse_a_retry_while_its_sessions_policy_is_off() {
            // SAFETY: every pointer is to a live value of this frame; each owned block starts null.
            unsafe {
                let session = open(Z_CONFIG_LISTEN_KEY, &listen_locator(), c"off");
                let mut publisher = publisher_on(&session, "demo/retry/publisher/off");
                let loaned = z_publisher_loan(&publisher);
                let stated = retry(3, 5);
                let mut moved = payload();
                assert_eq!(
                    publisher_put_retried(
                        loaned,
                        z_bytes_move(&mut moved),
                        core::ptr::null(),
                        &stated
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert_eq!(
                    publisher_delete_retried(loaned, core::ptr::null(), &stated),
                    ZEXT_ERR_POLICY_OFF
                );
                let mut moved = payload();
                assert_eq!(
                    publisher_put_retried(
                        loaned,
                        z_bytes_move(&mut moved),
                        core::ptr::null(),
                        &retry(3, 65_536)
                    ),
                    Z_EINVAL,
                    "a value out of range, whatever the policy"
                );
                let mut upstream = payload();
                let answered =
                    z_publisher_put(loaned, z_bytes_move(&mut upstream), core::ptr::null());
                let mut moved = payload();
                assert_eq!(
                    publisher_put_retried(
                        loaned,
                        z_bytes_move(&mut moved),
                        core::ptr::null(),
                        core::ptr::null()
                    ),
                    answered,
                    "CONTROL: no retry is z_publisher_put"
                );
                assert_eq!(
                    publisher_delete_retried(loaned, core::ptr::null(), core::ptr::null()),
                    z_publisher_delete(loaned, core::ptr::null()),
                    "CONTROL: no retry is z_publisher_delete"
                );
                assert_eq!(
                    z_undeclare_publisher(z_publisher_move(&mut publisher)),
                    Z_OK
                );
                close(session);
            }
        }

        /// A publisher declared on a session that dialled a listening one, its
        /// `publisher-admission-retry` on, makes a retried put the listener's subscriber hears,
        /// and a retried delete, each answering `Z_OK`, where its engine carries a retry out
        /// (`wz_capi_coop::CARRIES_ADMISSION_RETRY`); an engine that does not answers
        /// `ZEXT_ERR_UNSUPPORTED` once the link is up, and sends nothing. Turned red by a retry
        /// that does not ride on the publisher's options (`publisher_write`), or a publisher
        /// that keeps its session's policy as off.
        #[test]
        fn a_publishers_retried_put_reaches_the_peer_where_the_engine_carries_it_out() {
            let locator = listen_locator();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let listener = open(Z_CONFIG_LISTEN_KEY, &locator, c"off");
                let dialler = open(Z_CONFIG_CONNECT_KEY, &locator, c"on");
                let heard = AtomicUsize::new(0);
                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(
                        &mut closure,
                        Some(count_sample),
                        None,
                        core::ptr::from_ref(&heard).cast_mut().cast()
                    ),
                    Z_OK
                );
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                let text = "demo/retry/publisher/heard";
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&listener),
                        &mut subscriber,
                        &key(text),
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                let mut publisher = publisher_on(&dialler, text);
                let stated = retry(3, 5);
                let carries = wz_capi_coop::CARRIES_ADMISSION_RETRY;
                let mut answered = Z_ERR_TRANSPORT_NOT_AVAILABLE;
                until("the publisher's link to be up for its retried put", || {
                    let mut moved = payload();
                    answered = publisher_put_retried(
                        z_publisher_loan(&publisher),
                        z_bytes_move(&mut moved),
                        core::ptr::null(),
                        &stated,
                    );
                    if answered == Z_ERR_TRANSPORT_NOT_AVAILABLE {
                        return false;
                    }
                    !carries || heard.load(Ordering::SeqCst) > 0
                });
                if carries {
                    assert_eq!(answered, Z_OK, "a retried put the engine carries out");
                    assert_eq!(
                        publisher_delete_retried(
                            z_publisher_loan(&publisher),
                            core::ptr::null(),
                            &stated
                        ),
                        Z_OK
                    );
                } else {
                    assert_eq!(answered, ZEXT_ERR_UNSUPPORTED);
                    assert_eq!(
                        heard.load(Ordering::SeqCst),
                        0,
                        "a refused put sent nothing"
                    );
                }
                assert_eq!(
                    z_undeclare_publisher(z_publisher_move(&mut publisher)),
                    Z_OK
                );
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                close(dialler);
                close(listener);
            }
        }

        /// A session that dialled a listening one, its `publisher-admission-retry` on, makes a
        /// retried put the listener's subscriber hears, and a retried delete, each answering
        /// `Z_OK`, where its engine carries a retry out
        /// (`wz_capi_coop::CARRIES_ADMISSION_RETRY`); an engine that does not answers
        /// `ZEXT_ERR_UNSUPPORTED` once the link is up, and sends nothing. Turned red by a retry
        /// that does not reach the engine (`session_write`'s `opts.admission_retry`), or an
        /// engine that refuses what it carries out (`CoopEngine::refuses_retry`).
        #[test]
        fn a_retried_put_reaches_the_peer_where_the_engine_carries_it_out() {
            let locator = listen_locator();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let listener = open(Z_CONFIG_LISTEN_KEY, &locator, c"off");
                let dialler = open(Z_CONFIG_CONNECT_KEY, &locator, c"on");
                let heard = AtomicUsize::new(0);
                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(
                        &mut closure,
                        Some(count_sample),
                        None,
                        core::ptr::from_ref(&heard).cast_mut().cast()
                    ),
                    Z_OK
                );
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                let key = key("demo/retry/heard");
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&listener),
                        &mut subscriber,
                        &key,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                let stated = retry(3, 5);
                let carries = wz_capi_coop::CARRIES_ADMISSION_RETRY;
                let mut answered = Z_ERR_TRANSPORT_NOT_AVAILABLE;
                until("the dialler's link to be up for its retried put", || {
                    let mut moved = payload();
                    answered = put_retried(
                        z_session_loan(&dialler),
                        &key,
                        z_bytes_move(&mut moved),
                        core::ptr::null(),
                        &stated,
                    );
                    if answered == Z_ERR_TRANSPORT_NOT_AVAILABLE {
                        return false;
                    }
                    !carries || heard.load(Ordering::SeqCst) > 0
                });
                if carries {
                    assert_eq!(answered, Z_OK, "a retried put the engine carries out");
                    assert_eq!(
                        delete_retried(z_session_loan(&dialler), &key, core::ptr::null(), &stated),
                        Z_OK
                    );
                } else {
                    assert_eq!(answered, ZEXT_ERR_UNSUPPORTED);
                    assert_eq!(
                        heard.load(Ordering::SeqCst),
                        0,
                        "a refused put sent nothing"
                    );
                }
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                close(dialler);
                close(listener);
            }
        }
    }
}
