// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The QUERIER plane — pico's declared-once, get-many counterpart to the
//! publisher.
//!
//! ## Why the whole family, and why now
//!
//! Two independent measurements pointed here. Upstream's `z_get_lat.c` — the
//! canonical latency benchmark — was **five** exports from linking, all of them
//! this family. And R311y527 exported the publisher-side matching plane whole
//! (19 exports) while leaving `z_querier_get_matching_status`,
//! `z_querier_declare_matching_listener` and its background form absent, which
//! is precisely the asymmetry `matching.rs`'s own header warns against. The
//! ranking that round used — programs blocked — could not see it, because no
//! upstream example calls the querier matching form. So the gap was a BINDING
//! gap with a working implementation underneath it
//! (`Querier::declare_matching_listener` has existed all along), invisible to
//! the measurement that opened the round.
//!
//! Both are closed here, together, because they are the same family.
//!
//! ## A querier is a keyexpr plus options, in pico and in wz alike
//!
//! pico's querier holds `(session, keyexpr, get options)` and each
//! `z_querier_get` issues a query with them. wz's `Querier` is the same three
//! fields (`wz-runtime-tokio/src/session/querier.rs`), so the C handle is that
//! triple against the face registry, and `z_querier_get` writes its query with the
//! very helpers `z_get` uses (`crate::get::get_on_querier`). Restating them instead
//! of sharing them would have put the `_anyke` selector normalisation and the
//! receive-side reply gate in two places, and those two must agree or a reply is
//! silently dropped.
//!
//! ## The 184-byte handle
//!
//! `z_owned_querier_t` is 184 B in pico's header — measured, not guessed — and a
//! C program stack-allocates that. wz writes the querier's handle whole into it
//! (`crate::write_filter::FilterHandle`): a weak hold of the session's engine, the querier's write filter,
//! whose row in the engine keeps the key and its declaration, the shape, the encoding and the
//! links every get through it inherits, and the loan of the key in that row's words. No place
//! of the session's is taken beside the filter's
//! row; the size is what has to match, not the contents, because every field is
//! reached through an exported accessor.

use core::ffi::{c_char, c_void};

use wz_capi_port::{GetsOwner, WireKey};
// The cooperative engine is its own type, so its operations are the trait's methods in scope.
use wz_capi_port::SessionApi as _;
use wz_session_core::query_parts::QueryAsk;
use wz_session_core::sample::EncodingRef;
use wz_session_core::session_tables::{FilterFacts, Plane};

use crate::abi::{impl_handle_ownership7, z_loaned_keyexpr_t, z_moved_bytes_t};
use crate::ffi::guarded;
use crate::get::{z_moved_closure_reply_t, MovedAt};
use crate::get::{z_query_consolidation_t, z_query_target_t};
use crate::matching::{
    declare_on_filter, status_on_filter, z_matching_status_t, z_moved_closure_matching_status_t,
    z_owned_matching_listener_t,
};
use crate::option_defaults::{defaults, write_defaults, Defaults};
use crate::reply_keyexpr::z_reply_keyexpr_t;
use crate::result::{ZResult, Z_EINVAL, Z_ERR_SESSION_CLOSED, Z_OK};
use crate::session::{z_loaned_session_t, EngineHold, PicoSessionHandle, RowAsk};
use crate::write_filter::{filtered_at, with_filter, FilterHandle, WriteFilter};

// --- options ---------------------------------------------------------------

/// pico `z_querier_options_t` (`api/types.h:266-278`), 48 B measured.
///
/// `allowed_destination` is ABSENT because the generated `config.h` has
/// `Z_FEATURE_LOCAL_QUERYABLE == 0`; every offset below was read off that
/// generated header, not off a cmake flag (the R311y466 trap), and they are
/// pinned in this module's tests.
#[repr(C)]
pub struct z_querier_options_t {
    /// Moved default encoding, or NULL: the encoding of the value of every get
    /// through the querier that names none of its own. Read (and consumed) at
    /// declare. Typed as an opaque pointer because the moved wrapper is only read
    /// through `crate::encoding::take_moved_encoding`; the SLOT must be 8 B or
    /// everything after it lands wrong.
    pub encoding: *mut c_void,
    pub target: z_query_target_t,
    pub consolidation: z_query_consolidation_t,
    pub congestion_control: crate::qos::z_congestion_control_t,
    pub is_express: bool,
    /// Only with `locality-options-query` (`Z_FEATURE_LOCAL_QUERYABLE`), between
    /// `is_express` and `priority` as pico declares it, which moves `priority`
    /// from 24 to 28 and leaves the size at 48.
    #[cfg(feature = "locality-options-query")]
    pub allowed_destination: crate::locality::z_locality_t,
    pub priority: crate::qos::z_priority_t,
    pub timeout_ms: u64,
    pub accept_replies: z_reply_keyexpr_t,
}

/// pico `z_querier_get_options_t` (`api/types.h:290-297`), 40 B measured.
///
/// The `cancellation_token` / `source_info` tail exists when the build has
/// `unstable-api` (`Z_FEATURE_UNSTABLE_API` defined, as in the reference build;
/// without it the struct is the 24 B head). Both are HONOURED — `source_info`
/// since R311y562, `cancellation_token` since R311y575, which is also when it
/// stopped being a `c_void` that leaked one token per get. The two entry points
/// describe the same query and share `crate::get::Moved`, so the
/// cancellation semantics here are the same ones `z_get` has by construction
/// rather than by a second implementation.
#[repr(C)]
pub struct z_querier_get_options_t {
    pub payload: *mut z_moved_bytes_t,
    pub encoding: *mut c_void,
    pub attachment: *mut z_moved_bytes_t,
    #[cfg(feature = "unstable-api")]
    pub cancellation_token: *mut crate::cancellation::z_moved_cancellation_token_t,
    /// `z_source_info_t*` — the `(zid, eid, sn)` stamped on the outbound Query
    /// body (ext 0x01). READ as of R311y562; it was carried opaque alongside
    /// `cancellation_token` and the two were named ignored TOGETHER, which
    /// bundled a field wz has no plane for with one it does.
    #[cfg(feature = "unstable-api")]
    pub source_info: *mut crate::pubsub::z_source_info_t,
}

impl z_querier_get_options_t {
    /// Where these options hold what they move into a get; a querier's get is asked with the query
    /// its querier states.
    pub(crate) fn moved_at(&self) -> MovedAt {
        MovedAt {
            payload: self.payload,
            encoding: self.encoding,
            attachment: self.attachment,
            #[cfg(feature = "unstable-api")]
            source_info: self.source_info,
            #[cfg(feature = "unstable-api")]
            token: self.cancellation_token,
        }
    }
}

/// One pointer of the host: every field of this struct is one, so its layout is a count of them on
/// any host (24 and 40 B are the 64-bit host's).
const WORD: usize = core::mem::size_of::<*mut c_void>();

#[cfg(not(feature = "unstable-api"))]
const _: () = assert!(core::mem::size_of::<z_querier_get_options_t>() == 3 * WORD);

