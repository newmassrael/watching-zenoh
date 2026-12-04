// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The liveliness plane: tokens, and subscriptions on them.
//!
//! ## Nothing below the ABI is new
//!
//! A token and a liveliness subscription are declared through the port
//! ([`SessionEngine::declare_entity_on_link_set`]), as every preset declares them: the
//! session's engine, the registry of faces or a node, keeps the SSOT and replays both onto
//! every face as it comes up. This module is the zenoh-c
//! SPELLING of that plane: different type footprints, different options structs,
//! one implementation.
//!
//! The replay is what makes upstream's `z_liveliness.c` work at all: it declares
//! a token and then sleeps, so on a listening session the declaration is recorded
//! before any peer exists and every future face announces it.
//!
//! ## Dropping a token RETRACTS it
//!
//! The retraction lives in `TokenState`'s `Drop`, so the explicit
//! `z_liveliness_undeclare_token` and the implicit `z_drop(z_move(token))` take
//! the identical path and cannot drift. That is upstream's contract and
//! `z_liveliness.c` depends on it — its explicit undeclare sits after an infinite
//! loop and never runs, so a drop that merely freed memory would leave every
//! subscriber believing the token is still alive.
//!
//! ## A liveliness event arrives as an ORDINARY sample
//!
//! The callback is a `z_owned_closure_sample_t`, exactly as for a data
//! subscription: a token appearing is a PUT with an EMPTY payload and one going
//! away is a DELETE. Upstream's `z_sub_liveliness.c` switches on `z_sample_kind`
//! to print "Alive"/"Dropped", which is the whole of the mapping.

use std::sync::Arc;

use wz_capi_core::faces::WireKey;
use wz_capi_port::{EntityOrder, EntityRow, LivelinessSink, Refusal, SessionEngine};
use wz_runtime_tokio::declare::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::link_restriction::LinkRestriction;

use crate::abi::{
    z_loaned_keyexpr_t, z_loaned_liveliness_token_t, z_loaned_session_t, z_moved_closure_sample_t,
    z_moved_liveliness_token_t, z_owned_closure_sample_t, z_owned_liveliness_token_t,
    z_owned_subscriber_t, z_sample_kind_t, Handle, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};
use crate::ffi::{guard_val, guarded};
use crate::keyexpr::keyexpr_str;
use crate::result::{ZResult, Z_EINVAL, Z_ENULL, Z_EUNAVAILABLE, Z_OK};
use crate::sample::SampleMarshal;
use crate::sub::{state_handle, CClosure, SubscriberHolder};

/// zenoh-c `z_liveliness_token_options_t` (`zenoh_commons.h:859-861`) — a single
/// `uint8_t _dummy`, i.e. no options yet. Reproduced rather than skipped because
/// `z_liveliness_token_options_default` writes through a pointer to it and the C
/// side stack-allocates one.
#[repr(C)]
pub struct z_liveliness_token_options_t {
    /// Upstream's placeholder field. Never read.
    pub _dummy: u8,
}

/// zenoh-c `z_liveliness_subscriber_options_t` (`zenoh_commons.h:850-855`) — one
/// `bool history`: replay the state of tokens that were declared BEFORE this
/// subscription.
#[repr(C)]
pub struct z_liveliness_subscriber_options_t {
    /// Deliver the current state of already-declared tokens on subscribe.
    pub history: bool,
}

const _: () = {
    assert!(std::mem::size_of::<z_liveliness_token_options_t>() == 1);
    assert!(std::mem::size_of::<z_liveliness_subscriber_options_t>() == 1);
};

/// Behind a `z_owned_liveliness_token_t` handle: the token's row in the session's engine, the
/// registry's or a node's. It holds the engine counted, so that the token can be retracted after
/// the session handle has been let go of.
///
/// `Drop` RETRACTS — see the module note.
struct TokenState {
    engine: Arc<dyn SessionEngine>,
    row: EntityRow,
}

impl Drop for TokenState {
    fn drop(&mut self) {
        self.engine.undeclare_entity(self.row);
    }
}

