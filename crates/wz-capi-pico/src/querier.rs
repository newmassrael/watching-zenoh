// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The QUERIER plane — pico's declared-once, get-many counterpart to the
//! publisher.
//!
//! ## Why the whole family, and why now
//!
//! Two independent measurements pointed here. Upstream's `z_get_lat.c` — the
//! canonical latency benchmark — was **five** exports from linking, all of them
//! this family. And R311y527 shipped the publisher-side matching plane whole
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
//! triple against the face registry, and `z_querier_get` delegates to the very
//! body `z_get` uses (`crate::get::issue_get`). Restating the get instead of
//! sharing it would have put the `_anyke` selector normalisation and the
//! receive-side reply gate in two places, and those two must agree or a reply is
//! silently dropped.
//!
//! ## The 184-byte handle
//!
//! `z_owned_querier_t` is 184 B in pico's header — measured, not guessed — and a
//! C program stack-allocates that. wz stores one pointer and pads the rest, the
//! same handle model the rest of this crate uses; the size is what has to match,
//! not the contents, because every field is reached through an exported
//! accessor.

use core::ffi::{c_char, c_void};
use core::ptr::{addr_of_mut, NonNull};
use wz_capi_port::lodge::Strong;

use wz_capi_port::cancellation::{CancellationToken, TokenRef};
use wz_capi_port::FilterPlane;

use crate::abi::{handle_at, impl_handle_ownership7, z_loaned_keyexpr_t, z_moved_bytes_t};
use crate::ffi::guarded;
use crate::get::{z_moved_closure_reply_t, GetFrom, GetMoved, GetShape, GetSource};
use crate::get::{
    z_query_consolidation_t, z_query_target_t, Z_CONSOLIDATION_MODE_AUTO,
    Z_QUERY_TARGET_BEST_MATCHING,
};
use crate::keyexpr::declared_of;
use crate::matching::{
    declare_on_filter, z_matching_status_t, z_moved_closure_matching_status_t,
    z_owned_matching_listener_t,
};
// A build of one engine calls the engine through its own type, so the port's trait is in scope.
use crate::object_slot::{entity_engine, Answering};
#[cfg(not(feature = "engine-tokio"))]
use crate::prelude::*;
use crate::qos::{Z_CONGESTION_CONTROL_BLOCK, Z_PRIORITY_DEFAULT};
use crate::reply_keyexpr::{z_reply_keyexpr_t, Z_REPLY_KEYEXPR_MATCHING_QUERY};
use crate::result::{ZResult, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_OK};
use crate::session::z_loaned_session_t;
use crate::write_filter::{FilterOn, FilteredKey, PicoSession};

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
    /// Only with `local-queryable` (`Z_FEATURE_LOCAL_QUERYABLE`), between
    /// `is_express` and `priority` as pico declares it, which moves `priority`
    /// from 24 to 28 and leaves the size at 48.
    #[cfg(feature = "local-queryable")]
    pub allowed_destination: crate::locality::z_locality_t,
    pub priority: crate::qos::z_priority_t,
    pub timeout_ms: u64,
    pub accept_replies: z_reply_keyexpr_t,
}

crate::locality::locality_option_field!(
    z_querier_options_t,
    allowed_destination,
    "local-queryable"
);

/// pico `z_querier_get_options_t` (`api/types.h:290-297`), 40 B measured.
///
/// The `cancellation_token` / `source_info` tail exists when the build has
/// `unstable-api` (`Z_FEATURE_UNSTABLE_API` defined, as in the reference build;
/// without it the struct is the 24 B head). Both are HONOURED — `source_info`
/// since R311y562, `cancellation_token` since R311y575, which is also when it
/// stopped being a `c_void` that leaked one token per get. The two entry points
/// describe the same query and share `crate::get::issue_get`, so the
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

crate::option_fields::unstable_option_fields!(z_querier_get_options_t {
    source_info: *mut crate::pubsub::z_source_info_t = core::ptr::null_mut(),
});

