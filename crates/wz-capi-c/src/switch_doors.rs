// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The wz-only statements of a call, as C doors: the links an entity may use, a publish's retry
//! and all-or-none form, and the node a query is addressed to.
//!
//! ## Why doors beside the `z_*` functions and not fields of their option structs
//!
//! The option structs of `z_put`, `z_get`, `z_declare_subscriber` and the rest are upstream's
//! layout, held to the installed header by the footprint gate, and a field added to one would
//! move it. The `z_` / `zc_` / `ze_` exports are held to the reference library's symbol set. So
//! the statements are made through `wz_capi_c_*_ext` doors: each takes what its `z_*` twin takes
//! and one more argument, a pointer to a struct of the statements that call may make. A null
//! pointer and a struct filled by its `_default` function state nothing, and a call that states
//! nothing is the call the `z_*` function makes (it is the same body, which takes the statement
//! as an argument).
//!
//! Each statement struct is the program's size (`crate::sized_in`): its `struct_size` says how much
//! of it there is, a `_default` function writes no further than that, and a door reads no further.
//!
//! ## What a session whose policy is off does
//!
//! Each statement is a policy of the session model (`entity-link-restriction`,
//! `publisher-admission-retry`, `multi-route-atomic-tx`, `targeted-query`), off in a build made as
//! upstream is. A stated value is passed through the model's own `admit_by`, under the snapshot of
//! the session the call is made on, before anything is sent or declared: with the policy off the
//! door answers [`WZ_CAPI_C_E_POLICY_OFF`], and a declaration leaves its out-parameter in the
//! gravestone state. A session that is not there has no snapshot to admit by, and the door answers
//! `Z_ENULL`, as its `z_*` twin does. A value the policy would take but that no engine
//! can hold (a retry of zero passes, a target of no bytes, more passes or milliseconds than a
//! retry carries) is `Z_EINVAL`. Nothing stated is never refused, whatever the policy.
//!
//! The order: what can be judged from the statement alone (a `struct_size` short of the base, more
//! passes or milliseconds than a retry carries) is judged first and answers `Z_EINVAL` whatever the
//! session, and a byte set that names no field of this build's `WZ_CAPI_C_E_UNSUPPORTED`; then a session that
//! is not there answers `Z_ENULL`; then the session's snapshot admits what the statement asks of
//! its policies.
//!
//! The closure a declaration or a get is given, the payload of a put and the owned fields of its
//! options are consumed on a refusal as on a success, which is what the `z_*` twins do on every
//! path.
//!
//! ## A session opened as a router
//!
//! A session opened as a router (`router-node`) sends its puts and gets by its router's tables, on
//! every face they name, which limit nothing to a set of links, try nothing again and promise room
//! for nothing. A stated set of links, a retry and the all-or-none form are refused there with
//! `Z_EUNAVAILABLE`, whatever the policies say; a target node is carried as on any session.

use std::ffi::c_char;

use wz_session_core::admission_retry::{self, AdmissionRetry, AdmissionRetryError};
use wz_session_core::atomic_tx::{self, AtomicTxError};
use wz_session_core::link_restriction::{LinkRestriction, LinkRestrictionError, LINK_SLOTS};
use wz_session_core::peer_target::{self, PeerTargetError};
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::session_zid::SessionZid;

use crate::abi::{
    z_loaned_keyexpr_t, z_loaned_session_t, z_moved_bytes_t, z_moved_closure_query_t,
    z_moved_closure_reply_t, z_moved_closure_sample_t, z_owned_liveliness_token_t,
    z_owned_publisher_t, z_owned_querier_t, z_owned_queryable_t, z_owned_subscriber_t,
};
use crate::get::z_get_options_t;
#[cfg(feature = "liveliness-get")]
use crate::liveliness::z_liveliness_get_options_t;
use crate::liveliness::{z_liveliness_subscriber_options_t, z_liveliness_token_options_t};
use crate::publisher::z_publisher_options_t;
use crate::put::{z_delete_options_t, z_put_options_t};
use crate::querier::z_querier_options_t;
use crate::query::z_queryable_options_t;
use crate::result::{ZResult, WZ_CAPI_C_E_POLICY_OFF, Z_EINVAL, Z_ENULL};
use crate::session::session_handle;
use crate::sized_in::{none_set, read_in, SizedIn};
use crate::statement::QueryStatement;
use crate::sub::z_subscriber_options_t;
use crate::zid::{z_id_t, Z_ID_SIZE};

/// What a subscriber, a queryable, a liveliness token or a liveliness subscriber declaration
/// states: the links the entity may use.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct wz_capi_c_entity_ext_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero, and no bytes on a 64-bit target: the rest of the struct lies where it does on every
    /// target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// One bit per link slot: bit `i` set allows slot `i`, numbered as `zext/links.h` states
    /// (`ZEXT_LINK_SLOT_DIAL`, `ZEXT_LINK_SLOT_LISTENER`, `ZEXT_LINK_SLOT_GROUP`). Zero allows
    /// every link, which is no restriction.
    pub link_mask: u64,
}

/// What a put, a delete or a publisher declaration states.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct wz_capi_c_publish_ext_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero, and no bytes on a 64-bit target: the rest of the struct lies where it does on every
    /// target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The links the publish may be sent on, as in [`wz_capi_c_entity_ext_t::link_mask`].
    pub link_mask: u64,
    /// How many further passes a publish makes when no link had room; zero states no retry. A
    /// retry holds at most 255.
    pub attempts: u32,
    /// How long to wait before each further pass, in milliseconds; at least 1 beside a non-zero
    /// `attempts`, at most 65535.
    pub delay_ms: u32,
    /// Non-zero states that the publish reaches every link it may use, a multicast group among
    /// them, or none of them.
    pub all_or_none: u8,
    /// Zero.
    pub reserved: [u8; 7],
}

/// What a get or a querier declaration states.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct wz_capi_c_query_ext_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero, and no bytes on a 64-bit target: the rest of the struct lies where it does on every
    /// target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The links the query may be asked on, as in [`wz_capi_c_entity_ext_t::link_mask`].
    pub link_mask: u64,
    /// Non-zero addresses the query to the node `target` names; `target` is read only then.
    pub has_target: u8,
    /// The identity of the node, as `z_id_t` spells it.
    pub target: z_id_t,
    /// Zero.
    pub reserved: [u8; 7],
}

impl Default for wz_capi_c_entity_ext_t {
    /// The statement of nothing, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            link_mask: 0,
        }
    }
}

impl Default for wz_capi_c_publish_ext_t {
    /// The statement of nothing, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            link_mask: 0,
            attempts: 0,
            delay_ms: 0,
            all_or_none: 0,
            reserved: [0; 7],
        }
    }
}