/// The zenoh-c sample kind a liveliness transition maps onto.
fn liveliness_kind_of(kind: LivelinessSampleKind) -> z_sample_kind_t {
    match kind {
        LivelinessSampleKind::Put => Z_SAMPLE_KIND_PUT,
        LivelinessSampleKind::Delete => Z_SAMPLE_KIND_DELETE,
    }
}

/// Build the wz-side liveliness callback from a shared C closure: called through a shared
/// borrow, as the port's sink is ([`LivelinessSink::shared`]).
///
/// A liveliness sample carries no payload, so the marshal is built with an empty
/// one and no attachment; the KIND is the entire signal.
pub(crate) fn make_liveliness_callback(
    closure: Arc<CClosure>,
) -> impl for<'a> Fn(LivelinessSample<'a>) + Send + Sync + 'static {
    move |sample: LivelinessSample<'_>| {
        let Some(call) = closure.callback() else {
            return;
        };
        // A liveliness sample is a token TRANSITION rather than a published
        // value: no attachment, no timestamp, no `(zid, eid, sn)`, no encoding
        // and no QoS ext — upstream's carries none of them either. The default
        // meta says exactly that, and says it once, so a field added to
        // [`SampleMeta`](crate::sample::SampleMeta) does not need a decision
        // here to keep compiling.
        let mut marshal = SampleMarshal::new(
            sample.keyexpr.to_owned(),
            Vec::new(),
            liveliness_kind_of(sample.kind),
            crate::sample::SampleMeta::default(),
        );
        // Bind AFTER the move out of `new` — see `SampleMarshal::bind`.
        marshal.bind();
        let ctx = closure.context();
        // SAFETY + panic discipline identical to `make_subscriber_callback`: the
        // marshal outlives the call, the borrowed sample is valid only for its
        // duration, and an unwind out of the C callback across `extern "C"` is UB
        // and would tear down the drive thread, so it is caught here.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            call(marshal.as_loaned(), ctx);
        }));
    }
}

/// Fill in the default token options (zenoh-c `z_liveliness_token_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_token_options_default(
    this_: *mut z_liveliness_token_options_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_liveliness_token_options_t { _dummy: 0 } };
    }
}

/// Fill in the default subscriber options (zenoh-c
/// `z_liveliness_subscriber_options_default`): `history = false`.
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_subscriber_options_default(
    this_: *mut z_liveliness_subscriber_options_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_liveliness_subscriber_options_t { history: false } };
    }
}

/// Declare a liveliness token (zenoh-c `z_liveliness_declare_token`).
///
/// # Safety
/// `session` must be a valid loaned session; `token` must be valid and writable;
/// `key_expr` must be a valid loaned keyexpr. `_options` is accepted for ABI
/// compatibility and ignored — upstream's struct has no fields.
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_declare_token(
    session: *const z_loaned_session_t,
    token: *mut z_owned_liveliness_token_t,
    key_expr: *const z_loaned_keyexpr_t,
    _options: *const z_liveliness_token_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated; a token limited to no links.
    unsafe { declare_token_on(session, token, key_expr, Ok(LinkRestriction::Any)) }
}

