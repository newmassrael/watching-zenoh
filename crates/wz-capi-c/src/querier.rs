// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The QUERIER plane — a keyexpr plus get options bound to a session.
//!
//! A querier is exactly that in zenoh, in zenoh-pico and in wz, so
//! [`z_querier_get`] resolves its three ingredients from the declaration and
//! then calls the SAME `issue_get` `z_get` does.
//! Restating the body would have put the receive-side reply gate in two places,
//! and those two must agree or a reply is silently dropped.
//!
//! The matching listener is the querier's own: it watches for remote
//! QUERYABLES rather than subscribers, which is the one thing that differs from
//! the publisher's ([`crate::matching`]).

use std::ffi::{c_char, c_int};
use std::sync::{Arc, Mutex};

use wz_session_core::query_options::QueryOptions;

use crate::abi::{
    z_loaned_keyexpr_t, z_loaned_querier_t, z_loaned_session_t, z_moved_bytes_t,
    z_moved_closure_reply_t, z_moved_querier_t, z_owned_querier_t, Handle,
};
use crate::ffi::{guard_val, guarded};
use crate::get::{adopt_reply_closure, issue_get, z_query_consolidation_t};
use crate::keyexpr::keyexpr_str;
use crate::matching::{
    z_matching_status_t, z_moved_closure_matching_status_t, z_owned_closure_matching_status_t,
    CMatchClosure, MatchingHold,
};
#[cfg(wz_tokio_node)]
use crate::result::Z_EUNAVAILABLE;
use crate::result::{ZResult, Z_EGENERIC, Z_EINVAL, Z_ENULL, Z_OK};
use crate::session::session_handle;
use crate::statement::QueryStatement;

use wz_capi_port::SessionApi;

/// zenoh-c `z_querier_options_t` (`zenoh_commons.h:702-728`) — 32 bytes on the
/// no-unstable oracle, 40 with `Z_FEATURE_UNSTABLE_API`.
///
/// Mirrored field for field, both arms, so rustc computes the size.
#[repr(C)]
pub struct z_querier_options_t {
    /// Reply target hint. CARRIED.
    pub target: c_int,
    /// Reply consolidation. CARRIED.
    pub consolidation: z_query_consolidation_t,
    /// Congestion control. R311y551 — HONOURED: declared once here and packed
    /// into every `z_querier_get`'s Request QoS ext.
    pub congestion_control: c_int,
    /// Express flag. R311y551 — HONOURED (bit 4 of the Request QoS byte).
    pub is_express: bool,
    /// Destination locality. R2947 — HONOURED: declared once here and
    /// inherited by every `z_querier_get`, as on `z_get`.
    pub allowed_destination: c_int,
    /// Which reply keyexprs are accepted — unstable-only.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub accept_replies: c_int,
    /// Priority. R311y551 — HONOURED (bits 0-2 of the Request QoS byte).
    pub priority: c_int,
    /// Timeout in milliseconds. CARRIED.
    pub timeout_ms: u64,
}

/// Fill default querier options (zenoh-c `z_querier_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_querier_options_default(this_: *mut z_querier_options_t) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *this_ = z_querier_options_t {
            target: crate::get::Z_QUERY_TARGET_BEST_MATCHING,
            consolidation: z_query_consolidation_t {
                mode: crate::get::Z_CONSOLIDATION_MODE_AUTO,
            },
            // R311y545 — BLOCK, and it is 0 in zenoh-c (the enum is
            // INVERTED against zenoh-pico's). This literal was 1, which
            // spells DROP here; upstream's request-side default is
            // `CongestionControl::DEFAULT_REQUEST` = Block. Named rather
            // than a literal now, because the literal is what went wrong.
            congestion_control: crate::publisher::Z_CONGESTION_CONTROL_BLOCK,
            is_express: false,
            allowed_destination: 0,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            // R311y545 — MATCHING_QUERY (1), MEASURED against the real
            // libzenohc on the unstable oracle; upstream's default is
            // `ReplyKeyExpr::default()`, not ANY. This was 0, and Layer
            // C1cc cannot see it: the field exists only under
            // Z_FEATURE_UNSTABLE_API, which the installed header lacks.
            accept_replies: crate::get::ZC_REPLY_KEYEXPR_MATCHING_QUERY,
            priority: 5,
            timeout_ms: 0,
        }
    };
}

/// zenoh-c `z_querier_get_options_t`, mirrored field for field on both arms.
#[repr(C)]
pub struct z_querier_get_options_t {
    /// Query VALUE payload. CARRIED — consumed by [`z_querier_get`].
    pub payload: *mut z_moved_bytes_t,
    /// Value encoding for the query payload. R311y547 — READ, and carried in
    /// the Query value ext alongside the payload, the same as `z_get`'s.
    pub encoding: *mut crate::abi::z_moved_encoding_t,
    /// Querier source info — unstable-only. R311y563: READ and CONSUMED,
    /// stamped onto the outbound Query body's source_info ext.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub source_info: *const crate::source_info::z_source_info_t,
    /// Query attachment. CARRIED — consumed by [`z_querier_get`].
    pub attachment: *mut z_moved_bytes_t,
    /// Cancellation token — unstable-only, NEW at zenoh 1.10.0. R2949 —
    /// HONOURED and TAKEN on every path, as on [`crate::get::z_get_options_t`].
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub cancellation_token: *mut crate::cancellation::z_moved_cancellation_token_t,
}

/// R2949 — TAKE a querier-get's cancellation token, on the arm that has one.
///
/// # Safety
/// `options` must be a valid querier-get-options struct.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
unsafe fn querier_get_token(
    options: *mut z_querier_get_options_t,
) -> Option<crate::get::CancelToken> {
    // SAFETY: the caller's contract.
    unsafe { crate::cancellation::take_moved_cancellation_token((*options).cancellation_token) }
}

