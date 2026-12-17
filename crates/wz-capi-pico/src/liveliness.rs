// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `z_liveliness_*` — the presence plane: declare a token, subscribe to tokens.
//!
//! Both halves bind to wz atoms that already exist and are ACTIVE
//! (`liveliness-token`, `liveliness-subscriber`), so nothing here is new
//! protocol; it is the C-side binding plus the per-face fan-out this crate
//! applies to every declaration.
//!
//! ## Both halves are SSOTs, for the same reason every declaration here is
//!
//! A C session is N per-face wz sessions, so a token declared before a peer
//! connects must still reach that peer, and a token declared while three peers
//! are connected must reach all three. The registry therefore records both a
//! token entry and a liveliness-subscription entry and replays them in
//! `face_up`, exactly as it does for subscriptions, queryables and keyexpr
//! aliases. Without that, a token would be visible only to whichever peers
//! happened to be connected at declare time — which for upstream's own
//! `z_liveliness.c` (declare, then sleep) is frequently none of them.
//!
//! ## Dropping a token UNDECLARES it, and that is not incidental
//!
//! pico's `z_liveliness_token_drop` runs `_z_liveliness_token_clear`, which
//! calls `_z_undeclare_liveliness_token`
//! (`vendor/zenoh-pico/src/api/liveliness.c:35-43`) — so a token going out of
//! scope is what tells subscribers the resource is gone. Upstream's
//! `z_liveliness.c` relies on it: it never calls
//! `z_liveliness_undeclare_token`, it just drops. A drop that only freed
//! memory would leave every subscriber believing the token is still alive,
//! which is the exact failure the plane exists to prevent.

use core::ffi::c_void;

use wz_session_core::declare::liveliness_sample::LivelinessSampleKind;

use crate::abi::z_loaned_keyexpr_t;
use crate::ffi::guarded;
use crate::option_defaults::{write_defaults, Defaults};
use crate::pubsub::{liveliness_sink, z_moved_closure_sample_t, z_owned_subscriber_t};
use crate::refusal::Door;
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};
use crate::session::{z_loaned_session_t, EngineHold};

/// pico `z_liveliness_token_options_t` — a single `uint8_t __dummy`
/// (`api/liveliness.h:45-47`), 1 B measured. Carried for layout only; pico's
/// own default just zeroes it.
#[repr(C)]
pub struct z_liveliness_token_options_t {
    pub __dummy: u8,
}

/// pico `z_liveliness_subscriber_options_t` — `{ bool history }`
/// (`api/liveliness.h:89-91`), 1 B measured. `history` requests the peer's
/// CURRENT-state replay at declare time, which wz carries as the `history` of the port's
/// liveliness subscriber order (`EntityOrder::liveliness_subscriber`).
#[repr(C)]
pub struct z_liveliness_subscriber_options_t {
    pub history: bool,
}

/// Owned liveliness token (pico `z_owned_liveliness_token_t`, 24 B measured).
/// Handle in slot 0, zero-padded to pico's size — the same model every other
/// owned handle type in [`crate::abi`] uses.
#[repr(C)]
pub struct z_owned_liveliness_token_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 2],
}

/// Loaned liveliness token (pico `z_loaned_liveliness_token_t`), same layout.
#[repr(C)]
pub struct z_loaned_liveliness_token_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 2],
}

/// Moved owned token (pico `z_moved_liveliness_token_t`).
#[repr(C)]
pub struct z_moved_liveliness_token_t {
    pub(crate) _this: z_owned_liveliness_token_t,
}

/// The token's order: a token takes no closure and reads no options.
///
/// # Safety
/// None of its own; a function of the facts' type, which every order is.
unsafe fn token_order(
    _callback: *mut c_void,
    _options: *const c_void,
    _engine: &EngineHold,
    _then: Option<wz_capi_port::LetGo>,
) -> crate::session::Order {
    wz_capi_port::EntityOrder::token()
}

/// A token's facts. R2959 — pico declares the whole key, announces the token on that declaration,
/// and names it again in the retraction (`vendor/zenoh-pico/src/net/liveliness.c` @
/// `_Z_RETURN_IF_ERR(_z_declared_keyexpr_declare(zn, &ke, keyexpr));` and
/// `_z_declaration_t declaration = _z_make_undecl_token(id, &wireexpr);`). The session's record of
/// the token holds that declaration until the token is retracted; the door keeps no copy of the
/// key, and no door asks a token for it.
/// Under upstream's `entity-key-declaration` the token declares nothing and is announced on the
/// caller's key, on a session that opened at that value
/// ([`crate::door::EntityFacts::key_rule`]).
pub(crate) static TOKEN_FACTS: crate::door::EntityFacts = crate::door::EntityFacts {
    keyed: crate::door::KeyedKind::Token,
    retraction: crate::door::Retraction::NamingKey,
    lends_key: false,
    door: Door::Token,
    order: token_order,
};