/// The body of [`z_liveliness_declare_token`], for a token that may be limited to some links.
/// `links` is the restriction the declaration stated or the code its refusal answers; a refused
/// declaration leaves `token` in its gravestone state and declares nothing.
///
/// # Safety
/// As [`z_liveliness_declare_token`].
pub(crate) unsafe fn declare_token_on(
    session: *const z_loaned_session_t,
    token: *mut z_owned_liveliness_token_t,
    key_expr: *const z_loaned_keyexpr_t,
    links: Result<LinkRestriction, ZResult>,
) -> ZResult {
    guarded(|| {
        if token.is_null() {
            return Z_ENULL;
        }
        // The gravestone contract, written before any fallible work.
        unsafe { *token = z_owned_liveliness_token_t::null_value() };
        let links = match links {
            Ok(links) => links,
            Err(refusal) => return refusal,
        };

        // SAFETY: the caller's contract for both handles.
        let (Some(held), Some(ke)) = (unsafe { crate::session::session_handle(session) }, unsafe {
            keyexpr_str(key_expr)
        }) else {
            return Z_ENULL;
        };
        let ke = ke.to_owned();
        // The same outbound canonicity gate the data plane applies, hoisted so the
        // verdict is uniform whether or not a peer is connected yet.
        if wz_runtime_tokio::keyexpr_canon::check_outbound_keyexpr_pico_safe(&ke).is_err() {
            return Z_EINVAL;
        }
        // One declaration through the port, whichever engine holds the session: the registry
        // announces the token on every face and to each that comes up, a node counts it on its
        // own face and tells the faces that asked. Its retraction names it by id alone, as
        // zenoh's does. A set of links an engine cannot honour, and a session that has handed out
        // every entity id, are this ABI's code for a declaration it cannot make; a closed session
        // is refused as zenoh-c refuses one (`Z_EGENERIC`).
        let engine = held.engine();
        let row = match engine.declare_entity_on_link_set(
            &ke,
            WireKey::literal(),
            links,
            None,
            EntityOrder::Token,
        ) {
            Ok(declared) => declared.id,
            Err(Refusal::Closed) => return crate::result::Z_EGENERIC,
            Err(_) => return Z_EUNAVAILABLE,
        };
        let boxed = Box::new(TokenState { engine, row });
        // SAFETY: the caller's contract; the slot was gravestoned above.
        unsafe { *token = z_owned_liveliness_token_t::from_handle(Box::into_raw(boxed) as Handle) };
        Z_OK
    })
}

/// Retract a liveliness token (zenoh-c `z_liveliness_undeclare_token`). Consumes
/// the moved value.
///
/// # Safety
/// `this_` must be null or a valid moved token.
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_undeclare_token(
    this_: *mut z_moved_liveliness_token_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_OK;
        }
        // SAFETY: the caller's contract.
        let handle = unsafe { (*this_)._this.handle };
        if !handle.is_null() {
            // SAFETY: a live `Box<TokenState>` this crate leaked; its `Drop` is
            // the retraction, so this is the same path `z_liveliness_token_drop`
            // takes — deliberately, so the two cannot drift.
            drop(unsafe { Box::from_raw(handle as *mut TokenState) });
            unsafe { (*this_)._this = z_owned_liveliness_token_t::null_value() };
        }
        Z_OK
    })
}

/// Drop a liveliness token (zenoh-c `z_liveliness_token_drop`) — what
/// `z_drop(z_move(token))` dispatches to. This UNDECLARES; see the module note.
///
/// # Safety
/// `this_` must be null or a valid moved token.
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_token_drop(this_: *mut z_moved_liveliness_token_t) {
    // SAFETY: the caller's contract, delegated — the slot is nulled there, so a
    // double drop is a no-op.
    let _ = unsafe { z_liveliness_undeclare_token(this_) };
}

/// Borrow a token (zenoh-c `z_liveliness_token_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned token.
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_token_loan(
    this_: *const z_owned_liveliness_token_t,
) -> *const z_loaned_liveliness_token_t {
    this_ as *const z_loaned_liveliness_token_t
}

