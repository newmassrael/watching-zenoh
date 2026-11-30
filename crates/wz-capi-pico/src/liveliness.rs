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

#[cfg(feature = "liveliness-get")]
use wz_capi_port::cancellation::CancellationToken;
#[cfg(feature = "liveliness-get")]
use wz_capi_port::lodge::Strong;
use wz_capi_port::EntityRow;
#[cfg(feature = "liveliness-get")]
use wz_capi_port::WireKey;
use wz_session_core::declare::liveliness_sample::LivelinessSampleKind;

use crate::abi::z_loaned_keyexpr_t;
use crate::ffi::guarded;
use crate::keyexpr::{declared_of, DeclaredKeyexpr};
// The engine's operations, which a build of the cooperative engine reaches as its own type; a
// build that reaches it as the port's object calls them on that object.
#[cfg(not(feature = "engine-tokio"))]
use crate::prelude::*;
use crate::pubsub::{liveliness_sink, z_moved_closure_sample_t, z_owned_subscriber_t, CClosure};
use crate::refusal::{declare_refusal_code, Door};
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};
use crate::session::{engine_held, z_loaned_session_t, EngineHold};
use crate::write_filter::PicoSession;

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
/// liveliness subscriber order (`EntityOrder::LivelinessSubscriber`).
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

/// Declare a token on `keyexpr`: the whole key's declaration, then the token
/// announced on it and retracted naming the key. Answers the token's row, which its owner
/// retracts on the session's engine (`undeclare_liveliness_token`).
///
/// R2959 — pico declares the whole key, announces the token on that
/// declaration, and names it again in the retraction
/// (`vendor/zenoh-pico/src/net/liveliness.c` @
/// `_Z_RETURN_IF_ERR(_z_declared_keyexpr_declare(zn, &ke, keyexpr));` and
/// `_z_declaration_t declaration = _z_make_undecl_token(id, &wireexpr);`).
///
/// `existing` is the caller's own key when it is already a declaration,
/// which is shared rather than declared again.
pub(crate) fn declare_token(
    session: PicoSession<'_>,
    keyexpr: &str,
    existing: Option<&DeclaredKeyexpr>,
) -> Result<EntityRow, ZResult> {
    let request = wz_capi_port::DeclareRequest {
        keyexpr,
        own: wz_capi_port::OwnPrefix::Whole,
        held: existing.and_then(|existing| existing.held_on(session.engine)),
        announced_on: None,
        // Its retraction names the key it was announced on.
        retracts_naming_key: true,
        order: wz_capi_port::EntityOrder::Token,
    };
    // The session's record holds the declaration from here on, by the hold the engine's key step
    // took.
    let declared = session
        .engine
        .declare_entity(request)
        .map_err(|refused| declare_refusal_code(refused, Door::Token))?;
    Ok(declared.id)
}

/// Default token options (pico `z_liveliness_token_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_liveliness_token_options_default(
    options: *mut z_liveliness_token_options_t,
) -> ZResult {
    guarded(|| {
        if options.is_null() {
            return Z_ERR_NULL;
        }
        (*options).__dummy = 0;
        Z_OK
    })
}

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
        (*options).history = false;
        Z_OK
    })
}

/// Declare a liveliness token (pico `z_liveliness_declare_token`). A row of the one declaration
/// body ([`crate::door::declare`]); the options carry nothing.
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
    crate::door::declare(
        &TOKEN,
        zs,
        token.cast(),
        keyexpr,
        core::ptr::null_mut(),
        core::ptr::null(),
    )
}

/// The token door's row: a closed session takes no declaration, and the gate every declaration
/// takes refuses a key not in canon form with `Z_EINVAL`.
static TOKEN: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: false,
    out_bytes: crate::door::out_bytes::<z_owned_liveliness_token_t>(),
    declare: crate::door::Declare::Entity(declare_token_row),
    background: false,
};

