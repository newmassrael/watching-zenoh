// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The liveliness plane: tokens, and subscriptions on them.
//!
//! ## Nothing below the ABI is new
//!
//! A token and a liveliness subscription are declared through the port
//! ([`wz_capi_port::SessionApi::declare_entity_on_link_set`]), as every preset declares them: the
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

use std::ffi::c_void;
use std::mem::MaybeUninit;

use wz_capi_port::{CCall, EntityRow, ListenerAsk, LivelinessSink, Refusal};
use wz_session_core::bounded::heap_box;
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::link_restriction::LinkRestriction;

use crate::abi::{
    z_loaned_keyexpr_t, z_loaned_liveliness_token_t, z_loaned_sample_t, z_loaned_session_t,
    z_moved_closure_sample_t, z_moved_liveliness_token_t, z_owned_liveliness_token_t,
    z_owned_subscriber_t, z_sample_kind_t, Handle, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};
use crate::ffi::{guard_val, guarded};
use crate::keyexpr::keyexpr_str;
use crate::option_defaults::{defaults, write_defaults, Defaults};
use crate::result::{ZResult, Z_ENULL, Z_EUNAVAILABLE, Z_OK};
use crate::sample::SampleMarshal;
use crate::sub::{CClosure, StatePlace, SubscriberHolder};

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
    engine: crate::session::EngineHold,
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

/// The function of a C sample closure (`z_closure_sample_callback_t`).
type SampleFn = unsafe extern "C" fn(*const z_loaned_sample_t, *mut c_void);

/// The sink of a C liveliness closure: its words lie in the sink itself, so none of the heap is
/// asked for them, and the engine's letting go of it runs its `drop(context)`.
pub(crate) fn liveliness_sink(closure: CClosure) -> LivelinessSink {
    let (call, context, drop) = closure.into_parts();
    // SAFETY: two function pointers of one size; `fire_liveliness` alone calls it, as the type it
    // is erased from here.
    let call = call.map(|call| unsafe { core::mem::transmute::<SampleFn, CCall>(call) });
    // SAFETY: zenoh-c's closure contract (`crate::ffi::CClosure`): the context is usable from any
    // thread, and the drop runs once, after the last call, which the sink owes from here.
    unsafe { LivelinessSink::c(fire_liveliness, call, context, drop, None) }
}

/// The marshal of a C liveliness closure ([`liveliness_sink`]): hand `call` one change of a
/// token as the sample zenoh-c hands, with the token's key lent where the session holds it.
///
/// A liveliness sample carries no payload, so the marshal is an empty one with no attachment;
/// the KIND is the entire signal.
///
/// # Safety
/// `call` is the function [`liveliness_sink`] erased, and `context` its closure's.
unsafe fn fire_liveliness(call: CCall, context: *mut c_void, sample: LivelinessSample<'_>) {
    // SAFETY: the caller's: `call` was erased from this type, and is called only as it.
    let call = unsafe { core::mem::transmute::<CCall, SampleFn>(call) };
    // A liveliness sample is a token TRANSITION rather than a published
    // value: no attachment, no timestamp, no `(zid, eid, sn)`, no encoding
    // and no QoS ext — upstream's carries none of them either. The default
    // meta says exactly that, and says it once, so a field added to
    // [`SampleMeta`](crate::sample::SampleMeta) does not need a decision
    // here to keep compiling.
    let mut marshal = SampleMarshal::new(
        String::new(),
        Vec::new(),
        liveliness_kind_of(sample.kind),
        crate::sample::SampleMeta::default(),
    )
    .lending_key(sample.keyexpr);
    // Bind AFTER the move out of `new` — see `SampleMarshal::bind`.
    marshal.bind();
    // SAFETY + panic discipline identical to `make_subscriber_callback`: the
    // marshal outlives the call, the borrowed sample is valid only for its
    // duration, and an unwind out of the C callback across `extern "C"` is UB
    // and would tear down the drive thread, so it is caught here.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        call(marshal.as_loaned(), context);
    }));
}

/// Fill in the default token options (zenoh-c `z_liveliness_token_options_default`).
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_token_options_default(
    this_: *mut z_liveliness_token_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), TOKEN_DEFAULTS) };
}

/// The defaults [`z_liveliness_token_options_default`] writes: its one placeholder byte zero.
const TOKEN_DEFAULTS: Defaults = defaults!(z_liveliness_token_options_t);