/// Declare a token on `keyexpr` of `session`, as its door does ([`TOKEN_FACTS`]), for a composite
/// that keeps the token's row itself, on the links of `links` (the composite's set, `Any` for
/// none). Answers the row, which its owner retracts on the session's engine. `existing` is the
/// caller's own key when it is already a declaration, which is shared rather than declared again.
#[cfg(any(
    feature = "advanced",
    all(test, feature = "peer", feature = "link-tcp")
))]
pub(crate) fn declare_token(
    session: crate::write_filter::PicoSession<'_>,
    keyexpr: &str,
    existing: Option<&crate::keyexpr::DeclaredKeyexpr>,
    links: wz_session_core::link_restriction::EntityLinks,
) -> Result<wz_capi_port::EntityRow, ZResult> {
    crate::door::declare_by(
        &TOKEN_FACTS,
        session.engine,
        session.entity_keys,
        Some(session.mode),
        keyexpr,
        existing,
        None,
        wz_capi_port::EntityOrder::token(),
        links,
    )
    .map(|declared| declared.id)
}

/// The defaults [`z_liveliness_token_options_default`] writes: its one byte zero.
static TOKEN_DEFAULTS: Defaults = Defaults::of::<z_liveliness_token_options_t>(&[]);

/// Default token options (pico `z_liveliness_token_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_token_options_default(
    options: *mut z_liveliness_token_options_t,
) -> ZResult {
    guarded(|| {
        if options.is_null() {
            return Z_ERR_NULL;
        }
        // SAFETY: the caller's.
        unsafe { write_defaults(options.cast(), &TOKEN_DEFAULTS) };
        Z_OK
    })
}

/// The defaults [`z_liveliness_subscriber_options_default`] writes: no history.
static SUBSCRIBER_DEFAULTS: Defaults = Defaults::of::<z_liveliness_subscriber_options_t>(&[]);

/// Default liveliness-subscriber options (pico
/// `z_liveliness_subscriber_options_default`). `history = false` — future
/// events only, which is pico's default and wz's.
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_subscriber_options_default(
    options: *mut z_liveliness_subscriber_options_t,
) -> ZResult {
    guarded(|| {
        if options.is_null() {
            return Z_ERR_NULL;
        }
        // SAFETY: the caller's.
        unsafe { write_defaults(options.cast(), &SUBSCRIBER_DEFAULTS) };
        Z_OK
    })
}

/// Declare a liveliness token (pico `z_liveliness_declare_token`). A row of the one declaration
/// body (`crate::door::declare`); the options carry nothing.
///
/// Subscribers on an intersecting keyexpr see a PUT when the token appears and
/// a DELETE when it goes away; the DELETE half is [`z_liveliness_token_drop`].
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_declare_token(
    zs: *const z_loaned_session_t,
    token: *mut z_owned_liveliness_token_t,
    keyexpr: *const z_loaned_keyexpr_t,
    _options: *const z_liveliness_token_options_t,
) -> ZResult {
    // With the doors that state a set, this door is theirs stating none: one body for both.
    #[cfg(feature = "switch-doors")]
    {
        // SAFETY: the caller's; null options state no set.
        unsafe {
            crate::link_sets::zext_liveliness_declare_token(
                zs,
                token,
                keyexpr,
                _options,
                core::ptr::null(),
            )
        }
    }
    #[cfg(not(feature = "switch-doors"))]
    {
        crate::door::declare(
            &TOKEN,
            zs,
            token.cast(),
            keyexpr,
            core::ptr::null_mut(),
            core::ptr::null(),
        )
    }
}

/// The token door's row: a closed session takes no declaration, and the gate every declaration
/// takes refuses a key not in canon form with `Z_EINVAL`.
pub(crate) static TOKEN: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: false,
    out_bytes: crate::door::out_bytes::<z_owned_liveliness_token_t>(),
    declare: crate::door::Declare::Entity(&TOKEN_FACTS),
    background: false,
};

// A token's block holds its handle, whose one release both `z_liveliness_undeclare_token` and the
// implicit drop take: the token retracted on every face, which tells every subscriber it is gone
// (pico's contract, above), so the two cannot diverge. The session's record of the token holds the
// whole-key declaration pico makes for it until then; the door keeps no copy of the key.
crate::abi::impl_type_facts!(z_owned_liveliness_token_t, entity);