/// The reference build declares this at 40 B
/// (`-DZENOH_LINUX -DZ_FEATURE_UNSTABLE_API`); pinned so the unstable tail
/// cannot silently fall off, as it had on `z_get_options_t`.
#[cfg(feature = "unstable-api")]
const _: () = {
    assert!(core::mem::size_of::<z_querier_get_options_t>() == 5 * WORD);
    // By OFFSET too: this struct's unstable tail is a PAIR, and a pair is where
    // an order mistake hides — `cancellation_token` before `source_info` here,
    // the other way round in `z_get_options_t`. Upstream really does declare
    // them in opposite orders in the two structs
    // (`api/types.h:290-297` vs `:479-497`), so "same two fields" is not the
    // same layout and only a measured offset says which.
    assert!(core::mem::offset_of!(z_querier_get_options_t, attachment) == 2 * WORD);
    assert!(core::mem::offset_of!(z_querier_get_options_t, cancellation_token) == 3 * WORD);
    assert!(core::mem::offset_of!(z_querier_get_options_t, source_info) == 4 * WORD);
};

/// The defaults [`z_querier_options_default`] writes: a get's shape at pico's defaults, as
/// [`z_get_options_default`](crate::get::z_get_options_default) writes it, the encoding null.
pub(crate) const QUERIER_DEFAULTS: Defaults = defaults!(
    z_querier_options_t,
    &crate::get::shape_defaults!(z_querier_options_t)
);

/// Default querier options (pico `z_querier_options_default`,
/// `src/api/api.c`). Mirrors `z_get_options_default` field for field — the two
/// describe the same query, so a divergence between them would make
/// `z_querier_get` and `z_get` behave differently for the same program.
#[no_mangle]
pub unsafe extern "C" fn z_querier_options_default(options: *mut z_querier_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), QUERIER_DEFAULTS) };
}

/// The defaults [`z_querier_get_options_default`] writes: every moved field null.
pub(crate) const QUERIER_GET_DEFAULTS: Defaults = defaults!(z_querier_get_options_t);

/// Default per-get options (pico `z_querier_get_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_querier_get_options_default(options: *mut z_querier_get_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), QUERIER_GET_DEFAULTS) };
}

// --- handle ----------------------------------------------------------------

const _: () = assert!(
    core::mem::size_of::<FilterHandle>() <= core::mem::size_of::<z_owned_querier_t>()
        && core::mem::align_of::<FilterHandle>() <= core::mem::align_of::<z_owned_querier_t>(),
    "a querier's block holds its handle"
);
// The block is twenty-three pointers: ninety-two bytes on a 32-bit target, word-aligned there.
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    core::mem::size_of::<z_owned_querier_t>() == 92
        && core::mem::size_of::<FilterHandle>() <= 92
        && core::mem::align_of::<FilterHandle>() <= 4,
    "a querier's handle fits a block of ninety-two bytes aligned to its word"
);

// A querier's gets, on the write filter it is: pico's write filter for it, which decides whether a
// get is sent, whose row keeps the shape and the encoding every get through it asks with, and whose
// id names the querier as the owner of its gets.
impl WriteFilter {
    /// The owner the querier's gets are asked for, which its release ends them by: its filter,
    /// whose id no other entity of the session holds while the querier stands.
    pub(crate) fn owner(&self) -> GetsOwner {
        GetsOwner::of_filter(self.id())
    }

    /// The querier's key, as the loan in the filter's row names it: valid while the querier
    /// stands.
    pub(crate) fn asked_key(&self) -> &str {
        // SAFETY: the loan's first words are the key's text where the filter's row keeps it, a
        // `str` there, lent at the declaration (`crate::keyexpr::row_owner`) and
        // standing at one address until the filter is undeclared, which is when the querier goes.
        unsafe {
            let loan = &*self.key_words().as_ptr().cast::<z_loaned_keyexpr_t>();
            core::str::from_utf8_unchecked(core::slice::from_raw_parts(loan._start, loan._len))
        }
    }

    /// How the wire names the querier's key on the session `engine` holds.
    ///
    /// # Safety
    /// `engine` holds the querier's own session.
    pub(crate) unsafe fn wire(&self, engine: &EngineHold) -> WireKey {
        // SAFETY: the loan is the filter's row's, which stands while the querier does, on the
        // session `engine` holds, as the caller says.
        unsafe {
            crate::keyexpr::wire_key_of(
                &*self
                    .key_words()
                    .as_ptr()
                    .cast::<crate::abi::z_loaned_keyexpr_t>(),
                EngineHold::as_ref(engine),
            )
        }
    }

    /// Write into `query` what every get through the querier states of it, as the filter's row on
    /// `engine` keeps it: its request QoS included, as pico's `z_querier_get_options_t` carries no
    /// QoS fields for a get to override them with. Nothing once the session is closed, where no
    /// get is asked.
    pub(crate) fn ask_into(&self, engine: &EngineHold, query: &mut QueryAsk<'_>) {
        if let Some(facts) = self.facts(engine) {
            facts.query_into(query);
        }
    }

    /// The encoding the querier was declared with, its schema where the filter's row on `engine`
    /// keeps it: the DEFAULT encoding of a get's value, which the get's own overrides. pico keeps
    /// it in the querier (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `querier->_encoding = encoding == NULL ? _z_encoding_null() : _z_encoding_steal(encoding);`)
    /// and a get without one of its own sends with it (`vendor/zenoh-pico/src/api/api.c` @
    /// `&querier->_encoding);  // it is safe to use alias`). `None` for a querier declared with
    /// none, and once its session is closed.
    pub(crate) fn asked_encoding<'a>(&'a self, engine: &EngineHold) -> Option<EncodingRef<'a>> {
        let packed_id = self.facts(engine)?.encoding()?;
        // The packed id's low bit says the encoding has a schema (`EncodingHint::packed_id`).
        let schema = (packed_id & 1 == 1).then(|| self.schema(engine)).flatten();
        Some(EncodingRef { packed_id, schema })
    }
}

impl FilterHandle {
    /// The hold of the session a get through the querier is asked on. pico checks the session
    /// first, then the write filter, and on either refusal runs the closure's `drop`
    /// (`z_querier_get_with_parameters_substr`, `should_proceed`): a closed session answers
    /// `_Z_ERR_SESSION_CLOSED`, and R2962 — a write filter that says no queryable matches, once the
    /// peers told all they hold, SENDS NOTHING and the call still answers `Z_OK`, the refusal's
    /// code here. Before that the get is sent, where pico refuses it so (the cell
    /// `z_querier_get 0 scene-untold-peer`).
    pub(crate) fn asked(&self) -> Result<EngineHold, ZResult> {
        let engine = self.engine().ok_or(Z_ERR_SESSION_CLOSED)?;
        if let Some(code) = crate::session::shut_code(&engine) {
            return Err(code);
        }
        if self.entity().holds_back(&engine) {
            return Err(Z_OK);
        }
        Ok(engine)
    }
}

/// Owned querier (pico `z_owned_querier_t`, 184 B measured on a 64-bit host): the handle and
/// twenty-two words, which a 32-bit host's larger struct holds (the tests below say how).
#[repr(C)]
pub struct z_owned_querier_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 22],
}

/// Loaned querier (pico `z_loaned_querier_t`), same footprint.
#[repr(C)]
pub struct z_loaned_querier_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 22],
}