/// The token's kind of the declaration body: the token declared, a row of its session's that the
/// session's own limit bounds, and its handle answered ([`crate::entity_handle::EntityHandle`]).
/// The token lends no key, so its row's words stay as the row was put.
///
/// # Safety
/// As [`crate::door::declare`]'s.
unsafe fn declare_token_row(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    background: bool,
) -> Result<Option<crate::entity_handle::EntityHandle>, ZResult> {
    let _ = (callback, options, background);
    let (handle, ke) =
        crate::session::declaration_prologue(zs, keyexpr, crate::session::OnClosed::Refuse)?;
    let session = PicoSession::of(handle);
    let row = declare_token(session, ke, declared_of(keyexpr))?;
    Ok(Some(crate::entity_handle::EntityHandle::keyless(
        session.engine,
        row,
    )))
}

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
    crate::abi::obj_null(obj.cast(), <z_owned_liveliness_token_t>::facts());
}

/// `true` iff the owned token holds a live declaration (pico
/// `z_internal_liveliness_token_check`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_liveliness_token_check(
    obj: *const z_owned_liveliness_token_t,
) -> bool {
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
    crate::abi::obj_move(
        dst.cast(),
        src.cast(),
        <z_owned_liveliness_token_t>::facts(),
    );
}

/// Declare a subscriber on liveliness tokens intersecting `keyexpr` (pico
/// `z_liveliness_declare_subscriber`). Consumes the moved closure. A row of the one declaration
/// body ([`crate::door::declare`]).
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
    crate::door::declare(
        &LIVELINESS_SUBSCRIBER,
        zs,
        sub.cast(),
        keyexpr,
        callback.cast(),
        options.cast_const().cast(),
    )
}

/// The liveliness subscriber door's row.
static LIVELINESS_SUBSCRIBER: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_subscriber_t>(),
    declare: crate::door::Declare::Entity(declare_liveliness_subscriber_row),
    background: false,
};

/// The background liveliness subscriber door's row: no handle will undeclare it, and the row keeps
/// the closure until the session's close lets it go.
static BACKGROUND_LIVELINESS_SUBSCRIBER: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_subscriber_t>(),
    declare: crate::door::Declare::Entity(declare_liveliness_subscriber_row),
    background: true,
};

/// The liveliness subscriber's kind of the declaration body: the moved closure adopted (pico's
/// consume-on-all-paths contract, so every refusal below runs its C `drop(context)`), and the
/// subscriber declared ([`declare_liveliness_subscriber_in`]), its handle answered
/// ([`crate::entity_handle::EntityHandle`]), none for a background door. A background
/// subscriber's closure holds its session's count open until it is let go of, which the session's
/// close waits on.
///
/// # Safety
/// As [`crate::door::declare`]'s, for a sample closure and liveliness subscriber options.
unsafe fn declare_liveliness_subscriber_row(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    background: bool,
) -> Result<Option<crate::entity_handle::EntityHandle>, ZResult> {
    let closure = crate::pubsub::adopt_sample_closure(callback.cast());
    // A closed session takes no declaration; the closure consumed above runs its drop.
    let (handle, ke) =
        crate::session::declaration_prologue(zs, keyexpr, crate::session::OnClosed::Refuse)?;
    // A NULL options pointer is pico's "defaults", not an error.
    let options = options.cast::<z_liveliness_subscriber_options_t>();
    let history = !options.is_null() && (*options).history;
    let engine = engine_held(handle);
    let session = background.then(|| crate::session::session_let_go(zs));
    let declared = declare_liveliness_subscriber_in(
        engine,
        ke,
        declared_of(keyexpr),
        closure,
        history,
        session,
    )?;
    Ok((!background)
        .then(|| crate::entity_handle::EntityHandle::declared(engine, declared.id, declared.key)))
}