crate::abi::retire_doors! {
    /// Retract a liveliness token, notifying subscribers (pico `z_liveliness_undeclare_token`).
    /// Consumes the moved value.
    z_liveliness_undeclare_token(z_moved_liveliness_token_t => z_owned_liveliness_token_t)
        -> ZResult;
    /// Drop a liveliness token (pico `z_liveliness_token_drop`): the same path as its
    /// undeclaration. This UNDECLARES (see the module docs): upstream's `z_liveliness.c` never
    /// calls the explicit undeclare, so a drop that only freed memory would leave every
    /// subscriber believing the token is still alive.
    z_liveliness_token_drop(z_moved_liveliness_token_t => z_owned_liveliness_token_t);
}

/// Zero an owned token in place (pico `z_internal_liveliness_token_null`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_liveliness_token_null(obj: *mut z_owned_liveliness_token_t) {
    crate::abi::owned_row!(null z_owned_liveliness_token_t, z_internal_liveliness_token_null);
    crate::abi::obj_null(obj.cast(), <z_owned_liveliness_token_t>::facts());
}

/// `true` iff the owned token holds a live declaration (pico
/// `z_internal_liveliness_token_check`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_liveliness_token_check(
    obj: *const z_owned_liveliness_token_t,
) -> bool {
    crate::abi::owned_row!(check z_owned_liveliness_token_t, z_internal_liveliness_token_check);
    crate::abi::obj_check(obj.cast())
}

/// Borrow a token (pico `z_liveliness_token_loan`).
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_token_loan(
    obj: *const z_owned_liveliness_token_t,
) -> *const z_loaned_liveliness_token_t {
    obj as *const z_loaned_liveliness_token_t
}

/// Borrow a token mutably (pico `z_liveliness_token_loan_mut`).
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_token_loan_mut(
    obj: *mut z_owned_liveliness_token_t,
) -> *mut z_loaned_liveliness_token_t {
    obj as *mut z_loaned_liveliness_token_t
}

/// Move-cast (pico `z_liveliness_token_move`).
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_token_move(
    obj: *mut z_owned_liveliness_token_t,
) -> *mut z_moved_liveliness_token_t {
    obj as *mut z_moved_liveliness_token_t
}

/// Take the value out of `src` into `dst` (pico `z_liveliness_token_take`).
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_token_take(
    dst: *mut z_owned_liveliness_token_t,
    src: *mut z_moved_liveliness_token_t,
) {
    crate::abi::owned_row!(take z_owned_liveliness_token_t, z_liveliness_token_take);
    crate::abi::obj_move(
        dst.cast(),
        src.cast(),
        <z_owned_liveliness_token_t>::facts(),
    );
}

/// Declare a subscriber on liveliness tokens intersecting `keyexpr` (pico
/// `z_liveliness_declare_subscriber`). Consumes the moved closure. A row of the one declaration
/// body (`crate::door::declare`).
///
/// The callback receives an ordinary `z_loaned_sample_t`, as pico's does: a
/// token appearing is a PUT and one going away is a DELETE, both with an EMPTY
/// payload. That mapping is not this crate's invention — wz's own
/// [`LivelinessSampleKind`] documents the same Put/Delete correspondence, and
/// upstream's `z_sub_liveliness.c` switches on `z_sample_kind` to print
/// "Alive"/"Dropped".
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_declare_subscriber(
    zs: *const z_loaned_session_t,
    sub: *mut z_owned_subscriber_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_liveliness_subscriber_options_t,
) -> ZResult {
    // With the doors that state a set, this door is theirs stating none: one body for both.
    #[cfg(feature = "switch-doors")]
    {
        // SAFETY: the caller's; null options state no set.
        unsafe {
            crate::link_sets::zext_liveliness_declare_subscriber(
                zs,
                sub,
                keyexpr,
                callback,
                options,
                core::ptr::null(),
            )
        }
    }
    #[cfg(not(feature = "switch-doors"))]
    {
        crate::door::declare(
            &LIVELINESS_SUBSCRIBER,
            zs,
            sub.cast(),
            keyexpr,
            callback.cast(),
            options.cast_const().cast(),
        )
    }
}

/// The liveliness subscriber door's row.
pub(crate) static LIVELINESS_SUBSCRIBER: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_subscriber_t>(),
    declare: crate::door::Declare::Entity(&LIVELINESS_SUBSCRIBER_FACTS),
    background: false,
};

/// The background liveliness subscriber door's row: no handle will undeclare it, and the row keeps
/// the closure until the session's close lets it go.
pub(crate) static BACKGROUND_LIVELINESS_SUBSCRIBER: crate::door::DeclareRow =
    crate::door::DeclareRow {
        takes_closure: true,
        out_bytes: crate::door::out_bytes::<z_owned_subscriber_t>(),
        declare: crate::door::Declare::Entity(&LIVELINESS_SUBSCRIBER_FACTS),
        background: true,
    };

