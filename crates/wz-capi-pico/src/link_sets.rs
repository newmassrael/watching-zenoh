// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors that limit an entity, a get or a put to a set of the session's links (policy
//! `entity-link-restriction`), wz's own and declared in `zext.h`.
//!
//! A set is a value of its own, [`zext_link_set_t`], made once and handed to any door, so a kind of
//! entity added later needs no new value: each door is its upstream call with one more argument,
//! `const zext_link_set_t *links`, and a null pointer states no set, which makes the call its
//! upstream twin makes. The links are named by slots the engine numbers them by: the dialling role
//! is slot 0, the port in row `n` of the list the session listens on is slot `n + 1`, and the group
//! in row `k` of the list of groups it joins is slot `32 + k`. A later door builds the same value
//! from the ids the configuration names the links by.
//!
//! The order of the refusals, as the zenoh-c ABI's doors of the same capability answer them
//! (`wz_capi_c_*_ext`): a value that is no set (no slot named) is `Z_ERR_INVALID` whatever the
//! session; then a session that is not there is `Z_ERR_NULL`; then the set is admitted by the
//! session's own policy, as its open resolved it, and with the policy off the door answers
//! `ZEXT_ERR_POLICY_OFF`. An engine that cannot carry a set out answers `ZEXT_ERR_UNSUPPORTED`.
//! Each refusal declares and sends nothing, and what the call moved in (a closure, a payload, the
//! options' moved values) is consumed on every path, as the upstream call consumes it.
//!
//! A publisher's set is kept where the engine keeps what every write of it is sent by, its write
//! filter's record (`SessionEngine::limit_write_filter_links`), not in its handle, which is pico's
//! block of four words, full on a 32-bit target: each put and delete of it that states no set of its
//! own goes by that set.

use core::ffi::c_char;

use wz_session_core::link_restriction::{LinkRestriction, LinkRestrictionError};

#[cfg(feature = "keyexpr-on-links")]
use crate::abi::z_owned_keyexpr_t;
use crate::abi::{z_loaned_keyexpr_t, z_moved_bytes_t};
use crate::door_links::DoorLinks;
use crate::get::{z_get_options_t, z_moved_closure_reply_t, GetFrom};
use crate::liveliness::{
    z_liveliness_subscriber_options_t, z_liveliness_token_options_t, z_owned_liveliness_token_t,
};
use crate::pubsub::{
    z_moved_closure_sample_t, z_owned_publisher_t, z_owned_subscriber_t, z_publisher_options_t,
    z_put_options_t,
};
use crate::querier::{z_owned_querier_t, z_querier_options_t};
use crate::query::{z_moved_closure_query_t, z_owned_queryable_t, z_queryable_options_t};
use crate::result::{ZResult, ZEXT_ERR_POLICY_OFF, Z_ERR_INVALID, Z_ERR_NULL, Z_OK};
use crate::session::{z_loaned_session_t, z_subscriber_options_t};

pub use crate::link_slots::zext_link_set_t;

/// Write into `out` the set of the `count` slots `slots` names; a slot named twice is named
/// once. `Z_ERR_NULL` for a null `out`, or a null `slots` with a count, and `Z_ERR_INVALID`
/// for no slot or a slot past 63; `out` is left as it was on either.
///
/// # Safety
/// `out` must be null or writable; `slots` null or readable for `count` bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_link_set_from_slots(
    slots: *const u8,
    count: usize,
    out: *mut zext_link_set_t,
) -> ZResult {
    if out.is_null() || (slots.is_null() && count != 0) {
        return Z_ERR_NULL;
    }
    let named: &[u8] = if count == 0 {
        &[]
    } else {
        // SAFETY: the caller's: `slots` is readable for `count` bytes, and not null here.
        unsafe { core::slice::from_raw_parts(slots, count) }
    };
    match LinkRestriction::only(named.iter().copied()) {
        Ok(LinkRestriction::Only(mask)) => {
            // SAFETY: the caller's: `out` is writable, and not null here.
            unsafe { out.write(zext_link_set_t { slots: mask }) };
            Z_OK
        }
        Ok(LinkRestriction::Any) | Err(_) => Z_ERR_INVALID,
    }
}

/// The set `links` states: no set for no pointer, `Z_ERR_INVALID` for a value that names no slot.
fn shape(links: Option<&zext_link_set_t>) -> Result<LinkRestriction, ZResult> {
    links.map_or(Ok(LinkRestriction::Any), restriction_of)
}