impl z_querier_get_options_t {
    /// The token the caller handed over, taken, as [`crate::get::z_get_options_t`]'s.
    ///
    /// # Safety
    /// The field must be null or a moved token this crate produced.
    #[cfg(feature = "unstable-api")]
    unsafe fn take_cancellation_token(&self) -> Option<Strong<CancellationToken>> {
        crate::cancellation::take_moved_cancellation_token(self.cancellation_token)
    }

    #[cfg(not(feature = "unstable-api"))]
    unsafe fn take_cancellation_token(&self) -> Option<Strong<CancellationToken>> {
        None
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

/// Default querier options (pico `z_querier_options_default`,
/// `src/api/api.c`). Mirrors `z_get_options_default` field for field — the two
/// describe the same query, so a divergence between them would make
/// `z_querier_get` and `z_get` behave differently for the same program.
#[no_mangle]
pub unsafe extern "C" fn z_querier_options_default(options: *mut z_querier_options_t) {
    if options.is_null() {
        return;
    }
    *options = z_querier_options_t {
        encoding: core::ptr::null_mut(),
        target: Z_QUERY_TARGET_BEST_MATCHING,
        consolidation: z_query_consolidation_t {
            mode: Z_CONSOLIDATION_MODE_AUTO,
        },
        congestion_control: Z_CONGESTION_CONTROL_BLOCK,
        is_express: false,
        #[cfg(feature = "local-queryable")]
        allowed_destination: crate::locality::Z_LOCALITY_ANY,
        priority: Z_PRIORITY_DEFAULT,
        // 0 means "use the library default", never "infinite" — the same
        // convention `z_get_options_default` documents.
        timeout_ms: 0,
        accept_replies: Z_REPLY_KEYEXPR_MATCHING_QUERY,
    };
}

/// Default per-get options (pico `z_querier_get_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_querier_get_options_default(options: *mut z_querier_get_options_t) {
    if options.is_null() {
        return;
    }
    *options = z_querier_get_options_t {
        payload: core::ptr::null_mut(),
        encoding: core::ptr::null_mut(),
        attachment: core::ptr::null_mut(),
        #[cfg(feature = "unstable-api")]
        cancellation_token: core::ptr::null_mut(),
        #[cfg(feature = "unstable-api")]
        source_info: core::ptr::null_mut(),
    };
}

impl GetShape {
    /// The shape a querier's `options` state, or [`GetShape::defaults`] for NULL, which
    /// [`z_querier_options_default`] writes too.
    ///
    /// # Safety
    /// `options` must be null or valid.
    unsafe fn of_querier(options: *const z_querier_options_t) -> Self {
        let Some(options) = options.as_ref() else {
            return Self::defaults();
        };
        Self {
            target: options.target,
            consolidation: options.consolidation.mode,
            timeout_ms: options.timeout_ms,
            accept_replies: options.accept_replies,
            qos: crate::get::PicoQueryQos {
                congestion_control: options.congestion_control,
                priority: options.priority,
                is_express: options.is_express,
                destination: options.allowed_destination(),
            },
        }
    }
}

// --- handle ----------------------------------------------------------------

/// Behind a `z_owned_querier_t`: the declared keyexpr and the options every get
/// through it inherits. It lies in a place of its session's, whose lender holds the session's
/// engine to ask them on (`crate::object_slot::entity_engine`).
pub(crate) struct QuerierState {
    /// The session's engine on the tokio engine, whose places are its pools' and hold none.
    #[cfg(feature = "engine-tokio")]
    shared: crate::session::EngineHold,
    /// pico's write filter for this querier, which decides whether a get is SENT, and which its
    /// matching listeners are declared on and retracted with; the querier's key, which the
    /// session's record of the filter keeps with the whole-key declaration pico makes for it,
    /// retracted after the filter's Interest, as the publisher's is; and the `eid` half of the
    /// global id `z_querier_id` reports.
    entity: FilteredKey,
    /// The loan `z_querier_keyexpr` hands back, from the record ([`FilteredKey::lend`]); bound
    /// once the state sits at its final address.
    loaned_keyexpr: crate::abi::z_loaned_keyexpr_t,
    /// What the loan names besides the key's text, in the state with the session it names.
    record: crate::keyexpr::RecordKey,
    /// How every get through it asks, its request QoS included: pico's
    /// `z_querier_get_options_t` carries no QoS fields, so the per-get call has nothing to
    /// override them with, and this is where they live.
    shape: GetShape,
    /// The encoding the querier was declared with: the DEFAULT encoding of a
    /// get's value, which the get's own encoding overrides. pico keeps it in the
    /// querier (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `querier->_encoding = encoding == NULL ? _z_encoding_null() : _z_encoding_steal(encoding);`)
    /// and a get without one of its own sends with it (`vendor/zenoh-pico/src/api/api.c` @
    /// `&querier->_encoding);  // it is safe to use alias`). Kept as it was moved in, and lent
    /// to each get that names none.
    encoding: Option<crate::encoding::OwnedEncoding>,
    /// Cancels the gets this querier still has pending when it is undeclared, as pico's
    /// `_z_unregister_pending_queries_from_querier` does. Every get takes it, unless the program
    /// gave that get a token of its own. It lies in the querier's place, and each get's fan is
    /// registered on it there.
    cancel: CancellationToken,
    /// The links every get through it is limited to (`zext_declare_querier_on_links`), which its
    /// door admitted by the session's policy: every link for a querier `z_declare_querier` made.
    #[cfg(feature = "switch-doors")]
    links: wz_session_core::link_restriction::LinkRestriction,
}

/// A querier reaches its session's engine through its place, whose lender keeps the one count.
impl crate::object_slot::SessionEntity for QuerierState {
    #[cfg(not(feature = "engine-tokio"))]
    type Placed = Answering<QuerierState>;