/// The liveliness subscriber's order: the moved sample closure adopted into the row's sink, which
/// lets a background subscriber's session hold go after the closure, and whether the tokens
/// already alive are delivered first, from the options (a NULL options pointer is pico's
/// defaults, not an error).
///
/// # Safety
/// `callback` is a valid moved sample closure; `options` null or liveliness subscriber options.
unsafe fn liveliness_subscriber_order(
    callback: *mut c_void,
    options: *const c_void,
    _engine: &EngineHold,
    then: Option<wz_capi_port::LetGo>,
) -> crate::session::Order {
    // SAFETY: the caller's.
    let closure = unsafe { crate::pubsub::adopt_sample_closure(callback.cast()) };
    let options = options.cast::<z_liveliness_subscriber_options_t>();
    // SAFETY: the caller's: null or liveliness subscriber options.
    let history = !options.is_null() && unsafe { (*options).history };
    wz_capi_port::EntityOrder::liveliness_subscriber(history, liveliness_sink(closure, then))
}

/// A liveliness subscriber's facts. R2959 — pico declares the WHOLE key for a liveliness
/// subscriber and sends its interest on that declaration (`vendor/zenoh-pico/src/net/liveliness.c`
/// @ `_Z_CLEAN_RETURN_IF_ERR(_z_declared_keyexpr_declare(zn, &s._key, keyexpr), _z_subscription_clear(&s));`
/// and the `_z_make_interest(&wireexpr, ...)` on `sp_s->_key` below it); the key it is announced on
/// holds that declaration for as long as the engine's entry stands, and its Interest ends by its id
/// alone.
/// Under upstream's `entity-key-declaration` it declares nothing and its Interest names the
/// caller's key, on a session that opened at that value
/// ([`crate::door::EntityFacts::key_rule`]).
pub(crate) static LIVELINESS_SUBSCRIBER_FACTS: crate::door::EntityFacts =
    crate::door::EntityFacts {
        keyed: crate::door::KeyedKind::LivelinessSubscriber,
        retraction: crate::door::Retraction::ById,
        lends_key: true,
        door: Door::Entity,
        order: liveliness_subscriber_order,
    };

/// Declare a liveliness subscriber of `engine` on `keyexpr` as its door does
/// ([`LIVELINESS_SUBSCRIBER_FACTS`]), its row holding `closure`, with `session`, the hold a
/// background subscriber's session's close waits on, let go of after the closure: for a composite
/// that knows the engine and not the session's role, which a liveliness subscriber's retraction
/// does not read. Answers its row and its key as the declaration lent it, for its handle
/// ([`crate::entity_handle::EntityHandle::declared`]); a refused declaration lets go of the row's
/// callback, which drops the closure.
///
/// # Safety
/// `existing` is the caller's own key when it is already a declaration; `closure` is counted in
/// no owner (`CClosure::uncounted`).
#[cfg(feature = "advanced")]
pub(crate) unsafe fn declare_liveliness_subscriber_in(
    engine: &EngineHold,
    keys: crate::session_ext::EntityKeys,
    keyexpr: &str,
    existing: Option<&crate::keyexpr::DeclaredKeyexpr>,
    closure: crate::pubsub::CClosure,
    history: bool,
    session: Option<wz_capi_port::LetGo>,
) -> Result<wz_capi_port::Declared<wz_capi_port::EntityRow>, ZResult> {
    // The row holds the closure; a refusal drops the sink, which lets the closure go, and the
    // session's hold after it.
    let sink = liveliness_sink(closure, session);
    crate::door::declare_by(
        &LIVELINESS_SUBSCRIBER_FACTS,
        engine,
        keys,
        None,
        keyexpr,
        existing,
        None,
        wz_capi_port::EntityOrder::liveliness_subscriber(history, sink),
        wz_session_core::link_restriction::EntityLinks::ANY,
    )
}

// --- liveliness GET ---------------------------------------------------------