/// The no-unstable arm: the field does not exist.
///
/// # Safety
/// `options` is unused; the signature matches the sibling above.
#[cfg(feature = "zenoh-c-no-unstable-api")]
unsafe fn querier_get_token(
    _options: *mut z_querier_get_options_t,
) -> Option<crate::get::CancelToken> {
    None
}

/// Fill default per-get querier options (zenoh-c
/// `z_querier_get_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_querier_get_options_default(this_: *mut z_querier_get_options_t) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *this_ = z_querier_get_options_t {
            payload: std::ptr::null_mut(),
            encoding: std::ptr::null_mut(),
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            source_info: std::ptr::null_mut(),
            attachment: std::ptr::null_mut(),
            // Null, which is what upstream's own default writes: no token.
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            cancellation_token: std::ptr::null_mut(),
        }
    };
}

/// Behind a `z_owned_querier_t` handle: the keyexpr, the declared options, and
/// whatever matching listener the C side attached.
/// R311y563 — TAKE `z_querier_get_options_t::source_info`, on the arm that has
/// one.
///
/// A helper rather than an inline `#[cfg]` because the call sits inside a TUPLE
/// expression, where an attribute cannot go. Upstream gates the FIELD (it sits
/// behind `#if defined(Z_FEATURE_UNSTABLE_API)`), so on the no-unstable arm
/// there is nothing to take and `crate::source_info` is not compiled at all.
///
/// # Safety
/// `options` must be null or a valid querier-get-options struct.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
unsafe fn querier_get_source_info(
    options: *mut z_querier_get_options_t,
) -> Option<wz_session_core::sample::SourceInfo> {
    // SAFETY: the caller's contract.
    unsafe { crate::source_info::borrowed_source_info((*options).source_info) }
}

/// The no-unstable arm: the field does not exist, so the answer is always
/// `None`.
///
/// # Safety
/// `options` is unused; the signature matches the sibling above.
#[cfg(feature = "zenoh-c-no-unstable-api")]
unsafe fn querier_get_source_info(
    _options: *mut z_querier_get_options_t,
) -> Option<wz_session_core::sample::SourceInfo> {
    None
}

pub(crate) struct QuerierState {
    /// The session's engine, the registry's, held counted so that the querier can be used and
    /// dropped after the session handle has been let go of.
    pub(crate) engine: crate::session::EngineHold,
    /// The question this querier asks every face for the queryables of its key, held for its
    /// life and let go when it is dropped; `None` for a querier that asks its own session alone.
    interest: Option<wz_capi_port::FilterId>,
    /// R311y568 — the declared keyexpr AND the loaned view `z_querier_keyexpr`
    /// hands back, in one holder so the accessor and the wire cannot disagree.
    pub(crate) keyexpr: crate::keyexpr::DeclaredKeyexpr,
    /// The per-declaration options every `z_querier_get` starts from.
    base: QueryOptions,
    /// A background matching listener, held so it is undeclared when the
    /// querier is. `Mutex` because the C side may attach one after declaring,
    /// from a different thread than the one that declared.
    matching: Mutex<Option<MatchingHold>>,
    /// What the session copies a large value into its provider by, kept from the declaration
    /// because a get on the querier is made without the session handle; `None` for a session
    /// opened without a provider.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    promotion: Option<crate::shm::Promotion>,
}

impl Drop for QuerierState {
    fn drop(&mut self) {
        // The last querier asking on its key retracts the question on every face; one that still
        // has company sends nothing.
        if let Some(id) = self.interest.take() {
            self.engine.undeclare_write_filter(id);
        }
    }
}

/// What a querier declared with `base` counts: the queryables, only the complete ones when its
/// target is `ALL_COMPLETE`, as zenoh's querier asks for its matching
/// (`zenoh/src/api/querier.rs` @ `self.target == QueryTarget::AllComplete,`).
fn matching_plane(base: &QueryOptions) -> wz_capi_port::FilterPlane {
    wz_capi_port::FilterPlane::Queryables {
        complete_required: base.effective_target()
            == Some(wz_session_core::query_mode::QueryTarget::AllComplete),
    }
}

impl QuerierState {
    /// Where the querier's gets go: its peers, its own session, or both.
    pub(crate) fn destination(&self) -> wz_session_core::locality::Locality {
        self.base.allowed_destination
    }

    /// What the querier's matching counts: the queryables, only the complete ones when its
    /// target is `ALL_COMPLETE`.
    pub(crate) fn plane(&self) -> wz_capi_port::FilterPlane {
        matching_plane(&self.base)
    }

    /// Attach a matching listener, replacing (and so undeclaring) any previous.
    fn attach_matching(&self, hold: MatchingHold) {
        let mut slot = self.matching.lock().unwrap_or_else(|e| e.into_inner());
        *slot = Some(hold);
    }
}

impl QuerierHandle {
    /// What the querier's matching is asked of: the engine of its session, the queryables of its
    /// key, counted where it asks.
    pub(crate) fn match_subject(&self) -> crate::matching::MatchSubject<'_> {
        match self {
            Self::Registry(state) => crate::matching::MatchSubject {
                engine: state.engine.clone(),
                plane: state.plane(),
                key: state.keyexpr.literal(),
                locality: state.destination(),
                #[cfg(feature = "os-host")]
                filter: state.interest,
            },
            #[cfg(wz_tokio_node)]
            Self::Node(node) => crate::matching::MatchSubject {
                engine: node.node.as_engine(),
                plane: node.plane(),
                key: node.key(),
                locality: node.destination(),
            },
        }
    }

    /// Hold a background matching listener with the querier, retiring any previous one.
    fn attach_matching(&self, hold: MatchingHold) {
        match self {
            Self::Registry(state) => state.attach_matching(hold),
            #[cfg(wz_tokio_node)]
            Self::Node(node) => node.attach_matching(hold),
        }
    }
}

