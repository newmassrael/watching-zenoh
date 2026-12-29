// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put's or a delete's bounded retry for links that have no room for it (policy
//! `publisher-admission-retry`), stated as the `retry` bundle of a write door's options
//! (`crate::publication`, rule N1 of `docs/design/zext-conventions.md`).
//!
//! The retry is a value of two members, [`zext_retry_t`], whose zero is no retry, which makes
//! the write its upstream twin's. The engine offers the frame to its links without waiting for
//! room, and when some link had none waits `delay_us` and offers it again to those that had none
//! and to no other, up to `attempts` further passes, each link on its own
//! (`wz_session_core::admission_retry`), a write of the droppable class among them; a link that
//! found no room on the last pass is not sent the frame. A write some link took is answered
//! `Z_OK`, and one no link had room for on any pass `ZEXT_ERR_BUSY`, the session kept: a write
//! that states no retry is told nothing of a congestion drop, as pico's is not.
//!
//! The count and the delay are each taken whole: no attempts state no retry, whatever the delay,
//! and no delay gives the processor up once between two passes. A session that is not there is
//! `Z_ERR_NULL`; then the retry is admitted by the session's own policy, as its open resolved it,
//! and with the policy off the door answers `ZEXT_ERR_POLICY_OFF`. An engine that cannot carry a
//! retry out answers `ZEXT_ERR_UNSUPPORTED`. Each refusal sends nothing, and what the call moved in
//! (a payload, the options' moved values) is consumed on every path, as the upstream call consumes
//! it.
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

use wz_session_core::admission_retry::{self, AdmissionRetry};

use crate::door_links::DoorRetry;
use crate::publication::zext_retry_t;
use crate::result::{ZEXT_ERR_POLICY_OFF, Z_ERR_NULL};
use crate::session::z_loaned_session_t;

/// The retry `retry` states: none for one of no attempts.
pub(crate) fn retry_of(retry: zext_retry_t) -> Option<AdmissionRetry> {
    AdmissionRetry::new(retry.attempts, retry.delay_us).ok()
}

