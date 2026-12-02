// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program reads of the links of its session (policy `entity-link-restriction`), wz's own
//! and declared in `zext.h` beside the doors that state a set (`crate::link_sets`): a publisher's
//! or a querier's write filter answered link by link, the set an entity was declared on, and where
//! a liveliness token stands with the peers of the links it may use.
//!
//! Every answer names a link by the slot a set names it by, so a program compares what it reads
//! with what it stated bit for bit, and a link no slot names is a flag of its own. Every struct
//! written here is sized by the program (`crate::sized`): judged before anything else, and
//! written no further than its `struct_size`.

use wz_session_core::link_restriction::LinkRestriction;

use crate::abi::z_loaned_keyexpr_t;
use crate::entity_handle::{entity_of, EntityHandle};
use crate::keyexpr::DeclaredKeyexpr;
use crate::link_sets::zext_link_set_t;
use crate::result::{
    ZResult, ZEXT_ERR_UNSUPPORTED, Z_ERR_INVALID, Z_ERR_NULL, Z_ERR_SESSION_CLOSED,
    Z_ERR_TRANSPORT_TX_FAILED, Z_OK,
};
use crate::session::EngineHold;
use crate::sized::{Out, SizedOut};
use crate::write_filter::FilterOn;

/// What `engine` answers (`answer`) of an entity of its session, as a read door answers it:
/// `Z_ERR_SESSION_CLOSED` once the session is closed, whatever the engine still keeps, and
/// `ZEXT_ERR_UNSUPPORTED` for no answer from an open one, which keeps none in this build.
fn read_of<T>(engine: &EngineHold, answer: impl FnOnce() -> Option<T>) -> Result<T, ZResult> {
    if wz_capi_port::SessionEngine::is_closed(EngineHold::as_ref(engine)) {
        return Err(Z_ERR_SESSION_CLOSED);
    }
    answer().ok_or(ZEXT_ERR_UNSUPPORTED)
}

/// A write filter's answer link by link, as `zext_publisher_get_matching_links` and
/// `zext_querier_get_matching_links` write it: on which links that are up a peer declared what
/// the entity's filter counts (a subscriber on its key, for a querier a queryable, a complete one
/// where it asks for one), and to which links a write of it (a get, for a querier) goes now, its
/// set and the session's `write-filter-scope` applied. Sized by the program (`struct_size`
/// first); the whole struct is its base.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_matching_links_t {
    /// The bytes of the struct the program was compiled with; the bytes written, once written.
    pub struct_size: usize,
    /// The links whose peer declared what the filter counts: for a group, a member of it.
    pub matching: zext_link_set_t,
    /// The links a write of the entity goes to now.
    pub routed: zext_link_set_t,
    /// Whether a link no slot names has such a peer.
    pub matching_unnamed: bool,
    /// Whether a write goes to a link no slot names.
    pub routed_unnamed: bool,
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_matching_links_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The body of the two matching-links doors: `out` judged first, then the entity's filter, then
/// the engine's answer.
///
/// # Safety
/// `out` must be null or a struct of `struct_size` writable bytes.
unsafe fn matching_links(filter: Option<FilterOn<'_>>, out: *mut zext_matching_links_t) -> ZResult {
    // SAFETY: the caller's.
    let out = match unsafe { Out::of(out) } {
        Ok(out) => out,
        Err(code) => return code,
    };
    let Some(filter) = filter else {
        return Z_ERR_NULL;
    };
    match read_of(filter.engine, || filter.links()) {
        Ok(links) => {
            out.put(&zext_matching_links_t {
                struct_size: 0,
                matching: zext_link_set_t {
                    slots: links.matching,
                },
                routed: zext_link_set_t {
                    slots: links.routed,
                },
                matching_unnamed: links.matching_unnamed,
                routed_unnamed: links.routed_unnamed,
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
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_get_matching_links(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
    out: *mut zext_matching_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { matching_links(crate::pubsub::publisher_filter(publisher), out) }
    })
}

/// `z_querier_get_matching_status` link by link: on which links a peer declared a queryable on
/// the querier's key (a complete one where the querier asks for one), and on which links a get of
/// it is asked now. The answers and refusals are `zext_publisher_get_matching_links`'s.
///
/// # Safety
/// `querier` must be null or a live loaned querier; `out` null or a struct of `struct_size`
/// writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_querier_get_matching_links(
    querier: *const crate::querier::z_loaned_querier_t,
    out: *mut zext_matching_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { matching_links(crate::querier::querier_filter(querier), out) }
    })
}