/// What the handle slot of a querier holds: a querier of the registry of faces, or, in a build
/// with `router-node`, one declared on a node.
pub(crate) enum QuerierHandle {
    /// A querier that fans its gets out through the faces of the registry.
    Registry(QuerierState),
    /// A querier that asks as the session of a node.
    #[cfg(wz_tokio_node)]
    Node(NodeQuerier),
}

/// A querier declared on a node: the key it asks on and the options every get on it starts from,
/// and the node it asks through, held counted so that the querier can be used and dropped after
/// the session handle has been let go of.
#[cfg(wz_tokio_node)]
pub(crate) struct NodeQuerier {
    node: Arc<wz_capi_core::drive::RouterState>,
    keyexpr: crate::keyexpr::DeclaredKeyexpr,
    base: QueryOptions,
    /// The id of the interest the querier declared on the node's data plane, which tells the
    /// querier's node the queryables beyond its router: what its matching reads.
    interest: u64,
    /// A background matching listener, retired with the querier.
    matching: Mutex<Option<MatchingHold>>,
    /// What the node's session copies a large value into its provider by, as on the registry.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    promotion: Option<crate::shm::Promotion>,
}

#[cfg(wz_tokio_node)]
impl NodeQuerier {
    /// The key the querier asks on.
    pub(crate) fn key(&self) -> &str {
        self.keyexpr.literal()
    }

    /// Where the querier's gets go: its peers, its own session, or both.
    pub(crate) fn destination(&self) -> wz_session_core::locality::Locality {
        self.base.allowed_destination
    }

    /// What the querier's matching counts: the queryables, only the complete ones when its
    /// target is `ALL_COMPLETE`, as zenoh's querier asks for its matching.
    pub(crate) fn plane(&self) -> wz_capi_port::FilterPlane {
        matching_plane(&self.base)
    }

    /// Record a background matching listener, retiring any previous one.
    fn attach_matching(&self, hold: MatchingHold) {
        let mut slot = self.matching.lock().unwrap_or_else(|e| e.into_inner());
        *slot = Some(hold);
    }
}

#[cfg(wz_tokio_node)]
impl Drop for NodeQuerier {
    fn drop(&mut self) {
        self.node
            .forwarder()
            .undeclare_local_interest(self.interest, true);
    }
}

impl QuerierHandle {
    /// The key the querier asks on, as the cached view `z_querier_keyexpr` answers.
    fn loaned_keyexpr(&self) -> *const crate::abi::z_loaned_keyexpr_t {
        match self {
            Self::Registry(state) => state.keyexpr.as_loaned(),
            #[cfg(wz_tokio_node)]
            Self::Node(node) => node.keyexpr.as_loaned(),
        }
    }
}

/// Read the handle behind a loaned querier.
///
/// # Safety
/// `this_` must be null or a valid loaned querier whose handle is live.
pub(crate) unsafe fn querier_handle<'a>(
    this_: *const z_loaned_querier_t,
) -> Option<&'a QuerierHandle> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: a live `Box<QuerierHandle>` this crate leaked.
    Some(unsafe { &*(handle as *const QuerierHandle) })
}

/// Declare a querier (zenoh-c `z_declare_querier`).
///
/// # Safety
/// `session` must be a valid loaned session; `querier` must be valid and
/// writable; `key_expr` must be a valid loaned keyexpr; `options` must be null
/// or valid.
#[no_mangle]
pub unsafe extern "C" fn z_declare_querier(
    session: *const z_loaned_session_t,
    querier: *mut z_owned_querier_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut z_querier_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated; a querier that states nothing beyond its options.
    unsafe {
        declare_querier_stated(
            session,
            querier,
            key_expr,
            options,
            Ok(QueryStatement::default()),
        )
    }
}