/// pico `z_liveliness_get_options_t` (`api/liveliness.h:142-147`), **16 B
/// measured** against the reference build's own headers.
///
/// R311y575 — this struct was 8 B, on the reasoning that the
/// `cancellation_token` field "exists only under `Z_FEATURE_UNSTABLE_API`,
/// which defaults OFF". That is the R311y466 trap the sibling
/// `z_get_options_t` doc names, and R311y562 had already paid for it once on
/// that struct: `scripts/build-zenoh-pico-cli.sh` configures the reference pico
/// with `-DZ_FEATURE_UNSTABLE_API=ON`, and
/// `target/zenoh-pico-build/zenohpico/include/zenoh-pico/config.h:35` carries a
/// bare `#define Z_FEATURE_UNSTABLE_API`. MEASURED against those headers the
/// struct is 16 B with `cancellation_token` at offset 8, so
/// `z_liveliness_get_options_default` was writing 8 of the 16 bytes a drop-in
/// program allocates and leaving the tail as whatever was on the caller's stack
/// — where upstream writes NULL (`src/api/liveliness.c:111-115`).
///
/// The defect survived R311y565's mechanical layout gate because that gate pins
/// the structs its `PINNED` table names and this type was not in it. Adding it
/// there is the half of this fix that keeps the next one from happening.
#[cfg(feature = "liveliness-get")]
#[repr(C)]
pub struct z_liveliness_get_options_t {
    /// Snapshot timeout in milliseconds. `0` means "use the default", NOT
    /// "never expire" — pico rewrites it before issuing
    /// (`src/api/liveliness.c:132-133`), and so does this crate.
    pub timeout_ms: u64,
    /// `z_moved_cancellation_token_t*` — HONOURED as of R311y575. Cancelling the
    /// token drops this snapshot get's pending registration; an ALREADY-cancelled
    /// token fails the call with `Z_ERR_CANCELLED` and sends no Interest, which
    /// is upstream's own ordering (`src/net/liveliness.c:284-310, 341`). Only with
    /// `unstable-api`, as only with `Z_FEATURE_UNSTABLE_API` upstream.
    #[cfg(feature = "unstable-api")]
    pub cancellation_token: *mut crate::cancellation::z_moved_cancellation_token_t,
}

/// What `z_liveliness_get_options_t` moves into a get ([`crate::get::GetMoved::of`]): its
/// cancellation token alone. R311y575 -- taken before the null-callback refusal, which is a path
/// it must also be freed on: upstream drops it unconditionally once the call is made
/// (`src/api/liveliness.c:146`), so taking it later would leak one token per
/// `z_liveliness_get(zs, ke, NULL, &opts)`.
#[cfg(feature = "liveliness-get")]
pub(crate) static LIVELINESS_GET_MOVED: crate::get::GetFacts = crate::get::GetFacts {
    payload: None,
    encoding: None,
    attachment: None,
    source_info: None,
    #[cfg(feature = "unstable-api")]
    token: Some(crate::option_fields::field_at!(
        z_liveliness_get_options_t,
        cancellation_token: *mut crate::cancellation::z_moved_cancellation_token_t
    )),
};

/// The upstream layout this struct must match, measured against the reference
/// build's header. Pinned by OFFSET as well as size, because a
/// wrong size can mean a harmless missing tail or a displaced field, and only an
/// offset tells those apart. The mechanical gate
/// (`tests/pico_abi_option_layout.rs`) is what
/// notices upstream MOVING the field; this const is the compile-time floor under
/// it. Without the unstable API the struct is the 8 B timeout alone.
///
/// The offset holds on every host: the token follows an eight-byte `uint64_t`. The size and the
/// alignment are the 64-bit host's; on a 32-bit one they follow that ABI's alignment of a
/// `uint64_t` (4 on 32-bit x86 Linux, which makes the struct 12 B; 8 on Windows and ARM, 16 B),
/// which the `repr(C)` mirror of the same two fields takes from the target.
#[cfg(all(feature = "liveliness-get", feature = "unstable-api"))]
const _: () = {
    assert!(core::mem::offset_of!(z_liveliness_get_options_t, cancellation_token) == 8);
};

#[cfg(all(
    feature = "liveliness-get",
    feature = "unstable-api",
    target_pointer_width = "64"
))]
const _: () = {
    assert!(core::mem::size_of::<z_liveliness_get_options_t>() == 16);
    assert!(core::mem::align_of::<z_liveliness_get_options_t>() == 8);
};

#[cfg(all(feature = "liveliness-get", not(feature = "unstable-api")))]
const _: () = assert!(core::mem::size_of::<z_liveliness_get_options_t>() == 8);

/// The defaults [`z_liveliness_get_options_default`] writes: a zero timeout and, with
/// `unstable-api`, no token.
#[cfg(feature = "liveliness-get")]
pub(crate) static LIVELINESS_GET_DEFAULTS: Defaults =
    Defaults::of::<z_liveliness_get_options_t>(&[]);

/// Fill default liveliness-get options (pico `z_liveliness_get_options_default`,
/// `src/api/liveliness.c:111`).
#[cfg(feature = "liveliness-get")]
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_get_options_default(
    options: *mut z_liveliness_get_options_t,
) -> ZResult {
    guarded(|| {
        if options.is_null() {
            return Z_ERR_NULL;
        }
        // The whole struct, its token among it with `unstable-api` (upstream writes it too,
        // `src/api/liveliness.c:114`): a caller's struct keeps nothing its stack held.
        // SAFETY: the caller's.
        unsafe { write_defaults(options.cast(), &LIVELINESS_GET_DEFAULTS) };
        Z_OK
    })
}