/// The set a value names, `Z_ERR_INVALID` for one that names no slot.
pub(crate) fn restriction_of(links: &zext_link_set_t) -> Result<LinkRestriction, ZResult> {
    LinkRestriction::of_mask(links.slots).map_err(refusal)
}

/// The code a refused set answers.
fn refusal(refused: LinkRestrictionError) -> ZResult {
    match refused {
        LinkRestrictionError::PolicyOff => ZEXT_ERR_POLICY_OFF,
        LinkRestrictionError::Empty | LinkRestrictionError::SlotOutOfRange(_) => Z_ERR_INVALID,
    }
}

/// What `links` states, admitted on the session `zs` names (see the module doc for the order),
/// as the door hands it to the body it shares with its upstream twin.
///
/// # Safety
/// `zs` must be null or a live loaned session, and `links` null or a readable set.
// One body every door calls, so a door is this call and its body's, not a copy of the checks.
#[inline(never)]
unsafe fn admitted_on(zs: *const z_loaned_session_t, links: *const zext_link_set_t) -> DoorLinks {
    // SAFETY: the caller's.
    let stated = shape(unsafe { links.as_ref() });
    DoorLinks::of(stated.and_then(|links| {
        // SAFETY: the caller's.
        match unsafe { crate::session::session_handle(zs) } {
            Some(handle) => links.admit_by(&handle.ext.policy).map_err(refusal),
            None => Err(Z_ERR_NULL),
        }
    }))
}

/// `z_declare_keyexpr`, the declaration told to the nodes behind the links `links` names only
/// (null for every link): a declaration apart from one of the same key on other links or on none,
/// shared by a later declaration of the key on the same set alone. An entity declared on the key
/// names it by the declaration only where the entity's own set lies within this one, and a put or a
/// get, which may go to any link, names the key whole. `declared` is written on `Z_OK` alone.
///
/// # Safety
/// As `z_declare_keyexpr`; `links` must be null or a readable set.
#[cfg(feature = "keyexpr-on-links")]
#[no_mangle]
pub unsafe extern "C" fn zext_declare_keyexpr_on_links(
    zs: *const z_loaned_session_t,
    declared: *mut z_owned_keyexpr_t,
    keyexpr: *const z_loaned_keyexpr_t,
    links: *const zext_link_set_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { crate::keyexpr::declare_keyexpr_on(zs, declared, keyexpr, admitted_on(zs, links)) }
    })
}

/// `z_declare_publisher`, every put and delete of the publisher sent on the links `links` names
/// only (null for no limit): the publisher's write filter keeps the set. The options' moved
/// encoding is consumed on every path and a refused declaration leaves `publisher` null.
///
/// # Safety
/// As `z_declare_publisher`; `links` must be null or a readable set.
#[no_mangle]
pub unsafe extern "C" fn zext_declare_publisher_on_links(
    zs: *const z_loaned_session_t,
    publisher: *mut z_owned_publisher_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *const z_publisher_options_t,
    links: *const zext_link_set_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe {
        crate::door::declare_on(
            &crate::pubsub::PUBLISHER,
            zs,
            publisher.cast(),
            keyexpr,
            core::ptr::null_mut(),
            options.cast(),
            admitted_on(zs, links),
        )
    }
}

/// `z_declare_subscriber`, limited to the links `links` names (null for no limit): declared to
/// the nodes behind those links only, and hearing nothing that arrives over the others. The
/// closure is consumed on every path and a refused declaration leaves `subscriber` null.
///
/// # Safety
/// As `z_declare_subscriber`; `links` must be null or a readable set.
#[no_mangle]
pub unsafe extern "C" fn zext_declare_subscriber_on_links(
    zs: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *const z_subscriber_options_t,
    links: *const zext_link_set_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe {
        crate::door::declare_on(
            &crate::pubsub::SUBSCRIBER,
            zs,
            subscriber.cast(),
            keyexpr,
            callback.cast(),
            options.cast(),
            admitted_on(zs, links),
        )
    }
}