/// The body of [`z_declare_querier`], for a querier that may state more than the options do.
/// `stated` is what the declaration stated or the code its refusal answers; a refused declaration
/// leaves the querier in its gravestone state and declares nothing. Every get on the querier
/// starts from what it stated.
///
/// # Safety
/// As [`z_declare_querier`].
pub(crate) unsafe fn declare_querier_stated(
    session: *const z_loaned_session_t,
    querier: *mut z_owned_querier_t,
    key_expr: *const z_loaned_keyexpr_t,
    options: *mut z_querier_options_t,
    stated: Result<QueryStatement, ZResult>,
) -> ZResult {
    guarded(|| {
        if querier.is_null() {
            return Z_ENULL;
        }
        // The gravestone contract, before any fallible work.
        // SAFETY: the caller's contract.
        unsafe { *querier = z_owned_querier_t::null_value() };
        let stated = match stated {
            Ok(stated) => stated,
            Err(refusal) => return refusal,
        };

        // SAFETY: the caller's contract for both handles.
        let (Some(held), Some(ke)) = (unsafe { session_handle(session) }, unsafe {
            keyexpr_str(key_expr)
        }) else {
            return Z_ENULL;
        };
        let ke = ke.to_owned();
        if wz_session_core::keyexpr_canon::check_outbound_keyexpr_pico_safe(&ke).is_err() {
            return Z_EINVAL;
        }

        let base = if options.is_null() {
            QueryOptions::default()
        } else {
            // SAFETY: the caller's contract.
            querier_base(unsafe { &*options })
        };
        // A querier that states no timeout asks with the session's, as upstream's
        // (`zenoh-c/src/querier.rs` @ `if options.timeout_ms != 0 {`).
        let base = crate::get::with_session_timeout(base, held.queries_default_timeout_ms());

        // A node asks as its own face: the querier keeps the node and the options its gets start
        // from.
        #[cfg(wz_tokio_node)]
        if let crate::session::SessionHandle::Node(node) = held {
            // The node asks by its own tables and reads neither a set of links nor a node to
            // address: it does not carry the call, and declares nothing.
            if stated != QueryStatement::default() {
                return Z_EUNAVAILABLE;
            }
            // The node holds the declarations of every face it serves, and its router tells a
            // peer below it a declaration only for an interest it holds: so a querier asks for
            // the queryables of its key, as the Rust API's node does.
            let interest = crate::matching::next_interest_id();
            node.forwarder().declare_local_interest(interest, &ke, true);
            let declared = QuerierHandle::Node(NodeQuerier {
                node: Arc::clone(node),
                keyexpr: crate::keyexpr::DeclaredKeyexpr::new(ke),
                base,
                interest,
                matching: Mutex::new(None),
                #[cfg(all(
                    feature = "zenoh-c-shared-memory",
                    not(feature = "zenoh-c-no-unstable-api")
                ))]
                promotion: crate::shm::Promotion::of(held),
            });
            // SAFETY: the caller's contract; the slot was gravestoned above.
            unsafe { hand_out(querier, declared) };
            return Z_OK;
        }
        // Every other querier asks through the session's engine, which it holds counted so that
        // it can be used and dropped after the session handle has been let go of.
        let engine = held.engine();
        // A closed session declares no querier, whatever it asks, as zenoh's refuses one
        // (`zenoh/src/api/session.rs` @ `fn declare_querier_inner`).
        if engine.is_closed() {
            return Z_EGENERIC;
        }
        let base = stated.apply(base);
        // A querier that asks the peers asks them for the queryables of its key, once for the
        // future and for what stands now, and holds the question for its life, as zenoh's
        // declaration sends its Interest (same function); one that asks its own session alone
        // asks nobody.
        let interest = if base.allowed_destination.allows_remote() {
            let asked = engine.declare_write_filter(
                matching_plane(&base),
                &ke,
                &wz_capi_port::WireKey::literal(),
                Some(wz_session_core::declare_form::InterestAsk {
                    mapping_id: 0,
                    suffix: Some(ke.as_str()),
                    aggregate: false,
                }),
                base.allowed_destination,
                None,
            );
            match asked {
                Ok(declared) => Some(declared.id),
                // No entity id left to ask by: a querier that cannot ask could never be told what
                // matches it.
                Err(_) => return Z_EGENERIC,
            }
        } else {
            None
        };
        let declared = QuerierHandle::Registry(QuerierState {
            engine,
            interest,
            keyexpr: crate::keyexpr::DeclaredKeyexpr::new(ke),
            base,
            matching: Mutex::new(None),
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            promotion: crate::shm::Promotion::of(held),
        });
        // SAFETY: the caller's contract; the slot was gravestoned above.
        unsafe { hand_out(querier, declared) };
        Z_OK
    })
}

/// Hand `declared` out through `querier`, boxed, with its key bound where the box keeps it.
///
/// # Safety
/// `querier` must be valid and writable.
unsafe fn hand_out(querier: *mut z_owned_querier_t, declared: QuerierHandle) {
    let mut boxed = Box::new(declared);
    // Bind AFTER boxing — the state is at its final address only here.
    match &mut *boxed {
        QuerierHandle::Registry(state) => state.keyexpr.bind(),
        #[cfg(wz_tokio_node)]
        QuerierHandle::Node(node) => node.keyexpr.bind(),
    }
    let handle = Box::into_raw(boxed) as Handle;
    // SAFETY: the caller's contract.
    unsafe { *querier = z_owned_querier_t::from_handle(handle) };
}

/// Fold a `z_querier_options_t` into the query bundle every `z_querier_get`
/// on the handle starts from.
///
/// R2947 — lifted out of `z_declare_querier` so the fold is testable without a
/// session; the body is unchanged apart from the locality it now also folds.
fn querier_base(o: &z_querier_options_t) -> QueryOptions {
    let mut base = QueryOptions::default();
    {
        // SATURATE rather than wrap — a wrapped huge timeout becomes a tiny
        // one and expires every get immediately.
        base = base.with_timeout_ms(o.timeout_ms.min(u32::MAX as u64) as u32);
        if let Some(target) = crate::get::query_target_of(o.target) {
            base = base.with_target(target);
        }
        if let Some(mode) = crate::get::consolidation_of(o.consolidation.mode) {
            base = base.with_consolidation(mode);
        }
        // R311y551 — the request-side QoS trio, previously accepted and
        // ignored here exactly as on `z_get`. Declared ONCE on the querier
        // and inherited by every `z_querier_get`, which is upstream's shape:
        // `z_querier_get_options_t` carries no QoS fields at all, so the
        // per-get call has nothing to override them with.
        base = base
            .with_priority(crate::publisher::priority_from_c(o.priority))
            .with_congestion_control(crate::publisher::congestion_from_c(o.congestion_control))
            .with_express(o.is_express)
            // R2947 — and the destination locality, declared once here as
            // upstream's `z_declare_querier` does
            // (`zenoh-c/src/querier.rs` @ `.allowed_destination(options.allowed_destination.into())`).
            // Every `z_querier_get` then reaches `issue_get`, whose
            // local/remote split already honours it for `z_get`.
            .with_allowed_destination(crate::put::locality_from_c(o.allowed_destination));
    }
    base
}

/// Borrow a querier (zenoh-c `z_querier_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned querier.
#[no_mangle]
pub unsafe extern "C" fn z_querier_loan(
    this_: *const z_owned_querier_t,
) -> *const z_loaned_querier_t {
    this_ as *const z_loaned_querier_t
}