/// What `retry` states, admitted on the session `zs` names (see the module doc for the order),
/// as the door hands it to the body it shares with its upstream twin. No retry is the upstream
/// call's, which reads the session itself.
///
/// # Safety
/// `zs` must be null or a live loaned session.
pub(crate) unsafe fn admitted_on(zs: *const z_loaned_session_t, retry: zext_retry_t) -> DoorRetry {
    let Some(retry) = retry_of(retry) else {
        return DoorRetry::NONE;
    };
    // SAFETY: the caller's.
    DoorRetry::of(match unsafe { crate::session::session_handle(zs) } {
        // A policy that is off is the one thing a retry of some attempts is refused for.
        Some(handle) => admission_retry::admit_by(Some(retry), &handle.ext.policy)
            .map(|()| Some(retry))
            .map_err(|_| ZEXT_ERR_POLICY_OFF),
        None => Err(Z_ERR_NULL),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::publication::{zext_publisher_delete, zext_publisher_delete_options_t};
    use crate::pubsub::{z_loaned_publisher_t, z_publisher_delete_options_t};
    use crate::result::ZResult;

    /// A retry of `attempts` further passes `delay_us` apart.
    fn retry(attempts: u32, delay_us: u32) -> zext_retry_t {
        zext_retry_t { attempts, delay_us }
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

    /// Each member is taken whole, a delay of none beside some attempts among them; no attempts are
    /// no retry, whatever the delay. Turned red by a member narrowed (256 attempts read as none),
    /// or a delay beside no attempts read as a retry.
    #[test]
    fn each_member_is_taken_whole_and_no_attempts_are_no_retry() {
        for delay_us in [0, 5, u32::MAX] {
            assert_eq!(retry_of(retry(0, delay_us)), None, "delay {delay_us}");
        }
        for (attempts, delay_us) in [(1, 0), (3, 999), (256, 65_536), (u32::MAX, u32::MAX)] {
            let taken = retry_of(retry(attempts, delay_us)).expect("a retry");
            assert_eq!((taken.attempts.get(), taken.delay_us), (attempts, delay_us));
        }
    }

    /// A retry stated to a session that is not there is refused as one, and no retry is handed on
    /// whatever the session, which the upstream body judges. Turned red by an admission that reads
    /// the session for no retry, or hands one on unadmitted.
    #[test]
    fn a_retry_is_refused_on_a_missing_session_and_no_retry_is_not() {
        // SAFETY: no session is read but for null.
        unsafe {
            assert_eq!(
                admitted_on(core::ptr::null(), retry(3, 5)).admitted(),
                Err(Z_ERR_NULL)
            );
            for none in [retry(0, 0), retry(0, 5)] {
                assert_eq!(admitted_on(core::ptr::null(), none).admitted(), Ok(None));
            }
        }
    }

    /// A publisher's door answers a null publisher as `z_publisher_delete` does (CONTROL), with a
    /// retry or without. Turned red by a door that judges a retry of a publisher that is not
    /// there.
    #[test]
    fn a_publishers_door_answers_a_null_publisher_whatever_the_retry() {
        // SAFETY: every pointer is null or to a live value of this frame.
        unsafe {
            let null = core::ptr::null();
            for stated in [retry(3, 0), retry(3, 5), retry(0, 5)] {
                assert_eq!(
                    publisher_delete_retried(null, core::ptr::null(), &stated),
                    Z_ERR_NULL
                );
            }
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
        feature = "peer",
        feature = "config-policy",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "connectivity",
        feature = "time-base"
    ))]
    mod sessions {
        use core::ffi::{c_void, CStr};
        use core::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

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
        use crate::result::{ZEXT_ERR_UNSUPPORTED, Z_ERR_TRANSPORT_TX_FAILED, Z_OK};
        use crate::sim_world::{Node, World};
        use crate::{
            z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
            z_declare_subscriber, z_owned_bytes_t, z_owned_closure_sample_t, z_owned_session_t,
            z_put, z_session_loan, z_subscriber_drop, z_subscriber_move, Z_CONFIG_CONNECT_KEY,
            Z_CONFIG_LISTEN_KEY,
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

        /// A session of `world`, listening when `key` is `Z_CONFIG_LISTEN_KEY` and dialling the
        /// listener otherwise, its `publisher-admission-retry` stated `value`, which the test
        /// build's domain holds both values of.
        fn open(world: &Arc<World>, key: u8, value: &'static CStr) -> Node {
            world.configure_next_open(move |config| {
                // SAFETY: the config of the world's next open, loaned mutably.
                let stated = unsafe {
                    zext_config_set_policy(
                        config,
                        c"publisher-admission-retry".as_ptr(),
                        value.as_ptr(),
                    )
                };
                assert_eq!(
                    stated, Z_OK,
                    "the test build's domain of publisher-admission-retry holds {value:?}"
                );
            });
            if key == Z_CONFIG_LISTEN_KEY {
                world.listening()
            } else {
                world.dialling()
            }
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

        /// On a session whose `publisher-admission-retry` is off both doors refuse a retry by
        /// name (`ZEXT_ERR_POLICY_OFF`), one that waits no time between its passes among them. The
        /// CONTROL is the put door handed no retry, which answers as `z_put`
        /// answers on the same session. Turned red by a door that reads no admission
        /// (`admitted_on`), or one that refuses no retry.
        #[test]
        fn both_doors_refuse_a_retry_while_the_policy_is_off() {
            // SAFETY: every pointer is to a live value of this frame; each owned block starts null.
            unsafe {
                let world = World::new();
                let session = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
                let zs = z_session_loan(&*session);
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
                        &retry(3, 0)
                    ),
                    ZEXT_ERR_POLICY_OFF,
                    "a retry at once is a retry"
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
                world.end([session]);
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
        /// was declared, whatever its count and its delay. The CONTROL is each door handed no retry, which answers as its upstream twin answers
        /// on the same publisher. Turned red by a publisher that keeps no policy
        /// (`PublisherBits::admitting_retry` at its declaration), or a door that reads none.
        #[test]
        fn a_publishers_doors_refuse_a_retry_while_its_sessions_policy_is_off() {
            // SAFETY: every pointer is to a live value of this frame; each owned block starts null.
            unsafe {
                let world = World::new();
                let session = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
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
                        &retry(u32::MAX, u32::MAX)
                    ),
                    ZEXT_ERR_POLICY_OFF,
                    "the most a retry states is a retry"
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
                world.end([session]);
            }
        }

        /// A publisher given a retry by its settings hands it to the engine with each write that
        /// states none, reads it back, keeps it through a change of another setting, and hands
        /// none once it is taken away; a put of it is heard as any other is. On a session whose
        /// policy is off the change is refused by name and nothing is kept. Turned red by a write
        /// that reads no record (`WriteFilter::apply`), a change that drops the retry it does
        /// not state (`WriteFilter::change_settings`), or a bare put that still goes the plain
        /// way, which carries no retry.
        #[cfg(feature = "publisher-settings")]
        #[test]
        fn a_publishers_retry_is_one_of_its_settings() {
            use crate::publication::ZEXT_QOS_PRIORITY;
            use crate::publisher_settings::{
                zext_publisher_get_settings, zext_publisher_set_settings,
                zext_publisher_settings_t, ZEXT_QOS_RETRY,
            };
            let world = World::new();
            let stating = |stated: u32, retry: zext_retry_t| zext_publisher_settings_t {
                struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
                stated,
                priority: 6,
                retry,
                ..zext_publisher_settings_t::default()
            };
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
                let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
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
                let text = "demo/retry/publisher/settings";
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&*listener),
                        &mut subscriber,
                        &key(text),
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                let mut refused = publisher_on(&listener, text);
                assert_eq!(
                    zext_publisher_set_settings(
                        z_publisher_loan(&refused),
                        &stating(ZEXT_QOS_RETRY, retry(3, 5))
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert_eq!(z_undeclare_publisher(z_publisher_move(&mut refused)), Z_OK);

                let mut publisher = publisher_on(&dialler, text);
                let loaned = z_publisher_loan(&publisher);
                let handle =
                    crate::write_filter::filtered_at(loaned.cast()).expect("the publisher stands");
                let read = || {
                    let mut out = stating(0, retry(0, 0));
                    assert_eq!(zext_publisher_get_settings(loaned, &mut out), Z_OK);
                    out
                };
                assert_eq!(read().retry, retry(0, 0), "declared with none");
                let taken =
                    zext_publisher_set_settings(loaned, &stating(ZEXT_QOS_RETRY, retry(3, 5)));
                if wz_capi_coop::CARRIES_ADMISSION_RETRY {
                    assert_eq!(taken, Z_OK);
                    let kept = retry_of(retry(3, 5));
                    assert_eq!(
                        handle
                            .reach()
                            .expect("its session stands")
                            .puts_with_retry(),
                        kept
                    );
                    assert_eq!(
                        zext_publisher_set_settings(
                            loaned,
                            &stating(ZEXT_QOS_PRIORITY, retry(0, 0))
                        ),
                        Z_OK
                    );
                    assert_eq!(
                        (read().retry, read().priority),
                        (retry(3, 5), 6),
                        "the priority alone changed"
                    );
                    assert_eq!(
                        handle
                            .reach()
                            .expect("its session stands")
                            .puts_with_retry(),
                        kept
                    );
                    world.turns_until("a bare put of the publisher to be heard", || {
                        let mut moved = payload();
                        let _ =
                            z_publisher_put(loaned, z_bytes_move(&mut moved), core::ptr::null());
                        heard.load(Ordering::SeqCst) > 0
                    });
                    assert_eq!(
                        zext_publisher_set_settings(loaned, &stating(ZEXT_QOS_RETRY, retry(0, 0))),
                        Z_OK
                    );
                } else {
                    assert_eq!(taken, ZEXT_ERR_UNSUPPORTED);
                }
                assert_eq!(
                    handle
                        .reach()
                        .expect("its session stands")
                        .puts_with_retry(),
                    None
                );
                assert_eq!(read().retry, retry(0, 0), "taken away");
                assert_eq!(
                    z_undeclare_publisher(z_publisher_move(&mut publisher)),
                    Z_OK
                );
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                world.end([dialler, listener]);
            }
        }

        /// A publisher given a retry by its settings is told when no link had room for a put on any
        /// pass (`ZEXT_ERR_BUSY`), the session kept; every put before it, which the link took, is
        /// `Z_OK`, and so is one made once the link takes bytes again, the CONTROL. The program
        /// takes no byte, so a queue the link has fills, and a link whose puts end in their call
        /// has begun none of the message, which would end the link with it. Turned red by a
        /// spent retry answered as sent (`publish_code`), by one that waits for room, or by a put
        /// the link took answered as busy.
        #[cfg(feature = "publisher-settings")]
        #[test]
        fn a_put_no_link_had_room_for_is_told_to_a_publisher_with_a_retry() {
            use crate::publisher_settings::{
                zext_publisher_set_settings, zext_publisher_settings_t, ZEXT_QOS_RETRY,
            };
            use crate::result::ZEXT_ERR_BUSY;
            /// What each put carries: half a batch, as no link begins a chain of fragments for a put
            /// that may not wait for room.
            static PAYLOAD: [u8; crate::sim_world::OPENED_BATCH / 2] =
                [0x5a; crate::sim_world::OPENED_BATCH / 2];
            /// The puts at most made before one finds the link's queue full.
            const FILL_AT_MOST: usize =
                2 + 2 * wz_session_core::caps::APP_LINK_QUEUE_BYTES / PAYLOAD.len();
            if !wz_capi_coop::CARRIES_ADMISSION_RETRY {
                return;
            }
            let world = World::new();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
                let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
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
                let text = "demo/retry/publisher/busy";
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&*listener),
                        &mut subscriber,
                        &key(text),
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                let mut publisher = publisher_on(&dialler, text);
                let loaned = z_publisher_loan(&publisher);
                let stating = |stated: zext_retry_t| zext_publisher_settings_t {
                    struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
                    stated: ZEXT_QOS_RETRY,
                    retry: stated,
                    ..zext_publisher_settings_t::default()
                };
                let put = || {
                    let mut moved: z_owned_bytes_t = core::mem::zeroed();
                    assert_eq!(
                        crate::platform::z_bytes_from_static_buf(
                            &mut moved,
                            PAYLOAD.as_ptr(),
                            PAYLOAD.len()
                        ),
                        Z_OK
                    );
                    z_publisher_put(loaned, z_bytes_move(&mut moved), core::ptr::null())
                };
                assert_eq!(
                    zext_publisher_set_settings(loaned, &stating(retry(2, 0))),
                    Z_OK
                );
                world.turns_until("a put to be heard", || {
                    let _ = put();
                    heard.load(Ordering::SeqCst) > 0
                });
                world.turns_to_rest();

                world.cap_sends(0);
                let answered = (0..FILL_AT_MOST)
                    .map(|_| put())
                    .find(|&answered| answered != Z_OK);
                assert_eq!(answered, Some(ZEXT_ERR_BUSY), "no room on any pass");
                assert_eq!(put(), ZEXT_ERR_BUSY, "nor for the next");

                world.take_sends_whole();
                world.turns_to_rest();
                for behind in 0..2 {
                    let before = heard.load(Ordering::SeqCst);
                    assert_eq!(put(), Z_OK, "the link takes bytes again: {behind}");
                    world.turns_until("the put after the refusals to be heard", || {
                        heard.load(Ordering::SeqCst) > before
                    });
                    world.turns_to_rest();
                }
                assert_eq!(
                    z_undeclare_publisher(z_publisher_move(&mut publisher)),
                    Z_OK
                );
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                world.end([dialler, listener]);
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
            let world = World::new();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
                let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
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
                        z_session_loan(&*listener),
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
                let mut answered = Z_ERR_TRANSPORT_TX_FAILED;
                world.turns_until("the publisher's link to be up for its retried put", || {
                    let mut moved = payload();
                    answered = publisher_put_retried(
                        z_publisher_loan(&publisher),
                        z_bytes_move(&mut moved),
                        core::ptr::null(),
                        &stated,
                    );
                    if answered == Z_ERR_TRANSPORT_TX_FAILED {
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
                world.end([dialler, listener]);
            }
        }

        /// A session that dialled a listening one, its `publisher-admission-retry` on, makes a
        /// retried put the listener's subscriber hears, and a retried delete, each answering
        /// `Z_OK`, where its engine carries a retry out
        /// (`wz_capi_coop::CARRIES_ADMISSION_RETRY`); an engine that does not answers
        /// `ZEXT_ERR_UNSUPPORTED` once the link is up, and sends nothing. Turned red by a retry
        /// that does not reach the engine (`send_on_session`'s `opts.admission_retry`), or an
        /// engine that refuses what it carries out (`Session::refuses_retry`).
        #[test]
        fn a_retried_put_reaches_the_peer_where_the_engine_carries_it_out() {
            let world = World::new();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
                let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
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
                        z_session_loan(&*listener),
                        &mut subscriber,
                        &key,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                let stated = retry(3, 5);
                let carries = wz_capi_coop::CARRIES_ADMISSION_RETRY;
                let mut answered = Z_ERR_TRANSPORT_TX_FAILED;
                world.turns_until("the dialler's link to be up for its retried put", || {
                    let mut moved = payload();
                    answered = put_retried(
                        z_session_loan(&*dialler),
                        &key,
                        z_bytes_move(&mut moved),
                        core::ptr::null(),
                        &stated,
                    );
                    if answered == Z_ERR_TRANSPORT_TX_FAILED {
                        return false;
                    }
                    !carries || heard.load(Ordering::SeqCst) > 0
                });
                if carries {
                    assert_eq!(answered, Z_OK, "a retried put the engine carries out");
                    assert_eq!(
                        delete_retried(z_session_loan(&*dialler), &key, core::ptr::null(), &stated),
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
                world.end([dialler, listener]);
            }
        }
    }
}