/// Fill in the default subscriber options (zenoh-c
/// `z_liveliness_subscriber_options_default`): `history = false`.
///
/// # Safety
/// `this_` must be null or a valid, writable options struct.
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_subscriber_options_default(
    this_: *mut z_liveliness_subscriber_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), LIVELINESS_SUBSCRIBER_DEFAULTS) };
}

/// The defaults [`z_liveliness_subscriber_options_default`] writes: no history.
const LIVELINESS_SUBSCRIBER_DEFAULTS: Defaults = defaults!(z_liveliness_subscriber_options_t);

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
        // The place the token's state stands on is taken first, so a heap with no room for it
        // refuses while nothing is declared.
        let Ok(place) = heap_box(MaybeUninit::<TokenState>::uninit) else {
            return Z_EUNAVAILABLE;
        };
        // One declaration through the port, whichever engine holds the session: the registry
        // announces the token on every face and to each that comes up, a node counts it on its
        // own face and tells the faces that asked. Its retraction names it by id alone, as
        // zenoh's does. A set of links an engine cannot honour, and a session that has handed out
        // every entity id, are this ABI's code for a declaration it cannot make; a closed session
        // is refused as zenoh-c refuses one (`Z_EGENERIC`).
        let engine = held.engine();
        let row = match engine.declare_entity_on_link_set(
            ke,
            // SAFETY: the caller's contract for `key_expr`, already read above.
            unsafe { crate::keyexpr::keyexpr_wire(key_expr, &engine) },
            links,
            None,
            ListenerAsk::token(()),
        ) {
            Ok(declared) => declared.id,
            Err(Refusal::Closed) => {
                return crate::session::shut_or(&engine, crate::result::Z_EGENERIC)
            }
            Err(_) => return Z_EUNAVAILABLE,
        };
        let state = Box::into_raw(Box::write(place, TokenState { engine, row }));
        // SAFETY: the caller's contract; the slot was gravestoned above.
        unsafe { *token = z_owned_liveliness_token_t::from_handle(state as Handle) };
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
        // SAFETY: the caller's contract; a live handle is a leaked `Box<TokenState>`.
        unsafe { crate::abi::retire(this_, |v| drop(Box::from_raw(v.handle as *mut TokenState))) };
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
    crate::abi::owned_row!(
        drop z_owned_liveliness_token_t,
        z_moved_liveliness_token_t,
        z_internal_liveliness_token_null,
        z_internal_liveliness_token_check,
        z_liveliness_token_drop,
    );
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
        // Consume the moved closure FIRST (consume-on-all-paths), so every early
        // return below still runs the C `drop(context)` exactly once.
        // SAFETY: the caller's contract.
        let taken = unsafe { CClosure::take(callback) };
        let (Some(cclosure), false) = (taken, subscriber.is_null()) else {
            return Z_ENULL;
        };
        // SAFETY: the caller's contract.
        unsafe { *subscriber = z_owned_subscriber_t::null_value() };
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
        // retracts both, and waits for the callback to be let go of. The callback is told of the
        // key, not of each token on it, as upstream's router tells the session's own face: a key
        // already told is not told again (`zenoh/src/net/routing/hat/peer/token.rs` @
        // `fn maybe_propagate_token(`) and goes when no face holds a token on it
        // (`zenoh/src/net/routing/dispatcher/token.rs` @ `pub(crate) fn undeclare_token(`).
        // The place its handle stands on is taken first, so a heap with no room for it refuses
        // while nothing is declared.
        let Ok(place) = StatePlace::take() else {
            return Z_EUNAVAILABLE;
        };
        let sink = liveliness_sink(cclosure);
        let engine = held.engine();
        let row = match engine.declare_entity_on_link_set(
            ke,
            // SAFETY: the caller's contract for `key_expr`, already read above.
            unsafe { crate::keyexpr::keyexpr_wire(key_expr, &engine) },
            links,
            None,
            ListenerAsk::liveliness_subscriber(history, sink),
        ) {
            Ok(declared) => declared.id,
            Err(Refusal::Closed) => {
                return crate::session::shut_or(&engine, crate::result::Z_EGENERIC)
            }
            Err(_) => return Z_EUNAVAILABLE,
        };
        let handle = place.handle(SubscriberHolder { engine, row });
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
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), LIVELINESS_GET_DEFAULTS) };
}