/// Mutably borrow a querier (zenoh-c `z_querier_loan_mut`).
///
/// A CAST, like its immutable twin.
///
/// # Safety
/// `this_` must be null or a valid owned querier.
#[no_mangle]
pub unsafe extern "C" fn z_querier_loan_mut(
    this_: *mut z_owned_querier_t,
) -> *mut z_loaned_querier_t {
    this_ as *mut z_loaned_querier_t
}

/// This querier's GLOBAL ENTITY ID (zenoh-c `z_querier_id`).
///
/// R311y568. UNSTABLE-gated — see [`crate::sub::z_subscriber_id`].
///
/// # Safety
/// `querier` must be null or a valid loaned querier.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn z_querier_id(
    querier: *const z_loaned_querier_t,
) -> crate::entity::z_entity_global_id_t {
    guard_val(crate::entity::z_entity_global_id_t::empty(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { querier_handle(querier) } {
            Some(QuerierHandle::Registry(state)) => {
                crate::entity::z_entity_global_id_t::for_entity_of(
                    state.engine.zid(),
                    querier as *const std::ffi::c_void,
                )
            }
            #[cfg(wz_tokio_node)]
            Some(QuerierHandle::Node(node)) => crate::entity::z_entity_global_id_t::for_entity_of(
                crate::zid::z_id_t::from_wire(node.node.zid()).id,
                querier as *const std::ffi::c_void,
            ),
            None => crate::entity::z_entity_global_id_t::empty(),
        }
    })
}

/// The keyexpr a querier was declared under (zenoh-c `z_querier_keyexpr`).
///
/// R311y568. Reads the querier's OWN `KeyexprState` — the same one
/// `z_querier_get` publishes against — rather than a second copy, so the
/// accessor and the wire cannot disagree about what was declared.
///
/// # Safety
/// `querier` must be null or a valid loaned querier.
#[no_mangle]
pub unsafe extern "C" fn z_querier_keyexpr(
    querier: *const z_loaned_querier_t,
) -> *const crate::abi::z_loaned_keyexpr_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { querier_handle(querier) } {
            Some(held) => held.loaned_keyexpr(),
            None => std::ptr::null(),
        }
    })
}

/// Issue one get through a querier (zenoh-c `z_querier_get`). Consumes the moved
/// closure on every path.
///
/// # Safety
/// `querier` must be null or a valid loaned querier; `parameters` must be null
/// or NUL-terminated; `callback` must be a valid moved reply closure; `options`
/// must be null or valid.
#[no_mangle]
pub unsafe extern "C" fn z_querier_get(
    querier: *const z_loaned_querier_t,
    parameters: *const c_char,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_querier_get_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    unsafe {
        querier_get_with_selector(
            querier,
            crate::get::nul_terminated(parameters),
            callback,
            options,
        )
    }
}

/// R311y568 — [`z_querier_get`] with an explicit selector LENGTH (zenoh-c
/// `z_querier_get_with_parameters_substr`).
///
/// The querier twin of [`crate::get::z_get_with_parameters_substr`]; see there
/// for why the counted form is the general one.
///
/// # Safety
/// As [`z_querier_get`], except that `parameters` must be null or point at
/// `parameters_len` readable bytes rather than being NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn z_querier_get_with_parameters_substr(
    querier: *const z_loaned_querier_t,
    parameters: *const c_char,
    parameters_len: usize,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_querier_get_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    unsafe {
        querier_get_with_selector(
            querier,
            crate::get::counted_bytes(parameters, parameters_len),
            callback,
            options,
        )
    }
}

/// The body BOTH `z_querier_get` spellings share — one core, for the
/// consume-on-every-path reason [`crate::get`]'s records.
///
/// # Safety
/// As [`z_querier_get`], with `params` already read out of whichever selector
/// form the caller used.
unsafe fn querier_get_with_selector(
    querier: *const z_loaned_querier_t,
    params: Option<Vec<u8>>,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_querier_get_options_t,
) -> ZResult {
    guarded(|| {
        if callback.is_null() {
            return Z_ENULL;
        }
        // Adopt the closure FIRST (consume-on-all-paths): the C `drop(context)`
        // is the completion signal, so an early return correctly reports "this
        // get is over".
        // SAFETY: the caller's contract.
        let closure = unsafe { adopt_reply_closure(callback) };

        // The per-get moved payload / attachment are consumed on every path
        // too, matching upstream's unconditional ownership transfer.
        let ((payload, value), attachment, encoding, source_info, token) = if options.is_null() {
            ((None, None), None, None, None, None)
        } else {
            // SAFETY: the caller's contract.
            unsafe {
                (
                    crate::bytes::take_query_value((*options).payload),
                    crate::bytes::take_payload((*options).attachment),
                    crate::encoding::take_moved_encoding((*options).encoding),
                    querier_get_source_info(options),
                    querier_get_token(options),
                )
            }
        };

        // SAFETY: the caller's contract.
        let Some(held) = (unsafe { querier_handle(querier) }) else {
            return Z_ENULL;
        };
        // The querier's handle is the owner its gets are asked for, which its undeclaration ends
        // them by ([`undeclare`]).
        let callback = crate::get::reply_callback(closure).asked_for(owner_of(held));
        let base = match held {
            QuerierHandle::Registry(state) => &state.base,
            #[cfg(wz_tokio_node)]
            QuerierHandle::Node(node) => &node.base,
        };
        let mut opts = base.clone();
        if let Some(payload) = payload {
            opts = opts.with_payload(payload);
        }
        if let Some(encoding) = encoding {
            opts = opts.with_encoding(encoding);
        }
        if let Some(attachment) = attachment {
            opts = opts.with_attachment(attachment);
        }
        if let Some(info) = source_info {
            opts = opts.with_source_info(info);
        }
        // A build without `router-node` holds the registry alone, and the match has the one arm.
        #[cfg_attr(not(wz_tokio_node), allow(clippy::infallible_destructuring_match))]
        let state = match held {
            QuerierHandle::Registry(state) => state,
            #[cfg(wz_tokio_node)]
            QuerierHandle::Node(node) => {
                #[cfg(all(
                    feature = "zenoh-c-shared-memory",
                    not(feature = "zenoh-c-no-unstable-api")
                ))]
                let (opts, value) = promoted_value(node.promotion.as_ref(), opts, value);
                return issue_get(
                    &*node.node,
                    node.keyexpr.literal().to_owned(),
                    params,
                    opts,
                    value,
                    callback,
                    token,
                );
            }
        };
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        let (opts, value) = promoted_value(state.promotion.as_ref(), opts, value);
        issue_get(
            state.engine.as_ref(),
            state.keyexpr.literal().to_owned(),
            params,
            opts,
            value,
            callback,
            token,
        )
    })
}