/// Query the liveliness tokens currently alive under `keyexpr` (pico
/// `z_liveliness_get`).
///
/// The wire here is the DECLARATION plane, not the query plane: the request is
/// a CURRENT liveliness `Interest`, each live token comes back as a
/// `Declare(DeclToken)` and the snapshot ends with one `DeclFinal`. wz models
/// that through the engine's one `get`, whose application surface is
/// already reply-shaped — which is why this maps onto the same
/// `z_owned_closure_reply_t` and the same `crate::get::reply_callback` marshal that
/// `z_get` uses, rather than a parallel one.
///
/// Consumes the moved closure on EVERY path (pico's contract), and because the
/// C `drop(context)` IS the completion signal, an early error correctly reports
/// "this snapshot is over".
///
/// Fanned across every leg the engine reaches for the reason every declaration in
/// this crate is: one C session can be N per-face wz sessions, and a snapshot that
/// polled only the first face would silently under-report. The C thread holds
/// the get's place as its owner across the fan so a leg that answers and
/// finalises early cannot complete the get while later legs are still being
/// issued — the discipline of [`crate::get`]'s fan, which this one is. The
/// place is one of the session's pending liveliness gets
/// (`MAX_PENDING_LIVELINESS_GETS`), refused with `_Z_ERR_SYSTEM_OUT_OF_MEMORY`
/// when every one is held.
#[cfg(feature = "liveliness-get")]
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_get(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut crate::get::z_moved_closure_reply_t,
    options: *mut z_liveliness_get_options_t,
) -> ZResult {
    guarded(|| {
        crate::get::get_family(
            crate::get::GetFrom::Liveliness {
                on: crate::get::OnSession::of(zs, keyexpr),
                options,
            },
            core::ptr::null(),
            0,
            callback,
            crate::get_end::GetExt::NONE,
        )
    })
}

/// Ask `get`, a liveliness snapshot, on the session `on` names, as every get a session asks is asked
/// (`crate::get::session_get`), with how long the snapshot stands.
///
/// # Safety
/// The session and the key of `on` are null or live loans; `options` is null or valid.
#[cfg(feature = "liveliness-get")]
pub(crate) unsafe fn get_tokens(
    on: &crate::get::OnSession,
    options: *mut z_liveliness_get_options_t,
    closure: crate::get::CReplyClosure,
    get: &mut crate::get::Getting<'_>,
) -> Result<ZResult, ZResult> {
    // A NULL options pointer is pico's "defaults", not an error.
    let timeout_ms = if options.is_null() {
        0
    } else {
        (*options).timeout_ms
    };
    // wz's field is a `u32`; saturate rather than wrap, for the reason
    // `crate::get::get_timeout_ms` records — a wrapped huge timeout becomes
    // a tiny one and expires the snapshot immediately.
    let timeout_ms = timeout_ms.min(u32::MAX as u64) as u32;
    // A liveliness reply's keyexpr is the TOKEN's, which intersects the interest by
    // construction from a peer that keeps the protocol; zenoh-pico judges each token all the
    // same, and so do the snapshot's rows, in the dialect the pico ABI opens its sessions in.
    crate::get::session_get(on, &crate::get::Asks::Tokens { timeout_ms }, closure, get)
}

/// The kind of the sample a wz liveliness event is handed as: a token appearing is a Put, one going
/// away a Delete, which the sample's accessor answers as pico's kind.
pub(crate) fn liveliness_sample_kind(
    kind: LivelinessSampleKind,
) -> wz_session_core::sample::SampleKind {
    match kind {
        LivelinessSampleKind::Put => wz_session_core::sample::SampleKind::Put,
        LivelinessSampleKind::Delete => wz_session_core::sample::SampleKind::Del,
    }
}