impl Default for wz_capi_c_query_ext_t {
    /// The statement of nothing, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            link_mask: 0,
            has_target: 0,
            target: z_id_t { id: [0; Z_ID_SIZE] },
            reserved: [0; 7],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and every field's zero is its absent value: a
// statement of nothing.
unsafe impl SizedIn for wz_capi_c_entity_ext_t {
    const BASE: usize = wz_capi_port::struct_bases::wz_capi_c_entity_ext_t;
}

// SAFETY: as above.
unsafe impl SizedIn for wz_capi_c_publish_ext_t {
    const BASE: usize = wz_capi_port::struct_bases::wz_capi_c_publish_ext_t;
}

// SAFETY: as above.
unsafe impl SizedIn for wz_capi_c_query_ext_t {
    const BASE: usize = wz_capi_port::struct_bases::wz_capi_c_query_ext_t;
}

// The members lie where `wz_capi_c.h` lays them on every target, no byte of a struct is padding,
// and each base ends with a member.
const _: () = {
    use core::mem::offset_of;
    assert!(
        offset_of!(wz_capi_c_entity_ext_t, link_mask) + 8
            == <wz_capi_c_entity_ext_t as SizedIn>::BASE
    );
    assert!(offset_of!(wz_capi_c_publish_ext_t, link_mask) == 8);
    assert!(offset_of!(wz_capi_c_publish_ext_t, attempts) == 16);
    assert!(offset_of!(wz_capi_c_publish_ext_t, delay_ms) == 20);
    assert!(offset_of!(wz_capi_c_publish_ext_t, all_or_none) == 24);
    assert!(
        offset_of!(wz_capi_c_publish_ext_t, reserved) + 7
            == <wz_capi_c_publish_ext_t as SizedIn>::BASE
    );
    assert!(offset_of!(wz_capi_c_query_ext_t, link_mask) == 8);
    assert!(offset_of!(wz_capi_c_query_ext_t, has_target) == 16);
    assert!(offset_of!(wz_capi_c_query_ext_t, target) == 17);
    assert!(
        offset_of!(wz_capi_c_query_ext_t, reserved) + 7 == <wz_capi_c_query_ext_t as SizedIn>::BASE
    );
};

/// Write the statement of nothing into `this_`: no link restriction, the declaration of an entity
/// as `z_declare_subscriber` and `z_declare_queryable` make it.
///
/// Written no further than the `struct_size` the program set, which is kept; nothing where that is
/// short of the base.
///
/// # Safety
/// `this_` must be null or writable for its `struct_size` bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_entity_ext_default(this_: *mut wz_capi_c_entity_ext_t) {
    // SAFETY: the caller's contract.
    unsafe { crate::option_defaults::write_defaults(this_.cast(), ENTITY_EXT_DEFAULTS) };
}

/// The defaults [`wz_capi_c_entity_ext_default`] writes, the statement of nothing: no link restriction.
const ENTITY_EXT_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized wz_capi_c_entity_ext_t);

/// Write the statement of nothing into `this_`: no link restriction, no retry, no all-or-none
/// form.
///
/// Written no further than the `struct_size` the program set, which is kept; nothing where that is
/// short of the base.
///
/// # Safety
/// `this_` must be null or writable for its `struct_size` bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_publish_ext_default(this_: *mut wz_capi_c_publish_ext_t) {
    // SAFETY: the caller's contract.
    unsafe { crate::option_defaults::write_defaults(this_.cast(), PUBLISH_EXT_DEFAULTS) };
}

/// The defaults [`wz_capi_c_publish_ext_default`] writes, the statement of nothing: no link restriction, no retry, no all-or-none form.
const PUBLISH_EXT_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized wz_capi_c_publish_ext_t);

/// Write the statement of nothing into `this_`: no link restriction and no target node.
///
/// Written no further than the `struct_size` the program set, which is kept; nothing where that is
/// short of the base.
///
/// # Safety
/// `this_` must be null or writable for its `struct_size` bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_query_ext_default(this_: *mut wz_capi_c_query_ext_t) {
    // SAFETY: the caller's contract.
    unsafe { crate::option_defaults::write_defaults(this_.cast(), QUERY_EXT_DEFAULTS) };
}

/// The defaults [`wz_capi_c_query_ext_default`] writes, the statement of nothing: no link restriction and no target node.
const QUERY_EXT_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized wz_capi_c_query_ext_t);

/// The restriction a mask states: no bit is no restriction, and a set bit allows its slot.
fn restriction_of(mask: u64) -> Result<LinkRestriction, LinkRestrictionError> {
    if mask == 0 {
        return Ok(LinkRestriction::Any);
    }
    LinkRestriction::only((0..LINK_SLOTS).filter(|slot| mask & (1u64 << *slot) != 0))
}

/// The code a refused restriction answers.
fn link_refusal(refusal: LinkRestrictionError) -> ZResult {
    match refusal {
        LinkRestrictionError::PolicyOff => WZ_CAPI_C_E_POLICY_OFF,
        LinkRestrictionError::Empty | LinkRestrictionError::SlotOutOfRange(_) => Z_EINVAL,
    }
}

/// The retry two numbers state: none when both are zero. A retry of no passes or of no delay, and
/// one past the most this ABI's header takes, is `Z_EINVAL` here, in the statement's shape, so it
/// answers so whatever the session and its policy: the engine's retry takes more of both, and a
/// delay of none, which this header never offered.
fn retry_value(attempts: u32, delay_ms: u32) -> Result<Option<AdmissionRetry>, ZResult> {
    if attempts == 0 && delay_ms == 0 {
        return Ok(None);
    }
    if delay_ms == 0 || attempts > u32::from(u8::MAX) || delay_ms > u32::from(u16::MAX) {
        return Err(Z_EINVAL);
    }
    AdmissionRetry::new(attempts, delay_ms * 1_000)
        .map(Some)
        .map_err(retry_refusal)
}

/// The code a refused retry answers.
fn retry_refusal(refusal: AdmissionRetryError) -> ZResult {
    match refusal {
        AdmissionRetryError::PolicyOff => WZ_CAPI_C_E_POLICY_OFF,
        AdmissionRetryError::ZeroAttempts => Z_EINVAL,
    }
}

/// The retry, admitted by the `publisher-admission-retry` policy of `policy`.
fn admit_retry(retry: Option<AdmissionRetry>, policy: &SessionPolicy) -> Result<(), ZResult> {
    admission_retry::admit_by(retry, policy).map_err(retry_refusal)
}

/// The code a refused all-or-none statement answers.
fn atomic_refusal(refusal: AtomicTxError) -> ZResult {
    match refusal {
        AtomicTxError::PolicyOff => WZ_CAPI_C_E_POLICY_OFF,
    }
}