/// Declare a liveliness subscriber of `engine` on `keyexpr`, its row holding `closure`, with
/// `session`, the hold a background subscriber's session's close waits on, let go of after the
/// closure. Answers its row and its key as the declaration lent it, for its handle
/// ([`crate::entity_handle::EntityHandle::declared`]); a refused declaration lets go of the row's
/// callback, which drops the closure.
///
/// R2959 — pico declares the WHOLE key for a liveliness subscriber and sends its interest on that
/// declaration (`vendor/zenoh-pico/src/net/liveliness.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(_z_declared_keyexpr_declare(zn, &s._key, keyexpr), _z_subscription_clear(&s));`
/// and the `_z_make_interest(&wireexpr, ...)` on `sp_s->_key` below it); the key it is announced
/// on holds that declaration for as long as the engine's entry stands.
///
/// # Safety
/// `existing` is the caller's own key when it is already a declaration; `closure` is counted in
/// no owner (`CClosure::uncounted`).
pub(crate) unsafe fn declare_liveliness_subscriber_in(
    engine: &EngineHold,
    keyexpr: &str,
    existing: Option<&DeclaredKeyexpr>,
    closure: CClosure,
    history: bool,
    session: Option<wz_capi_port::LetGo>,
) -> Result<wz_capi_port::Declared<wz_capi_port::EntityRow>, ZResult> {
    // The row holds the closure; a refusal drops the sink, which lets the closure go, and the
    // session's hold after it.
    let sink = liveliness_sink(closure, session);
    let request = wz_capi_port::DeclareRequest {
        keyexpr,
        own: wz_capi_port::OwnPrefix::Whole,
        held: existing.and_then(|existing| existing.held_on(engine)),
        announced_on: None,
        // Its Interest ends by its id alone.
        retracts_naming_key: false,
        order: wz_capi_port::EntityOrder::LivelinessSubscriber { history, sink },
    };
    // The session's record holds the declaration the key is announced on from here on, by the
    // hold the engine's key step took; the key is lent from the record.
    engine
        .declare_entity(request)
        .map_err(|refused| declare_refusal_code(refused, Door::Entity))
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

#[cfg(feature = "liveliness-get")]
impl z_liveliness_get_options_t {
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

/// The upstream layout this struct must match, measured against the reference
/// build's header. Pinned by OFFSET as well as size for the R311y562 reason: a
/// wrong size can mean a harmless missing tail or a displaced field, and only an
/// offset tells those apart. The mechanical gate
/// (`crates/wz-integration-tests/tests/pico_abi_option_layout.rs`) is what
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
        (*options).timeout_ms = 0;
        // R311y575 — upstream writes this too (`src/api/liveliness.c:114`), and
        // not writing it was the OBSERVABLE half of the 8-vs-16 byte defect: a
        // caller's 16-byte struct kept whatever its stack held in the tail, so
        // the very next thing a drop-in program does with these options differs
        // from upstream on uninitialised memory.
        #[cfg(feature = "unstable-api")]
        {
            (*options).cancellation_token = core::ptr::null_mut();
        }
        Z_OK
    })
}

/// Query the liveliness tokens currently alive under `keyexpr` (pico
/// `z_liveliness_get`).
///
/// The wire here is the DECLARATION plane, not the query plane: the request is
/// a CURRENT liveliness `Interest`, each live token comes back as a
/// `Declare(DeclToken)` and the snapshot ends with one `DeclFinal`. wz models
/// that through the engine's `liveliness_get_on_wire`, whose application surface is
/// already reply-shaped — which is why this maps onto the same
/// `z_owned_closure_reply_t` and the same `crate::get::fire_reply` marshal that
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
        crate::get::get_door(
            crate::get::GetFrom::Liveliness {
                zs,
                keyexpr,
                options,
            },
            core::ptr::null(),
            0,
            callback,
        )
    })
}

/// The cancellation token a liveliness get's options move in, taken off them: none for NULL
/// options. R311y575 — taken before the null-callback refusal, which is a path it must also be
/// freed on: upstream drops it unconditionally once the call is made (`src/api/liveliness.c:146`),
/// so taking it later would leak one token per `z_liveliness_get(zs, ke, NULL, &opts)`.
///
/// # Safety
/// `options` is null or valid, its token null or a moved token this crate produced.
#[cfg(feature = "liveliness-get")]
pub(crate) unsafe fn snapshot_token(
    options: *mut z_liveliness_get_options_t,
) -> Option<Strong<CancellationToken>> {
    if options.is_null() {
        None
    } else {
        (*options).take_cancellation_token()
    }
}