/// The options and the value buffer of a get on a querier once the querier's session has
/// decided whether to copy the value into its provider, as a get made on the session itself is
/// (`crate::get::with_promoted_value`).
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
fn promoted_value(
    promotion: Option<&crate::shm::Promotion>,
    opts: QueryOptions,
    value: crate::bytes::ValueChunk,
) -> (QueryOptions, crate::bytes::ValueChunk) {
    crate::get::with_promoted_value(opts, value, |bytes| {
        promotion?.promote_bytes(
            wz_open_plan::session_defaults::PromotedMessage::Query,
            bytes,
        )
    })
}

/// Declare a background matching listener on a querier (zenoh-c
/// `z_querier_declare_background_matching_listener`). Consumes the moved closure
/// on every path.
///
/// The querier's listener watches for remote QUERYABLES, which is the one thing
/// that differs from the publisher's — everything below it (the cross-face OR,
/// the serialised delivery) is the shared registry path.
///
/// # Safety
/// `querier` must be null or a valid loaned querier; `callback` must be a valid
/// moved closure.
#[no_mangle]
pub unsafe extern "C" fn z_querier_declare_background_matching_listener(
    querier: *const z_loaned_querier_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    guarded(|| {
        if callback.is_null() {
            return Z_ENULL;
        }
        // Consume the moved closure FIRST (consume-on-all-paths).
        // SAFETY: the caller's contract.
        let owned = unsafe { &mut (*callback)._this };
        let cclosure = CMatchClosure::new(owned.context, owned.call, owned.drop);
        *owned = z_owned_closure_matching_status_t::null_value();

        // SAFETY: the caller's contract.
        let Some(held) = (unsafe { querier_handle(querier) }) else {
            return Z_ENULL;
        };
        let closure = Arc::new(cclosure);
        let sink: Arc<dyn Fn(bool) + Send + Sync> = Arc::new(move |matching: bool| {
            let Some(call) = closure.callback() else {
                return;
            };
            let status = z_matching_status_t { matching };
            let ctx = closure.context();
            // SAFETY: `call` is the C callback and `status` outlives it. An
            // unwind out of the callback across `extern "C"` is UB, so it is
            // caught — the drive loop survives a misbehaving callback.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                call(&status, ctx);
            }));
        });
        let Ok(hold) = MatchingHold::listen(held.match_subject(), sink) else {
            return Z_EGENERIC;
        };
        held.attach_matching(hold);
        Z_OK
    })
}

/// `true` iff the owned querier holds a live handle (zenoh-c
/// `z_internal_querier_check`).
///
/// # Safety
/// `this_` must be null or a valid owned querier.
#[no_mangle]
pub unsafe extern "C" fn z_internal_querier_check(this_: *const z_owned_querier_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned querier (zenoh-c `z_internal_querier_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned querier.
#[no_mangle]
pub unsafe extern "C" fn z_internal_querier_null(this_: *mut z_owned_querier_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_querier_t::null_value() };
    }
}

/// The owner a querier's gets are asked for: its handle, which stays where it is from its
/// declaration to its undeclaration.
fn owner_of(held: &QuerierHandle) -> wz_capi_port::GetsOwner {
    wz_capi_port::GetsOwner::of_place(held)
}

/// End every get the querier asked that is still pending, as upstream's undeclaration removes
/// its querier's pending queries, their callbacks with them
/// (`zenoh/src/api/session.rs` @ `// Remove all pending queries from this querier.`). Returns
/// once no call of them runs and their closures were let go of, unless it is made from inside a
/// callback of the session, which ends them as it ends
/// ([`SessionApi::cancel_gets_of`]).
fn undeclare(held: &QuerierHandle) {
    let owner = owner_of(held);
    match held {
        QuerierHandle::Registry(state) => SessionApi::cancel_gets_of(&*state.engine, owner, true),
        #[cfg(wz_tokio_node)]
        QuerierHandle::Node(node) => SessionApi::cancel_gets_of(&*node.node, owner, true),
    }
}

/// Undeclare a querier (zenoh-c `z_undeclare_querier`) — which also releases
/// any matching listener it carries.
///
/// # Safety
/// `this_` must be null or a valid moved querier.
#[no_mangle]
pub unsafe extern "C" fn z_undeclare_querier(this_: *mut z_moved_querier_t) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_OK;
        }
        // SAFETY: the caller's contract.
        let handle = unsafe { (*this_)._this.handle };
        if !handle.is_null() {
            // SAFETY: a live `Box<QuerierHandle>` this crate leaked; dropping it
            // drops the `MatchingHold`, which undeclares the listener.
            let held = unsafe { Box::from_raw(handle as *mut QuerierHandle) };
            undeclare(&held);
            drop(held);
            unsafe { (*this_)._this = z_owned_querier_t::null_value() };
        }
        Z_OK
    })
}