/// `z_declare_queryable`, limited to the links `links` names (null for no limit), as
/// [`zext_declare_subscriber_on_links`] limits a subscriber: it answers no query that arrives over
/// another link.
///
/// # Safety
/// As `z_declare_queryable`; `links` must be null or a readable set.
#[no_mangle]
pub unsafe extern "C" fn zext_declare_queryable_on_links(
    zs: *const z_loaned_session_t,
    queryable: *mut z_owned_queryable_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *const z_queryable_options_t,
    links: *const zext_link_set_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe {
        crate::door::declare_on(
            &crate::query::QUERYABLE,
            zs,
            queryable.cast(),
            keyexpr,
            callback.cast(),
            options.cast(),
            admitted_on(zs, links),
        )
    }
}

/// `z_liveliness_declare_token`, limited to the links `links` names (null for no limit): the
/// token is announced to the nodes behind those links only. A refused declaration leaves `token`
/// null.
///
/// # Safety
/// As `z_liveliness_declare_token`; `links` must be null or a readable set.
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_declare_token_on_links(
    zs: *const z_loaned_session_t,
    token: *mut z_owned_liveliness_token_t,
    keyexpr: *const z_loaned_keyexpr_t,
    _options: *const z_liveliness_token_options_t,
    links: *const zext_link_set_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe {
        crate::door::declare_on(
            &crate::liveliness::TOKEN,
            zs,
            token.cast(),
            keyexpr,
            core::ptr::null_mut(),
            core::ptr::null(),
            admitted_on(zs, links),
        )
    }
}

/// `z_liveliness_declare_subscriber`, limited to the links `links` names (null for no limit):
/// its interest is declared to the nodes behind those links only, and it hears no token that
/// arrives over another link. The closure is consumed on every path and a refused declaration
/// leaves `subscriber` null.
///
/// # Safety
/// As `z_liveliness_declare_subscriber`; `links` must be null or a readable set.
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_declare_subscriber_on_links(
    zs: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_liveliness_subscriber_options_t,
    links: *const zext_link_set_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe {
        crate::door::declare_on(
            &crate::liveliness::LIVELINESS_SUBSCRIBER,
            zs,
            subscriber.cast(),
            keyexpr,
            callback.cast(),
            options.cast_const().cast(),
            admitted_on(zs, links),
        )
    }
}

/// `z_declare_querier`, every get through the querier limited to the links `links` names (null
/// for no limit). The options' moved encoding is consumed on every path and a refused declaration
/// leaves `querier` null.
///
/// # Safety
/// As `z_declare_querier`; `links` must be null or a readable set.
#[no_mangle]
pub unsafe extern "C" fn zext_declare_querier_on_links(
    zs: *const z_loaned_session_t,
    querier: *mut z_owned_querier_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *mut z_querier_options_t,
    links: *const zext_link_set_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe {
        crate::door::declare_on(
            &crate::querier::QUERIER,
            zs,
            querier.cast(),
            keyexpr,
            core::ptr::null_mut(),
            options.cast_const().cast(),
            admitted_on(zs, links),
        )
    }
}

/// `z_get`, asked on the links `links` names only (null for no limit). The closure and the
/// options' moved values are consumed on every path; on a refusal the closure's `drop(context)`
/// runs before the door returns, which is the get reported over with no reply.
///
/// # Safety
/// As `z_get`; `links` must be null or a readable set.
#[no_mangle]
pub unsafe extern "C" fn zext_get_on_links(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    parameters: *const c_char,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_get_options_t,
    links: *const zext_link_set_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            let len = crate::abi::c_str_len(parameters);
            crate::get::get_door(
                GetFrom::Session {
                    zs,
                    keyexpr,
                    options,
                    addressed: Ok(None),
                    links: admitted_on(zs, links),
                },
                parameters,
                len,
                callback,
            )
        }
    })
}