/// `true` iff the owned token holds a live declaration (zenoh-c
/// `z_internal_liveliness_token_check`).
///
/// # Safety
/// `this_` must be null or a valid owned token.
#[no_mangle]
pub unsafe extern "C" fn z_internal_liveliness_token_check(
    this_: *const z_owned_liveliness_token_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned token (zenoh-c `z_internal_liveliness_token_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned token.
#[no_mangle]
pub unsafe extern "C" fn z_internal_liveliness_token_null(this_: *mut z_owned_liveliness_token_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_liveliness_token_t::null_value() };
    }
}

/// Declare a liveliness subscriber the C side never holds (zenoh-c
/// `z_liveliness_declare_background_subscriber`): it lives until the session is
/// closed.
///
/// R311y568. The same construction the data-plane
/// [`crate::sub::z_declare_background_subscriber`] uses — declare into a LOCAL
/// owned handle and discard it — for the same reason; see that function for the
/// full argument about why the discard is deliberate.
///
/// # Safety
/// `session` must be a valid loaned session; `key_expr` must be a valid loaned
/// keyexpr; `callback` must be a valid moved closure; `options` must be null or a
/// valid options struct.
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_declare_background_subscriber(
    session: *const z_loaned_session_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_liveliness_subscriber_options_t,
) -> ZResult {
    let mut sink = z_owned_subscriber_t::null_value();
    // SAFETY: the caller's contract, delegated.
    unsafe { z_liveliness_declare_subscriber(session, &mut sink, key_expr, callback, options) }
}

/// Declare a subscriber on liveliness tokens (zenoh-c
/// `z_liveliness_declare_subscriber`). Consumes the moved closure on every path.
///
/// # Safety
/// `session` must be a valid loaned session; `subscriber` must be valid and
/// writable; `key_expr` must be a valid loaned keyexpr; `callback` must be a
/// valid moved closure; `options` must be null or a valid options struct.
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_declare_subscriber(
    session: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_liveliness_subscriber_options_t,
) -> ZResult {
    // SAFETY: the caller's contract, delegated; a subscriber limited to no links.
    unsafe {
        declare_subscriber_on(
            session,
            subscriber,
            key_expr,
            callback,
            options,
            Ok(LinkRestriction::Any),
        )
    }
}

/// The body of [`z_liveliness_declare_subscriber`], for a subscriber that may be limited to some
/// links. `links` is the restriction the declaration stated or the code its refusal answers; the
/// closure is consumed and the subscriber left in its gravestone state either way, so a refused
/// declaration runs the C `drop(context)` once and declares nothing.
///
/// # Safety
/// As [`z_liveliness_declare_subscriber`].
pub(crate) unsafe fn declare_subscriber_on(
    session: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_liveliness_subscriber_options_t,
    links: Result<LinkRestriction, ZResult>,
) -> ZResult {
    guarded(|| {
        if subscriber.is_null() || callback.is_null() {
            return Z_ENULL;
        }
        unsafe { *subscriber = z_owned_subscriber_t::null_value() };

        // Consume the moved closure FIRST (consume-on-all-paths), so every early
        // return below still runs the C `drop(context)` exactly once.
        // SAFETY: the caller's contract.
        let owned = unsafe { &mut (*callback)._this };
        let cclosure = CClosure::new(owned.context, owned.call, owned.drop);
        *owned = z_owned_closure_sample_t::null_value();
        // A refusal returns with the closure adopted above, which is dropped with the frame.
        let links = match links {
            Ok(links) => links,
            Err(refusal) => return refusal,
        };

        // SAFETY: the caller's contract for both handles.
        let (Some(held), Some(ke)) = (unsafe { crate::session::session_handle(session) }, unsafe {
            keyexpr_str(key_expr)
        }) else {
            return Z_ENULL;
        };
        let ke = ke.to_owned();
        if wz_runtime_tokio::keyexpr_canon::check_outbound_keyexpr_pico_safe(&ke).is_err() {
            return Z_EINVAL;
        }
        // A NULL options pointer is upstream's "defaults", not an error.
        let history = if options.is_null() {
            false
        } else {
            // SAFETY: the caller's contract.
            unsafe { (*options).history }
        };
        // One declaration through the port, whichever engine holds the session: the registry
        // asks every face for the tokens on the key and each face that comes up, a node hosts it
        // on its own face, which is told the tokens of the others. Refused as a token is, the
        // closure the engine dropped having run its drop. It is handed back as the same
        // `z_owned_subscriber_t` a data subscription is, so one `z_undeclare_subscriber`
        // retracts both, and waits for the callback to be let go of.
        let sink = LivelinessSink::shared(make_liveliness_callback(Arc::new(cclosure)));
        let engine = held.engine();
        let row = match engine.declare_entity_on_link_set(
            &ke,
            WireKey::literal(),
            links,
            None,
            EntityOrder::LivelinessSubscriber { history, sink },
        ) {
            Ok(declared) => declared.id,
            Err(Refusal::Closed) => return crate::result::Z_EGENERIC,
            Err(_) => return Z_EUNAVAILABLE,
        };
        let handle = state_handle(
            SubscriberHolder {
                engine,
                row,
                #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
                zid: held.zid(),
            },
            ke,
        );
        // SAFETY: the caller's contract; the slot was gravestoned above.
        unsafe { *subscriber = z_owned_subscriber_t::from_handle(handle) };
        Z_OK
    })
}

// --- R311y539: the liveliness GET ------------------------------------------

/// zenoh-c `z_liveliness_get_options_t`, mirrored field for field on both arms.
#[cfg(feature = "liveliness-get")]
#[repr(C)]
pub struct z_liveliness_get_options_t {
    /// Snapshot timeout in milliseconds. `0` means "use the default", NOT
    /// "never expire" — the runtime resolves it, as upstream does.
    pub timeout_ms: u64,
    /// Cancellation token — unstable-only, NEW at zenoh 1.10.0. R2949 —
    /// HONOURED and TAKEN on every path, as on [`crate::get::z_get_options_t`].
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    pub cancellation_token: *mut crate::cancellation::z_moved_cancellation_token_t,
}

/// R2949 — TAKE a liveliness-get's cancellation token, on the arm that has one.
///
/// # Safety
/// `options` must be null or a valid liveliness-get-options struct.
#[cfg(all(feature = "liveliness-get", not(feature = "zenoh-c-no-unstable-api")))]
unsafe fn liveliness_get_token(
    options: *mut z_liveliness_get_options_t,
) -> Option<crate::get::CancelToken> {
    if options.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    unsafe { crate::cancellation::take_moved_cancellation_token((*options).cancellation_token) }
}

/// The no-unstable arm: the field does not exist.
///
/// # Safety
/// `options` is unused; the signature matches the sibling above.
#[cfg(all(feature = "liveliness-get", feature = "zenoh-c-no-unstable-api"))]
unsafe fn liveliness_get_token(
    _options: *mut z_liveliness_get_options_t,
) -> Option<crate::get::CancelToken> {
    None
}

#[cfg(feature = "liveliness-get")]
const _: () = {
    // Two arms, because the unstable field is what makes them differ. Written
    // as `8 + one pointer` rather than as the literal so the arithmetic says
    // WHY, the same discipline `abi.rs` uses for the opaque families.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    assert!(
        std::mem::size_of::<z_liveliness_get_options_t>()
            == 8 + std::mem::size_of::<*mut core::ffi::c_void>()
    );
    #[cfg(feature = "zenoh-c-no-unstable-api")]
    assert!(std::mem::size_of::<z_liveliness_get_options_t>() == 8);
    assert!(std::mem::align_of::<z_liveliness_get_options_t>() == 8);
};

/// Fill default liveliness-get options (zenoh-c
/// `z_liveliness_get_options_default`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[cfg(feature = "liveliness-get")]
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_get_options_default(this_: *mut z_liveliness_get_options_t) {
    if this_.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    // R311y545 — 10_000, MEASURED against the real libzenohc, not 0. Upstream
    // gives the liveliness get an explicit 10 s default where the plain
    // `z_get` default is 0; wz had 0 on both. This tree already carried "the
    // 10 s default is matched by INSPECTION, not measurement" as a residual,
    // and the measurement says it was not matched.
    unsafe {
        *this_ = z_liveliness_get_options_t {
            timeout_ms: 10_000,
            // Null, which is what upstream's own default writes: no token.
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            cancellation_token: std::ptr::null_mut(),
        }
    };
}

/// Query the liveliness tokens currently alive under `key_expr` (zenoh-c
/// `z_liveliness_get`). Consumes the moved closure on every path.
///
/// ## The wire here is the DECLARATION plane, not the query plane
///
/// The request is a CURRENT liveliness `Interest`, each live token comes back as
/// a `Declare(DeclToken)` and the snapshot ends with one `DeclFinal`. wz models
/// that with [`wz_runtime_tokio::session::Session::liveliness_get`], whose
/// application surface is already reply-shaped — which is why this maps onto the
/// same `z_owned_closure_reply_t` and the same `crate::get::fire_reply` marshal
/// `z_get` uses, rather than a parallel one.
///
/// The walk is the registry's own
/// ([`wz_capi_core::faces::SharedSession::liveliness_get_on_links`]): one leg for the tokens
/// of the session itself, which upstream's get finds beside those of its peers and which this
/// session answers because its ABI says so (`liveliness_to_self`), and one leg per
/// connected face. The C thread holds its own clone of the closure across the walk, so a face
/// that finalises early cannot complete the snapshot while later faces are still being issued.
///
/// # Safety
/// `session` must be a valid loaned session; `key_expr` must be a valid loaned
/// keyexpr; `callback` must be a valid moved reply closure; `options` must be
/// null or valid.
#[cfg(feature = "liveliness-get")]
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_get(
    session: *const crate::abi::z_loaned_session_t,
    key_expr: *const crate::abi::z_loaned_keyexpr_t,
    callback: *mut crate::abi::z_moved_closure_reply_t,
    options: *mut z_liveliness_get_options_t,
) -> crate::result::ZResult {
    // SAFETY: the caller's contract, delegated; a get limited to no links.
    unsafe {
        liveliness_get_on(
            session,
            key_expr,
            callback,
            options,
            Ok(LinkRestriction::Any),
        )
    }
}

/// One leg's reply callback, as the registry's walk mints it: the registry's own
/// (`wz_capi_core::faces::ReplyCallback`), named here because this crate takes the port only with
/// some of its features.
#[cfg(feature = "liveliness-get")]
type LegCallback = Box<dyn FnMut(&dyn wz_runtime_tokio::reply_sink::ReplyView) + Send>;

/// The body of [`z_liveliness_get`], for a get that may be limited to some links. `links` is the
/// restriction the get stated or the code its refusal answers; the closure and the options'
/// cancellation token are taken on every path, so a refused get runs the C `drop(context)` once
/// and asks nothing.
///
/// # Safety
/// As [`z_liveliness_get`].
#[cfg(feature = "liveliness-get")]
pub(crate) unsafe fn liveliness_get_on(
    session: *const crate::abi::z_loaned_session_t,
    key_expr: *const crate::abi::z_loaned_keyexpr_t,
    callback: *mut crate::abi::z_moved_closure_reply_t,
    options: *mut z_liveliness_get_options_t,
    links: Result<LinkRestriction, ZResult>,
) -> ZResult {
    crate::ffi::guarded(|| {
        if callback.is_null() {
            return crate::result::Z_ENULL;
        }
        // Adopt the closure FIRST (consume-on-all-paths): the C `drop(context)`
        // IS the completion signal, so every early return correctly reports
        // "this snapshot is over".
        // SAFETY: the caller's contract.
        let closure = unsafe { crate::get::adopt_reply_closure(callback) };
        // R2949 — the token, TAKEN on the same every-path line as the closure,
        // as upstream's `z_liveliness_get` takes it.
        // SAFETY: the caller's contract.
        let token = unsafe { liveliness_get_token(options) };
        // A refusal returns with the closure and the token adopted above, which drop with the
        // frame.
        let links = match links {
            Ok(links) => links,
            Err(refusal) => return refusal,
        };

        // SAFETY: the caller's contract for both handles.
        let (Some(held), Some(ke)) = (unsafe { crate::session::session_handle(session) }, unsafe {
            crate::keyexpr::keyexpr_str(key_expr)
        }) else {
            return crate::result::Z_ENULL;
        };
        let ke = ke.to_owned();
        if wz_runtime_tokio::keyexpr_canon::check_outbound_keyexpr_pico_safe(&ke).is_err() {
            return crate::result::Z_EINVAL;
        }
        // A build without `router-node` holds the registry alone, and the match has the one arm.
        #[cfg_attr(
            not(feature = "router-node"),
            allow(clippy::infallible_destructuring_match)
        )]
        let state = match held {
            crate::session::SessionHandle::Registry(state) => state,
            #[cfg(feature = "router-node")]
            crate::session::SessionHandle::Node(node) => {
                // The node answers from its own tables, which read no restriction of links: it
                // does not carry a get that states one, and asks nothing.
                if links.is_restricted() {
                    return Z_EUNAVAILABLE;
                }
                return liveliness_get_on_node(node, &ke, closure, token);
            }
        };
        // A NULL options pointer is upstream's "defaults", not an error.
        let timeout_ms = if options.is_null() {
            0
        } else {
            // SAFETY: the caller's contract.
            unsafe { (*options).timeout_ms }
        };
        // SATURATE rather than wrap: a wrapped huge timeout becomes a tiny one
        // and expires the snapshot immediately.
        let timeout_ms = timeout_ms.min(u32::MAX as u64) as u32;

        // A liveliness reply's keyexpr is the TOKEN's, which intersects the
        // interest by construction; the gate is carried anyway so this plane
        // uses the same admission rule as `z_get` rather than a second one.
        let gate = std::sync::Arc::new(crate::get::ReplyGate {
            query_keyexpr: ke.clone(),
            anyke: false,
        });

        // R2949 — registered BEFORE the first face is issued, as for `z_get`
        // (`crate::get::issue_get`); a token whose cancel has started fails the
        // snapshot with `Z_EGENERIC`, upstream's answer to the same refusal.
        let fan = match crate::get::register_on(token.as_ref()) {
            Ok(fan) => fan,
            Err(refusal) => return refusal,
        };

        // Each leg owns its share of the closure, the gate and the fan (the get's registration on
        // its token), and its drop is that leg's end, which covers a real final, a timeout sweep
        // and a face death alike.
        let mut leg = || -> LegCallback {
            let per_leg = crate::get::LegReply {
                closure: closure.clone(),
                gate: gate.clone(),
                _fan: fan.clone(),
            };
            Box::new(move |view: &dyn wz_runtime_tokio::reply_sink::ReplyView| {
                per_leg.fire(view);
            })
        };
        state.shared.liveliness_get_on_links(
            &ke,
            timeout_ms,
            wz_session_core::reply_sink::DeadlineTold::Reply,
            links,
            fan.as_deref(),
            &mut leg,
        );
        // `closure` is the C thread's own clone, held across the walk; it goes before the
        // fan for the reason `crate::get::issue_get` gives.
        drop(closure);
        drop(fan);
        crate::result::Z_OK
    })
}

/// A liveliness get as the session of a node: the node's own face knows the tokens alive, its own
/// among them, and answers the snapshot itself with one reply for each key that meets `keyexpr`.
/// The snapshot is complete when this returns, and the C closure's `drop(context)` runs as the
/// last reference to it is let go.
///
/// The snapshot is taken on the face's thread and handed over before this returns, so there is no
/// leg a token could stop; one whose cancel has already started fails the get with `Z_EGENERIC`,
/// as it does a registry's, and one that is live is registered for the snapshot's length.
#[cfg(all(feature = "router-node", feature = "liveliness-get"))]
fn liveliness_get_on_node(
    node: &wz_capi_core::drive::RouterState,
    keyexpr: &str,
    closure: Arc<crate::get::CReplyClosure>,
    token: Option<crate::get::CancelToken>,
) -> ZResult {
    let _registration = match crate::get::register_on(token.as_ref()) {
        Ok(fan) => fan,
        Err(refusal) => return refusal,
    };
    let gate = crate::get::ReplyGate {
        query_keyexpr: keyexpr.to_owned(),
        anyke: false,
    };
    for alive in node.liveliness().alive(keyexpr) {
        let reply = wz_runtime_tokio::reply_sink::BorrowedReply {
            rid: 0,
            keyexpr: &alive,
            kind: wz_runtime_tokio::reply_sink::ReplyKind::Put,
            payload: &[],
            err_encoding: None,
            attachment: None,
            put_encoding: None,
        };
        crate::get::fire_reply(&closure, &gate, &reply);
    }
    Z_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::abi::z_loaned_sample_t;
    use wz_capi_core::faces::{SessionResources, SharedSession};

    /// How many puts, deletes and drops the C closure below saw.
    static PUTS: AtomicUsize = AtomicUsize::new(0);
    static DELETES: AtomicUsize = AtomicUsize::new(0);
    static DROPS: AtomicUsize = AtomicUsize::new(0);

    /// A C liveliness callback that counts each kind it is handed.
    unsafe extern "C" fn count_kind(sample: *const z_loaned_sample_t, _context: *mut c_void) {
        // SAFETY: the sample is valid for this call.
        match unsafe { crate::sample::z_sample_kind(sample) } {
            Z_SAMPLE_KIND_PUT => PUTS.fetch_add(1, Ordering::SeqCst),
            Z_SAMPLE_KIND_DELETE => DELETES.fetch_add(1, Ordering::SeqCst),
            _ => 0,
        };
    }

    /// A C closure's drop that counts its runs.
    unsafe extern "C" fn count_drop(_context: *mut c_void) {
        DROPS.fetch_add(1, Ordering::SeqCst);
    }

    /// A token and a liveliness subscriber the doors hold as rows of their session's engine are
    /// retracted through the port: the subscriber, on a session that tells its own subscribers
    /// of its own tokens as zenoh-c's does, hears the token's PUT when it is declared and its
    /// DELETE when its handle is undeclared, and its C closure has been let go of by the time
    /// its own undeclare returns. CONTROLS: no DELETE while the token stands, no drop while the
    /// subscriber stands. Red on a token whose drop retracts by anything but the engine's row,
    /// on a callback that maps the kinds otherwise, or on a subscriber's undeclare that returns
    /// before its closure is let go of.
    #[test]
    fn a_token_and_a_liveliness_subscriber_are_retracted_through_the_port() {
        let mut resources = SessionResources::under(
            wz_session_core::policy::SessionPolicy::of_original(crate::session::STANDS_IN_FOR),
        );
        resources.liveliness_to_self = true;
        let shared = Arc::new(
            SharedSession::new_with_resources(
                wz_runtime_tokio::runtime_impl::TokioTime::new(),
                [0x5b; 16].into(),
                resources,
            )
            .expect("test host entropy"),
        );
        let engine = shared.as_engine();
        PUTS.store(0, Ordering::SeqCst);
        DELETES.store(0, Ordering::SeqCst);
        DROPS.store(0, Ordering::SeqCst);

        let closure = Arc::new(CClosure::new(
            std::ptr::null_mut(),
            Some(count_kind as unsafe extern "C" fn(*const z_loaned_sample_t, *mut c_void)),
            Some(count_drop as unsafe extern "C" fn(*mut c_void)),
        ));
        let row = engine
            .declare_entity_on_link_set(
                "wz/live/**",
                WireKey::literal(),
                LinkRestriction::Any,
                None,
                EntityOrder::LivelinessSubscriber {
                    history: false,
                    sink: LivelinessSink::shared(make_liveliness_callback(closure)),
                },
            )
            .expect("an open session with ids left declares")
            .id;
        let mut subscriber = z_owned_subscriber_t::from_handle(state_handle(
            SubscriberHolder {
                engine: Arc::clone(&engine),
                row,
                #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
                zid: [0x5b; 16],
            },
            "wz/live/**".to_owned(),
        ));

        let row = engine
            .declare_entity_on_link_set(
                "wz/live/a",
                WireKey::literal(),
                LinkRestriction::Any,
                None,
                EntityOrder::Token,
            )
            .expect("an open session with ids left declares")
            .id;
        let mut token =
            z_owned_liveliness_token_t::from_handle(Box::into_raw(Box::new(TokenState {
                engine,
                row,
            })) as Handle);
        assert_eq!(
            (PUTS.load(Ordering::SeqCst), DELETES.load(Ordering::SeqCst)),
            (1, 0),
            "CONTROL: the token's PUT, and no DELETE while it stands"
        );

        // SAFETY: a live owned token on this frame, moved once.
        let undeclared = unsafe {
            z_liveliness_undeclare_token((&mut token as *mut z_owned_liveliness_token_t).cast())
        };
        assert_eq!(undeclared, Z_OK);
        assert_eq!(
            DELETES.load(Ordering::SeqCst),
            1,
            "the token's undeclare retracted it, and the subscriber heard"
        );

        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            0,
            "CONTROL: the closure stands with the subscriber"
        );
        // SAFETY: a live owned subscriber on this frame, moved once.
        let undeclared = unsafe {
            crate::sub::z_undeclare_subscriber(
                (&mut subscriber as *mut z_owned_subscriber_t).cast(),
            )
        };
        assert_eq!(undeclared, Z_OK);
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            1,
            "the closure was let go of by the time the undeclare returned"
        );
    }
}