/// Drop a querier (zenoh-c `z_querier_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved querier.
#[no_mangle]
pub unsafe extern "C" fn z_querier_drop(this_: *mut z_moved_querier_t) {
    // SAFETY: delegated — the slot is nulled, so a double drop is a no-op.
    let _ = unsafe { z_undeclare_querier(this_) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R2947 — the querier's declared `allowed_destination` reaches the bundle
    /// every `z_querier_get` starts from. Before R2947 it was accepted and
    /// ignored, so every non-default value here resolved to `Any`.
    #[test]
    fn a_querier_carries_its_declared_allowed_destination() {
        use wz_session_core::locality::Locality;
        for (c_value, expected) in [
            (crate::publisher::ZC_LOCALITY_ANY, Locality::Any),
            (
                crate::publisher::ZC_LOCALITY_SESSION_LOCAL,
                Locality::SessionLocal,
            ),
            (crate::publisher::ZC_LOCALITY_REMOTE, Locality::Remote),
        ] {
            let mut o = z_querier_options_t {
                target: 0,
                consolidation: z_query_consolidation_t { mode: 0 },
                congestion_control: 0,
                is_express: false,
                allowed_destination: 0,
                #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
                accept_replies: 0,
                priority: 0,
                timeout_ms: 0,
            };
            // SAFETY: a live local.
            unsafe { z_querier_options_default(&mut o) };
            o.allowed_destination = c_value;
            assert_eq!(
                querier_base(&o).allowed_destination,
                expected,
                "z_querier_options_t.allowed_destination = {c_value}",
            );
        }
    }

    /// The two options structs default to what upstream's do, and both timeouts
    /// start at 0 meaning "resolve the default".
    #[test]
    fn the_querier_options_defaults_match_upstreams() {
        let mut opts = z_querier_options_t {
            target: 99,
            consolidation: z_query_consolidation_t { mode: 99 },
            congestion_control: 99,
            is_express: true,
            allowed_destination: 99,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            accept_replies: 99,
            priority: 99,
            timeout_ms: 99,
        };
        // SAFETY: live locals.
        unsafe { z_querier_options_default(&mut opts) };
        assert_eq!(opts.target, crate::get::Z_QUERY_TARGET_BEST_MATCHING);
        assert_eq!(
            opts.consolidation.mode,
            crate::get::Z_CONSOLIDATION_MODE_AUTO
        );
        assert_eq!(opts.timeout_ms, 0);

        let mut get_opts = z_querier_get_options_t {
            payload: 1 as *mut z_moved_bytes_t,
            encoding: 1 as *mut crate::abi::z_moved_encoding_t,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            source_info: 1 as *const crate::source_info::z_source_info_t,
            attachment: 1 as *mut z_moved_bytes_t,
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            cancellation_token: 1 as *mut crate::cancellation::z_moved_cancellation_token_t,
        };
        // SAFETY: live locals.
        unsafe { z_querier_get_options_default(&mut get_opts) };
        assert!(get_opts.payload.is_null());
        assert!(get_opts.attachment.is_null());
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        assert!(get_opts.cancellation_token.is_null());
    }

    /// Every export answers a NULL without dereferencing it.
    #[test]
    fn the_querier_exports_answer_null_without_dereferencing_it() {
        // SAFETY: passing NULL is exactly what these guards exist for.
        unsafe {
            assert!(!z_internal_querier_check(std::ptr::null()));
            assert_eq!(
                z_querier_get(
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut()
                ),
                Z_ENULL
            );
            assert_eq!(
                z_querier_declare_background_matching_listener(
                    std::ptr::null(),
                    std::ptr::null_mut()
                ),
                Z_ENULL
            );
            assert_eq!(z_undeclare_querier(std::ptr::null_mut()), Z_OK);
            z_querier_drop(std::ptr::null_mut());
        }
    }
}

/// A querier of the registry asks through the session's engine.
// The tests open a peer that listens, which a build does with `peer`.
#[cfg(all(test, feature = "peer"))]
mod engine_tests {
    use std::ffi::CString;

    use super::*;
    use crate::abi::{z_moved_querier_t, z_owned_session_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::publisher::zc_locality_t;
    use crate::session::quiet_peer::{close, open};
    use crate::session::z_session_loan;

    const KEY: &str = "wz/querier/engine";

    /// Declare a querier on [`KEY`] that asks `destination`, answering the code.
    unsafe fn declare(
        session: &z_owned_session_t,
        querier: &mut z_owned_querier_t,
        destination: zc_locality_t,
    ) -> ZResult {
        let key = CString::new(KEY).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut options: z_querier_options_t = std::mem::zeroed();
        z_querier_options_default(&mut options);
        options.allowed_destination = destination;
        z_declare_querier(
            z_session_loan(session),
            querier,
            z_view_keyexpr_loan(&view),
            &mut options,
        )
    }

    unsafe fn undeclare(querier: &mut z_owned_querier_t) {
        assert_eq!(
            z_undeclare_querier((querier as *mut z_owned_querier_t).cast::<z_moved_querier_t>()),
            Z_OK
        );
    }

    /// The querier holds the session's own engine, and its id names the engine's zid.
    #[test]
    fn a_querier_holds_its_sessions_engine() {
        // SAFETY: a session and a querier this test declares, loaned for each call.
        unsafe {
            let session = open();
            let held = session_handle(z_session_loan(&session)).expect("an open session");
            let mut querier: z_owned_querier_t = std::mem::zeroed();
            assert_eq!(
                declare(&session, &mut querier, crate::publisher::ZC_LOCALITY_ANY),
                Z_OK
            );
            match querier_handle(z_querier_loan(&querier)).expect("a declared querier") {
                QuerierHandle::Registry(state) => {
                    assert!(
                        std::ptr::eq::<crate::session::Engine>(&*state.engine, &*held.engine()),
                        "the querier holds the session's engine"
                    );
                    assert_eq!(
                        state.plane(),
                        wz_capi_port::FilterPlane::Queryables {
                            complete_required: false
                        },
                        "a querier of the default target counts every queryable"
                    );
                }
                #[cfg(wz_tokio_node)]
                QuerierHandle::Node(_) => unreachable!("a peer's session is the registry"),
            }
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            assert_eq!(z_querier_id(z_querier_loan(&querier)).zid.id, held.zid());
            undeclare(&mut querier);
            close(session);
        }
    }

    /// A querier that asks the peers holds a question of them for the queryables of its key, and
    /// lets it go when it is undeclared; one that asks its own session alone asks nobody.
    #[test]
    fn a_querier_to_the_peers_asks_them_for_its_life() {
        // SAFETY: a session and queriers this test declares, loaned for each call.
        unsafe {
            let session = open();
            let engine = session_handle(z_session_loan(&session))
                .expect("an open session")
                .engine();
            for (destination, asks) in [
                (crate::publisher::ZC_LOCALITY_ANY, true),
                (crate::publisher::ZC_LOCALITY_REMOTE, true),
                (crate::publisher::ZC_LOCALITY_SESSION_LOCAL, false),
            ] {
                let mut querier: z_owned_querier_t = std::mem::zeroed();
                assert_eq!(declare(&session, &mut querier, destination), Z_OK);
                let interest =
                    match querier_handle(z_querier_loan(&querier)).expect("a declared querier") {
                        QuerierHandle::Registry(state) => state.interest,
                        #[cfg(wz_tokio_node)]
                        QuerierHandle::Node(_) => unreachable!("a peer's session is the registry"),
                    };
                assert_eq!(interest.is_some(), asks, "destination {destination}");
                if let Some(id) = interest {
                    assert!(engine.filter_key_loan(id).is_some(), "held while it stands");
                }
                undeclare(&mut querier);
                if let Some(id) = interest {
                    assert!(
                        engine.filter_key_loan(id).is_none(),
                        "the question went with the querier"
                    );
                }
            }
            close(session);
        }
    }

    /// A closed session refuses a querier whatever it asks, and the slot stays the gravestone.
    #[test]
    fn a_closed_session_declares_no_querier() {
        for destination in [
            crate::publisher::ZC_LOCALITY_ANY,
            crate::publisher::ZC_LOCALITY_REMOTE,
            crate::publisher::ZC_LOCALITY_SESSION_LOCAL,
        ] {
            // SAFETY: a session this test opens and closes, loaned for each call.
            unsafe {
                let mut session = open();
                assert_eq!(
                    crate::session::z_close(
                        crate::session::z_session_loan_mut(&mut session),
                        std::ptr::null_mut()
                    ),
                    Z_OK
                );
                let mut querier: z_owned_querier_t = std::mem::zeroed();
                assert_eq!(
                    declare(&session, &mut querier, destination),
                    Z_EGENERIC,
                    "destination {destination}"
                );
                assert!(
                    !z_internal_querier_check(&querier),
                    "destination {destination}"
                );
                close(session);
            }
        }
    }

    /// A querier's matching status counts the queryables where it asks: a queryable of its own
    /// session matches a querier that asks both or the session alone, and not one that asks the
    /// peers alone. The cooperative engine counts the session's own queryables under
    /// `local-queryable`.
    #[cfg(all(
        feature = "queryable",
        any(feature = "engine-tokio", feature = "local-queryable")
    ))]
    #[test]
    fn a_querier_is_matched_only_where_it_asks() {
        matched_only_where_it_asks("peer");
    }

    /// The same of a node's querier.
    #[cfg(wz_tokio_node)]
    #[test]
    fn a_node_querier_is_matched_only_where_it_asks() {
        matched_only_where_it_asks("router");
    }

    // The session declares the queryable itself, through the port's order a build without
    // `queryable` does not have.
    #[cfg(all(
        feature = "queryable",
        any(feature = "engine-tokio", feature = "local-queryable")
    ))]
    fn matched_only_where_it_asks(mode: &str) {
        use crate::matching::{z_matching_status_t, z_querier_get_matching_status};
        use crate::session::quiet_peer::open_as;
        use wz_capi_port::{EntityOrder, QueryableSink, WireKey};
        use wz_session_core::link_restriction::LinkRestriction;
        use wz_session_core::locality::Locality;

        // SAFETY: a session, a queryable and queriers this test declares, loaned for each call.
        unsafe {
            let session = open_as(mode);
            let engine = session_handle(z_session_loan(&session))
                .expect("an open session")
                .engine();
            let row = engine
                .declare_entity_on_link_set(
                    KEY,
                    WireKey::literal(),
                    LinkRestriction::Any,
                    None,
                    EntityOrder::Queryable {
                        complete: true,
                        history: false,
                        allowed_origin: Locality::Any,
                        sink: QueryableSink::shared(|_, _, _queryable| {}),
                    },
                )
                .expect("an open session with ids left declares")
                .id;
            for (destination, matched) in [
                (crate::publisher::ZC_LOCALITY_ANY, true),
                (crate::publisher::ZC_LOCALITY_SESSION_LOCAL, true),
                (crate::publisher::ZC_LOCALITY_REMOTE, false),
            ] {
                let mut querier: z_owned_querier_t = std::mem::zeroed();
                assert_eq!(declare(&session, &mut querier, destination), Z_OK);
                let mut status = z_matching_status_t { matching: !matched };
                assert_eq!(
                    z_querier_get_matching_status(z_querier_loan(&querier), &mut status),
                    Z_OK
                );
                assert_eq!(
                    status.matching, matched,
                    "{mode}: destination {destination}"
                );
                undeclare(&mut querier);
            }
            engine.undeclare_entity(row);
            close(session);
        }
    }
}
