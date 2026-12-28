// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program reads of the links of its session (policy `entity-link-restriction`), wz's own
//! and declared in `zext.h` beside the doors that state a set (`crate::link_sets`): a publisher's
//! or a querier's write filter answered link by link (`matching-links`), the set an entity was
//! declared on (`link-set-reads`) and the set a key was declared on (`keyexpr-on-links`), each a
//! capability of its own.
//! Where a liveliness token stands is a door family of its own (`crate::token_state`).
//!
//! Every answer names a link by the slot a set names it by, so a program compares what it reads
//! with what it stated bit for bit, and a link no slot names is a flag of its own. Every struct
//! written here is sized by the program (`crate::sized`): judged before anything else, and
//! written no further than its `struct_size`.

#[cfg(any(feature = "link-set-reads", feature = "keyexpr-on-links"))]
use wz_session_core::link_restriction::LinkRestriction;

#[cfg(feature = "keyexpr-on-links")]
use crate::abi::z_loaned_keyexpr_t;
#[cfg(feature = "link-set-reads")]
use crate::entity_handle::{entity_of, EntityHandle};
#[cfg(feature = "keyexpr-on-links")]
use crate::keyexpr::DeclaredKeyexpr;
use crate::link_slots::zext_link_set_t;
#[cfg(feature = "keyexpr-on-links")]
use crate::result::Z_EINVAL;
#[cfg(any(feature = "link-set-reads", feature = "keyexpr-on-links"))]
use crate::result::Z_ERR_NULL;
use crate::result::{ZResult, Z_OK};
#[cfg(any(feature = "matching-links", feature = "link-set-reads"))]
use crate::result::{ZEXT_ERR_UNSUPPORTED, Z_ERR_SESSION_CLOSED};
#[cfg(any(feature = "matching-links", feature = "link-set-reads"))]
use crate::session::EngineHold;
use crate::sized::{Out, SizedOut};
#[cfg(any(feature = "matching-links", feature = "link-set-reads"))]
use crate::write_filter::FilterOn;

/// What `engine` answers (`answer`) of an entity of its session, as a read door answers it:
/// `Z_ERR_SESSION_CLOSED` once the session is closed, whatever the engine still keeps, and
/// `ZEXT_ERR_UNSUPPORTED` for no answer from an open one, which keeps none in this build.
#[cfg(any(feature = "matching-links", feature = "link-set-reads"))]
fn read_of<T>(engine: &EngineHold, answer: impl FnOnce() -> Option<T>) -> Result<T, ZResult> {
    if let Some(code) = crate::session::shut_code(engine) {
        return Err(code);
    }
    answer().ok_or(ZEXT_ERR_UNSUPPORTED)
}

/// A write filter's answer link by link, as `zext_publisher_get_matching_links` and
/// `zext_querier_get_matching_links` write it: on which links that are up a peer declared what
/// the entity's filter counts (a subscriber on its key, for a querier a queryable, a complete one
/// where it asks for one), and to which links a write of it (a get, for a querier) goes now, its
/// set and the session's `write-filter-scope` applied. Sized by the program (`struct_size`
/// first); the whole struct is its base.
#[cfg(feature = "matching-links")]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_matching_links_t {
    /// The bytes of the struct the program was compiled with; the bytes written, once written.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The links whose peer declared what the filter counts: for a group, a member of it.
    pub matching: zext_link_set_t,
    /// The links a write of the entity goes to now.
    pub routed: zext_link_set_t,
    /// Whether a link no slot names has such a peer.
    pub matching_unnamed: bool,
    /// Whether a write goes to a link no slot names.
    pub routed_unnamed: bool,
    /// Zero: the bytes a C compiler would pad the struct with, named.
    pub reserved_tail: [u8; 6],
}

// The layout `zext.h` declares, the same on every target.
#[cfg(feature = "matching-links")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_matching_links_t, matching) == 8);
    assert!(offset_of!(zext_matching_links_t, routed) == 16);
    assert!(offset_of!(zext_matching_links_t, matching_unnamed) == 24);
    assert!(offset_of!(zext_matching_links_t, routed_unnamed) == 25);
    assert!(offset_of!(zext_matching_links_t, reserved_tail) == 26);
    assert!(size_of::<zext_matching_links_t>() == 32);
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
#[cfg(feature = "matching-links")]
unsafe impl SizedOut for zext_matching_links_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The body of the two matching-links doors: `out` judged first, then the entity's filter, then
/// the engine's answer.
///
/// # Safety
/// `out` must be null or a struct of `struct_size` writable bytes.
#[cfg(feature = "matching-links")]
unsafe fn matching_links(
    filter: Result<FilterOn<'_>, ZResult>,
    out: *mut zext_matching_links_t,
) -> ZResult {
    // SAFETY: the caller's.
    let out = match unsafe { Out::of(out) } {
        Ok(out) => out,
        Err(code) => return code,
    };
    let filter = match filter {
        Ok(filter) => filter,
        Err(code) => return code,
    };
    match read_of(filter.engine, || filter.links()) {
        Ok(links) => {
            out.put(&zext_matching_links_t {
                struct_size: 0,
                reserved_size: [0; 8 - core::mem::size_of::<usize>()],
                matching: zext_link_set_t {
                    slots: links.matching,
                },
                routed: zext_link_set_t {
                    slots: links.routed,
                },
                matching_unnamed: links.matching_unnamed,
                routed_unnamed: links.routed_unnamed,
                reserved_tail: [0; 6],
            });
            Z_OK
        }
        Err(code) => code,
    }
}

/// `z_publisher_get_matching_status` link by link: on which links a peer declared a subscriber on
/// the publisher's key, and to which links a put of it goes now (`zext_matching_links_t`).
/// zenoh-pico answers one `bool` for the session, read off the publisher's write filter
/// (`vendor/zenoh-pico/src/api/api.c` @
/// `matching_status->matching = !_z_write_filter_active(&publisher->_filter);`); this reads the
/// same declarations, per link.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL `out` or publisher; `Z_EINVAL` for a `struct_size` short of
/// the struct; `Z_ERR_SESSION_CLOSED` once the publisher's session is closed;
/// `ZEXT_ERR_UNSUPPORTED` for an engine with no answer by link. A refusal writes nothing.
///
/// # Safety
/// `publisher` must be null or a live loaned publisher; `out` null or a struct of `struct_size`
/// writable bytes.
#[cfg(feature = "matching-links")]
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_get_matching_links(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
    out: *mut zext_matching_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            crate::write_filter::with_filter(publisher.cast(), |filter| matching_links(filter, out))
        }
    })
}