/// Moved querier (pico `z_moved_querier_t`).
#[repr(C)]
pub struct z_moved_querier_t {
    pub(crate) _this: z_owned_querier_t,
}

/// Let go of a querier's block: every get it asked that is still pending is ended by the engine,
/// the ones the program gave a token of their own among them, as pico's undeclaration ends its
/// querier's pending queries by its id (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_unregister_pending_queries_from_querier(_Z_RC_IN_VAL(&s), querier->_id);`), and the
/// release returns once no call of them runs and their closures were dropped, unless it is made
/// from inside a callback of the session (`wz_capi_port::SessionApi::cancel_gets_of`); then the
/// block goes as every entity's does ([`crate::entity_handle::release_entity_handle`]). A get's
/// closure the engine drops after the release, as one made from inside a callback leaves it, is the
/// engine's row's to drop: nothing of the querier's is left for it. A querier whose session is gone
/// has no gets nor row left to end.
///
/// # Safety
/// `block` is a querier's owned block holding a live handle, let go of once, here.
unsafe fn release_querier(block: *mut u8) -> ZResult {
    // SAFETY: the caller's: the block holds a live handle, which is let go of below.
    if let Some(handle) = unsafe { filtered_at(block.cast()) } {
        if let Some(engine) = handle.engine() {
            engine.cancel_gets_of(handle.entity().owner(), true);
        }
    }
    // SAFETY: the caller's.
    unsafe { crate::entity_handle::release_entity_handle(block) }
}

impl_handle_ownership7!(
    z_owned_querier_t,
    z_loaned_querier_t,
    z_moved_querier_t,
    block release_querier,
    z_internal_querier_null,
    z_internal_querier_check,
    z_querier_loan,
    z_querier_loan_mut,
    z_querier_move,
    z_querier_take,
    z_querier_drop
);

// --- declare / get ---------------------------------------------------------

/// Declare a querier (pico `z_declare_querier`): a row of the one declaration body
/// (`crate::door::declare`). Consumes the options' moved encoding, which pico steals at declare,
/// on every path once `querier` is a valid out-parameter; a closed session is met by the
/// declaration.
///
/// Emits nothing on the wire — pico's querier is caller-side state too — so the
/// keyexpr check is hoisted here rather than left to each get: a per-get reject
/// would be swallowed by the best-effort fan and the call would report `Z_OK`.
#[no_mangle]
pub unsafe extern "C" fn z_declare_querier(
    zs: *const z_loaned_session_t,
    querier: *mut z_owned_querier_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *mut z_querier_options_t,
) -> ZResult {
    // With the doors that state a set, this door is theirs stating none: one body for both.
    #[cfg(feature = "switch-doors")]
    {
        // SAFETY: the caller's; null options state no set.
        unsafe { crate::link_sets::querier_on(zs, querier, keyexpr, options, core::ptr::null()) }
    }
    #[cfg(not(feature = "switch-doors"))]
    {
        crate::ffi::guarded(|| {
            crate::door::declare(
                &QUERIER,
                QUERIER_MOVES,
                zs,
                querier.cast(),
                keyexpr,
                core::ptr::null_mut(),
                options.cast_const().cast(),
            )
        })
    }
}

/// The querier door's row, its upstream door's and its `zext` door's.
pub(crate) static QUERIER: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: false,
    out_bytes: crate::door::out_bytes::<z_owned_querier_t>(),
    declare: crate::door::Declare::Entity(QUERIER_FACTS),
    needs_block: true,
};