    #[cfg(feature = "engine-tokio")]
    fn kept_engine(&self) -> &crate::session::EngineHold {
        &self.shared
    }
}

/// Point the cached loan of the querier at `state` at the key the session's record keeps, naming
/// the engine where the querier reaches it, once placed.
///
/// # Safety
/// `state` is a live querier filled in a place
/// [`Slot::take_entity`](crate::object_slot::Slot::take_entity) took, read through the pointer it
/// was filled at, and its owner holds it.
unsafe fn bind_querier(state: *mut QuerierState) {
    // SAFETY: the caller's.
    let engine = unsafe { entity_engine(state) };
    // SAFETY: the caller's: the state is live and its owner holds it; the key and the record are
    // fields of their own, apart from the engine's count.
    unsafe {
        let loan = (*state)
            .entity
            .lend(engine, &mut *addr_of_mut!((*state).record));
        addr_of_mut!((*state).loaned_keyexpr).write(loan);
    }
}

impl QuerierState {
    /// The `eid` half of the global id `z_querier_id` reports.
    #[cfg(feature = "unstable-api")]
    pub(crate) fn entity_id(&self) -> wz_session_core::wire_id::EntityId {
        self.entity.eid
    }

    /// The cached borrow `z_querier_keyexpr` hands back.
    pub(crate) fn loaned_keyexpr(&self) -> *const crate::abi::z_loaned_keyexpr_t {
        &self.loaned_keyexpr as *const crate::abi::z_loaned_keyexpr_t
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

/// Let go of a querier: its pending gets are cancelled, as pico's
/// `_z_unregister_pending_queries_from_querier` does, and the release waits for their reply
/// callbacks to finish and their closures to be dropped, as pico's `_z_sync_group_wait` does. The
/// gets' closures are counted in the querier's place (`crate::object_slot::Answering`), which goes
/// back with the last of the querier and them.
///
/// # Safety
/// `h` must be a live handle a querier's slot was filled for, let go of once.
unsafe fn free_querier(h: *mut c_void) {
    let state = h as *mut QuerierState;
    (*state).cancel.cancel();
    crate::object_slot::closures_of::<_, ()>(state).wait_none();
    // Its write filter and the listeners on it, then its key's record, before the state goes.
    (*state).entity.retract(entity_engine(state));
    crate::object_slot::retire_entity::<_, ()>(state);
}

impl_handle_ownership7!(
    z_owned_querier_t,
    z_loaned_querier_t,
    z_moved_querier_t,
    free_querier,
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
/// ([`crate::door::declare`]). Consumes the options' moved encoding, which pico steals at declare,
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
    crate::door::declare(
        &QUERIER,
        zs,
        querier.cast(),
        keyexpr,
        core::ptr::null_mut(),
        options.cast_const().cast(),
    )
}

/// [`z_declare_querier`], every get through the querier limited to the set of links `links` its
/// door admitted, or refused with the code that admission answered: the owned block left null
/// and the options' moved encoding let go of, as on every refusal of the declaration, and
/// nothing declared. The set is written into the querier's place before the door returns, so the
/// querier's first get reads it.
///
/// # Safety
/// As [`z_declare_querier`]'s.
#[cfg(feature = "switch-doors")]
pub(crate) unsafe fn declare_querier_on(
    zs: *const z_loaned_session_t,
    querier: *mut z_owned_querier_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *mut z_querier_options_t,
    links: crate::door_links::DoorLinks,
) -> ZResult {
    if querier.is_null() {
        return Z_ERR_NULL;
    }
    let links = match links.admitted() {
        Ok(links) => links,
        Err(code) => {
            // SAFETY: the caller's: `querier` is a writable owned block, and `options` null or
            // valid querier options, whose moved encoding is taken once, here.
            unsafe {
                core::ptr::write_bytes(
                    querier.cast::<u8>(),
                    0,
                    core::mem::size_of::<z_owned_querier_t>(),
                );
                drop(querier_encoding(options));
            }
            return code;
        }
    };
    // SAFETY: the caller's.
    let declared = unsafe { z_declare_querier(zs, querier, keyexpr, options) };
    // A door that stated no set keeps what the declaration gave it: the config's set, or none.
    if declared != Z_OK || !links.is_restricted() {
        return declared;
    }
    // SAFETY: a querier declared just now: its block's first word is its place, a live querier no
    // get has read yet, as its handle is not handed back before this returns.
    let state = unsafe { querier.cast::<*mut QuerierState>().read() };
    // SAFETY: as above.
    unsafe { addr_of_mut!((*state).links).write(links) };
    // Its write filter keeps the set too, so what is read of the filter (where a get goes, the set
    // read back) names the links its gets are asked on.
    // SAFETY: as above: the place holds a live querier, whose lender holds its engine.
    let (filter, engine) = unsafe { ((*state).entity.filter.id(), entity_engine(state)) };
    match engine.limit_write_filter_links(filter, links) {
        Ok(()) => Z_OK,
        Err(refused) => {
            // SAFETY: the querier declared above, let go of once here; the block is left null.
            unsafe { z_querier_drop(z_querier_move(querier)) };
            crate::refusal::refusal_code(refused, crate::refusal::Door::WriteFilter)
        }
    }
}

/// The querier door's row.
static QUERIER: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: false,
    out_bytes: crate::door::out_bytes::<z_owned_querier_t>(),
    declare: crate::door::Declare::Place(declare_querier_row, None),
    background: false,
};

/// The moved encoding of querier options, taken: `None` for NULL options.
///
/// # Safety
/// `options` is null or valid querier options.
unsafe fn querier_encoding(
    options: *const z_querier_options_t,
) -> Option<crate::encoding::OwnedEncoding> {
    if options.is_null() {
        None
    } else {
        crate::encoding::take_moved_encoding((*options).encoding)
    }
}

/// The querier's kind of the declaration body: the options' moved encoding taken, the querier's
/// place taken from its session before anything is declared, so a session with no place left
/// refuses the querier and nothing is declared, then its key and write filter declared and the
/// querier written where it stays.
///
/// # Safety
/// As [`crate::door::declare`]'s, for querier options.
unsafe fn declare_querier_row(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    background: bool,
) -> Result<*mut c_void, ZResult> {
    let options = options.cast::<z_querier_options_t>();
    let encoding = querier_encoding(options);
    let _ = (callback, background);
    // A closed session is met by the declaration; a refusal lets the encoding taken above go.
    let (handle, ke) =
        crate::session::declaration_prologue(zs, keyexpr, crate::session::OnClosed::Declare)?;
    let session = PicoSession::of(handle);
    // pico dereferences `options` only when non-null and otherwise takes the
    // defaults, so a null `options` is a valid default querier — which is
    // exactly what `z_get_lat.c` passes.
    let shape = GetShape::of_querier(options);
    let Some(slot) =
        crate::object_slot::Slot::take_entity(session.engine, crate::object_slot::Kind::Querier)
    else {
        return Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
    };
    // pico declares the querier's whole key
    // (`vendor/zenoh-pico/src/net/primitives.c` @
    // `_Z_CLEAN_RETURN_IF_ERR(_z_declared_keyexpr_declare(zn, &querier->_key, keyexpr), _z_undeclare_querier(querier));`)
    // and its gets are issued on that declaration, then takes its id and makes its write
    // filter, counting QUERYABLES; a target of `ALL_COMPLETE` counts only the ones declared
    // complete (`vendor/zenoh-pico/src/api/api.c` @
    // `querier->_val._target == Z_QUERY_TARGET_ALL_COMPLETE`).
    let filtered = FilteredKey::declare(
        session,
        FilterPlane::Queryables {
            complete_required: shape.target == crate::get::Z_QUERY_TARGET_ALL_COMPLETE,
        },
        ke,
        declared_of(keyexpr),
        shape.qos.destination.allows_local(),
    )?;
    // The set its session's config gives the key, if any, kept by its write filter as a set its
    // door states is (`declare_querier_on`), which then replaces it; a refusal retracts the filter.
    #[cfg(feature = "switch-doors")]
    let links = handle
        .ext
        .entity_links
        .entity_set(ke, wz_session_core::link_restriction::LinkRestriction::Any);
    #[cfg(feature = "switch-doors")]
    if links.is_restricted() {
        session
            .engine
            .limit_write_filter_links(filtered.filter.id(), links)
            .map_err(|refused| {
                crate::refusal::refusal_code(refused, crate::refusal::Door::WriteFilter)
            })?;
    }
    // Written where it stays: the querier's token holds a lock made in its place.
    let write_state = |place: NonNull<QuerierState>| {
        let at = place.as_ptr();
        // SAFETY: the place is the querier's in its slot, valid for one `QuerierState`,
        // holding none and never moved while the querier stands; each field is written once
        // through a pointer to it, not null as it is inside the place, the token made there.
        unsafe {
            #[cfg(feature = "engine-tokio")]
            addr_of_mut!((*at).shared).write(crate::session::EngineHold::clone(session.engine));
            addr_of_mut!((*at).entity).write(filtered);
            addr_of_mut!((*at).loaned_keyexpr).write(crate::abi::z_loaned_keyexpr_t::borrowed(
                core::ptr::null(),
                0,
            ));
            addr_of_mut!((*at).record).write(crate::keyexpr::RecordKey::UNLENT);
            addr_of_mut!((*at).shape).write(shape);
            addr_of_mut!((*at).encoding).write(encoding);
            CancellationToken::init_in(NonNull::new_unchecked(addr_of_mut!((*at).cancel)));
            #[cfg(feature = "switch-doors")]
            addr_of_mut!((*at).links).write(links);
        }
    };
    let write = |at: *mut Answering<QuerierState>| {
        // SAFETY: the slot hands a place valid for writes of the querier's `Answering`,
        // holding none; `write_state` writes the whole querier.
        unsafe {
            Answering::write_at(at, write_state, |kept: NonNull<()>| {
                kept.as_ptr().write(());
            })
        }
    };
    // SAFETY: `write` leaves a whole `Answering<QuerierState>` in the place it is handed.
    let state = unsafe { slot.fill_in_place(write) };
    // The querier is the first thing in its place, so the place is its handle.
    let state = state.cast::<QuerierState>();
    bind_querier(state);
    Ok(state.cast::<c_void>())
}

crate::abi::retire_doors! {
    /// Undeclare a querier (pico `z_undeclare_querier`): its drop, whose release retracts its
    /// matching listeners; its place goes back with the last of it and its gets' closures.
    z_undeclare_querier(z_moved_querier_t => z_owned_querier_t) -> ZResult;
}

/// Issue a get through a querier (pico `z_querier_get`): a row of the one get body
/// ([`crate::get::get_door`]).
#[no_mangle]
pub unsafe extern "C" fn z_querier_get(
    querier: *const z_loaned_querier_t,
    parameters: *const c_char,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_querier_get_options_t,
) -> ZResult {
    let len = crate::abi::c_str_len(parameters);
    crate::get::get_door(
        GetFrom::Querier { querier, options },
        parameters,
        len,
        callback,
    )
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
    crate::get::get_door(
        GetFrom::Querier { querier, options },
        parameters,
        parameters_len,
        callback,
    )
}

/// What the options of a get through a querier move in, as `z_get` takes its own: nothing for
/// NULL options.
///
/// # Safety
/// `options` is null or valid, its moved fields null or moved values this crate produced.
pub(crate) unsafe fn moved_of(options: *mut z_querier_get_options_t) -> GetMoved {
    if options.is_null() {
        return GetMoved::none();
    }
    GetMoved::take(
        (*options).payload,
        (*options).encoding,
        (*options).attachment,
        (*options).source_info(),
        (*options).take_cancellation_token(),
    )
}

/// What a get through the querier `querier` names asks under: the querier's key, shape and
/// encoding, and the program's token or else the querier's own, its closure counted in the
/// querier, whose undeclaration waits for it and whose place stands until then.
///
/// pico checks the session first, then the write filter, and on either refusal runs the closure's
/// `drop` (`z_querier_get_with_parameters_substr`, `should_proceed`): a closed session answers
/// `_Z_ERR_SESSION_CLOSED`, and R2962 — a write filter that says no queryable matches SENDS
/// NOTHING and the call still answers `Z_OK` (`vendor/zenoh-pico/src/api/api.c` @
/// `} else if (closure.drop != NULL) {`), which this answers as the code of the refusal. A
/// session on a multicast transport proceeds whatever the filter says.
///
/// # Safety
/// `querier` is null or a live loaned querier.
pub(crate) unsafe fn source_of<'a>(
    querier: *const z_loaned_querier_t,
    closure: &mut crate::get::CReplyClosure,
    token: &mut Option<Strong<CancellationToken>>,
) -> Result<GetSource<'a>, ZResult> {
    let Some(at) = handle_at::<z_loaned_querier_t, QuerierState>(querier) else {
        return Err(Z_ERR_NULL);
    };
    crate::object_slot::count_in_entity::<_, (), _>(at, closure);
    // A live loaned querier names a live state in its place, whose lender holds the engine.
    let engine = entity_engine(at);
    let state = &*at;
    if engine.is_closed() {
        return Err(Z_ERR_SESSION_CLOSED);
    }
    if state.entity.filter.holds_back(engine) {
        return Err(Z_OK);
    }
    let token = match token.take() {
        Some(token) => TokenRef::shared(token),
        // SAFETY: the querier's token lies in its place, which is not given back before
        // `free_querier` has cancelled the token, and that waits for every fan on it.
        None => unsafe { TokenRef::placed(&state.cancel) },
    };
    Ok(GetSource {
        engine,
        keyexpr: state.entity.keyexpr(),
        wire: state.entity.wire_once(engine),
        shape: state.shape,
        // A get's own encoding wins; without one the value is sent with the encoding the
        // querier was declared with.
        fallback: state.encoding.as_ref(),
        token: Some(token),
        asked_for: crate::get::GetFor {
            target_peer: None,
            filter: Some(state.entity.filter.id()),
            #[cfg(feature = "switch-doors")]
            links: state.links,
            #[cfg(not(feature = "switch-doors"))]
            links: wz_session_core::link_restriction::LinkRestriction::Any,
        },
    })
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
        if matching_status.is_null() {
            return Z_ERR_NULL;
        }
        let Some(filter) = querier_filter(querier) else {
            return Z_ERR_NULL;
        };
        (*matching_status).matching = filter.matches();
        Z_OK
    })
}