/// `z_querier_get_matching_status` link by link: on which links a peer declared a queryable on
/// the querier's key (a complete one where the querier asks for one), and on which links a get of
/// it is asked now. The answers and refusals are `zext_publisher_get_matching_links`'s.
///
/// # Safety
/// `querier` must be null or a live loaned querier; `out` null or a struct of `struct_size`
/// writable bytes.
#[cfg(feature = "matching-links")]
#[no_mangle]
pub unsafe extern "C" fn zext_querier_get_matching_links(
    querier: *const crate::querier::z_loaned_querier_t,
    out: *mut zext_matching_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            crate::write_filter::with_filter(querier.cast(), |filter| matching_links(filter, out))
        }
    })
}

/// The set of links an entity was declared on, as the `zext_*_link_set` doors write it: whether
/// it states a set, and the set. Sized by the program (`struct_size` first); the whole struct is
/// its base.
#[cfg(any(feature = "link-set-reads", feature = "keyexpr-on-links"))]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_entity_links_t {
    /// The bytes of the struct the program was compiled with; the bytes written, once written.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// Whether the entity states a set; `false` for one that reaches every link.
    pub restricted: bool,
    /// Zero: the bytes a C compiler would pad `links` with, named.
    pub reserved: [u8; 7],
    /// Its set while `restricted`; no slot otherwise.
    pub links: zext_link_set_t,
}

// The layout `zext.h` declares, the same on every target.
#[cfg(any(feature = "link-set-reads", feature = "keyexpr-on-links"))]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_entity_links_t, restricted) == 8);
    assert!(offset_of!(zext_entity_links_t, reserved) == 9);
    assert!(offset_of!(zext_entity_links_t, links) == 16);
    assert!(size_of::<zext_entity_links_t>() == 24);
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
#[cfg(any(feature = "link-set-reads", feature = "keyexpr-on-links"))]
unsafe impl SizedOut for zext_entity_links_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// What an entity's set is read off: the session's record of its row (a subscriber, a liveliness
/// subscriber, a queryable, a token), or the record of its write filter, which keeps the set every
/// write (every get, for a querier) of a publisher or a querier is limited to.
#[cfg(feature = "link-set-reads")]
#[derive(Clone, Copy)]
enum SetHolder<'a> {
    Row(&'a EntityHandle),
    Filter(FilterOn<'a>),
}

/// The body of every `zext_*_link_set` door: `out` judged first, then the entity, then the
/// engine's answer.
///
/// # Safety
/// `out` must be null or a struct of `struct_size` writable bytes.
#[cfg(feature = "link-set-reads")]
unsafe fn entity_links(
    holder: Result<SetHolder<'_>, ZResult>,
    out: *mut zext_entity_links_t,
) -> ZResult {
    // SAFETY: the caller's.
    let out = match unsafe { Out::of(out) } {
        Ok(out) => out,
        Err(code) => return code,
    };
    let read = match holder {
        Err(code) => return code,
        Ok(SetHolder::Row(handle)) => {
            // A session gone is one closed before it.
            let Some(engine) = handle.engine() else {
                return Z_ERR_SESSION_CLOSED;
            };
            read_of(&engine, || {
                wz_capi_port::SessionApi::entity_link_set(EngineHold::as_ref(&engine), handle.row())
            })
        }
        Ok(SetHolder::Filter(filter)) => read_of(filter.engine, || filter.link_set()),
    };
    match read {
        Ok(links) => put_links(&out, links),
        Err(code) => code,
    }
}

/// Write `links` into `out` as the set doors write a set: `Z_OK`.
#[cfg(any(feature = "link-set-reads", feature = "keyexpr-on-links"))]
fn put_links(out: &Out<zext_entity_links_t>, links: LinkRestriction) -> ZResult {
    let slots = match links {
        LinkRestriction::Only(slots) => slots,
        LinkRestriction::Any => 0,
    };
    out.put(&zext_entity_links_t {
        struct_size: 0,
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        restricted: links.is_restricted(),
        reserved: [0; 7],
        links: zext_link_set_t { slots },
    });
    Z_OK
}

/// The set of links a key's declaration was told to (`zext_declare_keyexpr`'s `links`), which an
/// entity names the key by only where its own set lies within: `restricted` false for one
/// declared with no set (`z_declare_keyexpr`). Read off the key itself, which keeps its set as it
/// keeps its declaration, so a copy of the key reads the same and a closed session's key still
/// reads it. zenoh-pico's declared key has no set to read.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL `out` or key; `Z_EINVAL` for a `struct_size` short of the
/// struct; `Z_EINVAL` for a key that holds no declaration (a view, a key made with no session,
/// an entity's key), as `z_undeclare_keyexpr` refuses one. A refusal writes nothing.
///
/// # Safety
/// `keyexpr` must be null or a live loaned key; `out` null or a struct of `struct_size` writable
/// bytes.
#[cfg(feature = "keyexpr-on-links")]
#[no_mangle]
pub unsafe extern "C" fn zext_keyexpr_get_link_set(
    keyexpr: *const z_loaned_keyexpr_t,
    out: *mut zext_entity_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let out = match unsafe { Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        if keyexpr.is_null() {
            return Z_ERR_NULL;
        }
        // SAFETY: the caller's: `keyexpr` is a live loan.
        match unsafe { crate::keyexpr::declared_of(keyexpr) }.and_then(DeclaredKeyexpr::link_set) {
            Some(links) => put_links(&out, links),
            None => Z_EINVAL,
        }
    })
}

/// The holder of the entity whose owned or loaned block is `block`, of a kind whose block holds
/// its handle (`crate::entity_handle`).
///
/// # Safety
/// `block` is null or a live block of such an entity.
#[cfg(feature = "link-set-reads")]
unsafe fn row_holder<'a>(block: *const core::ffi::c_void) -> Result<SetHolder<'a>, ZResult> {
    // SAFETY: the caller's.
    unsafe { entity_of(block) }
        .map(SetHolder::Row)
        .ok_or(Z_ERR_NULL)
}

/// The set of links a publisher was declared on (`zext_declare_publisher`'s `links`), which every
/// put and delete of it that states none of its own is sent on: `restricted` false for one
/// declared with no set. zenoh-pico reads an entity's key (`z_publisher_keyexpr`) and has no set
/// to read.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL `out` or publisher; `Z_EINVAL` for a `struct_size` short of
/// the struct; `Z_ERR_SESSION_CLOSED` once the publisher's session is closed;
/// `ZEXT_ERR_UNSUPPORTED` for an engine that keeps no set. A refusal writes nothing.
///
/// # Safety
/// `publisher` must be null or a live loaned publisher; `out` null or a struct of `struct_size`
/// writable bytes.
#[cfg(feature = "link-set-reads")]
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_get_link_set(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
    out: *mut zext_entity_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            crate::write_filter::with_filter(publisher.cast(), |filter| {
                entity_links(filter.map(SetHolder::Filter), out)
            })
        }
    })
}