/// A querier's facts: pico declares its whole key
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(_z_declared_keyexpr_declare(zn, &querier->_key, keyexpr), _z_undeclare_querier(querier));`)
/// and its gets are issued on that declaration, then takes its id and makes its write filter, whose
/// Interest ends by its id alone.
pub(crate) const QUERIER_FACTS: crate::door::EntityFacts = crate::door::EntityFacts {
    keyed: crate::door::KeyedKind::Querier,
    retraction: crate::door::Retraction::ById,
    door: crate::refusal::Door::WriteFilter,
    encoding_at: crate::door::encoding_place(
        crate::option_fields::field_at!(z_querier_options_t, encoding: *mut c_void),
    ),
};

/// A querier's ask, handed by its doors beside their row.
pub(crate) const QUERIER_MOVES: crate::door::Moves = crate::door::Moves::Filter(querier_asks);

/// What a querier's options ask of its session: the shape its gets ask with and its encoding
/// (`Z_EINVAL` for a packed id the word cannot hold), on a write filter that counts queryables, the
/// ones declared complete alone for a target of `ALL_COMPLETE`
/// (`vendor/zenoh-pico/src/api/api.c` @
/// `querier->_val._target == Z_QUERY_TARGET_ALL_COMPLETE`).
///
/// # Safety
/// `options` is null or valid querier options.
pub(crate) unsafe fn querier_asks<'k, 's>(
    options: *const c_void,
    encoding: Option<EncodingRef<'k>>,
    handle: &PicoSessionHandle,
    node: Option<wz_session_core::session_zid::SessionZid>,
    place: crate::door::FilterPlace<'k, 's>,
) -> Result<RowAsk<'k, 's>, ZResult> {
    // pico dereferences `options` only when non-null and otherwise takes the
    // defaults, so a null `options` is a valid default querier — which is
    // exactly what `z_get_lat.c` passes.
    let options = options.cast::<z_querier_options_t>();
    let mut asked = QueryAsk::PLAIN;
    // SAFETY: the caller's: `options` is null or valid querier options.
    match unsafe { options.as_ref() } {
        Some(options) => crate::get::state_query!(&mut asked, options)?,
        None => crate::get::state_defaults(&mut asked),
    }
    let word = FilterFacts::query_word(&asked, encoding.map(|encoding| encoding.packed_id))
        .ok_or(Z_EINVAL)?;
    Ok(crate::write_filter::filter_ask(
        crate::write_filter::session_mode(handle),
        Plane::Queryables {
            complete_required: asked.parts.target
                == Some(wz_session_core::query_mode::QueryTarget::AllComplete),
        },
        (word, asked.parts.timeout_ms),
        node,
        encoding.and_then(|encoding| encoding.schema),
        false,
        place,
    ))
}

crate::abi::retire_doors! {
    /// Undeclare a querier (pico `z_undeclare_querier`): its drop, whose release ends its pending
    /// gets and retracts its write filter and the matching listeners on it.
    z_undeclare_querier(z_moved_querier_t => z_owned_querier_t) -> ZResult;
}

/// Issue a get through a querier (pico `z_querier_get`): its door
/// (`crate::get::get_on_querier`).
#[no_mangle]
pub unsafe extern "C" fn z_querier_get(
    querier: *const z_loaned_querier_t,
    parameters: *const c_char,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_querier_get_options_t,
) -> ZResult {
    let len = crate::abi::c_str_len(parameters);
    z_querier_get_with_parameters_substr(querier, parameters, len, callback, options)
}

/// Issue a get through a querier with explicitly-sized parameters (pico
/// `z_querier_get_with_parameters_substr`): a row of the one get body.
///
/// Consumes the moved closure and the moved `options->payload` /
/// `options->attachment` on EVERY path, including the failure ones — pico's
/// ownership transfer is unconditional once the call is made, and here the
/// closure's `drop(context)` IS the get's completion signal, so an early error
/// also correctly reports "this get is over".
#[no_mangle]
pub unsafe extern "C" fn z_querier_get_with_parameters_substr(
    querier: *const z_loaned_querier_t,
    parameters: *const c_char,
    parameters_len: usize,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_querier_get_options_t,
) -> ZResult {
    guarded(|| crate::get::get_on_querier(querier, options, parameters, parameters_len, callback))
}

/// The handle of the querier `querier` names, for a get through it: a null pointer and a block
/// the querier's drop vacated answer as pico answers a get on an undeclared querier.
///
/// # Safety
/// `querier` is null or a live loaned querier, whose handle stands for the call.
pub(crate) unsafe fn querier_of<'a>(
    querier: *const z_loaned_querier_t,
) -> Result<&'a FilterHandle, ZResult> {
    // SAFETY: the caller's.
    unsafe { filtered_at(querier.cast()) }
        .ok_or_else(|| crate::abi::vacant_code(querier, Z_ERR_SESSION_CLOSED))
}

// --- matching (the R311y527 asymmetry, closed) ------------------------------

/// Poll a querier's matching status (pico `z_querier_get_matching_status`):
/// whether its write filter has a match, as pico answers it
/// (`vendor/zenoh-pico/src/api/api.c` @
/// `matching_status->matching = !_z_write_filter_active(&querier->_filter);`) — a
/// connected peer's QUERYABLE, complete when the querier's target is
/// `ALL_COMPLETE`, and with `local-queryable` the session's own.
///
/// The querier twin of `z_publisher_get_matching_status`.
#[no_mangle]
pub unsafe extern "C" fn z_querier_get_matching_status(
    querier: *const z_loaned_querier_t,
    matching_status: *mut z_matching_status_t,
) -> ZResult {
    guarded(|| {
        with_filter(querier.cast(), |filter| {
            status_on_filter(filter, matching_status)
        })
    })
}

/// Declare a querier matching listener, handing back a handle (pico
/// `z_querier_declare_matching_listener`).
// Out of line: the background door is a jump to it.
#[inline(never)]
#[no_mangle]
pub unsafe extern "C" fn z_querier_declare_matching_listener(
    querier: *const z_loaned_querier_t,
    listener: *mut z_owned_matching_listener_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    guarded(|| {
        // Its own filter, as pico declares it (`vendor/zenoh-pico/src/api/api.c` @
        // `ret = _z_matching_listener_register(&_listener_id, _Z_RC_IN_VAL(&sess_rc), &querier->_filter.ctx,`):
        // the listener counts what the filter counts, a complete queryable alone for a target of
        // `ALL_COMPLETE` and the session's own for a querier whose destination admits them.
        with_filter(querier.cast(), |filter| {
            declare_on_filter(filter.ok(), querier.cast(), listener, callback)
        })
    })
}

/// Declare a session-lifetime querier matching listener with no handle (pico
/// `z_querier_declare_background_matching_listener`).
#[no_mangle]
pub unsafe extern "C" fn z_querier_declare_background_matching_listener(
    querier: *const z_loaned_querier_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    // The listener has no handle; the querier's write filter retracts it with the querier. pico's
    // background door is its handle door with a null slot, one body for both.
    z_querier_declare_matching_listener(querier, core::ptr::null_mut(), callback)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where pico's header puts each field of `z_querier_options_t` on this target, and the
    /// struct's size: `[target, consolidation, congestion_control, is_express,
    /// allowed_destination (0 without the switch), priority, timeout_ms, accept_replies, size]`.
    ///
    /// The header's fields are a pointer, four `int`-sized fields and a `bool` (with the local
    /// queryable's `int` after it), a `uint64_t` and an `int`. The 64-bit rows were measured
    /// against the vendored headers plus the generated `config.h`; the 32-bit rows are the same
    /// header laid out by each 32-bit ABI's rules, which differ only in the alignment of the
    /// `uint64_t`: 4 on 32-bit x86 Linux (System V i386), 8 on 32-bit Windows and ARM.
    fn options_layout() -> [usize; 9] {
        let word = core::mem::size_of::<*mut c_void>();
        let u64_align = core::mem::align_of::<u64>();
        match (word, u64_align, cfg!(feature = "locality-options-query")) {
            (8, _, false) => [8, 12, 16, 20, 0, 24, 32, 40, 48],
            (8, _, true) => [8, 12, 16, 20, 24, 28, 32, 40, 48],
            (4, 4, false) => [4, 8, 12, 16, 0, 20, 24, 32, 36],
            (4, 4, true) => [4, 8, 12, 16, 20, 24, 28, 36, 40],
            (4, 8, false) => [4, 8, 12, 16, 0, 20, 24, 32, 40],
            (4, 8, true) => [4, 8, 12, 16, 20, 24, 32, 40, 48],
            other => {
                panic!("no layout of the header for a word and uint64_t alignment of {other:?}")
            }
        }
    }

    /// The ABI a C program stack-allocates through pico's own header, measured
    /// against the vendored headers plus the GENERATED `config.h` (the feature
    /// switches move these numbers, so the source tree alone cannot tell you
    /// them).
    ///
    /// The owned querier is the handle model: twenty-three words, pico's 184 B on a 64-bit host.
    /// On a 32-bit one pico's `_z_querier_t` is larger than 23 words (92 B): its six-word key,
    /// a `uint32_t` id, a two-word session reference, a five-word encoding, seven `int`-sized
    /// fields, a `bool`, a `uint64_t` and a three-word write filter come to 108 B on 32-bit x86
    /// Linux and 112 B on 32-bit Windows, so the handle model writes no byte past a program's
    /// storage; `csrc/pico_layout_pins.c` holds that count against the header with a compiler.
    /// The get options are all pointers: five words with the unstable tail, three without.
    #[test]
    fn querier_abi_sizes_match_pico() {
        let word = core::mem::size_of::<*mut c_void>();
        assert_eq!(core::mem::size_of::<z_owned_querier_t>(), 23 * word);
        assert_eq!(core::mem::size_of::<z_loaned_querier_t>(), 23 * word);
        assert_eq!(core::mem::size_of::<z_moved_querier_t>(), 23 * word);
        assert_eq!(
            core::mem::size_of::<z_querier_options_t>(),
            options_layout()[8]
        );
        // The token and source-info tail is the unstable API's.
        assert_eq!(
            core::mem::size_of::<z_querier_get_options_t>(),
            if cfg!(feature = "unstable-api") {
                5 * word
            } else {
                3 * word
            }
        );
    }

    /// Every offset in `z_querier_options_t`, because a C caller fills this
    /// struct field by field through pico's header and a slip is silent.
    #[test]
    fn querier_options_offsets_match_pico() {
        let [target, consolidation, congestion, express, allowed, priority, timeout, accept, _] =
            options_layout();
        #[cfg(not(feature = "locality-options-query"))]
        let _ = allowed;
        let o = z_querier_options_t {
            encoding: core::ptr::null_mut(),
            target: 0,
            consolidation: z_query_consolidation_t { mode: 0 },
            congestion_control: 0,
            is_express: false,
            #[cfg(feature = "locality-options-query")]
            allowed_destination: crate::locality::Z_LOCALITY_ANY,
            priority: 0,
            timeout_ms: 0,
            accept_replies: 0,
        };
        let base = &o as *const _ as usize;
        assert_eq!(&o.encoding as *const _ as usize - base, 0);
        assert_eq!(&o.target as *const _ as usize - base, target);
        assert_eq!(&o.consolidation as *const _ as usize - base, consolidation);
        assert_eq!(
            &o.congestion_control as *const _ as usize - base,
            congestion
        );
        assert_eq!(&o.is_express as *const _ as usize - base, express);
        #[cfg(feature = "locality-options-query")]
        assert_eq!(&o.allowed_destination as *const _ as usize - base, allowed);
        assert_eq!(&o.priority as *const _ as usize - base, priority);
        assert_eq!(&o.timeout_ms as *const _ as usize - base, timeout);
        assert_eq!(&o.accept_replies as *const _ as usize - base, accept);
    }

    /// A defaulted querier must describe the SAME query a defaulted `z_get`
    /// does. They are two spellings of one operation, so a divergence here
    /// would make `z_querier_get` and `z_get` behave differently for a program
    /// that defaulted both.
    #[test]
    fn querier_defaults_agree_with_get_defaults() {
        let mut q = z_querier_options_t {
            encoding: core::ptr::null_mut(),
            target: 99,
            consolidation: z_query_consolidation_t { mode: 99 },
            congestion_control: 99,
            is_express: true,
            #[cfg(feature = "locality-options-query")]
            allowed_destination: 99,
            priority: 99,
            timeout_ms: 99,
            accept_replies: 99,
        };
        let mut g: crate::get::z_get_options_t = unsafe { core::mem::zeroed() };
        unsafe {
            z_querier_options_default(&mut q);
            crate::get::z_get_options_default(&mut g);
        }
        assert_eq!(q.target, g.target);
        assert_eq!(q.consolidation.mode, g.consolidation.mode);
        assert_eq!(q.congestion_control, g.congestion_control);
        assert_eq!(q.is_express, g.is_express);
        assert_eq!(q.priority, g.priority);
        assert_eq!(q.timeout_ms, g.timeout_ms);
        assert_eq!(q.accept_replies, g.accept_replies);
        #[cfg(feature = "locality-options-query")]
        assert_eq!(q.allowed_destination, g.allowed_destination);
    }
    /// The options `z_querier_options_default` writes state what a NULL pointer does, the query a
    /// defaulted `z_get` states: one statement of the defaults. Each field set is read from its
    /// own. Turned red by a default the querier reads apart from a get's.
    #[test]
    fn a_null_queriers_shape_is_the_default_options_shape() {
        let mut options: z_querier_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: `options` is a live, writable struct.
        unsafe { z_querier_options_default(&mut options) };
        let shape = |query: &QueryAsk<'_>| {
            (
                query.parts.target,
                query.parts.consolidation,
                query.parts.timeout_ms,
                query.parts.anyke,
                query.parts.qos,
                query.allowed_destination,
            )
        };
        let mut defaults = QueryAsk::PLAIN;
        crate::get::state_defaults(&mut defaults);
        let mut read = QueryAsk::PLAIN;
        crate::get::state_query!(&mut read, &options).expect("values the enums name");
        assert_eq!(shape(&read), shape(&defaults));
        options.timeout_ms = 77;
        options.target = crate::get::Z_QUERY_TARGET_ALL_COMPLETE;
        options.is_express = true;
        let mut set = QueryAsk::PLAIN;
        crate::get::state_query!(&mut set, &options).expect("values the enums name");
        assert_eq!(set.parts.timeout_ms, 77);
        assert_eq!(
            set.parts.target,
            Some(wz_session_core::query_mode::QueryTarget::AllComplete)
        );
        assert!(set.parts.qos.is_express());
    }
}