/// Declare a querier matching listener, handing back a handle (pico
/// `z_querier_declare_matching_listener`).
#[no_mangle]
pub unsafe extern "C" fn z_querier_declare_matching_listener(
    querier: *const z_loaned_querier_t,
    listener: *mut z_owned_matching_listener_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    guarded(|| declare_on_filter(querier_filter(querier), listener, callback))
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

/// The write filter a querier's matching listener is declared on — its own, as pico
/// declares it (`vendor/zenoh-pico/src/api/api.c` @
/// `ret = _z_matching_listener_register(&_listener_id, _Z_RC_IN_VAL(&sess_rc), &querier->_filter.ctx,`):
/// so the listener counts what the filter counts, a complete queryable alone for a target of
/// `ALL_COMPLETE` and the session's own for a querier whose destination admits them.
///
/// # Safety
/// `querier` must be null or a live loaned querier, which stands for `'a`.
pub(crate) unsafe fn querier_filter<'a>(
    querier: *const z_loaned_querier_t,
) -> Option<FilterOn<'a>> {
    let state = handle_at::<z_loaned_querier_t, QuerierState>(querier)?;
    Some(FilterOn {
        filter: &(*state).entity.filter,
        // A live loaned querier names a live state in its place, whose lender holds the engine.
        engine: entity_engine(state),
    })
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
        match (word, u64_align, cfg!(feature = "local-queryable")) {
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
        #[cfg(not(feature = "local-queryable"))]
        let _ = allowed;
        let o = z_querier_options_t {
            encoding: core::ptr::null_mut(),
            target: 0,
            consolidation: z_query_consolidation_t { mode: 0 },
            congestion_control: 0,
            is_express: false,
            #[cfg(feature = "local-queryable")]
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
        #[cfg(feature = "local-queryable")]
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
            #[cfg(feature = "local-queryable")]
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
        #[cfg(feature = "local-queryable")]
        assert_eq!(q.allowed_destination, g.allowed_destination);
    }
    /// A NULL options pointer shapes a querier as the options `z_querier_options_default` writes
    /// do, and both are the shape a defaulted `z_get` has: one statement of the defaults.
    #[test]
    fn a_null_queriers_shape_is_the_default_options_shape() {
        let mut options: z_querier_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: `options` is a live, writable struct; NULL is read as the defaults.
        let (defaulted, null) = unsafe {
            z_querier_options_default(&mut options);
            (
                GetShape::of_querier(&options),
                GetShape::of_querier(core::ptr::null()),
            )
        };
        assert_eq!(defaulted, GetShape::defaults());
        assert_eq!(null, GetShape::defaults());
        options.timeout_ms = 77;
        options.target = crate::get::Z_QUERY_TARGET_ALL_COMPLETE;
        options.is_express = true;
        // SAFETY: `options` is a live struct.
        let set = unsafe { GetShape::of_querier(&options) };
        assert_eq!(set.timeout_ms, 77);
        assert_eq!(set.target, crate::get::Z_QUERY_TARGET_ALL_COMPLETE);
        assert!(set.qos.is_express);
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

    const STALE: *mut c_void = 0xAA as *mut c_void;

    /// An owned encoding a refused door is handed moved.
    fn moved_encoding() -> crate::encoding::z_owned_encoding_t {
        let mut encoding = crate::encoding::z_owned_encoding_t::null_value();
        // SAFETY: a live encoding block and a NUL-terminated text.
        let rc =
            unsafe { crate::encoding::z_encoding_from_str(&mut encoding, c"text/plain".as_ptr()) };
        assert_eq!(rc, Z_OK);
        assert!(
            !encoding.handle.is_null(),
            "CONTROL: the encoding holds a value"
        );
        encoding
    }

    /// Turned red by a publisher kind that reads the session before it takes the options' encoding:
    /// the encoding's handle stays; or by a body that does not null the block first.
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
        assert!(encoding.handle.is_null(), "the moved encoding was taken");
        assert!(out.handle.is_null() && out._pad.iter().all(|word| word.is_null()));
    }

    /// Turned red by a querier kind that reads the session before it takes the options' encoding:
    /// the encoding's handle stays.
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
        assert!(encoding.handle.is_null(), "the moved encoding was taken");
        assert!(out.handle.is_null() && out._pad.iter().all(|word| word.is_null()));
    }
}