/// The all-or-none statement, admitted by the `multi-route-atomic-tx` policy of `policy`.
fn admit_atomic(stated: bool, policy: &SessionPolicy) -> Result<(), ZResult> {
    atomic_tx::admit_by(stated, policy).map_err(atomic_refusal)
}

/// The bytes the engine names the node `id` by: the identity with its trailing zero bytes cut, as
/// the wire carries it, which is what a face records and a target is matched against. An identity
/// of zero bytes only has none.
fn target_bytes(id: &[u8; Z_ID_SIZE]) -> &[u8] {
    let len = id.iter().rposition(|b| *b != 0).map_or(0, |last| last + 1);
    &id[..len]
}

/// The code a refused target answers.
fn target_refusal(refusal: PeerTargetError) -> ZResult {
    match refusal {
        PeerTargetError::PolicyOff(_) => WZ_CAPI_C_E_POLICY_OFF,
        PeerTargetError::Empty | PeerTargetError::TooLong(_) => Z_EINVAL,
    }
}

/// The target, admitted by the `targeted-query` policy of `policy`.
fn admit_target(target: Option<&[u8]>, policy: &SessionPolicy) -> Result<(), ZResult> {
    peer_target::admit_by(target, policy).map_err(target_refusal)
}

/// A statement a door takes, read in two steps. Its SHAPE is the statement's own business (a mask
/// naming a slot there is not, a retry no engine can hold) and is checked first, with or without
/// a session; what it ASKS of the session's policies is admitted after, under the snapshot of the
/// session the call is made on. So a statement that is not one answers `Z_EINVAL` whatever the
/// session, and only a well-formed one meets the question a missing session cannot answer.
trait Stated {
    /// The statement as read, before its policies are asked.
    type Shape;
    /// What the door's body is handed once the policies admitted the statement.
    type Admitted;
    /// The shape of `ext`; no pointer states nothing.
    fn shape(ext: Option<&Self>) -> Result<Self::Shape, ZResult>;
    /// `shape`, admitted by the policies of `policy`.
    fn admit(shape: Self::Shape, policy: &SessionPolicy) -> Result<Self::Admitted, ZResult>;
}

impl Stated for wz_capi_c_entity_ext_t {
    type Shape = LinkRestriction;
    type Admitted = LinkRestriction;

    fn shape(ext: Option<&Self>) -> Result<LinkRestriction, ZResult> {
        let Some(ext) = ext else {
            return Ok(LinkRestriction::Any);
        };
        none_set(&ext.reserved_size)?;
        restriction_of(ext.link_mask).map_err(link_refusal)
    }

    fn admit(links: LinkRestriction, policy: &SessionPolicy) -> Result<LinkRestriction, ZResult> {
        links.admit_by(policy).map_err(link_refusal)
    }
}

impl Stated for wz_capi_c_publish_ext_t {
    type Shape = PublishOptions<'static>;
    type Admitted = PublishOptions<'static>;

    /// The options that state what `ext` states and nothing else.
    fn shape(ext: Option<&Self>) -> Result<PublishOptions<'static>, ZResult> {
        let stated = PublishOptions::default();
        let Some(ext) = ext else {
            return Ok(stated);
        };
        none_set(&ext.reserved_size)?;
        none_set(&ext.reserved)?;
        let stated = stated.with_links(restriction_of(ext.link_mask).map_err(link_refusal)?);
        let stated = match retry_value(ext.attempts, ext.delay_ms)? {
            Some(retry) => stated.with_admission_retry(retry),
            None => stated,
        };
        Ok(if ext.all_or_none != 0 {
            stated.with_atomic_tx()
        } else {
            stated
        })
    }

    /// The links, then the retry, then the all-or-none form, the first refusal answering.
    fn admit(
        stated: PublishOptions<'static>,
        policy: &SessionPolicy,
    ) -> Result<PublishOptions<'static>, ZResult> {
        let links = stated.links.admit_by(policy).map_err(link_refusal)?;
        admit_retry(stated.admission_retry, policy)?;
        admit_atomic(stated.atomic_tx, policy)?;
        Ok(stated.with_links(links))
    }
}

impl Stated for wz_capi_c_query_ext_t {
    type Shape = QueryStatement;
    type Admitted = QueryStatement;

    fn shape(ext: Option<&Self>) -> Result<QueryStatement, ZResult> {
        let Some(ext) = ext else {
            return Ok(QueryStatement::default());
        };
        none_set(&ext.reserved_size)?;
        none_set(&ext.reserved)?;
        let links = restriction_of(ext.link_mask).map_err(link_refusal)?;
        // A target of no byte names no node, whatever the session: refused here.
        let target_peer = if ext.has_target != 0 {
            let zid = target_bytes(&ext.target.id);
            peer_target::check(zid).map_err(target_refusal)?;
            // Cut at its last non-zero byte, a target of any byte is not all zero: a zid.
            Some(SessionZid::new(zid).map_err(|_| Z_EINVAL)?)
        } else {
            None
        };
        Ok(QueryStatement { links, target_peer })
    }

    /// The links, then the target, the first refusal answering.
    fn admit(stated: QueryStatement, policy: &SessionPolicy) -> Result<QueryStatement, ZResult> {
        let links = stated.links.admit_by(policy).map_err(link_refusal)?;
        if let Some(zid) = &stated.target_peer {
            admit_target(Some(zid.as_slice()), policy)?;
        }
        Ok(QueryStatement { links, ..stated })
    }
}

/// What `ext` states, admitted under `policy`: its shape, then its policies. What the tests read a
/// statement through; a door reads it through [`admitted_on`], which reads the session between.
#[cfg(test)]
fn admitted_by<E: Stated>(ext: Option<&E>, policy: &SessionPolicy) -> Result<E::Admitted, ZResult> {
    E::admit(E::shape(ext)?, policy)
}

/// What `ext` states, admitted under the snapshot of the session `session` names: its shape
/// first (`Z_EINVAL` for one that is not a statement and `WZ_CAPI_C_E_UNSUPPORTED` for one that
/// states what this build has no field for, whatever the session), then `Z_ENULL` for a
/// session that is not there, since with no session there is no policy to admit by and the `z_*`
/// twin answers a missing session the same, then its policies.
///
/// # Safety
/// `session` must be null or a valid loaned session, and `ext` null or a statement of its
/// `struct_size` readable bytes.
unsafe fn admitted_on<E: Stated + SizedIn>(
    session: *const z_loaned_session_t,
    ext: *const E,
) -> Result<E::Admitted, ZResult> {
    let shape = if ext.is_null() {
        E::shape(None)?
    } else {
        // SAFETY: the caller's contract for `ext`.
        E::shape(Some(&unsafe { read_in(ext) }?))?
    };
    // SAFETY: the caller's contract for `session`.
    match unsafe { session_handle(session) } {
        Some(held) => E::admit(shape, held.session_policy()),
        None => Err(Z_ENULL),
    }
}