/// A querier's handle, written whole into its block, on a session of the cooperative engine.
#[cfg(all(test, feature = "peer"))]
mod handle_tests {
    use super::*;
    use crate::result::Z_ERR_NULL;
    use crate::session::z_querier_keyexpr;
    #[cfg(feature = "link-tcp")]
    use crate::session::{
        engine_held, listening_on_loopback, session_handle, z_close, z_session_drop,
        z_session_loan, z_session_loan_mut, z_session_move,
    };

    /// A querier's global id is its session's zid and the eid its filter's row keeps, which no other
    /// querier of the session shares; a null pointer and a querier whose session is gone read as
    /// the null id. Turned red by an id whose zid is not the engine's the querier holds, or whose
    /// eid is not its row's (`FilterHandle::global_id`), and by a door that says an id of no
    /// entity (`entity_id_of`'s null arm).
    #[cfg(all(feature = "link-tcp", feature = "query", feature = "unstable-api"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its sockets, which the interpreter does not have"
    )]
    fn a_queriers_id_is_its_rows_and_null_once_its_session_is_gone() {
        use crate::session::z_querier_id;
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned_session = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let zid = unsafe { crate::zid::z_info_zid(loaned_session) };
        let declare = |key: &str| {
            let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
            // SAFETY: an owned querier is plain words, all zero for the null one.
            let mut owned: z_owned_querier_t = unsafe { core::mem::zeroed() };
            // SAFETY: every pointer is live; null options are pico's defaults.
            let code = unsafe {
                z_declare_querier(loaned_session, &mut owned, &caller, core::ptr::null_mut())
            };
            assert_eq!(code, Z_OK);
            owned
        };
        let mut first = declare("demo/id/first");
        let mut second = declare("demo/id/second");
        let id_of = |owned: &z_owned_querier_t| {
            // SAFETY: each querier stands until it is let go of below, and its block is its loan.
            let id = unsafe { z_querier_id(core::ptr::from_ref(owned).cast()) };
            (id.zid.id, id.eid)
        };
        let (one, other) = (id_of(&first), id_of(&second));
        assert_eq!(one.0, zid.id, "the session's zid");
        assert_eq!(other.0, zid.id, "the session's zid");
        assert_ne!(one.1, 0, "an entity's eid, not the null id's");
        assert_ne!(one.1, other.1, "each querier its own");
        let null = ([0; crate::zid::Z_ID_SIZE], 0);
        // SAFETY: a null pointer is a querier of no entity.
        let none = unsafe { z_querier_id(core::ptr::null()) };
        assert_eq!((none.zid.id, none.eid), null, "a null pointer");
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
        assert_eq!(id_of(&first), null, "once the session is gone");
        // SAFETY: the queriers declared above, each let go of once here.
        unsafe {
            z_querier_drop(z_querier_move(&mut first));
            z_querier_drop(z_querier_move(&mut second));
        }
    }

    /// A publisher and a querier on a key not in canon form, which only a view made unchecked
    /// holds, are declared on the text as the key holds it, as zenoh-pico declares the text a key
    /// holds: `z_publisher_keyexpr` and `z_querier_keyexpr` lend that text, which the
    /// declaration each names on the wire covers whole. Turned red by a door that judges or
    /// rewrites the text where it is declared.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_key_not_in_canon_form_is_declared_and_lent_as_given() {
        use crate::pubsub::{
            z_declare_publisher, z_owned_publisher_t, z_publisher_loan, z_publisher_move,
            z_undeclare_publisher,
        };
        use crate::session::z_publisher_keyexpr;
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned_session = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle =
            unsafe { session_handle(loaned_session) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let shared = EngineHold::as_ref(&engine);
        let text = "demo/$*$*/given";
        let caller = z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len());
        // SAFETY: zeroed blocks are null entities.
        let (mut publisher, mut querier): (z_owned_publisher_t, z_owned_querier_t) =
            unsafe { (core::mem::zeroed(), core::mem::zeroed()) };
        // SAFETY: every pointer is live; null options are pico's defaults.
        unsafe {
            assert_eq!(
                z_declare_publisher(loaned_session, &mut publisher, &caller, core::ptr::null()),
                Z_OK
            );
            assert_eq!(
                z_declare_querier(loaned_session, &mut querier, &caller, core::ptr::null_mut()),
                Z_OK
            );
        }
        // SAFETY: the publisher is live, a loan of its own block.
        let loaned_publisher = unsafe { z_publisher_loan(&publisher) };
        let loaned_querier = core::ptr::from_ref(&querier).cast::<z_loaned_querier_t>();
        // SAFETY: both entities stand until their undeclarations below, and so do their rows.
        unsafe {
            for lent in [
                z_publisher_keyexpr(loaned_publisher),
                z_querier_keyexpr(loaned_querier),
            ] {
                assert_eq!(
                    crate::keyexpr::keyexpr_str(lent),
                    Some(text),
                    "lent as given"
                );
                let wire = crate::keyexpr::wire_key_of(&*lent, shared);
                assert_ne!(wire.mapping_id, 0, "named on the wire by the declaration");
                assert_eq!(
                    wire.names_in(text),
                    (wire.mapping_id, None),
                    "the declaration covers the whole text"
                );
            }
            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
                Z_OK
            );
            assert_eq!(z_undeclare_querier(z_querier_move(&mut querier)), Z_OK);
        }
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// What `z_querier_keyexpr` lends is the key the querier's filter's row keeps, in the row's own
    /// words: its bytes, not the caller's, named on the wire by the declaration made for the whole
    /// key; the block holds no count of the engine; once the session is closed the loan stands and
    /// a get is refused with `Z_ERR_SESSION_CLOSED`, and the undeclaration still answers `Z_OK`,
    /// takes no count and leaves the block null.
    ///
    /// Turned red by a handle not written into the block (`door::declare_entity`), a loan that lies
    /// anywhere but the row's words or names no declaration, a loan that goes with the close
    /// (`FilterHandle::loaned_keyexpr`), or a block that counts the engine (`EntityHandle::of`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_queriers_lent_key_lies_in_its_filters_row_and_its_block_counts_no_engine() {
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned_session = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle =
            unsafe { session_handle(loaned_session) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let shared = EngineHold::as_ref(&engine);
        let before = EngineHold::holders(&engine);
        let key = "demo/lent/querier";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        // SAFETY: a zeroed block is a null querier.
        let mut owned: z_owned_querier_t = unsafe { core::mem::zeroed() };
        // SAFETY: every pointer is live; null options are pico's defaults.
        let code = unsafe {
            z_declare_querier(loaned_session, &mut owned, &caller, core::ptr::null_mut())
        };
        assert_eq!(code, Z_OK);
        assert_eq!(
            EngineHold::holders(&engine),
            before,
            "the block holds no count of the engine"
        );
        let loaned = core::ptr::from_ref(&owned).cast::<z_loaned_querier_t>();
        // SAFETY: the loan is live until the querier is undeclared below, and the row the loan
        // names stands while the querier does.
        unsafe {
            let lent = z_querier_keyexpr(loaned);
            assert_eq!(crate::keyexpr::keyexpr_str(lent), Some(key));
            assert_ne!(
                (*lent)._start,
                key.as_ptr(),
                "the row's text, not the caller's"
            );
            let held = filtered_at(loaned.cast()).expect("declared").entity();
            let words = held.key_loan(&engine).expect("the filter's words");
            assert_eq!(
                lent.cast::<usize>(),
                words.as_ptr().cast::<usize>().cast_const(),
                "the loan lies in the filter's row"
            );
            assert_eq!(held.asked_key(), key);
            let wire = crate::keyexpr::wire_key_of(&*lent, shared);
            assert_ne!(wire.mapping_id, 0, "named on the wire by the declaration");
            assert_eq!(
                wire.names_in(key),
                (wire.mapping_id, None),
                "the declaration covers the whole key"
            );
            assert_eq!(held.owner(), GetsOwner::of_filter(held.id()));
        }

        // SAFETY: the session is live and owned by this frame, closed once here.
        let code = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(code, Z_OK);
        // SAFETY: as above: the querier stands until its undeclaration below.
        unsafe {
            assert_eq!(
                crate::keyexpr::keyexpr_str(z_querier_keyexpr(loaned)),
                Some(key),
                "a closed session's querier keeps its key"
            );
            let mut status = crate::matching::z_matching_status_t { matching: true };
            assert_eq!(z_querier_get_matching_status(loaned, &mut status), Z_OK);
            assert!(!status.matching, "and matches nothing");
            let mut reply: crate::get::z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                crate::get::z_closure_reply(&mut reply, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_querier_get(
                    loaned,
                    c"".as_ptr(),
                    crate::get::z_closure_reply_move(&mut reply),
                    core::ptr::null_mut(),
                ),
                Z_ERR_SESSION_CLOSED
            );
        }
        let held = EngineHold::holders(&engine);
        // SAFETY: the querier declared above, a moved querier being its owned one.
        let code = unsafe { z_undeclare_querier(z_querier_move(&mut owned)) };
        assert_eq!(code, Z_OK, "pico's querier asks nothing of its session");
        assert_eq!(
            EngineHold::holders(&engine),
            held,
            "the release takes no count"
        );
        // SAFETY: the block is live.
        assert!(!unsafe { z_internal_querier_check(&owned) }, "a null block");
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A querier's gets ask with what its declaration stated, read off its filter's row: its
    /// target, the consolidation it names, its timeout, whether it accepts replies on any key, its
    /// QoS and its destination, and the encoding it was declared with, whose schema the row keeps.
    /// Turned red by a declaration that keeps the shape anywhere but the row (the word
    /// `querier_asks` makes of it), or a schema the row is not handed.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_queriers_gets_ask_with_what_its_row_keeps() {
        use crate::encoding::{
            z_encoding_from_str, z_encoding_loan_mut, z_encoding_move,
            z_encoding_set_schema_from_str, z_owned_encoding_t,
        };
        let made = || {
            // SAFETY: a block of this frame, written by the doors below, and NUL-terminated texts.
            unsafe {
                let mut encoding: z_owned_encoding_t = core::mem::zeroed();
                assert_eq!(
                    z_encoding_from_str(&mut encoding, c"text/plain".as_ptr()),
                    Z_OK
                );
                assert_eq!(
                    z_encoding_set_schema_from_str(
                        z_encoding_loan_mut(&mut encoding),
                        c"utf8".as_ptr()
                    ),
                    Z_OK
                );
                encoding
            }
        };
        let mut twin = made();
        // SAFETY: the block holds an encoding of its own, taken once here.
        let twin =
            unsafe { crate::encoding::take_moved_encoding(z_encoding_move(&mut twin).cast()) }
                .expect("an encoding");
        let shape = |query: &QueryAsk<'_>| {
            (
                query.parts.target,
                query.parts.consolidation,
                query.parts.timeout_ms,
                query.parts.anyke,
                query.parts.qos,
                query.allowed_destination,
            )
        };
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned_session = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle =
            unsafe { session_handle(loaned_session) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let key = "demo/shape/querier";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        let mut encoding = made();
        // SAFETY: a zeroed options value the default writes over.
        let mut options: z_querier_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: a live options value.
        unsafe { z_querier_options_default(&mut options) };
        // SAFETY: a live owned encoding of this frame, moved into the declaration below.
        options.encoding = unsafe { z_encoding_move(&mut encoding) }.cast();
        options.target = crate::get::Z_QUERY_TARGET_ALL;
        options.consolidation = z_query_consolidation_t {
            mode: crate::get::Z_CONSOLIDATION_MODE_MONOTONIC,
        };
        options.timeout_ms = 4_321;
        options.accept_replies = crate::reply_keyexpr::Z_REPLY_KEYEXPR_ANY;
        options.priority = 2;
        options.is_express = true;
        let mut stated = QueryAsk::PLAIN;
        crate::get::state_query!(&mut stated, &options).expect("values the enums name");
        // SAFETY: a zeroed block is a null querier.
        let mut owned: z_owned_querier_t = unsafe { core::mem::zeroed() };
        // SAFETY: every pointer is live; the options' encoding is moved into the declaration.
        let code = unsafe { z_declare_querier(loaned_session, &mut owned, &caller, &mut options) };
        assert_eq!(code, Z_OK);
        let loaned = core::ptr::from_ref(&owned).cast::<z_loaned_querier_t>();
        {
            // SAFETY: declared above, standing until its undeclaration below.
            let held = unsafe { filtered_at(loaned.cast()) }
                .expect("declared")
                .entity();
            let mut asked = QueryAsk::PLAIN;
            held.ask_into(&engine, &mut asked);
            assert_eq!(shape(&asked), shape(&stated));
            assert_eq!(asked.parts.timeout_ms, 4_321, "CONTROL: the stated timeout");
            let kept = held.asked_encoding(&engine).expect("declared with one");
            assert_eq!(kept.packed_id, twin.view().packed_id);
            assert_eq!(kept.schema, Some(b"utf8".as_slice()));
        }
        // SAFETY: the querier declared above, a moved querier being its owned one.
        assert_eq!(
            unsafe { z_undeclare_querier(z_querier_move(&mut owned)) },
            Z_OK
        );
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A querier kept past its session keeps none of its engine: the session's drop drops the
    /// engine, and then its key is lent as zenoh-pico's querier lends its own, a get is refused with `Z_ERR_SESSION_CLOSED` as pico's get
    /// through a querier answers with no session, its closure let go of, a matching status is
    /// refused with `Z_ERR_SESSION_CLOSED`, and the undeclaration answers `Z_OK`, as zenoh-pico's
    /// does, and leaves the block null. Turned red by a handle that counts the engine
    /// (`EngineHold::weak` in `door::write_handle`): the engine then stands past the session's
    /// drop; and by a key lent of a held engine alone (`FilterHandle::loaned_keyexpr`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_querier_kept_past_its_session_keeps_none_of_its_engine() {
        use crate::matching::z_matching_status_t;

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned_session = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle =
            unsafe { session_handle(loaned_session) }.expect("an open session has its handle");
        let engine = EngineHold::weak(engine_held(handle));
        let key = "demo/past/querier";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        // SAFETY: a zeroed block is a null querier.
        let mut owned: z_owned_querier_t = unsafe { core::mem::zeroed() };
        // SAFETY: every pointer is live; null options are pico's defaults; the querier is let go
        // of once, through its moved owned value.
        unsafe {
            assert_eq!(
                z_declare_querier(loaned_session, &mut owned, &caller, core::ptr::null_mut()),
                Z_OK
            );
            let loaned = core::ptr::from_ref(&owned).cast::<z_loaned_querier_t>();
            assert!(
                !z_querier_keyexpr(loaned).is_null(),
                "CONTROL: the querier lends its key while its session stands"
            );
            z_session_drop(z_session_move(&mut session));
            assert!(
                engine.hold().is_none(),
                "the session's drop dropped its engine"
            );
            assert_eq!(
                crate::keyexpr::keyexpr_str(z_querier_keyexpr(loaned)),
                Some(key),
                "the querier's key is its own"
            );
            let mut reply: crate::get::z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                crate::get::z_closure_reply(&mut reply, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_querier_get(
                    loaned,
                    c"".as_ptr(),
                    crate::get::z_closure_reply_move(&mut reply),
                    core::ptr::null_mut(),
                ),
                Z_ERR_SESSION_CLOSED
            );
            let mut status = z_matching_status_t { matching: true };
            assert_eq!(
                z_querier_get_matching_status(loaned, &mut status),
                Z_ERR_SESSION_CLOSED
            );
            assert_eq!(z_undeclare_querier(z_querier_move(&mut owned)), Z_OK);
            assert!(!z_internal_querier_check(&owned), "a null block");
        }
    }

    /// A publisher and a querier on one key each hold a write filter of their own: their ids
    /// differ, each lends its key from its own filter's row, and each undeclaration retracts its
    /// own filter and leaves the other standing. Turned red by a declaration body that hands both
    /// entities one filter, or an undeclaration that leaves its filter's row behind.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn each_filtered_entity_declares_with_its_own_filter() {
        use crate::pubsub::{
            z_declare_publisher, z_owned_publisher_t, z_publisher_loan, z_publisher_move,
            z_undeclare_publisher,
        };
        use crate::session::z_publisher_keyexpr;
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned_session = unsafe { z_session_loan(&session) };
        let key = "demo/filtered/both";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        // SAFETY: zeroed blocks are null entities.
        let (mut publisher, mut querier): (z_owned_publisher_t, z_owned_querier_t) =
            unsafe { (core::mem::zeroed(), core::mem::zeroed()) };
        // SAFETY: every pointer is live; null options are pico's defaults.
        unsafe {
            assert_eq!(
                z_declare_publisher(loaned_session, &mut publisher, &caller, core::ptr::null()),
                Z_OK
            );
            assert_eq!(
                z_declare_querier(loaned_session, &mut querier, &caller, core::ptr::null_mut()),
                Z_OK
            );
        }
        // SAFETY: the publisher is live, a loan of its own block.
        let loaned_publisher = unsafe { z_publisher_loan(&publisher) };
        let loaned_querier = core::ptr::from_ref(&querier).cast::<z_loaned_querier_t>();
        // SAFETY: both entities stand until their undeclarations below.
        let (engine, publisher_filter_id, querier_filter_id) = unsafe {
            let publisher = filtered_at(loaned_publisher.cast()).expect("declared");
            let querier = filtered_at(loaned_querier.cast()).expect("declared");
            (
                publisher.engine().expect("its session stands"),
                publisher.entity().id(),
                querier.entity().id(),
            )
        };
        assert_ne!(publisher_filter_id, querier_filter_id, "a filter each");
        // SAFETY: as above.
        unsafe {
            let (lent_publisher, lent_querier) = (
                z_publisher_keyexpr(loaned_publisher),
                z_querier_keyexpr(loaned_querier),
            );
            assert_eq!(crate::keyexpr::keyexpr_str(lent_publisher), Some(key));
            assert_eq!(crate::keyexpr::keyexpr_str(lent_querier), Some(key));
            assert_ne!(
                lent_publisher.cast::<u8>(),
                lent_querier.cast::<u8>(),
                "each key is lent from its own filter's row"
            );
            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
                Z_OK
            );
        }
        assert!(
            engine.filter_key_loan(publisher_filter_id).is_none(),
            "the publisher's filter went with it"
        );
        assert!(
            engine.filter_key_loan(querier_filter_id).is_some(),
            "the querier's filter stands"
        );
        // SAFETY: the querier stands until its undeclaration here.
        unsafe {
            assert_eq!(
                crate::keyexpr::keyexpr_str(z_querier_keyexpr(loaned_querier)),
                Some(key)
            );
            assert_eq!(z_undeclare_querier(z_querier_move(&mut querier)), Z_OK);
        }
        assert!(
            engine.filter_key_loan(querier_filter_id).is_none(),
            "the querier's filter went with it"
        );
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A null loan names no querier at any door: no key is lent, no filter is read, and a get is
    /// refused with `Z_ERR_NULL`; a block of zero bits is a null querier. Turned red by a
    /// `filtered_at` that reads a block whose first word is null as a handle.
    #[test]
    fn a_null_loan_or_a_zeroed_block_names_no_querier() {
        // SAFETY: a zeroed block is a null querier, read here only through its first word.
        let zeroed: z_owned_querier_t = unsafe { core::mem::zeroed() };
        // SAFETY: null, and a live zeroed block.
        unsafe {
            assert!(filtered_at(core::ptr::null()).is_none());
            assert!(filtered_at(core::ptr::from_ref(&zeroed).cast()).is_none());
            assert!(z_querier_keyexpr(core::ptr::null()).is_null());
            assert_eq!(
                with_filter(core::ptr::null(), |filter| filter.err()),
                Some(Z_ERR_NULL)
            );
            let mut reply: crate::get::z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                crate::get::z_closure_reply(&mut reply, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_querier_get(
                    core::ptr::null(),
                    c"".as_ptr(),
                    crate::get::z_closure_reply_move(&mut reply),
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL
            );
        }
    }
}