/// Declare a session-lifetime liveliness subscriber with no handle (pico
/// `z_liveliness_declare_background_subscriber`).
///
/// R311y559 — the BACKGROUND form of [`z_liveliness_declare_subscriber`]. It
/// takes the same arguments minus the handle slot and installs the same
/// subscription; the difference is ownership, not behaviour. Its closure lies in
/// its row, as an owned subscriber's does, and its place goes back at once; the
/// row holds the session's count open until it lets the closure go, so the close
/// waits for it.
///
/// # Safety
/// `zs` must be null or a live loaned session; `keyexpr` must be null or a live
/// loaned keyexpr; `callback` must be a valid moved closure, consumed on every
/// path; `options` must be null or valid.
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_declare_background_subscriber(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_liveliness_subscriber_options_t,
) -> ZResult {
    crate::door::declare(
        &BACKGROUND_LIVELINESS_SUBSCRIBER,
        zs,
        core::ptr::null_mut(),
        keyexpr,
        callback.cast(),
        options.cast_const().cast(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pubsub::Z_SAMPLE_KIND_DELETE;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    /// The token's and the subscriber's defaults are written by their own rows through the one
    /// writer: zero bytes, no history, and NULL refused. Turned red by a default door that writes
    /// its struct itself or by another door's row.
    #[test]
    fn each_liveliness_default_is_written_by_its_row() {
        use crate::option_defaults::defaulted;
        // SAFETY: each door fills a struct of its own type, or refuses NULL.
        unsafe {
            let token = defaulted(&TOKEN_DEFAULTS, |at| {
                assert_eq!(z_liveliness_token_options_default(at.cast()), Z_OK);
            });
            assert!(token.iter().all(|byte| *byte == 0), "the token's byte zero");
            let subscriber = defaulted(&SUBSCRIBER_DEFAULTS, |at| {
                assert_eq!(z_liveliness_subscriber_options_default(at.cast()), Z_OK);
            });
            assert!(subscriber.iter().all(|byte| *byte == 0), "no history");
            assert_eq!(
                z_liveliness_token_options_default(core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(
                z_liveliness_subscriber_options_default(core::ptr::null_mut()),
                Z_ERR_NULL
            );
        }
    }

    static CALLS: AtomicUsize = AtomicUsize::new(0);
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    /// The kind of the last sample the C callback was handed.
    static KIND: AtomicUsize = AtomicUsize::new(usize::MAX);

    unsafe extern "C" fn noted(
        sample: *const crate::pubsub::z_loaned_sample_t,
        context: *mut c_void,
    ) {
        assert_eq!(context as usize, 0x5c, "the program's context");
        // SAFETY: the sample the sink handed, valid for this call.
        let kind = unsafe { crate::pubsub::z_sample_kind(sample) };
        KIND.store(kind as usize, Ordering::SeqCst);
        CALLS.fetch_add(1, Ordering::SeqCst);
    }

    unsafe extern "C" fn dropped(context: *mut c_void) {
        assert_eq!(context as usize, 0x5c, "the program's context");
        DROPS.fetch_add(1, Ordering::SeqCst);
    }

    /// The callback a liveliness subscriber's row holds hands each change to the program's C
    /// callback, as a sample of the change's kind, and letting it go runs the C drop once. Turned
    /// red by a sink that calls nothing, one that hands the wrong kind, or one whose drop is not
    /// the closure's.
    #[test]
    fn a_liveliness_rows_callback_calls_the_c_closure_it_holds_and_drops_it_once() {
        let context = 0x5c_usize as *mut c_void;
        let closure = crate::pubsub::CClosure::uncounted(context, Some(noted), Some(dropped));
        let sink = liveliness_sink(closure, None);
        wz_session_core::callbacks::LivelinessCallback::hand(
            &sink,
            LivelinessSample {
                kind: LivelinessSampleKind::Delete,
                keyexpr: "demo/alive",
                token_id: 1,
            },
        );
        assert_eq!(CALLS.load(Ordering::SeqCst), 1, "the change handed");
        assert_eq!(
            KIND.load(Ordering::SeqCst),
            Z_SAMPLE_KIND_DELETE as usize,
            "as a sample of its kind"
        );
        assert_eq!(DROPS.load(Ordering::SeqCst), 0);
        drop(sink);
        assert_eq!(DROPS.load(Ordering::SeqCst), 1, "the C drop ran once");
    }

    /// A liveliness get reads its session through the one body every get on a session does: on no
    /// session it answers `Z_ERR_NULL` after its closure is adopted, so the closure's drop runs
    /// once and the caller's closure is left null. Turned red by a door that reads the session
    /// before it adopts the closure (the drop count stays 0).
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn a_liveliness_get_on_no_session_drops_its_closure_once() {
        static GET_DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counted(_context: *mut c_void) {
            GET_DROPS.fetch_add(1, Ordering::SeqCst);
        }
        let mut owned: crate::get::z_owned_closure_reply_t =
            // SAFETY: a closure's null value is all zero bits.
            unsafe { core::mem::zeroed() };
        // SAFETY: a live closure block, then a null session and key with that closure moved in.
        let rc = unsafe {
            assert_eq!(
                crate::get::z_closure_reply(&mut owned, None, Some(counted), core::ptr::null_mut()),
                Z_OK
            );
            z_liveliness_get(
                core::ptr::null(),
                core::ptr::null(),
                crate::get::z_closure_reply_move(&mut owned),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(rc, Z_ERR_NULL, "no session");
        assert_eq!(
            GET_DROPS.load(Ordering::SeqCst),
            1,
            "the closure dropped once"
        );
        assert!(owned.drop.is_none(), "the caller's closure was taken");
    }

    /// A token's door declares its whole key by one request: the token's record holds the
    /// declaration by the hold the engine's key step took, which is the declaration's one count
    /// while the token stands, and a hold the program takes of the same key is the second.
    ///
    /// Turned red by a request that covers the key's non-wild prefix alone (the program's hold
    /// declares the whole key anew, a count of one), or a key step whose hold the record does not
    /// take over (a count of three).
    #[cfg(feature = "peer")]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_tokens_door_declares_its_whole_key_and_its_record_holds_it_once() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        use wz_session_core::session_tables::KeyexprCount;

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let token = declare_token(
            crate::write_filter::PicoSession::of(handle),
            "demo/tok/*",
            None,
            wz_session_core::link_restriction::EntityLinks::ANY,
        )
        .expect("declared");
        let held =
            wz_capi_port::SessionApi::acquire_keyexpr(EngineHold::as_ref(&engine), "demo/tok/*")
                .expect("room for a hold");
        // SAFETY: the declaration's row stands while the token's record holds it, which it does
        // until the token is dropped below, after the last read of the count.
        let count = unsafe { &*(held.row_address() as *const KeyexprCount) };
        assert_eq!(
            count.holds(),
            2,
            "the token's record and the program's hold"
        );
        held.release(EngineHold::as_ref(&engine));
        assert_eq!(count.holds(), 1, "the token's record holds it alone");
        wz_capi_port::SessionApi::undeclare_entity(EngineHold::as_ref(&engine), token);
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A composite declares a liveliness subscriber knowing no role of its session
    /// (`declare_liveliness_subscriber_in`), which its kind admits only because its retraction
    /// reads none; a token's retraction names its key in every role. Turned red by facts whose
    /// retraction reads the role, which would refuse the composite's every declaration.
    #[test]
    fn a_liveliness_subscribers_retraction_reads_no_role() {
        assert_eq!(
            LIVELINESS_SUBSCRIBER_FACTS.retraction.names_key(None),
            Some(false)
        );
        assert_eq!(TOKEN_FACTS.retraction.names_key(None), Some(true));
    }

    /// A token's block holds its handle: the session's engine, one count of it, and the token's
    /// row, with no place of the session's taken for it; its undeclaration retracts the row once,
    /// gives the count back and leaves the block null, and the drop of the null block after it
    /// does nothing. The CONTROL is the session's count of its engine before the declaration.
    /// Turned red by a release that leaves the row standing, one that keeps the count, or a block
    /// that holds anything but the handle.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_tokens_block_holds_its_row_and_its_undeclaration_retracts_it_once() {
        use crate::entity_handle::entity_of;
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let before = EngineHold::holders(&engine);
        let key = "demo/tok/row";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        // SAFETY: an owned token of zero bits is null.
        let mut token: z_owned_liveliness_token_t = unsafe { core::mem::zeroed() };
        // SAFETY: every pointer is to a live value of this frame; null options are pico's
        // defaults.
        let code =
            unsafe { z_liveliness_declare_token(loaned, &mut token, &caller, core::ptr::null()) };
        assert_eq!(code, Z_OK);
        // SAFETY: the block holds the token until it is undeclared below.
        let declared = unsafe { entity_of(z_liveliness_token_loan(&token).cast()) };
        let row = declared.expect("the block holds the handle").row();
        assert!(
            wz_capi_port::SessionApi::entity_id_of(EngineHold::as_ref(&engine), row).is_some(),
            "the row stands"
        );
        assert_eq!(
            EngineHold::holders(&engine),
            before + 1,
            "the block holds one count of the engine"
        );
        // SAFETY: the token declared above, let go of once here, then its null block again.
        unsafe {
            assert_eq!(
                z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
                Z_OK
            );
            assert!(
                wz_capi_port::SessionApi::entity_id_of(EngineHold::as_ref(&engine), row).is_none(),
                "its undeclaration retracted it"
            );
            assert_eq!(
                EngineHold::holders(&engine),
                before,
                "and gave its count back"
            );
            assert!(
                !z_internal_liveliness_token_check(&token),
                "the block is null"
            );
            z_liveliness_token_drop(z_liveliness_token_move(&mut token));
        }
        assert_eq!(
            EngineHold::holders(&engine),
            before,
            "a null block lets nothing go"
        );
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }
}