/// The set of links a subscriber, or a liveliness subscriber, was declared on
/// (`zext_declare_subscriber`, `zext_liveliness_declare_subscriber`). The
/// answers and refusals are `zext_publisher_get_link_set`'s.
///
/// # Safety
/// `subscriber` must be null or a live loaned subscriber; `out` null or a struct of
/// `struct_size` writable bytes.
#[cfg(feature = "link-set-reads")]
#[no_mangle]
pub unsafe extern "C" fn zext_subscriber_get_link_set(
    subscriber: *const crate::pubsub::z_loaned_subscriber_t,
    out: *mut zext_entity_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { entity_links(row_holder(subscriber.cast()), out) }
    })
}

/// The set of links a queryable was declared on (`zext_declare_queryable`). The answers
/// and refusals are `zext_publisher_get_link_set`'s.
///
/// # Safety
/// `queryable` must be null or a live loaned queryable; `out` null or a struct of `struct_size`
/// writable bytes.
#[cfg(feature = "link-set-reads")]
#[no_mangle]
pub unsafe extern "C" fn zext_queryable_get_link_set(
    queryable: *const crate::query::z_loaned_queryable_t,
    out: *mut zext_entity_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { entity_links(row_holder(queryable.cast()), out) }
    })
}

/// The set of links every get of a querier is asked on (`zext_declare_querier`). The
/// answers and refusals are `zext_publisher_get_link_set`'s.
///
/// # Safety
/// `querier` must be null or a live loaned querier; `out` null or a struct of `struct_size`
/// writable bytes.
#[cfg(feature = "link-set-reads")]
#[no_mangle]
pub unsafe extern "C" fn zext_querier_get_link_set(
    querier: *const crate::querier::z_loaned_querier_t,
    out: *mut zext_entity_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            crate::write_filter::with_filter(querier.cast(), |filter| {
                entity_links(filter.map(SetHolder::Filter), out)
            })
        }
    })
}