/// The publisher's and the querier's doors are rows of the one declaration body: refused for no
/// session, each takes the options' moved encoding (pico steals it before anything can fail) and
/// leaves its owned block null.
#[cfg(test)]
mod declare_row_tests {
    use super::*;
    use crate::pubsub::{
        z_declare_publisher, z_owned_publisher_t, z_publisher_options_default,
        z_publisher_options_t,
    };
    use crate::result::Z_ERR_NULL;

    const STALE: *mut c_void = core::ptr::without_provenance_mut::<c_void>(0xAA);

    /// An owned encoding a refused door is handed moved.
    fn moved_encoding() -> crate::encoding::z_owned_encoding_t {
        let mut encoding = crate::encoding::z_owned_encoding_t::null_value();
        // SAFETY: a live encoding block and a NUL-terminated text.
        let rc = unsafe {
            crate::encoding::z_encoding_from_str(&mut encoding, c"text/plain;s".as_ptr())
        };
        assert_eq!(rc, Z_OK);
        assert!(!crate::encoding::spent(&encoding), "CONTROL: it holds one");
        encoding
    }

    /// Turned red by a publisher kind that reads the session before it takes the options' encoding:
    /// the encoding's schema stays; or by a body that does not null the block first.
    #[test]
    fn a_refused_publisher_takes_its_moved_encoding_and_leaves_its_block_null() {
        let mut encoding = moved_encoding();
        // SAFETY: a zeroed options value the default writes over.
        let mut options: z_publisher_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: a live options value.
        unsafe { z_publisher_options_default(&mut options) };
        options.encoding = core::ptr::from_mut(&mut encoding).cast();
        let mut out = z_owned_publisher_t {
            handle: STALE,
            _pad: [STALE; 3],
        };
        // SAFETY: a null session and key; live block and options.
        let rc = unsafe {
            z_declare_publisher(core::ptr::null(), &mut out, core::ptr::null(), &options)
        };
        assert_eq!(rc, Z_ERR_NULL, "no session");
        assert!(
            crate::encoding::spent(&encoding),
            "the moved encoding was taken"
        );
        assert!(out.handle.is_null() && out._pad.iter().all(|word| word.is_null()));
    }