/// The set of links an entity was declared on, as the `zext_*_link_set` doors write it: whether
/// it states a set, and the set. Sized by the program (`struct_size` first); the whole struct is
/// its base.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_entity_links_t {
    /// The bytes of the struct the program was compiled with; the bytes written, once written.
    pub struct_size: usize,
    /// Whether the entity states a set; `false` for one that reaches every link.
    pub restricted: bool,
    /// Its set while `restricted`; no slot otherwise.
    pub links: zext_link_set_t,
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_entity_links_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// What an entity's set is read off: the session's record of its row (a subscriber, a liveliness
/// subscriber, a queryable, a token), or the record of its write filter, which keeps the set every
/// write (every get, for a querier) of a publisher or a querier is limited to.
#[derive(Clone, Copy)]
enum SetHolder<'a> {
    Row(&'a EntityHandle),
    Filter(FilterOn<'a>),
}

impl SetHolder<'_> {
    fn engine(&self) -> &EngineHold {
        match self {
            Self::Row(handle) => handle.engine(),
            Self::Filter(filter) => filter.engine,
        }
    }

    fn link_set(&self) -> Option<LinkRestriction> {
        match self {
            Self::Row(handle) => wz_capi_port::SessionEngine::entity_link_set(
                EngineHold::as_ref(handle.engine()),
                handle.row(),
            ),
            Self::Filter(filter) => filter.link_set(),
        }
    }
}

/// The body of every `zext_*_link_set` door: `out` judged first, then the entity, then the
/// engine's answer.
///
/// # Safety
/// `out` must be null or a struct of `struct_size` writable bytes.
unsafe fn entity_links(holder: Option<SetHolder<'_>>, out: *mut zext_entity_links_t) -> ZResult {
    // SAFETY: the caller's.
    let out = match unsafe { Out::of(out) } {
        Ok(out) => out,
        Err(code) => return code,
    };
    let Some(holder) = holder else {
        return Z_ERR_NULL;
    };
    match read_of(holder.engine(), || holder.link_set()) {
        Ok(links) => put_links(&out, links),
        Err(code) => code,
    }
}

/// Write `links` into `out` as the set doors write a set: `Z_OK`.
fn put_links(out: &Out<zext_entity_links_t>, links: LinkRestriction) -> ZResult {
    let slots = match links {
        LinkRestriction::Only(slots) => slots,
        LinkRestriction::Any => 0,
    };
    out.put(&zext_entity_links_t {
        struct_size: 0,
        restricted: links.is_restricted(),
        links: zext_link_set_t { slots },
    });
    Z_OK
}

/// The set of links a key's declaration was told to (`zext_declare_keyexpr_on_links`), which an
/// entity names the key by only where its own set lies within: `restricted` false for one
/// declared with no set (`z_declare_keyexpr`). Read off the key itself, which keeps its set as it
/// keeps its declaration, so a copy of the key reads the same and a closed session's key still
/// reads it. zenoh-pico's declared key has no set to read.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL `out` or key; `Z_EINVAL` for a `struct_size` short of the
/// struct; `Z_ERR_INVALID` for a key that holds no declaration (a view, a key made with no session,
/// an entity's key), as `z_undeclare_keyexpr` refuses one. A refusal writes nothing.
///
/// # Safety
/// `keyexpr` must be null or a live loaned key; `out` null or a struct of `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_keyexpr_link_set(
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
            None => Z_ERR_INVALID,
        }
    })
}

/// The holder of the entity whose owned or loaned block is `block`, of a kind whose block holds
/// its handle (`crate::entity_handle`).
///
/// # Safety
/// `block` is null or a live block of such an entity.
unsafe fn row_holder<'a>(block: *const core::ffi::c_void) -> Option<SetHolder<'a>> {
    // SAFETY: the caller's.
    unsafe { entity_of(block) }.map(SetHolder::Row)
}

/// The set of links a publisher was declared on (`zext_declare_publisher_on_links`), which every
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
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_link_set(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
    out: *mut zext_entity_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            entity_links(
                crate::pubsub::publisher_filter(publisher).map(SetHolder::Filter),
                out,
            )
        }
    })
}

/// The set of links a subscriber, or a liveliness subscriber, was declared on
/// (`zext_declare_subscriber_on_links`, `zext_liveliness_declare_subscriber_on_links`). The
/// answers and refusals are `zext_publisher_link_set`'s.
///
/// # Safety
/// `subscriber` must be null or a live loaned subscriber; `out` null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_subscriber_link_set(
    subscriber: *const crate::pubsub::z_loaned_subscriber_t,
    out: *mut zext_entity_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { entity_links(row_holder(subscriber.cast()), out) }
    })
}

/// The set of links a queryable was declared on (`zext_declare_queryable_on_links`). The answers
/// and refusals are `zext_publisher_link_set`'s.
///
/// # Safety
/// `queryable` must be null or a live loaned queryable; `out` null or a struct of `struct_size`
/// writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_queryable_link_set(
    queryable: *const crate::query::z_loaned_queryable_t,
    out: *mut zext_entity_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { entity_links(row_holder(queryable.cast()), out) }
    })
}

/// The set of links every get of a querier is asked on (`zext_declare_querier_on_links`). The
/// answers and refusals are `zext_publisher_link_set`'s.
///
/// # Safety
/// `querier` must be null or a live loaned querier; `out` null or a struct of `struct_size`
/// writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_querier_link_set(
    querier: *const crate::querier::z_loaned_querier_t,
    out: *mut zext_entity_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            entity_links(
                crate::querier::querier_filter(querier).map(SetHolder::Filter),
                out,
            )
        }
    })
}