/// The defaults [`z_liveliness_get_options_default`] writes: a 10 s timeout and no cancellation
/// token, which is what upstream's own default writes. 10 s and not 0, measured against the real
/// libzenohc: upstream gives the liveliness get an explicit 10 s default where the plain `z_get`
/// default is 0.
#[cfg(feature = "liveliness-get")]
const LIVELINESS_GET_DEFAULTS: Defaults = defaults!(
    z_liveliness_get_options_t,
    &[crate::option_defaults::preset!(z_liveliness_get_options_t, timeout_ms: u64 = 10_000),]
);

/// Query the liveliness tokens currently alive under `key_expr` (zenoh-c
/// `z_liveliness_get`). Consumes the moved closure on every path.
///
/// ## The wire here is the DECLARATION plane, not the query plane
///
/// The request is a CURRENT liveliness `Interest`, each live token comes back as
/// a `Declare(DeclToken)` and the snapshot ends with one `DeclFinal`. wz models
/// that as the engine's get of the tokens, whose
/// application surface is already reply-shaped — which is why this maps onto the
/// same `z_owned_closure_reply_t` and the same `crate::get::fire_reply` marshal
/// `z_get` uses, rather than a parallel one.
///
/// The get is the engine's one get of the tokens ([`wz_capi_port::GetOf::Tokens`]): the
/// registry walks one leg for the tokens of the session itself, which upstream's get finds beside
/// those of its peers and which this session answers because its ABI says so
/// (`liveliness_to_self`), and one leg per connected face; a node answers from its own tables and
/// asks a router above it. Each leg holds a count of the get's one callback, so a face that
/// finalises early cannot complete the snapshot while later faces are still being issued, and a
/// refused get answers as a refused `z_get` does (`crate::get::get_answer`).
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
        // Adopt the closure FIRST (consume-on-all-paths): the C `drop(context)`
        // IS the completion signal, so every early return correctly reports
        // "this snapshot is over".
        // SAFETY: the caller's contract.
        let closure = unsafe { crate::get::CReplyClosure::take(callback) };
        // R2949 — the token, TAKEN on the same every-path line as the closure,
        // as upstream's `z_liveliness_get` takes it.
        // SAFETY: the caller's contract.
        let token = unsafe { liveliness_get_token(options) };
        let Some(closure) = closure else {
            return crate::result::Z_ENULL;
        };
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
        // A NULL options pointer is upstream's "defaults", not an error: the session's
        // `queries_default_timeout`, which upstream's liveliness get starts from
        // (`zenoh/src/api/liveliness.rs` @ `timeout: self.session.queries_default_timeout(),`).
        let timeout_ms = if options.is_null() {
            u64::from(held.queries_default_timeout_ms())
        } else {
            // SAFETY: the caller's contract.
            unsafe { (*options).timeout_ms }
        };
        // SATURATE rather than wrap: a wrapped huge timeout becomes a tiny one
        // and expires the snapshot immediately.
        let timeout_ms = timeout_ms.min(u32::MAX as u64) as u32;
        let wire = wz_capi_port::WireKey::literal();
        let order = wz_capi_port::GetOrder {
            links,
            ..wz_capi_port::GetOrder::plain(ke, &wire, wz_capi_port::GetOf::tokens(timeout_ms))
        };
        let token = token.map(wz_capi_port::cancellation::TokenRef::shared);
        let callback = crate::get::reply_callback(closure);
        // A node answers from its own tables, which read no restriction of links: the engine
        // refuses a get that states one, and asks nothing.
        let issued =
            wz_capi_port::SessionApi::issue_get(held.engine_ref(), &order, token, callback);
        let answer = match issued {
            // zenoh-c answers any refusal of its liveliness get with `Z_EGENERIC`, a closed
            // session's among them (`zenoh-c/src/liveliness.rs` @
            // `crate::report_error!("Failed to subscribe to liveliness: {e}");`), where its get
            // names the closed session.
            Err(Refusal::Closed) => crate::result::Z_EGENERIC,
            issued => crate::get::get_answer(issued),
        };
        crate::session::shut_or(held.engine_ref(), answer)
    })
}