/// `z_put`, stating more than its options do (`ext`, null for nothing). See the module note for
/// the refusals: `WZ_CAPI_C_E_POLICY_OFF`, `WZ_CAPI_C_E_UNSUPPORTED` and `Z_EINVAL`. The payload and the options' owned fields
/// are consumed on every path.
///
/// # Safety
/// As `z_put`; `ext` must be null or a valid statement.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_put_ext(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    payload: *mut z_moved_bytes_t,
    options: *mut z_put_options_t,
    ext: *const wz_capi_c_publish_ext_t,
) -> ZResult {
    // SAFETY: the caller's contract for `session` and `ext`.
    let statement = unsafe { admitted_on(session, ext) };
    // SAFETY: the caller's contract, delegated.
    unsafe { crate::put::put_stated(session, key_expr, payload, options, statement) }
}

/// `z_delete`, stating more than its options do (`ext`, null for nothing); refused as
/// [`wz_capi_c_put_ext`] is.
///
/// # Safety
/// As `z_delete`; `ext` must be null or a valid statement.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_delete_ext(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut z_delete_options_t,
    ext: *const wz_capi_c_publish_ext_t,
) -> ZResult {
    // SAFETY: the caller's contract for `session` and `ext`.
    let statement = unsafe { admitted_on(session, ext) };
    // SAFETY: the caller's contract, delegated.
    unsafe { crate::put::delete_stated(session, key_expr, options, statement) }
}

/// `z_declare_publisher`, stating more than its options do (`ext`, null for nothing): every put
/// and delete on the publisher is made as stated. A refused declaration leaves `publisher` in its
/// gravestone state; refused as [`wz_capi_c_put_ext`] is.
///
/// # Safety
/// As `z_declare_publisher`; `ext` must be null or a valid statement.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_declare_publisher_ext(
    session: *const z_loaned_session_t,
    publisher: *mut z_owned_publisher_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut z_publisher_options_t,
    ext: *const wz_capi_c_publish_ext_t,
) -> ZResult {
    // SAFETY: the caller's contract for `session` and `ext`.
    let statement = unsafe { admitted_on(session, ext) };
    // SAFETY: the caller's contract, delegated.
    unsafe {
        crate::publisher::declare_publisher_stated(session, publisher, key_expr, options, statement)
    }
}

/// `z_get`, stating more than its options do (`ext`, null for nothing). The closure is consumed on
/// every path; refused as [`wz_capi_c_put_ext`] is.
///
/// # Safety
/// As `z_get`; `ext` must be null or a valid statement.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_get_ext(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    parameters: *const c_char,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_get_options_t,
    ext: *const wz_capi_c_query_ext_t,
) -> ZResult {
    // SAFETY: the caller's contract for `session` and `ext`.
    let stated = unsafe { admitted_on(session, ext) };
    // SAFETY: the caller's contract, delegated; the selector is read as `z_get` reads it.
    unsafe {
        crate::get::get_with_selector(
            session,
            key_expr,
            crate::get::nul_terminated(parameters),
            callback,
            options,
            stated,
        )
    }
}

/// `z_declare_querier`, stating more than its options do (`ext`, null for nothing): every get on
/// the querier is asked as stated. A refused declaration leaves `querier` in its gravestone state;
/// refused as [`wz_capi_c_put_ext`] is.
///
/// # Safety
/// As `z_declare_querier`; `ext` must be null or a valid statement.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_declare_querier_ext(
    session: *const z_loaned_session_t,
    querier: *mut z_owned_querier_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut z_querier_options_t,
    ext: *const wz_capi_c_query_ext_t,
) -> ZResult {
    // SAFETY: the caller's contract for `session` and `ext`.
    let stated = unsafe { admitted_on(session, ext) };
    // SAFETY: the caller's contract, delegated.
    unsafe { crate::querier::declare_querier_stated(session, querier, key_expr, options, stated) }
}

/// `z_declare_subscriber`, limited to the links `ext` names (null for no limit): it is declared to
/// the nodes behind those links only, and a link that comes up later is declared to only if its
/// slot is named. The closure is consumed on every path and a refused declaration leaves
/// `subscriber` in its gravestone state; refused as [`wz_capi_c_put_ext`] is.
///
/// # Safety
/// As `z_declare_subscriber`; `ext` must be null or a valid statement.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_declare_subscriber_ext(
    session: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_subscriber_options_t,
    ext: *const wz_capi_c_entity_ext_t,
) -> ZResult {
    // SAFETY: the caller's contract for `session` and `ext`.
    let links = unsafe { admitted_on(session, ext) };
    // SAFETY: the caller's contract, delegated.
    unsafe {
        crate::sub::declare_subscriber_on(session, subscriber, key_expr, callback, options, links)
    }
}

/// `z_declare_queryable`, limited to the links `ext` names (null for no limit), as
/// [`wz_capi_c_declare_subscriber_ext`] limits a subscriber.
///
/// # Safety
/// As `z_declare_queryable`; `ext` must be null or a valid statement.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_declare_queryable_ext(
    session: *const z_loaned_session_t,
    queryable: *mut z_owned_queryable_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *mut z_queryable_options_t,
    ext: *const wz_capi_c_entity_ext_t,
) -> ZResult {
    // SAFETY: the caller's contract for `session` and `ext`.
    let links = unsafe { admitted_on(session, ext) };
    // SAFETY: the caller's contract, delegated.
    unsafe {
        crate::query::declare_queryable_on(session, queryable, key_expr, callback, options, links)
    }
}

/// `z_liveliness_declare_token`, limited to the links `ext` names (null for no limit): the token
/// is announced to the nodes behind those links only, a link that comes up later is told of it
/// only if its slot is named, and so is a multicast group, by its group slot. A
/// subscriber on the session's own liveliness hears it whatever the restriction says. A refused
/// declaration leaves `token` in its gravestone state; refused as [`wz_capi_c_put_ext`] is.
///
/// # Safety
/// As `z_liveliness_declare_token`; `ext` must be null or a valid statement.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_liveliness_declare_token_ext(
    session: *const z_loaned_session_t,
    token: *mut z_owned_liveliness_token_t,
    key_expr: *const z_loaned_keyexpr_t,
    _options: *const z_liveliness_token_options_t,
    ext: *const wz_capi_c_entity_ext_t,
) -> ZResult {
    // SAFETY: the caller's contract for `session` and `ext`.
    let links = unsafe { admitted_on(session, ext) };
    // SAFETY: the caller's contract, delegated.
    unsafe { crate::liveliness::declare_token_on(session, token, key_expr, links) }
}