/// The set of links a liveliness token is announced on (`zext_liveliness_declare_token_on_links`).
/// The answers and refusals are `zext_publisher_link_set`'s.
///
/// # Safety
/// `token` must be null or a live loaned token; `out` null or a struct of `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_token_link_set(
    token: *const crate::liveliness::z_loaned_liveliness_token_t,
    out: *mut zext_entity_links_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { entity_links(row_holder(token.cast()), out) }
    })
}

/// A liveliness token's phase, as `zext_liveliness_token_state` writes it. A later release may add
/// a phase: a program reads one it does not know as not `ZEXT_TOKEN_ACTIVE`.
pub type zext_token_phase_t = u8;
/// No link the token may use is up: no peer holds it.
pub const ZEXT_TOKEN_PENDING: zext_token_phase_t = 0;
/// A link the token may use is up whose peer is still owed it.
pub const ZEXT_TOKEN_OPENING: zext_token_phase_t = 1;
/// Every link the token may use that is up told its peer of it, one at least.
pub const ZEXT_TOKEN_ACTIVE: zext_token_phase_t = 2;
/// The token's session is closed.
pub const ZEXT_TOKEN_CLOSED: zext_token_phase_t = 3;

/// Where a liveliness token stands with the peers of the links it may use (its set, every link
/// for a token declared with none), as `zext_liveliness_token_state` writes it. Sized by the
/// program (`struct_size` first); the whole struct is its base.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_liveliness_token_state_t {
    /// The bytes of the struct the program was compiled with; the bytes written, once written.
    pub struct_size: usize,
    /// One of the `ZEXT_TOKEN_*` phases.
    pub phase: zext_token_phase_t,
    /// The links whose peer holds the token.
    pub told: zext_link_set_t,
    /// Whether a link no slot names holds it.
    pub told_unnamed: bool,
    /// Why a link that owes the token has not taken it: `Z_ERR_TRANSPORT_TX_FAILED` while the
    /// link's replay waits to send again a turn the link refused; `Z_OK` for nothing.
    pub last_error: ZResult,
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_liveliness_token_state_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The struct a door writes of the engine's answer: the phase the program branches on read off
/// where the token stands. Owed somewhere is opening, whatever is told elsewhere; told nowhere and
/// owed nowhere is pending.
fn token_state_of(state: wz_capi_port::TokenState) -> zext_liveliness_token_state_t {
    let phase = if state.owed {
        ZEXT_TOKEN_OPENING
    } else if state.told == 0 && !state.told_unnamed {
        ZEXT_TOKEN_PENDING
    } else {
        ZEXT_TOKEN_ACTIVE
    };
    zext_liveliness_token_state_t {
        struct_size: 0,
        phase,
        told: zext_link_set_t { slots: state.told },
        told_unnamed: state.told_unnamed,
        last_error: if state.held_back {
            Z_ERR_TRANSPORT_TX_FAILED
        } else {
            Z_OK
        },
    }
}

/// The body of `zext_liveliness_token_state`: `out` judged first, then the token, then its
/// session, whose close is a phase and not a refusal.
///
/// # Safety
/// `out` must be null or a struct of `struct_size` writable bytes.
unsafe fn token_state(
    token: Option<&EntityHandle>,
    out: *mut zext_liveliness_token_state_t,
) -> ZResult {
    // SAFETY: the caller's.
    let out = match unsafe { Out::of(out) } {
        Ok(out) => out,
        Err(code) => return code,
    };
    let Some(token) = token else {
        return Z_ERR_NULL;
    };
    let engine = EngineHold::as_ref(token.engine());
    let state = if wz_capi_port::SessionEngine::is_closed(engine) {
        zext_liveliness_token_state_t {
            struct_size: 0,
            phase: ZEXT_TOKEN_CLOSED,
            told: zext_link_set_t { slots: 0 },
            told_unnamed: false,
            last_error: Z_OK,
        }
    } else {
        match wz_capi_port::SessionEngine::token_state(engine, token.row()) {
            Some(state) => token_state_of(state),
            None => return ZEXT_ERR_UNSUPPORTED,
        }
    };
    out.put(&state);
    Z_OK
}