/// The set of links a liveliness token is announced on (`zext_liveliness_declare_token`).
/// The answers and refusals are `zext_publisher_get_link_set`'s.
///
/// # Safety
/// `token` must be null or a live loaned token; `out` null or a struct of `struct_size` writable
/// bytes.
#[cfg(feature = "link-set-reads")]
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_token_get_link_set(
    token: *const crate::liveliness::z_loaned_liveliness_token_t,
    out: *mut zext_entity_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { entity_links(row_holder(token.cast()), out) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::{Z_EINVAL, Z_ERR_NULL};
    use crate::sized::a_short_struct_is_refused_untouched;

    /// A struct of no publisher or querier is refused `Z_ERR_NULL` and left as it was, and one
    /// short of the struct is refused `Z_EINVAL` before the entity is read, untouched. Turned red
    /// by a door that reads the entity first, or writes before it judges the struct.
    #[cfg(feature = "matching-links")]
    #[test]
    fn a_short_struct_or_no_entity_is_refused_and_nothing_is_written() {
        let doors: [fn(*mut zext_matching_links_t) -> ZResult; 2] = [
            |at| {
                // SAFETY: a null publisher is the case under test; `at` is null or the test's
                // struct.
                unsafe { zext_publisher_get_matching_links(core::ptr::null(), at) }
            },
            |at| {
                // SAFETY: as above, for a querier.
                unsafe { zext_querier_get_matching_links(core::ptr::null(), at) }
            },
        ];
        for door in doors {
            a_short_struct_is_refused_untouched::<zext_matching_links_t, _>(door, Z_EINVAL);
            let mut out = zext_matching_links_t {
                struct_size: core::mem::size_of::<zext_matching_links_t>(),
                reserved_size: [0xA5; 8 - core::mem::size_of::<usize>()],
                matching: zext_link_set_t { slots: 0xA5 },
                routed: zext_link_set_t { slots: 0xA5 },
                matching_unnamed: true,
                routed_unnamed: true,
                reserved_tail: [0xA5; 6],
            };
            let before = out;
            assert_eq!(door(&mut out), Z_ERR_NULL, "no entity");
            assert_eq!(out, before, "a refusal writes nothing");
            assert_eq!(door(core::ptr::null_mut()), Z_ERR_NULL, "no struct");
        }
    }

    /// Every set door refuses a struct of no entity `Z_ERR_NULL` and one short of the struct
    /// `Z_EINVAL`, before the entity is read, and writes nothing either way. Turned red by a door
    /// that reads the entity first, or writes before it judges the struct.
    #[cfg(any(feature = "link-set-reads", feature = "keyexpr-on-links"))]
    #[test]
    fn a_set_door_refuses_a_short_struct_or_no_entity_and_writes_nothing() {
        // SAFETY (each door): a null entity is the case under test; `at` is null or the test's
        // struct. The doors are those of the build: an entity's set's and a key's set's.
        let doors: &[fn(*mut zext_entity_links_t) -> ZResult] = &[
            #[cfg(feature = "link-set-reads")]
            |at| unsafe { zext_publisher_get_link_set(core::ptr::null(), at) },
            #[cfg(feature = "link-set-reads")]
            |at| unsafe { zext_subscriber_get_link_set(core::ptr::null(), at) },
            #[cfg(feature = "link-set-reads")]
            |at| unsafe { zext_queryable_get_link_set(core::ptr::null(), at) },
            #[cfg(feature = "link-set-reads")]
            |at| unsafe { zext_querier_get_link_set(core::ptr::null(), at) },
            #[cfg(feature = "link-set-reads")]
            |at| unsafe { zext_liveliness_token_get_link_set(core::ptr::null(), at) },
            #[cfg(feature = "keyexpr-on-links")]
            |at| unsafe { zext_keyexpr_get_link_set(core::ptr::null(), at) },
        ];
        for &door in doors {
            a_short_struct_is_refused_untouched::<zext_entity_links_t, _>(door, Z_EINVAL);
            let mut out = zext_entity_links_t {
                struct_size: core::mem::size_of::<zext_entity_links_t>(),
                reserved_size: [0xA5; 8 - core::mem::size_of::<usize>()],
                restricted: true,
                reserved: [0xA5; 7],
                links: zext_link_set_t { slots: 0xA5 },
            };
            let before = out;
            assert_eq!(door(&mut out), Z_ERR_NULL, "no entity");
            assert_eq!(out, before, "a refusal writes nothing");
            assert_eq!(door(core::ptr::null_mut()), Z_ERR_NULL, "no struct");
        }
    }

    /// The doors over sessions of the cooperative engine, which numbers its links
    /// (`crate::link_sets`'s tests open them).
    #[cfg(all(
        feature = "peer",
        feature = "config-policy",
        feature = "config-limits",
        feature = "matching-links",
        feature = "link-set-reads",
        feature = "keyexpr-on-links",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "connectivity",
        feature = "time-base"
    ))]
    mod sessions {
        use core::sync::atomic::AtomicUsize;

        use super::*;
        use crate::abi::z_loaned_keyexpr_t;
        use crate::link_sets::tests::sessions::{count_sample, key, open, World};
        use crate::link_sets::{
            zext_declare_querier, zext_declare_queryable, zext_declare_subscriber,
            zext_liveliness_declare_subscriber, zext_liveliness_declare_token,
            zext_liveliness_subscriber_options_t, zext_liveliness_token_options_t,
            zext_querier_options_t, zext_queryable_options_t, zext_subscriber_options_t,
            DeclareOptions,
        };
        use crate::liveliness::{
            z_liveliness_token_loan, z_liveliness_token_move, z_liveliness_undeclare_token,
            z_owned_liveliness_token_t,
        };
        use crate::publication::zext_declare_publisher;
        use crate::{
            z_closure_query, z_closure_query_move, z_closure_sample, z_closure_sample_move,
            z_declare_publisher, z_declare_querier, z_declare_queryable, z_declare_subscriber,
            z_owned_closure_query_t, z_owned_closure_sample_t, z_owned_publisher_t,
            z_owned_querier_t, z_owned_queryable_t, z_owned_session_t, z_owned_subscriber_t,
            z_publisher_drop, z_publisher_loan, z_publisher_move, z_querier_drop, z_querier_loan,
            z_querier_move, z_queryable_drop, z_queryable_loan, z_queryable_move, z_session_loan,
            z_subscriber_drop, z_subscriber_loan, z_subscriber_move, Z_CONFIG_CONNECT_KEY,
            Z_CONFIG_LISTEN_KEY,
        };

        /// A struct of this build's size, its sets and flags set so a write of every member shows.
        fn fresh() -> zext_matching_links_t {
            zext_matching_links_t {
                struct_size: core::mem::size_of::<zext_matching_links_t>(),
                reserved_size: [0xFF; 8 - core::mem::size_of::<usize>()],
                matching: zext_link_set_t { slots: u64::MAX },
                routed: zext_link_set_t { slots: u64::MAX },
                matching_unnamed: true,
                routed_unnamed: true,
                reserved_tail: [0xFF; 6],
            }
        }

        /// What `publisher` answers now.
        unsafe fn publisher_links(publisher: &z_owned_publisher_t) -> zext_matching_links_t {
            let mut out = fresh();
            assert_eq!(
                zext_publisher_get_matching_links(z_publisher_loan(publisher), &mut out),
                Z_OK
            );
            assert_eq!(
                out.struct_size,
                core::mem::size_of::<zext_matching_links_t>()
            );
            assert!(
                out.reserved_size
                    .iter()
                    .chain(&out.reserved_tail)
                    .all(|b| *b == 0),
                "the reserved bytes are written zero"
            );
            out
        }

        /// A publisher on `keyexpr` of the session `zs`, limited to `links` when it is given.
        unsafe fn publisher_on(
            session: &z_owned_session_t,
            keyexpr: &z_loaned_keyexpr_t,
            links: Option<&zext_link_set_t>,
        ) -> z_owned_publisher_t {
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            let declared = match links {
                Some(links) => crate::publication::zext_declare_publisher(
                    z_session_loan(session),
                    &mut publisher,
                    keyexpr,
                    core::ptr::null(),
                    &crate::publication::zext_publisher_options_t {
                        links: *links,
                        ..crate::publication::zext_publisher_options_t::default()
                    },
                ),
                None => z_declare_publisher(
                    z_session_loan(session),
                    &mut publisher,
                    keyexpr,
                    core::ptr::null(),
                ),
            };
            assert_eq!(declared, Z_OK);
            publisher
        }

        /// The dialled link is the slot of the dialler's one connect row, and the listener's one
        /// port the slot of its one listen row. Once the listener's subscriber is declared, the
        /// dialler's publisher on its connect row reads a match there and a write that goes there;
        /// its publisher limited to a port's slot reads the same match and a write that goes
        /// nowhere, since the dialler listens on no port; its publisher on a key nobody subscribes
        /// reads no match, and a write that goes there until the listener said it told all it holds;
        /// and the listener's own publisher, on the key the dialler subscribes, reads both on its
        /// port's slot. Turned red by an answer that
        /// leaves the entity's set out of `routed` (`Reach`), counts a link without its peer's
        /// declaration as `matching` (`FilterMatch::declared_on`), or numbers a face by another
        /// slot than the one a set names it by (`link_sets::face_link`).
        #[test]
        fn each_link_reads_its_own_match_and_route() {
            let world = World::new();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
                let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
                let heard = AtomicUsize::new(0);
                let counter: *mut core::ffi::c_void = core::ptr::from_ref(&heard).cast_mut().cast();
                let subscribe = |session: &z_owned_session_t, keyexpr: &z_loaned_keyexpr_t| {
                    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                    assert_eq!(
                        z_closure_sample(&mut closure, Some(count_sample), None, counter),
                        Z_OK
                    );
                    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                    assert_eq!(
                        z_declare_subscriber(
                            z_session_loan(session),
                            &mut subscriber,
                            keyexpr,
                            z_closure_sample_move(&mut closure),
                            core::ptr::null(),
                        ),
                        Z_OK
                    );
                    subscriber
                };
                let (to_listener, to_dialler) =
                    (key("demo/reads/to-listener"), key("demo/reads/to-dialler"));
                let mut subscribers = [
                    subscribe(&listener, &to_listener),
                    subscribe(&dialler, &to_dialler),
                ];
                let bit = |slot: Option<wz_session_core::link_restriction::LinkSlot>| {
                    1u64 << slot.expect("a slot of the build").get()
                };
                let dialled = bit(wz_session_core::link_restriction::LinkSlot::dial(0));
                let port = bit(wz_session_core::link_restriction::LinkSlot::listener(0));
                let on_dialled = zext_link_set_t { slots: dialled };
                let on_port = zext_link_set_t { slots: port };
                let mut publishers = [
                    publisher_on(&dialler, &to_listener, Some(&on_dialled)),
                    publisher_on(&dialler, &to_listener, Some(&on_port)),
                    publisher_on(&dialler, &key("demo/reads/nobody"), None),
                    publisher_on(&listener, &to_dialler, None),
                ];
                let nobody = publisher_links(&publishers[2]);
                assert_eq!(
                    (nobody.matching.slots, nobody.routed.slots),
                    (0, dialled),
                    "a match of the listener's may be on its way"
                );
                world.turns_until("the listener's subscriber to reach the dialler", || {
                    publisher_links(&publishers[0]).matching.slots == dialled
                });
                world.turns_until("the dialler's subscriber to reach the listener", || {
                    publisher_links(&publishers[3]).matching.slots == port
                });
                let to_dialled = publisher_links(&publishers[0]);
                assert_eq!(
                    to_dialled.routed.slots, dialled,
                    "a put goes to the dialled link"
                );
                assert!(!to_dialled.matching_unnamed && !to_dialled.routed_unnamed);
                let to_port = publisher_links(&publishers[1]);
                assert_eq!(
                    to_port.matching.slots, dialled,
                    "the peer declared it all the same"
                );
                assert_eq!(to_port.routed.slots, 0, "no link of its set is up");
                world.turns_until("the listener to have told the dialler all it holds", || {
                    publisher_links(&publishers[2]).routed.slots == 0
                });
                assert_eq!(publisher_links(&publishers[2]).matching.slots, 0);
                assert_eq!(
                    publisher_links(&publishers[3]).routed.slots,
                    port,
                    "the listener's port is its listen row's slot"
                );
                for publisher in &mut publishers {
                    z_publisher_drop(z_publisher_move(publisher));
                }
                for subscriber in &mut subscribers {
                    z_subscriber_drop(z_subscriber_move(subscriber));
                }
                world.end([dialler, listener]);
            }
        }

        /// A querier reads its queryables as a publisher reads its subscribers: the dialler's
        /// querier on the key the listener answers reads a match and a get that goes on slot 0.
        /// Turned red by a querier whose door reads another entity's filter, or a plane counted as
        /// the other's.
        #[test]
        fn a_querier_reads_the_queryable_its_peer_declared() {
            let world = World::new();
            // SAFETY: as above.
            unsafe {
                let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
                let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
                let answered = key("demo/reads/answered");
                let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_query(&mut closure, None, None, core::ptr::null_mut()),
                    Z_OK
                );
                let mut queryable: z_owned_queryable_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_queryable(
                        z_session_loan(&*listener),
                        &mut queryable,
                        &answered,
                        z_closure_query_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                let mut querier: z_owned_querier_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_querier(
                        z_session_loan(&*dialler),
                        &mut querier,
                        &answered,
                        core::ptr::null_mut(),
                    ),
                    Z_OK
                );
                let read = || {
                    let mut out = fresh();
                    assert_eq!(
                        zext_querier_get_matching_links(z_querier_loan(&querier), &mut out),
                        Z_OK
                    );
                    out
                };
                world.turns_until("the listener's queryable to reach the dialler", || {
                    read().matching.slots == 1
                });
                assert_eq!(read().routed.slots, 1, "a get is asked on the dialled link");
                // A publisher on the same key counts subscribers, of which there is none.
                let mut publisher = publisher_on(&dialler, &answered, None);
                assert_eq!(publisher_links(&publisher).matching.slots, 0);
                z_publisher_drop(z_publisher_move(&mut publisher));
                z_querier_drop(z_querier_move(&mut querier));
                z_queryable_drop(z_queryable_move(&mut queryable));
                world.end([dialler, listener]);
            }
        }

        /// A struct of this build's size, its members set so a write of each shows.
        fn fresh_set() -> zext_entity_links_t {
            zext_entity_links_t {
                struct_size: core::mem::size_of::<zext_entity_links_t>(),
                reserved_size: [0xFF; 8 - core::mem::size_of::<usize>()],
                restricted: true,
                reserved: [0xFF; 7],
                links: zext_link_set_t { slots: u64::MAX },
            }
        }

        /// What `door` writes, `Z_OK` expected: `(restricted, slots)`.
        fn read_set(door: impl FnOnce(*mut zext_entity_links_t) -> ZResult) -> (bool, u64) {
            let mut out = fresh_set();
            assert_eq!(door(&mut out), Z_OK);
            assert_eq!(out.struct_size, core::mem::size_of::<zext_entity_links_t>());
            assert!(
                out.reserved_size
                    .iter()
                    .chain(&out.reserved)
                    .all(|b| *b == 0),
                "the reserved bytes are written zero"
            );
            (out.restricted, out.links.slots)
        }

        /// The key's declaration as the engine of `zs` names it for an entity told to `links`:
        /// its id, `0` where the key is named whole.
        unsafe fn named_for(
            zs: *const crate::session::z_loaned_session_t,
            loan: *const z_loaned_keyexpr_t,
            links: Option<LinkRestriction>,
        ) -> u16 {
            let handle = crate::session::session_handle(zs).expect("an open session");
            let engine = crate::session::engine_ref(handle);
            let wire = match links {
                Some(links) => crate::keyexpr::wire_key_on(
                    &*loan,
                    engine,
                    wz_session_core::link_restriction::RowLinks::keeping(links),
                ),
                None => crate::keyexpr::wire_key_of(&*loan, engine),
            };
            wire.mapping_id
        }

        /// A key declared on a set reads its set back, and so does its copy, while a key declared
        /// on no set reads none and a view, which holds no declaration, is refused; the
        /// declaration names the key for an entity of a set within its own and never for a put,
        /// which may go to any link, nor for an entity of a wider set; the same key on the same set
        /// shares one declaration, and on another set or on none is one apart. On a session whose
        /// policy is off the door refuses the set by name and options short of their base are
        /// refused before the session is read, writing nothing. The CONTROL is the key declared on no set, named
        /// for every write. Turned red by a key that keeps no set (`WireDeclaration::links`), a
        /// declaration named outside its set (`DeclaredKeyexpr::wire_on`, `held_on`), or a set taken for
        /// another by the key alone (`declare_on`).
        #[test]
        fn a_key_declared_on_a_set_names_itself_within_its_set_alone() {
            use crate::keyexpr::{
                z_declare_keyexpr, z_keyexpr_clone, z_keyexpr_drop, z_keyexpr_loan, z_keyexpr_move,
            };
            use crate::link_sets::{zext_declare_keyexpr, zext_keyexpr_options_t};
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let world = World::new();
                let session = open(&world, Z_CONFIG_LISTEN_KEY, c"on");
                let zs = z_session_loan(&*session);
                let text = key("demo/sets/declared");
                let slot_1 = zext_link_set_t { slots: 1 << 1 };
                let only_1 = LinkRestriction::only([1]).expect("one slot");
                let both = LinkRestriction::only([0, 1]).expect("two slots");
                let mut on_set: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_keyexpr(
                        zs,
                        &mut on_set,
                        &text,
                        &zext_keyexpr_options_t::on(slot_1)
                    ),
                    Z_OK
                );
                let set_key = z_keyexpr_loan(&on_set);
                assert_eq!(
                    read_set(|at| zext_keyexpr_get_link_set(set_key, at)),
                    (true, 1 << 1)
                );
                let mut copy: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
                assert_eq!(z_keyexpr_clone(&mut copy, set_key), Z_OK);
                assert_eq!(
                    read_set(|at| zext_keyexpr_get_link_set(z_keyexpr_loan(&copy), at)),
                    (true, 1 << 1),
                    "a copy keeps the set"
                );
                let mut anywhere: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
                assert_eq!(z_declare_keyexpr(zs, &mut anywhere, set_key), Z_OK);
                let plain = z_keyexpr_loan(&anywhere);
                assert_eq!(
                    read_set(|at| zext_keyexpr_get_link_set(plain, at)),
                    (false, 0)
                );
                let mut again: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_keyexpr(
                        zs,
                        &mut again,
                        &text,
                        &zext_keyexpr_options_t::on(slot_1)
                    ),
                    Z_OK
                );

                let id = named_for(zs, set_key, Some(only_1));
                assert_ne!(id, 0, "an entity of the set is named by the declaration");
                assert_eq!(
                    named_for(zs, z_keyexpr_loan(&again), Some(only_1)),
                    id,
                    "the same set shares one declaration"
                );
                assert_eq!(named_for(zs, z_keyexpr_loan(&copy), Some(only_1)), id);
                assert_eq!(named_for(zs, set_key, None), 0, "a put names it whole");
                assert_eq!(
                    named_for(zs, set_key, Some(both)),
                    0,
                    "an entity of a wider set names it whole"
                );
                let control = named_for(zs, plain, None);
                assert_ne!(control, 0, "CONTROL: a key on no set names a put");
                assert_ne!(control, id, "the same key on no set is a declaration apart");
                let declared = crate::keyexpr::declared_of(set_key).expect("a kept key");
                let handle = crate::session::session_handle(zs).expect("an open session");
                let engine = crate::session::engine_held(handle);
                let within = wz_session_core::link_restriction::RowLinks::keeping(only_1);
                let wider = wz_session_core::link_restriction::RowLinks::keeping(both);
                assert!(declared.held_on(engine, within).is_some());
                assert!(declared.held_on(engine, wider).is_none());

                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, None, None, core::ptr::null_mut()),
                    Z_OK
                );
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_subscriber(
                        zs,
                        &mut subscriber,
                        set_key,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                        &zext_subscriber_options_t::on(slot_1),
                    ),
                    Z_OK,
                    "an entity of the set declares on the key"
                );
                z_subscriber_drop(z_subscriber_move(&mut subscriber));

                let view = key("demo/sets/view");
                let mut out = fresh_set();
                let before = out;
                assert_eq!(zext_keyexpr_get_link_set(&view, &mut out), Z_EINVAL);
                assert_eq!(
                    out, before,
                    "a view holds no declaration and is written nothing"
                );
                let mut refused: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
                let short = zext_keyexpr_options_t {
                    struct_size: core::mem::size_of::<usize>(),
                    ..zext_keyexpr_options_t::on(slot_1)
                };
                assert_eq!(
                    zext_declare_keyexpr(zs, &mut refused, &text, &short),
                    Z_EINVAL
                );
                assert!(crate::link_sets::tests::sessions::is_null(&refused));
                for owned in [&mut on_set, &mut copy, &mut anywhere, &mut again] {
                    z_keyexpr_drop(z_keyexpr_move(owned));
                }
                world.end([session]);

                let world_off = World::new();

                let off = open(&world_off, Z_CONFIG_LISTEN_KEY, c"off");
                assert_eq!(
                    zext_declare_keyexpr(
                        z_session_loan(&*off),
                        &mut refused,
                        &text,
                        &zext_keyexpr_options_t::on(slot_1)
                    ),
                    crate::result::ZEXT_ERR_POLICY_OFF
                );
                assert!(crate::link_sets::tests::sessions::is_null(&refused));
                world_off.end([off]);
            }
        }

        /// The session's key-wire form decides nothing of what a set answers: under each form a key
        /// is declared on a set where `entity-link-restriction` is on, its set read back, and
        /// refused by name with the block null where it is off. The CONTROL is upstream's form,
        /// `declared`. Turned red by a door that reads the form before the policy, or a form whose
        /// session honours no set (`acquire_keyexpr_on_links`).
        #[cfg(feature = "keyexpr-declare-on-use")]
        #[test]
        fn a_key_is_declared_on_a_set_under_every_key_wire_form() {
            use crate::keyexpr::{z_keyexpr_drop, z_keyexpr_loan, z_keyexpr_move};
            use crate::link_sets::tests::sessions::{is_null, state};
            use crate::link_sets::{zext_declare_keyexpr, zext_keyexpr_options_t};
            for form in [c"declared", c"literal", c"on-use"] {
                for (sets, answer) in [(c"on", Z_OK), (c"off", crate::result::ZEXT_ERR_POLICY_OFF)]
                {
                    let world = World::new();
                    // SAFETY: every pointer is to a live value of this frame or the config the
                    // world lends the statement; the owned block starts null and is dropped once.
                    unsafe {
                        world.configure_next_open(move |config| {
                            state(config, sets);
                            let stated = crate::config_policy::zext_config_set_policy(
                                config,
                                c"key-wire-form".as_ptr(),
                                form.as_ptr(),
                            );
                            assert_eq!(stated, Z_OK, "{form:?} is in the test build's domain");
                        });
                        let session = world.listening();
                        let text = key("demo/sets/form");
                        let mut declared: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
                        let answered = zext_declare_keyexpr(
                            z_session_loan(&*session),
                            &mut declared,
                            &text,
                            &zext_keyexpr_options_t::on(zext_link_set_t { slots: 1 << 1 }),
                        );
                        assert_eq!(answered, answer, "{form:?}, sets {sets:?}");
                        if answered == Z_OK {
                            assert_eq!(
                                read_set(|at| zext_keyexpr_get_link_set(
                                    z_keyexpr_loan(&declared),
                                    at
                                )),
                                (true, 1 << 1),
                                "{form:?}"
                            );
                        } else {
                            assert!(is_null(&declared), "{form:?}: a refused key is left null");
                        }
                        z_keyexpr_drop(z_keyexpr_move(&mut declared));
                        world.end([session]);
                    }
                }
            }
        }

        /// The bytes the sessions of `world` sent on their link for `step`, the world at rest
        /// before it and after it.
        #[cfg(feature = "keyexpr-declare-on-use")]
        fn bytes_of(world: &World, step: impl FnOnce()) -> usize {
            world.turns_to_rest();
            let _ = world.take_carried();
            step();
            world.turns_to_rest();
            world.take_carried()
        }

        /// The bytes each step of a key declared on a set sends, in the order they are made.
        #[cfg(feature = "keyexpr-declare-on-use")]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        struct Steps {
            /// The key's declaration.
            told: usize,
            /// A put on the declared key, which may go to any link.
            put: usize,
            /// The first put of a publisher of the set, and the one after it.
            published: [usize; 2],
            /// The key's undeclaration, the publisher gone before it.
            gone: usize,
        }

        /// The steps of a key declared on `links`, or on every link where none is stated, by a
        /// client whose session names its keys in `form`, a subscriber of the key at the one
        /// peer hearing every put.
        #[cfg(feature = "keyexpr-declare-on-use")]
        fn steps_of(form: &'static core::ffi::CStr, links: Option<zext_link_set_t>) -> Steps {
            use crate::keyexpr::{
                z_declare_keyexpr, z_keyexpr_loan, z_keyexpr_move, z_undeclare_keyexpr,
            };
            use crate::link_sets::tests::sessions::state;
            use crate::link_sets::{zext_declare_keyexpr, zext_keyexpr_options_t};
            use crate::{
                z_bytes_copy_from_str, z_bytes_move, z_owned_bytes_t, z_publisher_put, z_put,
            };
            let world = World::new();
            // SAFETY: every pointer is to a live value of this frame or the config the world lends
            // the statement; each owned block starts null and is let go of once.
            unsafe {
                let payload = || {
                    let mut payload: z_owned_bytes_t = core::mem::zeroed();
                    assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                    payload
                };
                let listener = world.listening();
                world.configure_next_open(move |config| {
                    state(config, c"on");
                    let stated = crate::config_policy::zext_config_set_policy(
                        config,
                        c"key-wire-form".as_ptr(),
                        form.as_ptr(),
                    );
                    assert_eq!(stated, Z_OK, "{form:?} is in the test build's domain");
                });
                let dialler = world.dialling();
                let zs = z_session_loan(&*dialler);
                let text = key("demo/sets/steps");
                let heard = AtomicUsize::new(0);
                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                let counter = core::ptr::from_ref(&heard).cast_mut().cast();
                assert_eq!(
                    z_closure_sample(&mut closure, Some(count_sample), None, counter),
                    Z_OK
                );
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&*listener),
                        &mut subscriber,
                        &text,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                let mut declared: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
                let told = bytes_of(&world, || {
                    let answered = match links {
                        Some(links) => {
                            let on = zext_keyexpr_options_t::on(links);
                            zext_declare_keyexpr(zs, &mut declared, &text, &on)
                        }
                        None => z_declare_keyexpr(zs, &mut declared, &text),
                    };
                    assert_eq!(answered, Z_OK, "{form:?}");
                });
                let put = bytes_of(&world, || {
                    let key = z_keyexpr_loan(&declared);
                    let sent = z_put(zs, key, z_bytes_move(&mut payload()), core::ptr::null());
                    assert_eq!(sent, Z_OK);
                });
                let mut publisher =
                    publisher_on(&dialler, &*z_keyexpr_loan(&declared), links.as_ref());
                let published = [(); 2].map(|()| {
                    bytes_of(&world, || {
                        let sent = z_publisher_put(
                            z_publisher_loan(&publisher),
                            z_bytes_move(&mut payload()),
                            core::ptr::null(),
                        );
                        assert_eq!(sent, Z_OK);
                    })
                });
                let to_peer = links.is_none_or(|links| links.slots & 1 == 1);
                assert_eq!(
                    heard.load(core::sync::atomic::Ordering::SeqCst),
                    if to_peer { 3 } else { 1 },
                    "{form:?}: each put that goes to the peer is heard once"
                );
                z_publisher_drop(z_publisher_move(&mut publisher));
                let gone = bytes_of(&world, || {
                    let answered = z_undeclare_keyexpr(zs, z_keyexpr_move(&mut declared));
                    assert_eq!(answered, Z_OK);
                });
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                world.end([dialler, listener]);
                Steps {
                    told,
                    put,
                    published,
                    gone,
                }
            }
        }

        /// A key declared on a set is told to the set's peer, and retracted from it, when one on
        /// every link is under the session's key-wire form: as it is declared, or under `on-use`
        /// before the first put that names it. A put that may go to any link names the key whole
        /// under every form, and so does each put under `literal`. The CONTROL is `declared`,
        /// upstream's. A set whose link is down sends the put on any link and nothing else. Turned
        /// red by a declaration on a set told by another rule than one on every link, or by one
        /// told outside its set.
        #[cfg(feature = "keyexpr-declare-on-use")]
        #[test]
        fn a_key_on_a_set_is_told_when_its_key_wire_form_says() {
            let [at_once, on_use, whole] = [c"declared", c"on-use", c"literal"].map(|form| {
                let on_set = steps_of(form, Some(zext_link_set_t { slots: 1 }));
                let on_all = steps_of(form, None);
                // The put before the publisher's names a key of every link by its declaration, and
                // so may tell it first: the publisher's second put is the one that compares.
                assert_eq!(
                    (on_set.told, on_set.published[1], on_set.gone),
                    (on_all.told, on_all.published[1], on_all.gone),
                    "{form:?}: a set is told as every link is"
                );
                on_set
            });
            assert!(at_once.told > 0 && at_once.gone > 0, "CONTROL: {at_once:?}");
            let [first, second] = at_once.published;
            assert_eq!(first, second, "each put names the key told before it");
            assert!(second < at_once.put, "by its id: {at_once:?}");
            let expected = Steps {
                told: 0,
                published: [at_once.told + second, second],
                ..at_once
            };
            assert_eq!(on_use, expected, "on-use");
            assert_eq!(whole.published, [at_once.put; 2], "literal names it whole");
            let port = wz_session_core::link_restriction::LISTENER_SLOTS.start;
            let elsewhere = zext_link_set_t { slots: 1 << port };
            for form in [c"declared", c"on-use", c"literal"] {
                let expected = Steps {
                    told: 0,
                    put: at_once.put,
                    published: [0; 2],
                    gone: 0,
                };
                assert_eq!(steps_of(form, Some(elsewhere)), expected, "{form:?}");
            }
        }

        /// A sample closure that counts nothing.
        unsafe fn quiet_samples() -> z_owned_closure_sample_t {
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, None, None, core::ptr::null_mut()),
                Z_OK
            );
            closure
        }

        /// Each kind of entity reads back the set its door stated, and the one its upstream twin
        /// declared (the door handed no set) reads none: a subscriber on slot 1, a liveliness
        /// subscriber on slot 0, a queryable on slots 0 and 1, a token on slot 1, a publisher on
        /// slot 1 and a querier on slot 0. Turned red by a door that reads another record than its
        /// entity's (`SetHolder`), a querier's set kept in its place and not in its write filter
        /// (`declare_by`), or `restricted` read off anything but the record.
        #[test]
        fn each_entity_reads_back_the_set_it_was_declared_on() {
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let world = World::new();
                let session = open(&world, Z_CONFIG_LISTEN_KEY, c"on");
                let zs = z_session_loan(&*session);
                let on = key("demo/sets/entity");
                let slot_0 = zext_link_set_t { slots: 1 };
                let slot_1 = zext_link_set_t { slots: 1 << 1 };
                let both = zext_link_set_t { slots: 0b11 };
                let none = zext_link_set_t { slots: 0 };
                let stated = |links: Option<&zext_link_set_t>, slots: u64| {
                    (*links.unwrap_or(&none), (links.is_some(), slots))
                };
                for (links, expected) in [stated(Some(&slot_1), 1 << 1), stated(None, 0)] {
                    let mut closure = quiet_samples();
                    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                    assert_eq!(
                        zext_declare_subscriber(
                            zs,
                            &mut subscriber,
                            &on,
                            z_closure_sample_move(&mut closure),
                            core::ptr::null(),
                            &zext_subscriber_options_t::on(links),
                        ),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_subscriber_get_link_set(z_subscriber_loan(&subscriber), at)
                    });
                    assert_eq!(read, expected, "a subscriber");
                    z_subscriber_drop(z_subscriber_move(&mut subscriber));
                }
                for (links, expected) in [stated(Some(&slot_0), 1), stated(None, 0)] {
                    let mut closure = quiet_samples();
                    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                    assert_eq!(
                        zext_liveliness_declare_subscriber(
                            zs,
                            &mut subscriber,
                            &on,
                            z_closure_sample_move(&mut closure),
                            core::ptr::null_mut(),
                            &zext_liveliness_subscriber_options_t::on(links),
                        ),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_subscriber_get_link_set(z_subscriber_loan(&subscriber), at)
                    });
                    assert_eq!(read, expected, "a liveliness subscriber");
                    z_subscriber_drop(z_subscriber_move(&mut subscriber));
                }
                for (links, expected) in [stated(Some(&both), 0b11), stated(None, 0)] {
                    let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                    assert_eq!(
                        z_closure_query(&mut closure, None, None, core::ptr::null_mut()),
                        Z_OK
                    );
                    let mut queryable: z_owned_queryable_t = core::mem::zeroed();
                    assert_eq!(
                        zext_declare_queryable(
                            zs,
                            &mut queryable,
                            &on,
                            z_closure_query_move(&mut closure),
                            core::ptr::null(),
                            &zext_queryable_options_t::on(links),
                        ),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_queryable_get_link_set(z_queryable_loan(&queryable), at)
                    });
                    assert_eq!(read, expected, "a queryable");
                    z_queryable_drop(z_queryable_move(&mut queryable));
                }
                for (links, expected) in [stated(Some(&slot_1), 1 << 1), stated(None, 0)] {
                    let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
                    assert_eq!(
                        zext_liveliness_declare_token(
                            zs,
                            &mut token,
                            &on,
                            core::ptr::null(),
                            &zext_liveliness_token_options_t::on(links),
                        ),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_liveliness_token_get_link_set(z_liveliness_token_loan(&token), at)
                    });
                    assert_eq!(read, expected, "a token");
                    assert_eq!(
                        z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
                        Z_OK
                    );
                }
                for (links, expected) in [stated(Some(&slot_1), 1 << 1), stated(None, 0)] {
                    let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                    assert_eq!(
                        zext_declare_publisher(
                            zs,
                            &mut publisher,
                            &on,
                            core::ptr::null(),
                            &crate::publication::zext_publisher_options_t {
                                links,
                                ..crate::publication::zext_publisher_options_t::default()
                            },
                        ),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_publisher_get_link_set(z_publisher_loan(&publisher), at)
                    });
                    assert_eq!(read, expected, "a publisher");
                    z_publisher_drop(z_publisher_move(&mut publisher));
                }
                for (links, expected) in [stated(Some(&slot_0), 1), stated(None, 0)] {
                    let mut querier: z_owned_querier_t = core::mem::zeroed();
                    assert_eq!(
                        zext_declare_querier(
                            zs,
                            &mut querier,
                            &on,
                            core::ptr::null_mut(),
                            &zext_querier_options_t::on(links),
                        ),
                        Z_OK
                    );
                    let read =
                        read_set(|at| zext_querier_get_link_set(z_querier_loan(&querier), at));
                    assert_eq!(read, expected, "a querier");
                    z_querier_drop(z_querier_move(&mut querier));
                }
                world.end([session]);
            }
        }

        /// A subscriber whose session was closed reads `Z_ERR_SESSION_CLOSED`, and nothing is
        /// written. Turned red by a set read off a closed session's record, or no answer of a
        /// closed session read as an engine's that keeps no set.
        #[test]
        fn a_closed_sessions_subscriber_reads_no_set() {
            // SAFETY: as above.
            unsafe {
                let world = World::new();
                let mut session = open(&world, Z_CONFIG_LISTEN_KEY, c"on");
                let mut closure = quiet_samples();
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_subscriber(
                        z_session_loan(&*session),
                        &mut subscriber,
                        &key("demo/sets/closed"),
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                        &zext_subscriber_options_t::on(zext_link_set_t { slots: 1 }),
                    ),
                    Z_OK
                );
                assert_eq!(world.close(&mut session), Z_OK);
                let mut out = fresh_set();
                let before = out;
                assert_eq!(
                    zext_subscriber_get_link_set(z_subscriber_loan(&subscriber), &mut out),
                    Z_ERR_SESSION_CLOSED
                );
                assert_eq!(out, before);
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                world.end([session]);
            }
        }

        /// A publisher whose session was closed reads `Z_ERR_SESSION_CLOSED`, and nothing is
        /// written. Turned red by a closed session's answer read as an engine's that answers no
        /// link apart.
        #[test]
        fn a_closed_sessions_publisher_is_refused_as_closed() {
            // SAFETY: as above.
            unsafe {
                let world = World::new();
                let mut session = open(&world, Z_CONFIG_LISTEN_KEY, c"on");
                let mut publisher = publisher_on(&session, &key("demo/reads/closed"), None);
                assert_eq!(world.close(&mut session), Z_OK);
                let mut out = fresh();
                let before = out;
                assert_eq!(
                    zext_publisher_get_matching_links(z_publisher_loan(&publisher), &mut out),
                    Z_ERR_SESSION_CLOSED
                );
                assert_eq!(out, before);
                z_publisher_drop(z_publisher_move(&mut publisher));
                world.end([session]);
            }
        }
    }
}