/// The rest of a liveliness get once [`crate::get::get_door`] has adopted its closure: the session
/// and the key read, the snapshot's deadline, its reply gate, and its fan.
///
/// # Safety
/// `zs` and `keyexpr` are null or live loans; `options` is null or valid.
#[cfg(feature = "liveliness-get")]
pub(crate) unsafe fn ask_snapshot(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *mut z_liveliness_get_options_t,
    mut closure: crate::get::CReplyClosure,
    token: Option<Strong<CancellationToken>>,
) -> ZResult {
    // A closed session issues no get and a key the gate refuses is refused; the closure
    // adopted runs its drop.
    let (engine, ke) = match crate::get::asked_on_session(zs, keyexpr, &mut closure) {
        Ok(asked) => asked,
        Err(code) => return code,
    };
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
    // construction from a peer that keeps the protocol; the snapshot's rows judge no key on
    // either engine, and zenoh-pico judges each token, so the door keeps the asked key, where
    // the session keeps its keys, and judges by the rule a query's door gate judges by.
    let gate = match crate::keyexpr::KeyText::of_session(engine, ke) {
        Ok(query_keyexpr) => crate::get::ReplyGate { query_keyexpr },
        Err(code) => return code,
    };

    // The place, the cancellation, the callback's ownership and the order they drop in are the
    // fan's, shared with `z_get` (R311y575, R2949): registered BEFORE the first leg is
    // issued, as upstream does (`src/net/liveliness.c:341` registers it before
    // `_z_send_n_msg`), an already cancelled token answering `Z_ERR_CANCELLED` with no
    // Interest sent.
    crate::get::fan_get(
        engine,
        crate::object_slot::Kind::LivelinessGet,
        closure,
        ke,
        Some(gate),
        token.map(wz_capi_port::cancellation::TokenRef::shared),
        &mut |asked, fan, callback| {
            engine.liveliness_get_on_wire(
                wz_capi_port::LivelinessGetAsk {
                    keyexpr: asked,
                    wire: &WireKey::literal(),
                    timeout_ms,
                    // zenoh-pico's liveliness get keeps no deadline at all
                    // (`vendor/zenoh-pico/src/net/liveliness.c` @
                    // `_ZP_UNUSED(timeout_ms);`) and never hands an error reply: the
                    // deadline wz keeps ends it with the drop alone.
                    told: wz_session_core::reply_sink::DeadlineTold::Silent,
                },
                fan,
                callback,
            )
        },
    )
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
        let closure = CClosure::uncounted(context, Some(noted), Some(dropped));
        let sink = liveliness_sink(closure, None);
        sink.call(LivelinessSample {
            kind: LivelinessSampleKind::Delete,
            keyexpr: "demo/alive",
            token_id: 1,
        });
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
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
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
        let token = declare_token(PicoSession::of(handle), "demo/tok/*", None).expect("declared");
        let held = engine
            .acquire_keyexpr("demo/tok/*")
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
        wz_capi_port::SessionEngine::undeclare_entity(EngineHold::as_ref(&engine), token);
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A token's block holds its handle: the session's engine, one count of it, and the token's
    /// row, with no place of the session's taken for it; its undeclaration retracts the row once,
    /// gives the count back and leaves the block null, and the drop of the null block after it
    /// does nothing. The CONTROL is the session's count of its engine before the declaration.
    /// Turned red by a release that leaves the row standing, one that keeps the count, or a block
    /// that holds anything but the handle.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_tokens_block_holds_its_row_and_its_undeclaration_retracts_it_once() {
        use crate::entity_handle::entity_of;
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        use wz_capi_port::SessionEngine;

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
            SessionEngine::entity_id_of(EngineHold::as_ref(&engine), row).is_some(),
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
                SessionEngine::entity_id_of(EngineHold::as_ref(&engine), row).is_none(),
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