/// Where a liveliness token stands with the peers of the links it may use: `ZEXT_TOKEN_PENDING`
/// while no such link is up, `ZEXT_TOKEN_OPENING` while one that is up still owes its peer the
/// token, `ZEXT_TOKEN_ACTIVE` once every one that is up told its peer, and `ZEXT_TOKEN_CLOSED`
/// once its session is closed; `told` names the links whose peer holds it. zenoh-pico sends a
/// token's declaration once and keeps no state of it
/// (`vendor/zenoh-pico/src/net/liveliness.c` @ `z_result_t _z_declare_liveliness_token(`).
///
/// There is no closing phase: a token is retracted by its undeclaration, which takes the handle
/// this reads through, and a session's close holds its lock until its links are gone.
///
/// `Z_OK` and the state; `Z_ERR_NULL` for a NULL `out` or token; `Z_EINVAL` for a
/// `struct_size` short of the struct; `ZEXT_ERR_UNSUPPORTED` for an engine that keeps no such
/// record. A refusal writes nothing.
///
/// # Safety
/// `token` must be null or a live loaned token; `out` null or a struct of `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_token_state(
    token: *const crate::liveliness::z_loaned_liveliness_token_t,
    out: *mut zext_liveliness_token_state_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { token_state(entity_of(token.cast()), out) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_EINVAL;
    use crate::sized::a_short_struct_is_refused_untouched;

    /// A struct of no publisher or querier is refused `Z_ERR_NULL` and left as it was, and one
    /// short of the struct is refused `Z_EINVAL` before the entity is read, untouched. Turned red
    /// by a door that reads the entity first, or writes before it judges the struct.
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
                matching: zext_link_set_t { slots: 0xA5 },
                routed: zext_link_set_t { slots: 0xA5 },
                matching_unnamed: true,
                routed_unnamed: true,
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
    #[test]
    fn a_set_door_refuses_a_short_struct_or_no_entity_and_writes_nothing() {
        // SAFETY (each door): a null entity is the case under test; `at` is null or the test's
        // struct.
        let doors: [fn(*mut zext_entity_links_t) -> ZResult; 6] = [
            |at| unsafe { zext_publisher_link_set(core::ptr::null(), at) },
            |at| unsafe { zext_subscriber_link_set(core::ptr::null(), at) },
            |at| unsafe { zext_queryable_link_set(core::ptr::null(), at) },
            |at| unsafe { zext_querier_link_set(core::ptr::null(), at) },
            |at| unsafe { zext_liveliness_token_link_set(core::ptr::null(), at) },
            |at| unsafe { zext_keyexpr_link_set(core::ptr::null(), at) },
        ];
        for door in doors {
            a_short_struct_is_refused_untouched::<zext_entity_links_t, _>(door, Z_EINVAL);
            let mut out = zext_entity_links_t {
                struct_size: core::mem::size_of::<zext_entity_links_t>(),
                restricted: true,
                links: zext_link_set_t { slots: 0xA5 },
            };
            let before = out;
            assert_eq!(door(&mut out), Z_ERR_NULL, "no entity");
            assert_eq!(out, before, "a refusal writes nothing");
            assert_eq!(door(core::ptr::null_mut()), Z_ERR_NULL, "no struct");
        }
    }

    /// The phase is read off where the token stands: owed anywhere is opening, whatever is told
    /// elsewhere; told nowhere and owed nowhere pending; told and owed nowhere active; a refused
    /// send is the error and nothing else is. Turned red by a phase that reads `told` before
    /// `owed`, or an error written for a link that refused nothing.
    #[test]
    fn a_tokens_phase_is_read_off_where_it_stands() {
        use wz_capi_port::TokenState;
        let nowhere = TokenState::default();
        assert_eq!(token_state_of(nowhere).phase, ZEXT_TOKEN_PENDING);
        let told = TokenState {
            told: 1 << 2,
            ..nowhere
        };
        let state = token_state_of(told);
        assert_eq!(
            (state.phase, state.told.slots, state.last_error),
            (ZEXT_TOKEN_ACTIVE, 1 << 2, Z_OK)
        );
        let in_a_group = TokenState {
            told_unnamed: true,
            ..nowhere
        };
        assert_eq!(token_state_of(in_a_group).phase, ZEXT_TOKEN_ACTIVE);
        let owed = TokenState { owed: true, ..told };
        assert_eq!(token_state_of(owed).phase, ZEXT_TOKEN_OPENING);
        assert_eq!(token_state_of(owed).last_error, Z_OK);
        let held = TokenState {
            held_back: true,
            ..owed
        };
        assert_eq!(token_state_of(held).last_error, Z_ERR_TRANSPORT_TX_FAILED);
        assert_eq!(token_state_of(held).told.slots, 1 << 2);
    }

    /// The token state door refuses a struct short of the struct `Z_EINVAL` and one of no token
    /// `Z_ERR_NULL`, writing nothing. Turned red by a door that reads the token first.
    #[test]
    fn the_token_state_door_refuses_a_short_struct_or_no_token() {
        let door = |at: *mut zext_liveliness_token_state_t| {
            // SAFETY: a null token is the case under test; `at` is null or the test's struct.
            unsafe { zext_liveliness_token_state(core::ptr::null(), at) }
        };
        a_short_struct_is_refused_untouched::<zext_liveliness_token_state_t, _>(door, Z_EINVAL);
        let mut out = zext_liveliness_token_state_t {
            struct_size: core::mem::size_of::<zext_liveliness_token_state_t>(),
            phase: 0xA5,
            told: zext_link_set_t { slots: 0xA5 },
            told_unnamed: true,
            last_error: 7,
        };
        let before = out;
        assert_eq!(door(&mut out), Z_ERR_NULL, "no token");
        assert_eq!(out, before, "a refusal writes nothing");
        assert_eq!(door(core::ptr::null_mut()), Z_ERR_NULL, "no struct");
    }

    /// The doors over sessions of the cooperative engine, which numbers its links
    /// (`crate::link_sets`'s tests open them).
    #[cfg(all(
        not(feature = "engine-tokio"),
        feature = "peer",
        feature = "config-policy",
        feature = "config-limits"
    ))]
    mod sessions {
        use core::sync::atomic::AtomicUsize;

        use super::*;
        use crate::abi::z_loaned_keyexpr_t;
        use crate::link_sets::tests::sessions::{
            close, count_sample, key, listen_locator, open, until,
        };
        use crate::link_sets::{
            zext_declare_publisher_on_links, zext_declare_querier_on_links,
            zext_declare_queryable_on_links, zext_declare_subscriber_on_links,
            zext_liveliness_declare_subscriber_on_links, zext_liveliness_declare_token_on_links,
        };
        use crate::liveliness::{
            z_liveliness_token_drop, z_liveliness_token_loan, z_liveliness_token_move,
            z_liveliness_undeclare_token, z_owned_liveliness_token_t,
        };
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
                matching: zext_link_set_t { slots: u64::MAX },
                routed: zext_link_set_t { slots: u64::MAX },
                matching_unnamed: true,
                routed_unnamed: true,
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
                Some(links) => zext_declare_publisher_on_links(
                    z_session_loan(session),
                    &mut publisher,
                    keyexpr,
                    core::ptr::null(),
                    links,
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

        /// The dialled link is slot 0 of the dialler and the listener's one port slot 1 of the
        /// listener. Once the listener's subscriber is declared, the dialler's publisher on slot 0
        /// reads a match on slot 0 and a write that goes there; its publisher limited to slot 1
        /// reads the same match and a write that goes nowhere, since no link of its set is up; its
        /// publisher on a key nobody subscribes reads neither; and the listener's own publisher, on
        /// the key the dialler subscribes, reads both on slot 1. Turned red by an answer that
        /// leaves the entity's set out of `routed` (`Reach`), counts a link without its peer's
        /// declaration as `matching` (`FilterMatch::declared_on`), or numbers a face by another
        /// slot than the one a set names it by (`link_sets::face_link`).
        #[test]
        fn each_link_reads_its_own_match_and_route() {
            let locator = listen_locator();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let listener = open(Z_CONFIG_LISTEN_KEY, &locator, c"off");
                let dialler = open(Z_CONFIG_CONNECT_KEY, &locator, c"on");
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
                let slot_0 = zext_link_set_t { slots: 1 };
                let slot_1 = zext_link_set_t { slots: 1 << 1 };
                let mut publishers = [
                    publisher_on(&dialler, &to_listener, Some(&slot_0)),
                    publisher_on(&dialler, &to_listener, Some(&slot_1)),
                    publisher_on(&dialler, &key("demo/reads/nobody"), None),
                    publisher_on(&listener, &to_dialler, None),
                ];
                until("the listener's subscriber to reach the dialler", || {
                    publisher_links(&publishers[0]).matching.slots == 1
                });
                until("the dialler's subscriber to reach the listener", || {
                    publisher_links(&publishers[3]).matching.slots == 1 << 1
                });
                let on_slot_0 = publisher_links(&publishers[0]);
                assert_eq!(on_slot_0.routed.slots, 1, "a put goes to the dialled link");
                assert!(!on_slot_0.matching_unnamed && !on_slot_0.routed_unnamed);
                let on_slot_1 = publisher_links(&publishers[1]);
                assert_eq!(
                    on_slot_1.matching.slots, 1,
                    "the peer declared it all the same"
                );
                assert_eq!(on_slot_1.routed.slots, 0, "no link of its set is up");
                let nobody = publisher_links(&publishers[2]);
                assert_eq!((nobody.matching.slots, nobody.routed.slots), (0, 0));
                assert_eq!(
                    publisher_links(&publishers[3]).routed.slots,
                    1 << 1,
                    "the listener's port is slot 1"
                );
                for publisher in &mut publishers {
                    z_publisher_drop(z_publisher_move(publisher));
                }
                for subscriber in &mut subscribers {
                    z_subscriber_drop(z_subscriber_move(subscriber));
                }
                close(dialler);
                close(listener);
            }
        }

        /// A querier reads its queryables as a publisher reads its subscribers: the dialler's
        /// querier on the key the listener answers reads a match and a get that goes on slot 0.
        /// Turned red by a querier whose door reads another entity's filter, or a plane counted as
        /// the other's.
        #[test]
        fn a_querier_reads_the_queryable_its_peer_declared() {
            let locator = listen_locator();
            // SAFETY: as above.
            unsafe {
                let listener = open(Z_CONFIG_LISTEN_KEY, &locator, c"off");
                let dialler = open(Z_CONFIG_CONNECT_KEY, &locator, c"on");
                let answered = key("demo/reads/answered");
                let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_query(&mut closure, None, None, core::ptr::null_mut()),
                    Z_OK
                );
                let mut queryable: z_owned_queryable_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_queryable(
                        z_session_loan(&listener),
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
                        z_session_loan(&dialler),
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
                until("the listener's queryable to reach the dialler", || {
                    read().matching.slots == 1
                });
                assert_eq!(read().routed.slots, 1, "a get is asked on the dialled link");
                // A publisher on the same key counts subscribers, of which there is none.
                let mut publisher = publisher_on(&dialler, &answered, None);
                assert_eq!(publisher_links(&publisher).matching.slots, 0);
                z_publisher_drop(z_publisher_move(&mut publisher));
                z_querier_drop(z_querier_move(&mut querier));
                z_queryable_drop(z_queryable_move(&mut queryable));
                close(dialler);
                close(listener);
            }
        }

        /// A struct of this build's size, its members set so a write of each shows.
        fn fresh_set() -> zext_entity_links_t {
            zext_entity_links_t {
                struct_size: core::mem::size_of::<zext_entity_links_t>(),
                restricted: true,
                links: zext_link_set_t { slots: u64::MAX },
            }
        }

        /// What `door` writes, `Z_OK` expected: `(restricted, slots)`.
        fn read_set(door: impl FnOnce(*mut zext_entity_links_t) -> ZResult) -> (bool, u64) {
            let mut out = fresh_set();
            assert_eq!(door(&mut out), Z_OK);
            assert_eq!(out.struct_size, core::mem::size_of::<zext_entity_links_t>());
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
                    loan,
                    engine,
                    wz_session_core::link_restriction::RowLinks::keeping(links),
                ),
                None => crate::keyexpr::wire_key_of(loan, engine),
            };
            wire.mapping_id
        }

        /// A key declared on a set reads its set back, and so does its copy, while a key declared
        /// on no set reads none and a view, which holds no declaration, is refused; the
        /// declaration names the key for an entity of a set within its own and never for a put,
        /// which may go to any link, nor for an entity of a wider set; the same key on the same set
        /// shares one declaration, and on another set or on none is one apart. On a session whose
        /// policy is off the door refuses the set by name and a value of no slot is refused before
        /// the session is read, writing nothing. The CONTROL is the key declared on no set, named
        /// for every write. Turned red by a key that keeps no set (`WireDeclaration::links`), a
        /// declaration named outside its set (`Covering::wire`, `held_on`), or a set taken for
        /// another by the key alone (`declare_up_to`).
        #[test]
        fn a_key_declared_on_a_set_names_itself_within_its_set_alone() {
            use crate::keyexpr::{
                z_declare_keyexpr, z_keyexpr_clone, z_keyexpr_drop, z_keyexpr_loan, z_keyexpr_move,
            };
            use crate::link_sets::zext_declare_keyexpr_on_links;
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let session = open(Z_CONFIG_LISTEN_KEY, &listen_locator(), c"on");
                let zs = z_session_loan(&session);
                let text = key("demo/sets/declared");
                let slot_1 = zext_link_set_t { slots: 1 << 1 };
                let only_1 = LinkRestriction::only([1]).expect("one slot");
                let both = LinkRestriction::only([0, 1]).expect("two slots");
                let mut on_set: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_keyexpr_on_links(zs, &mut on_set, &text, &slot_1),
                    Z_OK
                );
                let set_key = z_keyexpr_loan(&on_set);
                assert_eq!(
                    read_set(|at| zext_keyexpr_link_set(set_key, at)),
                    (true, 1 << 1)
                );
                let mut copy: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
                assert_eq!(z_keyexpr_clone(&mut copy, set_key), Z_OK);
                assert_eq!(
                    read_set(|at| zext_keyexpr_link_set(z_keyexpr_loan(&copy), at)),
                    (true, 1 << 1),
                    "a copy keeps the set"
                );
                let mut anywhere: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
                assert_eq!(z_declare_keyexpr(zs, &mut anywhere, set_key), Z_OK);
                let plain = z_keyexpr_loan(&anywhere);
                assert_eq!(read_set(|at| zext_keyexpr_link_set(plain, at)), (false, 0));
                let mut again: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_keyexpr_on_links(zs, &mut again, &text, &slot_1),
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
                    zext_declare_subscriber_on_links(
                        zs,
                        &mut subscriber,
                        set_key,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                        &slot_1,
                    ),
                    Z_OK,
                    "an entity of the set declares on the key"
                );
                z_subscriber_drop(z_subscriber_move(&mut subscriber));

                let view = key("demo/sets/view");
                let mut out = fresh_set();
                let before = out;
                assert_eq!(zext_keyexpr_link_set(&view, &mut out), Z_ERR_INVALID);
                assert_eq!(
                    out, before,
                    "a view holds no declaration and is written nothing"
                );
                let mut refused: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
                let empty = zext_link_set_t { slots: 0 };
                assert_eq!(
                    zext_declare_keyexpr_on_links(zs, &mut refused, &text, &empty),
                    Z_ERR_INVALID
                );
                assert!(crate::link_sets::tests::sessions::is_null(&refused));
                for owned in [&mut on_set, &mut copy, &mut anywhere, &mut again] {
                    z_keyexpr_drop(z_keyexpr_move(owned));
                }
                close(session);

                let off = open(Z_CONFIG_LISTEN_KEY, &listen_locator(), c"off");
                assert_eq!(
                    zext_declare_keyexpr_on_links(
                        z_session_loan(&off),
                        &mut refused,
                        &text,
                        &slot_1
                    ),
                    crate::result::ZEXT_ERR_POLICY_OFF
                );
                assert!(crate::link_sets::tests::sessions::is_null(&refused));
                close(off);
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
        /// (`declare_querier_on`), or `restricted` read off anything but the record.
        #[test]
        fn each_entity_reads_back_the_set_it_was_declared_on() {
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let session = open(Z_CONFIG_LISTEN_KEY, &listen_locator(), c"on");
                let zs = z_session_loan(&session);
                let on = key("demo/sets/entity");
                let slot_0 = zext_link_set_t { slots: 1 };
                let slot_1 = zext_link_set_t { slots: 1 << 1 };
                let both = zext_link_set_t { slots: 0b11 };
                let stated = |links: Option<&zext_link_set_t>, slots: u64| {
                    (
                        links.map_or(core::ptr::null(), core::ptr::from_ref),
                        (links.is_some(), slots),
                    )
                };
                for (links, expected) in [stated(Some(&slot_1), 1 << 1), stated(None, 0)] {
                    let mut closure = quiet_samples();
                    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                    assert_eq!(
                        zext_declare_subscriber_on_links(
                            zs,
                            &mut subscriber,
                            &on,
                            z_closure_sample_move(&mut closure),
                            core::ptr::null(),
                            links,
                        ),
                        Z_OK
                    );
                    let read =
                        read_set(|at| zext_subscriber_link_set(z_subscriber_loan(&subscriber), at));
                    assert_eq!(read, expected, "a subscriber");
                    z_subscriber_drop(z_subscriber_move(&mut subscriber));
                }
                for (links, expected) in [stated(Some(&slot_0), 1), stated(None, 0)] {
                    let mut closure = quiet_samples();
                    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                    assert_eq!(
                        zext_liveliness_declare_subscriber_on_links(
                            zs,
                            &mut subscriber,
                            &on,
                            z_closure_sample_move(&mut closure),
                            core::ptr::null_mut(),
                            links,
                        ),
                        Z_OK
                    );
                    let read =
                        read_set(|at| zext_subscriber_link_set(z_subscriber_loan(&subscriber), at));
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
                        zext_declare_queryable_on_links(
                            zs,
                            &mut queryable,
                            &on,
                            z_closure_query_move(&mut closure),
                            core::ptr::null(),
                            links,
                        ),
                        Z_OK
                    );
                    let read =
                        read_set(|at| zext_queryable_link_set(z_queryable_loan(&queryable), at));
                    assert_eq!(read, expected, "a queryable");
                    z_queryable_drop(z_queryable_move(&mut queryable));
                }
                for (links, expected) in [stated(Some(&slot_1), 1 << 1), stated(None, 0)] {
                    let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
                    assert_eq!(
                        zext_liveliness_declare_token_on_links(
                            zs,
                            &mut token,
                            &on,
                            core::ptr::null(),
                            links,
                        ),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_liveliness_token_link_set(z_liveliness_token_loan(&token), at)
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
                        zext_declare_publisher_on_links(
                            zs,
                            &mut publisher,
                            &on,
                            core::ptr::null(),
                            links,
                        ),
                        Z_OK
                    );
                    let read =
                        read_set(|at| zext_publisher_link_set(z_publisher_loan(&publisher), at));
                    assert_eq!(read, expected, "a publisher");
                    z_publisher_drop(z_publisher_move(&mut publisher));
                }
                for (links, expected) in [stated(Some(&slot_0), 1), stated(None, 0)] {
                    let mut querier: z_owned_querier_t = core::mem::zeroed();
                    assert_eq!(
                        zext_declare_querier_on_links(
                            zs,
                            &mut querier,
                            &on,
                            core::ptr::null_mut(),
                            links,
                        ),
                        Z_OK
                    );
                    let read = read_set(|at| zext_querier_link_set(z_querier_loan(&querier), at));
                    assert_eq!(read, expected, "a querier");
                    z_querier_drop(z_querier_move(&mut querier));
                }
                close(session);
            }
        }

        /// A subscriber whose session was closed reads `Z_ERR_SESSION_CLOSED`, and nothing is
        /// written. Turned red by a set read off a closed session's record, or no answer of a
        /// closed session read as an engine's that keeps no set.
        #[test]
        fn a_closed_sessions_subscriber_reads_no_set() {
            // SAFETY: as above.
            unsafe {
                let mut session = open(Z_CONFIG_LISTEN_KEY, &listen_locator(), c"on");
                let mut closure = quiet_samples();
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_subscriber_on_links(
                        z_session_loan(&session),
                        &mut subscriber,
                        &key("demo/sets/closed"),
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                        &zext_link_set_t { slots: 1 },
                    ),
                    Z_OK
                );
                crate::z_close(crate::z_session_loan_mut(&mut session), core::ptr::null());
                let mut out = fresh_set();
                let before = out;
                assert_eq!(
                    zext_subscriber_link_set(z_subscriber_loan(&subscriber), &mut out),
                    Z_ERR_SESSION_CLOSED
                );
                assert_eq!(out, before);
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                crate::z_session_drop(crate::z_session_move(&mut session));
            }
        }

        /// What `token` reads now, `Z_OK` expected.
        unsafe fn token_reads(token: &z_owned_liveliness_token_t) -> zext_liveliness_token_state_t {
            let mut out = zext_liveliness_token_state_t {
                struct_size: core::mem::size_of::<zext_liveliness_token_state_t>(),
                phase: 0xA5,
                told: zext_link_set_t { slots: u64::MAX },
                told_unnamed: true,
                last_error: 7,
            };
            assert_eq!(
                zext_liveliness_token_state(z_liveliness_token_loan(token), &mut out),
                Z_OK
            );
            out
        }

        /// A token on `keyexpr` of the session `zs`, limited to `links` when it is given.
        unsafe fn token_on(
            zs: *const crate::z_loaned_session_t,
            keyexpr: &'static str,
            links: Option<&zext_link_set_t>,
        ) -> z_owned_liveliness_token_t {
            let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
            assert_eq!(
                zext_liveliness_declare_token_on_links(
                    zs,
                    &mut token,
                    &key(keyexpr),
                    core::ptr::null(),
                    links.map_or(core::ptr::null(), core::ptr::from_ref),
                ),
                Z_OK
            );
            token
        }

        /// The listener's token is pending while no link is up and active, told on the listener's
        /// port (slot 1), once the dialler's link is; its token limited to slot 0, which names no
        /// link of the listener, stays pending; the dialler's token is active on slot 0; and once the
        /// listener's session is closed its token reads closed. Turned red by a link counted that
        /// the token's set does not admit, a token read active before its link's replay reached it
        /// (`Replay::has_told`), or a closed session read as a refusal.
        #[test]
        fn a_token_is_pending_until_a_link_it_may_use_tells_its_peer() {
            let locator = listen_locator();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let mut listener = open(Z_CONFIG_LISTEN_KEY, &locator, c"on");
                let slot_0 = zext_link_set_t { slots: 1 };
                let mut on_port = token_on(z_session_loan(&listener), "demo/state/port", None);
                let mut on_dial =
                    token_on(z_session_loan(&listener), "demo/state/dial", Some(&slot_0));
                let pending = token_reads(&on_port);
                assert_eq!(
                    (pending.phase, pending.told.slots, pending.told_unnamed),
                    (ZEXT_TOKEN_PENDING, 0, false),
                    "no link is up"
                );
                assert_eq!(pending.last_error, Z_OK);
                let dialler = open(Z_CONFIG_CONNECT_KEY, &locator, c"on");
                let mut dialled = token_on(z_session_loan(&dialler), "demo/state/dialled", None);
                until("the listener's port to tell its token", || {
                    token_reads(&on_port).phase == ZEXT_TOKEN_ACTIVE
                });
                assert_eq!(
                    token_reads(&on_port).told.slots,
                    1 << 1,
                    "the port is slot 1"
                );
                assert_eq!(
                    token_reads(&on_dial).phase,
                    ZEXT_TOKEN_PENDING,
                    "no link of its set is up"
                );
                until("the dialled link to tell the dialler's token", || {
                    token_reads(&dialled).phase == ZEXT_TOKEN_ACTIVE
                });
                assert_eq!(
                    token_reads(&dialled).told.slots,
                    1,
                    "the dialled link is slot 0"
                );
                crate::z_close(crate::z_session_loan_mut(&mut listener), core::ptr::null());
                let closed = token_reads(&on_port);
                assert_eq!((closed.phase, closed.told.slots), (ZEXT_TOKEN_CLOSED, 0));
                for token in [&mut on_port, &mut on_dial, &mut dialled] {
                    z_liveliness_token_drop(z_liveliness_token_move(token));
                }
                close(dialler);
                crate::z_session_drop(crate::z_session_move(&mut listener));
            }
        }

        /// A publisher whose session was closed reads `Z_ERR_SESSION_CLOSED`, and nothing is
        /// written. Turned red by a closed session's answer read as an engine's that answers no
        /// link apart.
        #[test]
        fn a_closed_sessions_publisher_is_refused_as_closed() {
            // SAFETY: as above.
            unsafe {
                let mut session = open(Z_CONFIG_LISTEN_KEY, &listen_locator(), c"on");
                let mut publisher = publisher_on(&session, &key("demo/reads/closed"), None);
                crate::z_close(crate::z_session_loan_mut(&mut session), core::ptr::null());
                let mut out = fresh();
                let before = out;
                assert_eq!(
                    zext_publisher_get_matching_links(z_publisher_loan(&publisher), &mut out),
                    Z_ERR_SESSION_CLOSED
                );
                assert_eq!(out, before);
                z_publisher_drop(z_publisher_move(&mut publisher));
                crate::z_session_drop(crate::z_session_move(&mut session));
            }
        }
    }
}