// The tests open a peer with nothing to open, which only `listen-in-background` starts.
#[cfg(all(test, feature = "peer", feature = "listen-in-background"))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::abi::z_owned_closure_sample_t;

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

    /// The token's doors refuse what names no slot or no session and touch nothing past what
    /// they write: a declaration into no slot is refused, one on no session leaves its slot the
    /// gravestone, and the gravestone's check, undeclare and drop do nothing. Turned red by a
    /// door that reads its session before it writes the gravestone, or a gravestone read as a
    /// live token.
    #[test]
    fn a_token_on_no_session_is_refused_and_leaves_the_gravestone() {
        use core::ptr::{null, null_mut};
        // SAFETY: every pointer is null or a local of the test's.
        unsafe {
            assert_eq!(
                z_liveliness_declare_token(null(), null_mut(), null(), null()),
                Z_ENULL
            );
            let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
            core::ptr::write_bytes(&mut token, 0xa5, 1);
            assert!(
                z_internal_liveliness_token_check(&token),
                "CONTROL: a slot that holds a word reads as a token"
            );
            assert_eq!(
                z_liveliness_declare_token(null(), &mut token, null(), null()),
                Z_ENULL
            );
            assert!(!z_internal_liveliness_token_check(&token), "the gravestone");
            let moved = core::ptr::from_mut(&mut token).cast::<z_moved_liveliness_token_t>();
            assert_eq!(z_liveliness_undeclare_token(moved), Z_OK);
            z_liveliness_token_drop(moved);
            z_liveliness_token_drop(null_mut());
            assert!(!z_internal_liveliness_token_check(&token));
            assert!(!z_internal_liveliness_token_check(null()));
            z_internal_liveliness_token_null(null_mut());
        }
    }

    /// A token and a liveliness subscriber the doors declare on a session's engine are retracted
    /// through it: the subscriber, on a session that tells its own subscribers of its own tokens
    /// as zenoh-c's does, hears the token's PUT inside the call that declares it and its DELETE
    /// inside the call that undeclares it, and its C closure has been let go of by the time its
    /// own undeclare returns. CONTROLS: no DELETE while the token stands, no drop while the
    /// subscriber stands. Red on a token whose drop retracts by anything but the engine's row,
    /// on a callback that maps the kinds otherwise, or on a subscriber's undeclare that returns
    /// before its closure is let go of.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_token_and_a_liveliness_subscriber_are_retracted_through_the_engine() {
        use std::ffi::CString;

        use crate::abi::{z_moved_subscriber_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::session::quiet_peer::{close, open};
        use crate::session::z_session_loan;

        PUTS.store(0, Ordering::SeqCst);
        DELETES.store(0, Ordering::SeqCst);
        DROPS.store(0, Ordering::SeqCst);
        // SAFETY: a session, key views, a closure, a subscriber and a token this test makes, each
        // a local moved once.
        unsafe {
            let session = open();
            let view_of = |text: &CString| {
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
                view
            };
            let (watched, on) = (
                CString::new("wz/live/**").unwrap(),
                CString::new("wz/live/a").unwrap(),
            );
            let (watched, on) = (view_of(&watched), view_of(&on));

            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(count_kind),
                Some(count_drop),
                std::ptr::null_mut(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_subscriber(
                    z_session_loan(&session),
                    &mut subscriber,
                    z_view_keyexpr_loan(&watched),
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(&session),
                    &mut token,
                    z_view_keyexpr_loan(&on),
                    std::ptr::null()
                ),
                Z_OK
            );
            assert_eq!(
                (PUTS.load(Ordering::SeqCst), DELETES.load(Ordering::SeqCst)),
                (1, 0),
                "CONTROL: the token's PUT, and no DELETE while it stands"
            );

            assert_eq!(
                z_liveliness_undeclare_token(
                    (&mut token as *mut z_owned_liveliness_token_t)
                        .cast::<z_moved_liveliness_token_t>()
                ),
                Z_OK
            );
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
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            assert_eq!(
                DROPS.load(Ordering::SeqCst),
                1,
                "the closure was let go of by the time the undeclare returned"
            );
            close(session);
        }
    }

    /// A liveliness get asks the session's engine: a closed session refuses it with the code
    /// zenoh-c's liveliness get answers every refusal with, `Z_EGENERIC` (`zenoh-c/src/liveliness.rs`
    /// @ `crate::report_error!("Failed to subscribe to liveliness: {e}");`), and the C closure is
    /// let go of once, within the call. Red on a door that asks anything but the engine the session
    /// holds, that keeps the closure, or that answers the get's closed-session code.
    #[cfg(feature = "liveliness-get")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_liveliness_get_on_a_closed_session_is_refused_by_its_engine() {
        use std::ffi::CString;

        use crate::abi::{z_moved_closure_reply_t, z_owned_closure_reply_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::session::quiet_peer::{close, open};
        use crate::session::{z_close, z_session_loan, z_session_loan_mut};

        static GET_DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn count_get_drop(_context: *mut c_void) {
            GET_DROPS.fetch_add(1, Ordering::SeqCst);
        }

        // SAFETY: a session, a key view and a closure this test makes, each a local.
        unsafe {
            let mut session = open();
            assert_eq!(
                z_close(z_session_loan_mut(&mut session), std::ptr::null_mut()),
                crate::result::Z_OK
            );
            let key = CString::new("wz/liveliness/closed").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut view, key.as_ptr()),
                crate::result::Z_OK
            );
            let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
            crate::get::z_closure_reply(
                &mut closure,
                None,
                Some(count_get_drop),
                std::ptr::null_mut(),
            );
            assert_eq!(
                z_liveliness_get(
                    z_session_loan(&session),
                    z_view_keyexpr_loan(&view),
                    (&mut closure as *mut z_owned_closure_reply_t)
                        .cast::<z_moved_closure_reply_t>(),
                    std::ptr::null_mut(),
                ),
                crate::result::Z_EGENERIC
            );
            assert_eq!(
                GET_DROPS.load(Ordering::SeqCst),
                1,
                "let go of within the call"
            );
            close(session);
        }
    }

    /// A token and a liveliness subscriber declared on a closed session are refused with
    /// `Z_EGENERIC`, which zenoh-c answers for every declaration of either it cannot make
    /// (`zenoh-c/src/liveliness.rs` @
    /// `crate::report_error!("Failed to subscribe to liveliness: {e}");`), the subscriber's C
    /// closure let go of once within the call. CONTROL: the same declarations on the open session
    /// are taken. Red on a door that answers a closed session with another code, or keeps the
    /// closure.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_closed_session_refuses_a_token_and_a_liveliness_subscriber_as_zenoh_c_does() {
        use std::ffi::CString;

        use crate::abi::{z_moved_subscriber_t, z_owned_session_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::session::quiet_peer::{close, open};
        use crate::session::{z_close, z_session_loan, z_session_loan_mut};

        static SUB_DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn count_sub_drop(_context: *mut c_void) {
            SUB_DROPS.fetch_add(1, Ordering::SeqCst);
        }

        // SAFETY: a session, a key view, closures, a subscriber and tokens this test makes, each a
        // local moved once.
        unsafe {
            let mut session = open();
            let key = CString::new("wz/live/closed").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let declare = |session: &z_owned_session_t| {
                let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
                let token_rc = z_liveliness_declare_token(
                    z_session_loan(session),
                    &mut token,
                    z_view_keyexpr_loan(&view),
                    std::ptr::null(),
                );
                let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
                crate::sub::z_closure_sample(
                    &mut closure,
                    None,
                    Some(count_sub_drop),
                    std::ptr::null_mut(),
                );
                let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
                let subscriber_rc = z_liveliness_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    z_view_keyexpr_loan(&view),
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                );
                if subscriber_rc == Z_OK {
                    assert_eq!(
                        crate::sub::z_undeclare_subscriber(
                            (&mut subscriber as *mut z_owned_subscriber_t)
                                .cast::<z_moved_subscriber_t>()
                        ),
                        Z_OK
                    );
                }
                if token_rc == Z_OK {
                    assert_eq!(
                        z_liveliness_undeclare_token(
                            (&mut token as *mut z_owned_liveliness_token_t)
                                .cast::<z_moved_liveliness_token_t>()
                        ),
                        Z_OK
                    );
                }
                (token_rc, subscriber_rc)
            };
            assert_eq!(
                declare(&session),
                (Z_OK, Z_OK),
                "CONTROL: an open session's"
            );
            let dropped = SUB_DROPS.load(Ordering::SeqCst);

            assert_eq!(
                z_close(z_session_loan_mut(&mut session), std::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                declare(&session),
                (crate::result::Z_EGENERIC, crate::result::Z_EGENERIC),
                "a closed session's"
            );
            assert_eq!(
                SUB_DROPS.load(Ordering::SeqCst),
                dropped + 1,
                "the refused subscriber's closure let go of within the call"
            );
            close(session);
        }
    }
}