/// `z_liveliness_declare_subscriber`, limited to the links `ext` names (null for no limit): its
/// interest is declared to the nodes behind those links only, and a link that comes up later is
/// declared to only if its slot is named. The closure is consumed on every path and a refused
/// declaration leaves `subscriber` in its gravestone state; refused as [`wz_capi_c_put_ext`] is.
///
/// # Safety
/// As `z_liveliness_declare_subscriber`; `ext` must be null or a valid statement.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_liveliness_declare_subscriber_ext(
    session: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_liveliness_subscriber_options_t,
    ext: *const wz_capi_c_entity_ext_t,
) -> ZResult {
    // SAFETY: the caller's contract for `session` and `ext`.
    let links = unsafe { admitted_on(session, ext) };
    // SAFETY: the caller's contract, delegated.
    unsafe {
        crate::liveliness::declare_subscriber_on(
            session, subscriber, key_expr, callback, options, links,
        )
    }
}

/// `z_liveliness_get`, limited to the links `ext` names (null for no limit): the snapshot is asked
/// of the nodes behind those links only, and a multicast group is not asked.
/// The tokens of the session itself are behind no link and answer it whatever the restriction
/// says. The closure and the options' cancellation token are consumed on every path; refused as
/// [`wz_capi_c_put_ext`] is.
///
/// # Safety
/// As `z_liveliness_get`; `ext` must be null or a valid statement.
#[cfg(feature = "liveliness-get")]
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_liveliness_get_ext(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_liveliness_get_options_t,
    ext: *const wz_capi_c_entity_ext_t,
) -> ZResult {
    // SAFETY: the caller's contract for `session` and `ext`.
    let links = unsafe { admitted_on(session, ext) };
    // SAFETY: the caller's contract, delegated.
    unsafe { crate::liveliness::liveliness_get_on(session, key_expr, callback, options, links) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::WZ_CAPI_C_E_UNSUPPORTED;

    /// The snapshot an open of this ABI resolves until a document states a policy: zenoh-c's
    /// own values.
    fn opened() -> SessionPolicy {
        SessionPolicy::of_original(crate::session::STANDS_IN_FOR)
    }

    /// What a declaration states, admitted under the snapshot an open resolves.
    fn entity_links(ext: Option<&wz_capi_c_entity_ext_t>) -> Result<LinkRestriction, ZResult> {
        super::admitted_by(ext, &opened())
    }

    /// What a publish states, admitted under the snapshot an open resolves.
    fn publish_statement(
        ext: Option<&wz_capi_c_publish_ext_t>,
    ) -> Result<PublishOptions<'static>, ZResult> {
        super::admitted_by(ext, &opened())
    }

    /// Whether `got` states the links `links`, the retry `retry` and, where `atomic`, the
    /// all-or-none form, and no node.
    fn states(
        got: &PublishOptions<'_>,
        links: LinkRestriction,
        retry: Option<AdmissionRetry>,
        atomic: bool,
    ) -> bool {
        got.links == links
            && got.admission_retry == retry
            && got.atomic_tx == atomic
            && got.target_peer.is_none()
    }

    /// What a query states, admitted under the snapshot an open resolves.
    fn query_statement(ext: Option<&wz_capi_c_query_ext_t>) -> Result<QueryStatement, ZResult> {
        super::admitted_by(ext, &opened())
    }

    /// Each statement is admitted by the snapshot it is handed and not by the build: a snapshot
    /// that turns a policy on admits what the policy governs, and one that turns it off refuses
    /// it, whatever the build's default is.
    #[test]
    fn a_statement_is_admitted_by_the_snapshot_it_is_handed() {
        use wz_session_core::policy::{
            EntityLinkRestriction, MultiRouteAtomicTx, PublisherAdmissionRetry, TargetedQuery,
        };
        let mut on = SessionPolicy::defaults();
        let mut off = SessionPolicy::defaults();
        let both = on
            .select_entity_link_restriction(EntityLinkRestriction::On)
            .and_then(|()| off.select_entity_link_restriction(EntityLinkRestriction::Off))
            .is_ok()
            && on
                .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                .and_then(|()| off.select_publisher_admission_retry(PublisherAdmissionRetry::Off))
                .is_ok()
            && on
                .select_multi_route_atomic_tx(MultiRouteAtomicTx::On)
                .and_then(|()| off.select_multi_route_atomic_tx(MultiRouteAtomicTx::Off))
                .is_ok()
            && on
                .select_targeted_query(TargetedQuery::On)
                .and_then(|()| off.select_targeted_query(TargetedQuery::Off))
                .is_ok();
        if !both {
            // The build allows one value of a policy: there is no pair of snapshots to hand.
            return;
        }
        let publish = wz_capi_c_publish_ext_t {
            link_mask: 1,
            attempts: 2,
            delay_ms: 10,
            all_or_none: 1,
            ..Default::default()
        };
        assert_eq!(
            super::admitted_by(Some(&publish), &on).map(|got| states(
                &got,
                LinkRestriction::only([0]).expect("one slot"),
                Some(AdmissionRetry::new(2, 10_000).expect("a further pass")),
                true,
            )),
            Ok(true)
        );
        assert_eq!(
            super::admitted_by(Some(&publish), &off).err(),
            Some(WZ_CAPI_C_E_POLICY_OFF)
        );
        let query = wz_capi_c_query_ext_t {
            has_target: 1,
            target: some_id(),
            ..Default::default()
        };
        assert_eq!(
            super::admitted_by(Some(&query), &on),
            Ok(QueryStatement {
                links: LinkRestriction::Any,
                target_peer: Some(SessionZid::from([0xc7, 0xd1])),
            })
        );
        assert_eq!(
            super::admitted_by(Some(&query), &off),
            Err(WZ_CAPI_C_E_POLICY_OFF)
        );
        let entity = wz_capi_c_entity_ext_t {
            link_mask: 0b110,
            ..Default::default()
        };
        assert_eq!(
            super::admitted_by(Some(&entity), &on),
            Ok(LinkRestriction::only([1, 2]).expect("two slots"))
        );
        assert_eq!(
            super::admitted_by(Some(&entity), &off),
            Err(WZ_CAPI_C_E_POLICY_OFF)
        );
    }

    fn links_on() -> bool {
        SessionPolicy::from_build().entity_link_restriction()
    }

    fn retry_on() -> bool {
        SessionPolicy::from_build().publisher_admission_retry()
    }

    fn atomic_on() -> bool {
        SessionPolicy::from_build().multi_route_atomic_tx()
    }

    fn target_on() -> bool {
        SessionPolicy::from_build().targeted_query()
    }

    fn some_id() -> z_id_t {
        let mut id = [0u8; Z_ID_SIZE];
        id[0] = 0xc7;
        id[1] = 0xd1;
        z_id_t { id }
    }

    /// The answer the build's policy gives a stated value: the value when the policy is on, the
    /// policy's code when it is off.
    fn decided<T: std::fmt::Debug + PartialEq>(on: bool, when_on: T, got: Result<T, ZResult>) {
        if on {
            assert_eq!(got, Ok(when_on), "a build with the policy on takes it");
        } else {
            assert_eq!(
                got,
                Err(WZ_CAPI_C_E_POLICY_OFF),
                "a build with the policy off refuses it"
            );
        }
    }

    /// Each `_default` function writes the statement of nothing, no further than the program's
    /// struct. Turned red by a door that writes this build's struct whatever the program's size.
    #[test]
    fn the_default_functions_write_the_statement_of_nothing() {
        use crate::sized_options::the_default_writes_no_further_than_its_size as held;
        held(
            ENTITY_EXT_DEFAULTS,
            &wz_capi_c_entity_ext_t::default(),
            |got, stated| got == stated,
            // SAFETY: the rule hands the door null or a struct of its `struct_size` bytes.
            |this| unsafe { wz_capi_c_entity_ext_default(this) },
        );
        held(
            PUBLISH_EXT_DEFAULTS,
            &wz_capi_c_publish_ext_t::default(),
            |got, stated| got == stated,
            // SAFETY: as above.
            |this| unsafe { wz_capi_c_publish_ext_default(this) },
        );
        held(
            QUERY_EXT_DEFAULTS,
            &wz_capi_c_query_ext_t::default(),
            |got, stated| {
                got.struct_size == stated.struct_size
                    && got.link_mask == stated.link_mask
                    && got.has_target == stated.has_target
                    && got.target.id == stated.target.id
                    && got.reserved == stated.reserved
            },
            // SAFETY: as above.
            |this| unsafe { wz_capi_c_query_ext_default(this) },
        );
    }

    /// A door reads each statement no further than the program's struct, and refuses a reserved byte
    /// that is set: the shape is judged before the session, so a session that is not there tells a
    /// statement that was read (`Z_ENULL`) from one that was refused. Turned red by a statement read
    /// as this build's struct whatever its size, or a reserved byte let by.
    #[test]
    fn a_statement_is_read_no_further_than_the_programs_struct() {
        use crate::sized_in::the_size_rule_holds as held;
        fn door<E: Stated + SizedIn>(ext: *const E) -> ZResult {
            // SAFETY: no session, and a struct of its `struct_size` bytes.
            unsafe { admitted_on(std::ptr::null(), ext) }
                .err()
                .expect("a session that is not there admits nothing")
        }
        held(&wz_capi_c_entity_ext_t::default(), Z_ENULL, door);
        held(&wz_capi_c_publish_ext_t::default(), Z_ENULL, door);
        held(&wz_capi_c_query_ext_t::default(), Z_ENULL, door);
        let mut publish = wz_capi_c_publish_ext_t::default();
        publish.reserved[6] = 1;
        assert_eq!(door(&publish), WZ_CAPI_C_E_UNSUPPORTED);
        let mut query = wz_capi_c_query_ext_t::default();
        query.reserved[0] = 1;
        assert_eq!(door(&query), WZ_CAPI_C_E_UNSUPPORTED);
    }

    #[test]
    fn a_mask_without_a_bit_is_no_restriction_and_each_bit_names_its_slot() {
        assert_eq!(restriction_of(0), Ok(LinkRestriction::Any));
        assert_eq!(
            restriction_of(1 << 5),
            Ok(LinkRestriction::only([5]).expect("one slot"))
        );
        assert_eq!(
            restriction_of(0b101),
            Ok(LinkRestriction::only([0, 2]).expect("two slots"))
        );
        // The last slot is the top bit, and every bit set names every slot.
        assert_eq!(
            restriction_of(1 << 63),
            Ok(LinkRestriction::only([63]).expect("the last slot"))
        );
        assert_eq!(
            restriction_of(u64::MAX),
            Ok(LinkRestriction::Only(u64::MAX))
        );
    }

    #[test]
    fn a_retry_is_built_as_stated_and_one_that_does_not_fit_is_not_built() {
        assert_eq!(retry_value(0, 0), Ok(None));
        assert_eq!(
            retry_value(3, 20),
            Ok(Some(
                AdmissionRetry::new(3, 20_000).expect("a further pass")
            ))
        );
        assert_eq!(
            retry_value(255, 65535),
            Ok(Some(
                AdmissionRetry::new(255, 65_535_000).expect("a further pass")
            ))
        );
        assert_eq!(retry_value(256, 20), Err(Z_EINVAL));
        assert_eq!(retry_value(3, 65536), Err(Z_EINVAL));
        // Half a retry is no retry: refused in the shape, before any session or policy is read.
        assert_eq!(retry_value(0, 5), Err(Z_EINVAL));
        assert_eq!(retry_value(5, 0), Err(Z_EINVAL));
    }

    #[test]
    fn a_target_is_the_identity_without_its_trailing_zero_bytes() {
        assert_eq!(target_bytes(&some_id().id), [0xc7, 0xd1]);
        let mut inner = [0u8; Z_ID_SIZE];
        inner[1] = 0xd1;
        assert_eq!(target_bytes(&inner), [0x00, 0xd1]);
        let mut full = [0x11u8; Z_ID_SIZE];
        full[15] = 0x22;
        assert_eq!(target_bytes(&full).len(), 16);
        assert!(target_bytes(&[0u8; Z_ID_SIZE]).is_empty());
    }

    #[test]
    fn every_refusal_of_the_model_has_its_code() {
        assert_eq!(
            link_refusal(LinkRestrictionError::PolicyOff),
            WZ_CAPI_C_E_POLICY_OFF
        );
        assert_eq!(link_refusal(LinkRestrictionError::Empty), Z_EINVAL);
        assert_eq!(
            link_refusal(LinkRestrictionError::SlotOutOfRange(64)),
            Z_EINVAL
        );
        assert_eq!(
            retry_refusal(AdmissionRetryError::PolicyOff),
            WZ_CAPI_C_E_POLICY_OFF
        );
        assert_eq!(retry_refusal(AdmissionRetryError::ZeroAttempts), Z_EINVAL);
        assert_eq!(
            atomic_refusal(AtomicTxError::PolicyOff),
            WZ_CAPI_C_E_POLICY_OFF
        );
        assert_eq!(
            target_refusal(PeerTargetError::PolicyOff(peer_target::TargetPolicy::Query)),
            WZ_CAPI_C_E_POLICY_OFF
        );
        assert_eq!(target_refusal(PeerTargetError::Empty), Z_EINVAL);
        assert_eq!(target_refusal(PeerTargetError::TooLong(17)), Z_EINVAL);
    }

    #[test]
    fn nothing_stated_is_admitted_whatever_the_policy() {
        assert_eq!(entity_links(None), Ok(LinkRestriction::Any));
        assert_eq!(
            entity_links(Some(&wz_capi_c_entity_ext_t::default())),
            Ok(LinkRestriction::Any)
        );
        assert_eq!(publish_statement(None).map(|got| got.statement()), Ok(None));
        assert_eq!(
            publish_statement(Some(&wz_capi_c_publish_ext_t::default())).map(|got| got.statement()),
            Ok(None)
        );
        assert_eq!(query_statement(None), Ok(QueryStatement::default()));
        assert_eq!(
            query_statement(Some(&wz_capi_c_query_ext_t::default())),
            Ok(QueryStatement::default())
        );
        // A target left unstated is not read, whatever its bytes say.
        let unread = wz_capi_c_query_ext_t {
            target: some_id(),
            ..Default::default()
        };
        assert_eq!(
            query_statement(Some(&unread)),
            Ok(QueryStatement::default())
        );
    }

    #[test]
    fn a_link_mask_is_admitted_only_when_the_policy_is_on() {
        let stated = wz_capi_c_entity_ext_t {
            link_mask: 0b110,
            ..Default::default()
        };
        decided(
            links_on(),
            LinkRestriction::only([1, 2]).expect("two slots"),
            entity_links(Some(&stated)),
        );
        let publish = wz_capi_c_publish_ext_t {
            link_mask: 0b110,
            ..Default::default()
        };
        decided(
            links_on(),
            true,
            publish_statement(Some(&publish)).map(|got| {
                states(
                    &got,
                    LinkRestriction::only([1, 2]).expect("two slots"),
                    None,
                    false,
                )
            }),
        );
        let query = wz_capi_c_query_ext_t {
            link_mask: 0b110,
            ..Default::default()
        };
        decided(
            links_on(),
            QueryStatement {
                links: LinkRestriction::only([1, 2]).expect("two slots"),
                target_peer: None,
            },
            query_statement(Some(&query)),
        );
    }

    #[test]
    fn a_retry_is_admitted_only_when_the_policy_is_on_and_its_numbers_are_a_retry() {
        let publish = wz_capi_c_publish_ext_t {
            attempts: 3,
            delay_ms: 20,
            ..Default::default()
        };
        decided(
            retry_on(),
            true,
            publish_statement(Some(&publish)).map(|got| {
                states(
                    &got,
                    LinkRestriction::Any,
                    Some(AdmissionRetry::new(3, 20_000).expect("a further pass")),
                    false,
                )
            }),
        );
        // Half a retry is no retry, whatever the policy: it is refused in the statement's shape,
        // as `wz_capi_c.h` says of a retry of no pass or no delay.
        for (attempts, delay_ms) in [(0, 5), (5, 0)] {
            let half = wz_capi_c_publish_ext_t {
                attempts,
                delay_ms,
                ..Default::default()
            };
            assert_eq!(
                publish_statement(Some(&half)).err(),
                Some(Z_EINVAL),
                "{attempts} passes, {delay_ms} ms"
            );
        }
        // A number past what a retry holds is no retry, whatever the policy.
        let wide = wz_capi_c_publish_ext_t {
            attempts: 256,
            delay_ms: 1,
            ..Default::default()
        };
        assert_eq!(publish_statement(Some(&wide)).err(), Some(Z_EINVAL));
    }

    #[test]
    fn all_or_none_is_admitted_only_when_the_policy_is_on() {
        let mut publish = wz_capi_c_publish_ext_t {
            all_or_none: 1,
            ..Default::default()
        };
        decided(
            atomic_on(),
            true,
            publish_statement(Some(&publish))
                .map(|got| states(&got, LinkRestriction::Any, None, true)),
        );
        // Any non-zero byte states it.
        publish.all_or_none = 0x80;
        decided(
            atomic_on(),
            true,
            publish_statement(Some(&publish))
                .map(|got| states(&got, LinkRestriction::Any, None, true)),
        );
    }

    #[test]
    fn a_target_is_admitted_only_when_the_policy_is_on_and_names_a_node() {
        let mut query = wz_capi_c_query_ext_t {
            has_target: 1,
            target: some_id(),
            ..Default::default()
        };
        decided(
            target_on(),
            QueryStatement {
                links: LinkRestriction::Any,
                target_peer: Some(SessionZid::from([0xc7, 0xd1])),
            },
            query_statement(Some(&query)),
        );
        // An identity of no byte names no node, whatever the policy: it is refused in the
        // statement's shape, as `wz_capi_c.h` says of a target of no byte.
        query.target = z_id_t {
            id: [0u8; Z_ID_SIZE],
        };
        assert_eq!(query_statement(Some(&query)), Err(Z_EINVAL));
    }

    #[test]
    fn a_publish_stating_several_things_is_refused_when_any_policy_is_off() {
        let publish = wz_capi_c_publish_ext_t {
            link_mask: 1,
            attempts: 2,
            delay_ms: 10,
            all_or_none: 1,
            ..Default::default()
        };
        let all_on = links_on() && retry_on() && atomic_on();
        let got = publish_statement(Some(&publish)).map(|got| {
            states(
                &got,
                LinkRestriction::only([0]).expect("one slot"),
                Some(AdmissionRetry::new(2, 10_000).expect("a further pass")),
                true,
            )
        });
        if all_on {
            assert_eq!(got, Ok(true));
        } else {
            assert_eq!(got, Err(WZ_CAPI_C_E_POLICY_OFF));
        }
    }

    /// The doors on handles that are not there: a session that is not there has no snapshot to
    /// admit a statement by, so a well-formed stated value is `Z_ENULL` as a statement of nothing
    /// is and as the `z_*` twin answers, whether the build's default of its policy is on or off.
    /// A statement that is not one (a retry of more passes than a retry holds) is `Z_EINVAL`
    /// before the session is read: its shape is the statement's own. Reading the session first
    /// turns that assertion red.
    #[test]
    fn the_doors_on_no_session_answer_the_twin_whatever_is_stated() {
        let refused_or_null = |_policy_on: bool| Z_ENULL;

        let no_retry = wz_capi_c_publish_ext_t {
            attempts: 256,
            delay_ms: 1,
            ..Default::default()
        };
        // SAFETY: every handle is null and the statement is a local.
        unsafe {
            assert_eq!(
                wz_capi_c_put_ext(
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &no_retry
                ),
                Z_EINVAL,
                "256 passes is no retry, whatever the session"
            );
        }
        let no_pass = wz_capi_c_publish_ext_t {
            delay_ms: 5,
            ..Default::default()
        };
        // SAFETY: every handle is null and the statement is a local.
        unsafe {
            assert_eq!(
                wz_capi_c_put_ext(
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &no_pass
                ),
                Z_EINVAL,
                "a delay with no pass is no retry, whatever the session"
            );
        }

        let retry = wz_capi_c_publish_ext_t {
            attempts: 2,
            delay_ms: 10,
            ..Default::default()
        };
        let mask = wz_capi_c_entity_ext_t {
            link_mask: 1,
            ..Default::default()
        };
        let target = wz_capi_c_query_ext_t {
            has_target: 1,
            target: some_id(),
            ..Default::default()
        };

        // SAFETY: every handle is null, which each door answers; the owned out-parameters and the
        // moved closures are zeroed locals, which are gravestones.
        unsafe {
            let none_publish = std::ptr::null::<wz_capi_c_publish_ext_t>();
            let none_query = std::ptr::null::<wz_capi_c_query_ext_t>();
            let none_entity = std::ptr::null::<wz_capi_c_entity_ext_t>();
            let session = std::ptr::null::<z_loaned_session_t>();
            let key = std::ptr::null::<z_loaned_keyexpr_t>();

            assert_eq!(
                wz_capi_c_put_ext(
                    session,
                    key,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    none_publish
                ),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_put_ext(
                    session,
                    key,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &retry
                ),
                refused_or_null(retry_on())
            );
            assert_eq!(
                wz_capi_c_delete_ext(session, key, std::ptr::null_mut(), none_publish),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_delete_ext(session, key, std::ptr::null_mut(), &retry),
                refused_or_null(retry_on())
            );

            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                wz_capi_c_declare_publisher_ext(
                    session,
                    &mut publisher,
                    key,
                    std::ptr::null_mut(),
                    none_publish
                ),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_declare_publisher_ext(
                    session,
                    &mut publisher,
                    key,
                    std::ptr::null_mut(),
                    &retry
                ),
                refused_or_null(retry_on())
            );

            let mut reply: z_moved_closure_reply_t = std::mem::zeroed();
            assert_eq!(
                wz_capi_c_get_ext(
                    session,
                    key,
                    std::ptr::null(),
                    &mut reply,
                    std::ptr::null_mut(),
                    none_query
                ),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_get_ext(
                    session,
                    key,
                    std::ptr::null(),
                    &mut reply,
                    std::ptr::null_mut(),
                    &target
                ),
                refused_or_null(target_on())
            );
            let nobody = wz_capi_c_query_ext_t {
                has_target: 1,
                ..Default::default()
            };
            assert_eq!(
                wz_capi_c_get_ext(
                    session,
                    key,
                    std::ptr::null(),
                    &mut reply,
                    std::ptr::null_mut(),
                    &nobody
                ),
                Z_EINVAL,
                "a target of no byte names no node, whatever the session"
            );

            let mut querier: z_owned_querier_t = std::mem::zeroed();
            assert_eq!(
                wz_capi_c_declare_querier_ext(
                    session,
                    &mut querier,
                    key,
                    std::ptr::null_mut(),
                    none_query
                ),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_declare_querier_ext(
                    session,
                    &mut querier,
                    key,
                    std::ptr::null_mut(),
                    &target
                ),
                refused_or_null(target_on())
            );

            let mut sample: z_moved_closure_sample_t = std::mem::zeroed();
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                wz_capi_c_declare_subscriber_ext(
                    session,
                    &mut subscriber,
                    key,
                    &mut sample,
                    std::ptr::null_mut(),
                    none_entity
                ),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_declare_subscriber_ext(
                    session,
                    &mut subscriber,
                    key,
                    &mut sample,
                    std::ptr::null_mut(),
                    &mask
                ),
                refused_or_null(links_on())
            );

            let mut query: z_moved_closure_query_t = std::mem::zeroed();
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                wz_capi_c_declare_queryable_ext(
                    session,
                    &mut queryable,
                    key,
                    &mut query,
                    std::ptr::null_mut(),
                    none_entity
                ),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_declare_queryable_ext(
                    session,
                    &mut queryable,
                    key,
                    &mut query,
                    std::ptr::null_mut(),
                    &mask
                ),
                refused_or_null(links_on())
            );

            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                wz_capi_c_liveliness_declare_token_ext(
                    session,
                    &mut token,
                    key,
                    std::ptr::null(),
                    none_entity
                ),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_liveliness_declare_token_ext(
                    session,
                    &mut token,
                    key,
                    std::ptr::null(),
                    &mask
                ),
                refused_or_null(links_on())
            );

            let mut live: z_moved_closure_sample_t = std::mem::zeroed();
            let mut watcher: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                wz_capi_c_liveliness_declare_subscriber_ext(
                    session,
                    &mut watcher,
                    key,
                    &mut live,
                    std::ptr::null_mut(),
                    none_entity
                ),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_liveliness_declare_subscriber_ext(
                    session,
                    &mut watcher,
                    key,
                    &mut live,
                    std::ptr::null_mut(),
                    &mask
                ),
                refused_or_null(links_on())
            );
        }
    }

    /// The liveliness get's door on handles that are not there, as the other doors are: nothing
    /// stated is `Z_ENULL` as `z_liveliness_get` answers; a stated mask is `Z_ENULL` too,
    /// whether the build's policy is on or off, since a session that is not there has no
    /// snapshot to admit it by; and a null closure is `Z_ENULL` before the statement is read.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_liveliness_get_door_refuses_a_statement_before_the_handles() {
        let refused_or_null = Z_ENULL;
        let mask = wz_capi_c_entity_ext_t {
            link_mask: 1,
            ..Default::default()
        };

        // SAFETY: every handle is null, which the door answers; the moved closure is a zeroed
        // local, which is a gravestone.
        unsafe {
            let session = std::ptr::null::<z_loaned_session_t>();
            let key = std::ptr::null::<z_loaned_keyexpr_t>();
            let mut reply: z_moved_closure_reply_t = std::mem::zeroed();
            assert_eq!(
                wz_capi_c_liveliness_get_ext(
                    session,
                    key,
                    &mut reply,
                    std::ptr::null_mut(),
                    std::ptr::null()
                ),
                Z_ENULL,
                "a null statement"
            );
            assert_eq!(
                wz_capi_c_liveliness_get_ext(
                    session,
                    key,
                    &mut reply,
                    std::ptr::null_mut(),
                    &wz_capi_c_entity_ext_t::default()
                ),
                Z_ENULL,
                "the default statement"
            );
            assert_eq!(
                wz_capi_c_liveliness_get_ext(session, key, &mut reply, std::ptr::null_mut(), &mask),
                refused_or_null,
                "a stated mask"
            );
            assert_eq!(
                wz_capi_c_liveliness_get_ext(
                    session,
                    key,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &mask
                ),
                Z_ENULL,
                "no closure is answered before the statement"
            );
        }
    }
}