    /// Turned red by a querier kind that reads the session before it takes the options' encoding:
    /// the encoding's schema stays.
    #[test]
    fn a_refused_querier_takes_its_moved_encoding_and_leaves_its_block_null() {
        let mut encoding = moved_encoding();
        // SAFETY: a zeroed options value the default writes over.
        let mut options: z_querier_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: a live options value.
        unsafe { z_querier_options_default(&mut options) };
        options.encoding = core::ptr::from_mut(&mut encoding).cast();
        let mut out = z_owned_querier_t {
            handle: STALE,
            _pad: [STALE; 22],
        };
        // SAFETY: a null session and key; live block and options.
        let rc = unsafe {
            z_declare_querier(core::ptr::null(), &mut out, core::ptr::null(), &mut options)
        };
        assert_eq!(rc, Z_ERR_NULL, "no session");
        assert!(
            crate::encoding::spent(&encoding),
            "the moved encoding was taken"
        );
        assert!(out.handle.is_null() && out._pad.iter().all(|word| word.is_null()));
    }

    /// A publisher or a querier with no handle to write is refused before its kind is asked, its
    /// options' moved encoding taken as on every other refusal. Turned red by that refusal letting
    /// go of the closure alone.
    #[test]
    fn a_publisher_and_a_querier_with_no_handle_take_their_moved_encoding() {
        let mut encoding = moved_encoding();
        // SAFETY: a zeroed options value the default writes over.
        let mut options: crate::pubsub::z_publisher_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: a live options value.
        unsafe { crate::pubsub::z_publisher_options_default(&mut options) };
        options.encoding = core::ptr::from_mut(&mut encoding).cast();
        // SAFETY: a null session, handle and key; live options.
        let rc = unsafe {
            crate::pubsub::z_declare_publisher(
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
                &options,
            )
        };
        assert_eq!(rc, Z_ERR_NULL);
        assert!(
            crate::encoding::spent(&encoding),
            "the publisher's was taken"
        );

        let mut encoding = moved_encoding();
        // SAFETY: a zeroed options value the default writes over.
        let mut options: z_querier_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: a live options value.
        unsafe { z_querier_options_default(&mut options) };
        options.encoding = core::ptr::from_mut(&mut encoding).cast();
        // SAFETY: as above.
        let rc = unsafe {
            z_declare_querier(
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
                &mut options,
            )
        };
        assert_eq!(rc, Z_ERR_NULL);
        assert!(crate::encoding::spent(&encoding), "the querier's was taken");
    }
}