/// `z_put`, sent on the links `links` names only (null for no limit). The payload and the
/// options' moved values are consumed on every path.
///
/// # Safety
/// As `z_put`; `links` must be null or a readable set.
#[no_mangle]
pub unsafe extern "C" fn zext_put_on_links(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    payload: *mut z_moved_bytes_t,
    options: *const z_put_options_t,
    links: *const zext_link_set_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe { crate::pubsub::put_on(zs, keyexpr, payload, options, admitted_on(zs, links)) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A set is the slots it names, each named once, and `zext_link_set_from_slots` refuses no slot
    /// and a slot past 63, leaving `out` as it was. Turned red by a set that drops a slot, or by an
    /// empty set or slot 64 written as a set.
    #[test]
    fn a_set_is_made_of_the_slots_it_names_and_refused_empty_or_past_63() {
        let mut out = zext_link_set_t { slots: 0xAA };
        let named = [0u8, 32, 63, 32];
        // SAFETY: live values of this frame.
        unsafe {
            assert_eq!(
                zext_link_set_from_slots(named.as_ptr(), named.len(), &mut out),
                Z_OK
            );
            assert_eq!(out.slots, 1 | (1 << 32) | (1 << 63));
            let mut kept = zext_link_set_t { slots: 0xAA };
            assert_eq!(
                zext_link_set_from_slots(named.as_ptr(), 0, &mut kept),
                Z_ERR_INVALID,
                "no slot is no set"
            );
            assert_eq!(
                zext_link_set_from_slots([1u8, 64].as_ptr(), 2, &mut kept),
                Z_ERR_INVALID,
                "slot 64 is past the slots"
            );
            assert_eq!(kept.slots, 0xAA, "a refusal writes nothing");
            assert_eq!(
                zext_link_set_from_slots(core::ptr::null(), 1, &mut kept),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_link_set_from_slots(named.as_ptr(), 1, core::ptr::null_mut()),
                Z_ERR_NULL
            );
        }
    }

    /// No pointer states no set, a value that names no slot is `Z_ERR_INVALID` before the session
    /// is read, and a missing session is `Z_ERR_NULL` after it. Turned red by a shape that takes
    /// a value of no slot as every link, or that reads the session first.
    #[test]
    fn a_set_is_judged_before_the_session_and_a_missing_session_after() {
        assert_eq!(shape(None), Ok(LinkRestriction::Any));
        assert_eq!(
            shape(Some(&zext_link_set_t { slots: 0 })),
            Err(Z_ERR_INVALID)
        );
        assert_eq!(
            shape(Some(&zext_link_set_t {
                slots: 1 | (1 << 32)
            })),
            Ok(LinkRestriction::only([0, 32]).expect("two slots"))
        );
        let empty = zext_link_set_t { slots: 0 };
        let one = zext_link_set_t { slots: 1 };
        // SAFETY: no session is read but for null; the sets are live values of this frame.
        unsafe {
            assert_eq!(
                admitted_on(core::ptr::null(), &empty).admitted(),
                Err(Z_ERR_INVALID)
            );
            assert_eq!(
                admitted_on(core::ptr::null(), &one).admitted(),
                Err(Z_ERR_NULL)
            );
        }
        assert_eq!(
            refusal(LinkRestrictionError::PolicyOff),
            ZEXT_ERR_POLICY_OFF
        );
    }

    /// The doors over sessions of the cooperative engine, opened from configs that state the
    /// session's `entity-link-restriction` and the entities the tests hold.
    #[cfg(all(
        not(feature = "engine-tokio"),
        feature = "peer",
        feature = "config-policy",
        feature = "config-limits"
    ))]
    pub(crate) mod sessions {
        use core::ffi::{c_void, CStr};
        use core::sync::atomic::{AtomicUsize, Ordering};
        use std::ffi::CString;
        use std::time::{Duration, Instant};

        use super::super::*;
        use crate::abi::z_loaned_keyexpr_t;
        use crate::config_policy::zext_config_policy;
        use crate::{
            z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_query, z_closure_query_move,
            z_closure_reply, z_closure_reply_move, z_closure_sample, z_closure_sample_move,
            z_config_default, z_config_loan_mut, z_config_move, z_declare_subscriber, z_open,
            z_owned_bytes_t, z_owned_closure_query_t, z_owned_closure_reply_t,
            z_owned_closure_sample_t, z_owned_config_t, z_owned_session_t, z_publisher_drop,
            z_publisher_loan, z_publisher_move, z_publisher_put, z_put, z_session_drop,
            z_session_loan, z_session_loan_mut, z_session_move, z_subscriber_drop,
            z_subscriber_move, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
        };

        /// A session opened from a config that names `locator` under `key`, its
        /// `entity-link-restriction` stated `value`, which the test build's domain holds both
        /// values of, and room for the entities a test holds at once: four subscribers, four
        /// publishers and the keys they declare, past the one subscriber a session of this
        /// ABI opens with (`[limit.pico_open]` of `MAX_SUBSCRIPTIONS`).
        pub(crate) unsafe fn open(key: u8, locator: &str, value: &CStr) -> z_owned_session_t {
            let mut config = config_for(key, locator, value);
            let mut session: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut config), core::ptr::null()),
                Z_OK
            );
            session
        }

        /// The config [`open`] opens a session from.
        pub(crate) unsafe fn config_for(key: u8, locator: &str, value: &CStr) -> z_owned_config_t {
            let locator = CString::new(locator).expect("a locator");
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut config), key, locator.as_ptr()),
                Z_OK
            );
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut config),
                    crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
                    c"MAX_SUBSCRIPTIONS=4,MAX_PUBLISHERS=4,MAX_DECLARED_KEYEXPRS=8".as_ptr(),
                ),
                Z_OK
            );
            assert_eq!(
                zext_config_policy(
                    z_config_loan_mut(&mut config),
                    c"entity-link-restriction".as_ptr(),
                    value.as_ptr(),
                ),
                Z_OK,
                "the test build's domain of entity-link-restriction holds {value:?}"
            );
            config
        }

        pub(crate) unsafe fn close(mut session: z_owned_session_t) {
            z_close(z_session_loan_mut(&mut session), core::ptr::null());
            z_session_drop(z_session_move(&mut session));
        }

        pub(crate) fn listen_locator() -> String {
            format!(
                "tcp/127.0.0.1:{}",
                wz_runtime_tokio_test_support::free_port()
            )
        }

        pub(crate) unsafe extern "C" fn count_drop(context: *mut c_void) {
            (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
        }

        pub(crate) unsafe extern "C" fn count_sample(
            _sample: *const crate::z_loaned_sample_t,
            context: *mut c_void,
        ) {
            (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
        }

        pub(crate) fn key(text: &'static str) -> z_loaned_keyexpr_t {
            z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len())
        }

        /// Whether the bytes of `block` are all zero: the null state a refused declaration leaves.
        pub(crate) fn is_null<T>(block: &T) -> bool {
            // SAFETY: `block` is a live value of `size_of::<T>()` bytes, read as bytes.
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    core::ptr::from_ref(block).cast::<u8>(),
                    core::mem::size_of::<T>(),
                )
            };
            bytes.iter().all(|byte| *byte == 0)
        }

        /// On a session whose `entity-link-restriction` is off every door refuses a set by name
        /// (`ZEXT_ERR_POLICY_OFF`), consumes what the call moved in (each closure dropped once)
        /// and leaves its out-parameter null; a value of no slot is `Z_ERR_INVALID`. The CONTROL is
        /// the subscriber door handed no set, which declares as `z_declare_subscriber` does.
        /// Turned red by a door that reads no admission (`admitted_on`), or a refusal that keeps
        /// the closure.
        #[test]
        fn every_door_refuses_a_set_while_the_policy_is_off() {
            // SAFETY: every pointer is to a live value of this frame; each owned block starts null.
            unsafe {
                let session = open(Z_CONFIG_LISTEN_KEY, &listen_locator(), c"off");
                let zs = z_session_loan(&session);
                let one = zext_link_set_t { slots: 1 };
                let key = key("demo/links/off");
                let drops = AtomicUsize::new(0);
                let ctx = core::ptr::from_ref(&drops).cast_mut().cast::<c_void>();

                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, None, Some(count_drop), ctx),
                    Z_OK
                );
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_subscriber_on_links(
                        zs,
                        &mut subscriber,
                        &key,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                        &one,
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert!(is_null(&subscriber), "a refused subscriber is left null");
                assert_eq!(drops.load(Ordering::SeqCst), 1, "its closure dropped once");

                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, None, Some(count_drop), ctx),
                    Z_OK
                );
                assert_eq!(
                    zext_declare_subscriber_on_links(
                        zs,
                        &mut subscriber,
                        &key,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                        &zext_link_set_t { slots: 0 },
                    ),
                    Z_ERR_INVALID,
                    "a value of no slot"
                );
                assert_eq!(drops.load(Ordering::SeqCst), 2);

                let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_query(&mut closure, None, Some(count_drop), ctx),
                    Z_OK
                );
                let mut queryable: z_owned_queryable_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_queryable_on_links(
                        zs,
                        &mut queryable,
                        &key,
                        z_closure_query_move(&mut closure),
                        core::ptr::null(),
                        &one,
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert!(is_null(&queryable));
                assert_eq!(drops.load(Ordering::SeqCst), 3);

                let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
                assert_eq!(
                    zext_liveliness_declare_token_on_links(
                        zs,
                        &mut token,
                        &key,
                        core::ptr::null(),
                        &one,
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert!(is_null(&token));

                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, None, Some(count_drop), ctx),
                    Z_OK
                );
                let mut alive: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    zext_liveliness_declare_subscriber_on_links(
                        zs,
                        &mut alive,
                        &key,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null_mut(),
                        &one,
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert!(is_null(&alive));
                assert_eq!(drops.load(Ordering::SeqCst), 4);

                let mut querier: z_owned_querier_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_querier_on_links(
                        zs,
                        &mut querier,
                        &key,
                        core::ptr::null_mut(),
                        &one,
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert!(is_null(&querier));

                let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_reply(&mut closure, None, Some(count_drop), ctx),
                    Z_OK
                );
                assert_eq!(
                    zext_get_on_links(
                        zs,
                        &key,
                        core::ptr::null(),
                        z_closure_reply_move(&mut closure),
                        core::ptr::null_mut(),
                        &one,
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert_eq!(drops.load(Ordering::SeqCst), 5, "the get reported over");

                let mut payload: z_owned_bytes_t = core::mem::zeroed();
                assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                assert_eq!(
                    zext_put_on_links(
                        zs,
                        &key,
                        z_bytes_move(&mut payload),
                        core::ptr::null(),
                        &one
                    ),
                    ZEXT_ERR_POLICY_OFF
                );

                let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_publisher_on_links(
                        zs,
                        &mut publisher,
                        &key,
                        core::ptr::null(),
                        &one,
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert!(is_null(&publisher), "a refused publisher is left null");

                // CONTROL: no set is the upstream call.
                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, None, Some(count_drop), ctx),
                    Z_OK
                );
                assert_eq!(
                    zext_declare_subscriber_on_links(
                        zs,
                        &mut subscriber,
                        &key,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                        core::ptr::null(),
                    ),
                    Z_OK,
                    "CONTROL: no set is declared"
                );
                assert!(!is_null(&subscriber));
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                assert_eq!(drops.load(Ordering::SeqCst), 6);
                close(session);
            }
        }

        /// Wait until `done`, for at most five seconds, each session stepped by its read task.
        pub(crate) fn until(what: &str, done: impl Fn() -> bool) {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !done() {
                assert!(Instant::now() < deadline, "timed out waiting for {what}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        /// A session that dialled a listening one holds that link as slot 0: its subscriber on
        /// slot 0 hears the listener's put and its subscriber on slot 1 does not, and its put on
        /// slot 1 reaches no subscriber of the listener while its put on slot 0 does. The CONTROL
        /// is the put on slot 0, sent after the one on slot 1 on the one link the two share, so
        /// the one on slot 1 would have arrived first. Turned red by a door whose set does not
        /// reach the engine (`DeclareRequest::links`, `session_write`'s `opts.links`), or by a
        /// dialled link numbered other than slot 0. A publisher on each slot does the same for every
        /// put of it, turned red by a set its write filter does not keep
        /// (`limit_write_filter_links`) or a put that does not read it (`link_sets::of_put`).
        #[test]
        fn a_set_on_the_dialled_slot_reaches_the_peer_and_one_on_another_slot_does_not() {
            let locator = listen_locator();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let listener = open(Z_CONFIG_LISTEN_KEY, &locator, c"off");
                let dialler = open(Z_CONFIG_CONNECT_KEY, &locator, c"on");
                let (dialled, other) = (AtomicUsize::new(0), AtomicUsize::new(0));
                let (to_dialled, to_other) = (AtomicUsize::new(0), AtomicUsize::new(0));
                let counter = |count: &AtomicUsize| -> *mut c_void {
                    core::ptr::from_ref(count).cast_mut().cast()
                };
                let subscribe = |zs: *const z_loaned_session_t,
                                 key: &z_loaned_keyexpr_t,
                                 count: *mut c_void,
                                 links: Option<&zext_link_set_t>| {
                    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                    assert_eq!(
                        z_closure_sample(&mut closure, Some(count_sample), None, count),
                        Z_OK
                    );
                    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                    let declared = match links {
                        Some(links) => zext_declare_subscriber_on_links(
                            zs,
                            &mut subscriber,
                            key,
                            z_closure_sample_move(&mut closure),
                            core::ptr::null(),
                            links,
                        ),
                        None => z_declare_subscriber(
                            zs,
                            &mut subscriber,
                            key,
                            z_closure_sample_move(&mut closure),
                            core::ptr::null(),
                        ),
                    };
                    assert_eq!(declared, Z_OK);
                    subscriber
                };
                let slot_0 = zext_link_set_t { slots: 1 };
                let slot_1 = zext_link_set_t { slots: 1 << 1 };
                let heard = key("demo/links/heard");
                let mut subscribers = [
                    subscribe(
                        z_session_loan(&dialler),
                        &heard,
                        counter(&dialled),
                        Some(&slot_0),
                    ),
                    subscribe(
                        z_session_loan(&dialler),
                        &heard,
                        counter(&other),
                        Some(&slot_1),
                    ),
                    subscribe(
                        z_session_loan(&listener),
                        &key("demo/links/to-dialled"),
                        counter(&to_dialled),
                        None,
                    ),
                    subscribe(
                        z_session_loan(&listener),
                        &key("demo/links/to-other"),
                        counter(&to_other),
                        None,
                    ),
                ];
                until(
                    "the listener's put to reach the subscriber on slot 0",
                    || {
                        let mut payload: z_owned_bytes_t = core::mem::zeroed();
                        assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                        let _ = z_put(
                            z_session_loan(&listener),
                            &heard,
                            z_bytes_move(&mut payload),
                            core::ptr::null(),
                        );
                        dialled.load(Ordering::SeqCst) > 0
                    },
                );
                assert_eq!(
                    other.load(Ordering::SeqCst),
                    0,
                    "slot 1 names no link of it"
                );
                until("the put on slot 0 to reach the listener", || {
                    for (target, links) in [
                        ("demo/links/to-other", &slot_1),
                        ("demo/links/to-dialled", &slot_0),
                    ] {
                        let mut payload: z_owned_bytes_t = core::mem::zeroed();
                        assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                        // A put whose set names no link of the session reaches nobody, whatever
                        // it answers; the one on slot 0 is sent.
                        let sent = zext_put_on_links(
                            z_session_loan(&dialler),
                            &key(target),
                            z_bytes_move(&mut payload),
                            core::ptr::null(),
                            links,
                        );
                        if core::ptr::eq(links, &slot_0) {
                            assert_eq!(sent, Z_OK);
                        }
                    }
                    to_dialled.load(Ordering::SeqCst) > 0
                });
                assert_eq!(
                    to_other.load(Ordering::SeqCst),
                    0,
                    "the put on slot 1 went nowhere"
                );

                // A publisher keeps its set for every put of it: the one on slot 1 reaches no
                // subscriber of the listener, the one on slot 0, which puts after it, does.
                let (from_dialled, from_other) = (AtomicUsize::new(0), AtomicUsize::new(0));
                let mut listening = [
                    subscribe(
                        z_session_loan(&listener),
                        &key("demo/links/pub-dialled"),
                        counter(&from_dialled),
                        None,
                    ),
                    subscribe(
                        z_session_loan(&listener),
                        &key("demo/links/pub-other"),
                        counter(&from_other),
                        None,
                    ),
                ];
                let publish_on = |target: &'static str, links: &zext_link_set_t| {
                    let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                    assert_eq!(
                        zext_declare_publisher_on_links(
                            z_session_loan(&dialler),
                            &mut publisher,
                            &key(target),
                            core::ptr::null(),
                            links,
                        ),
                        Z_OK
                    );
                    publisher
                };
                let mut publishers = [
                    publish_on("demo/links/pub-other", &slot_1),
                    publish_on("demo/links/pub-dialled", &slot_0),
                ];
                until("the publisher on slot 0 to reach the listener", || {
                    for publisher in &publishers {
                        let mut payload: z_owned_bytes_t = core::mem::zeroed();
                        assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                        // A put whose publisher's set names no link of the session reaches
                        // nobody, whatever it answers.
                        let _ = z_publisher_put(
                            z_publisher_loan(publisher),
                            z_bytes_move(&mut payload),
                            core::ptr::null(),
                        );
                    }
                    from_dialled.load(Ordering::SeqCst) > 0
                });
                assert_eq!(
                    from_other.load(Ordering::SeqCst),
                    0,
                    "the publisher on slot 1 reached nobody"
                );
                for publisher in &mut publishers {
                    z_publisher_drop(z_publisher_move(publisher));
                }
                for subscriber in &mut listening {
                    z_subscriber_drop(z_subscriber_move(subscriber));
                }
                for subscriber in &mut subscribers {
                    z_subscriber_drop(z_subscriber_move(subscriber));
                }
                close(dialler);
                close(listener);
            }
        }
    }
}
