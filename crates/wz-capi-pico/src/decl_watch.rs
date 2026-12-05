// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declaration listener (`zext/routing.h`): what the peers of a session declare and retract,
//! told to a C program through a closure (`zext_declare_declaration_listener`,
//! `zext_undeclare_declaration_listener` and the listener's L2 forms).
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h` (the
//! extension namespace, apart from the drop-in headers). It is in a build with either of the
//! capabilities `remote-declaration-watch` and `declarations-synced-event`, both off by default:
//!
//! * every build with the door tells a listener each subscriber, queryable or liveliness token a
//!   peer declares (`ZEXT_DECLARATION_DECLARED`, with the id the peer declared it under and its
//!   key expression, and whether the peer held it when the listener was declared or declared it
//!   after, `phase`) and each one it retracts (`ZEXT_DECLARATION_UNDECLARED`, with the id and,
//!   for a subscriber or a queryable, the key it was declared on, which the peer's table of what
//!   it declared names; the wire names none, so a token's retraction has no key);
//! * a listener's options may narrow it to a key expression: it is told a declaration on a key
//!   that intersects it, and the retraction of each such declaration, judged by the key it was
//!   declared on;
//! * with `remote-declaration-watch` each event names the peer, as the zenoh id its link's
//!   handshake gave (`zid` and `zid_len`); without it `zid_len` is 0, the peer unknown;
//! * with `declarations-synced-event` a listener is told once per establishment of a link that
//!   the peer has sent everything it held when the link came up (`ZEXT_DECLARATION_SYNCED`);
//!   without it that event is never told;
//! * a listener whose events the library had no room to hold is told how many it lost
//!   (`ZEXT_DECLARATION_LOST`, the count in `id`) ahead of its next event.
//!
//! What a listener hears, and what it does not, is the port's ([`wz_session_core::decl_watch`]): of
//! subscribers and queryables, what each peer holds when the listener is declared, told first as
//! declarations, then the peers' declarations from then on, on every link the session holds and
//! every link that comes up later; of tokens, what comes after; and no undeclaration for what a
//! peer held on a link that was lost.
//! Both engines listen: the tokio engine on each of its faces, the cooperative engine from the
//! dispatch of what each link of the session receives.
//!
//! The closure's call runs where the session hands out its callbacks, the drive of its links,
//! never under a lock of the library, so it may call into the session; the event and the key it
//! points to are valid only for the call. The closure's drop runs once, after the last call: when
//! the listener is undeclared, or when the session is closed if that comes first. A program may
//! free what the call reads once `zext_undeclare_declaration_listener` returns, as after an
//! undeclare of pico's own entities; undeclared from inside the call, the drop runs when the call
//! returns.

use core::ffi::{c_char, c_void};

use wz_capi_port::CCall;
use wz_session_core::decl_watch::{DeclPhase, DeclPlane, DeclWatchEvent, DeclWatchKey};
use wz_session_core::session_zid::ZID_MAX;

pub use crate::closures::{
    zext_closure_declaration_event, zext_closure_declaration_event_callback_t,
    zext_closure_declaration_event_move, zext_moved_closure_declaration_event_t,
    zext_owned_closure_declaration_event_t,
};
use crate::entity_handle::EntityHandle;
pub use crate::entity_kind::{
    zext_entity_kind_t, ZEXT_ENTITY_LIVELINESS_TOKEN, ZEXT_ENTITY_QUERYABLE, ZEXT_ENTITY_SUBSCRIBER,
};
use crate::ffi::{catch, guarded, CClosure, InCallback};
use crate::refusal::{refusal_code, Door};
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_OK};
use crate::session::{engine_held, session_handle, z_loaned_session_t, EngineHold};

/// What a declaration event says.
pub type zext_declaration_event_kind_t = u8;
/// The peer declared an entity.
pub const ZEXT_DECLARATION_DECLARED: zext_declaration_event_kind_t = 0;
/// The peer retracted an entity it had declared.
pub const ZEXT_DECLARATION_UNDECLARED: zext_declaration_event_kind_t = 1;
/// The peer has sent every declaration it held when its link came up.
pub const ZEXT_DECLARATION_SYNCED: zext_declaration_event_kind_t = 2;
/// The library had no room to hold events the listener was owed: `id` counts those lost.
pub const ZEXT_DECLARATION_LOST: zext_declaration_event_kind_t = 3;

/// When an event's declaration was made, against the listener.
pub type zext_declaration_phase_t = u8;
/// An event that states no phase: a loss, which may span both.
pub const ZEXT_DECLARATION_PHASE_UNSTATED: zext_declaration_phase_t = 0;
/// A declaration the peer held when the listener was declared, told in the listener's catch-up
/// ahead of every live event.
pub const ZEXT_DECLARATION_PHASE_INITIAL: zext_declaration_phase_t = 1;
/// A declaration made, or a retraction or a sync told, after the listener was declared.
pub const ZEXT_DECLARATION_PHASE_LIVE: zext_declaration_phase_t = 2;

/// One event of a declaration listener, as the closure's call reads it: 64 bytes on a 64-bit
/// target, 56 on a 32-bit one, every member after `reserved_size` at one offset on both (V3a);
/// the reserved bytes are zero. Sized by its first field: `struct_size` states the bytes the
/// library filled, and a later build appends its fields at the end, so a program built against a
/// later struct reads a field only when it ends at or under `struct_size`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct zext_declaration_event_t {
    /// The bytes of this struct the library filled: its size.
    pub struct_size: usize,
    /// Zero, and no byte where `size_t` is eight: `struct_size` takes eight bytes everywhere.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// `ZEXT_DECLARATION_DECLARED`, `_UNDECLARED`, `_SYNCED` or `_LOST`.
    pub kind: zext_declaration_event_kind_t,
    /// The kind of entity the listener was declared for: `ZEXT_ENTITY_SUBSCRIBER`, `_QUERYABLE`
    /// or `_LIVELINESS_TOKEN`.
    pub entity: zext_entity_kind_t,
    /// How many bytes of `zid` name the peer; 0 when the peer is not known (a build without
    /// `remote-declaration-watch`, or a link that no longer held its identity).
    pub zid_len: u8,
    /// Zero.
    pub reserved: [u8; 5],
    /// The id the peer declared the entity under, which its undeclaration names again; 0 for
    /// `ZEXT_DECLARATION_SYNCED`; how many events were lost for `ZEXT_DECLARATION_LOST`.
    pub id: u64,
    /// The key expression of a `ZEXT_DECLARATION_DECLARED`, and of the declaration a
    /// `ZEXT_DECLARATION_UNDECLARED` retracts where the library knows it (a subscriber's or a
    /// queryable's), not NUL-terminated and valid only for the call; null for the others.
    pub keyexpr: *const c_char,
    /// The length of `keyexpr` in bytes; 0 when it is null.
    pub keyexpr_len: usize,
    /// The peer's zenoh id in the layout of `z_id_t`, zero past `zid_len`.
    pub zid: [u8; ZID_MAX],
    /// `ZEXT_DECLARATION_PHASE_INITIAL` for a declaration the peer held when the listener was
    /// declared, `_LIVE` for one made after and for a retraction or a sync, `_UNSTATED` for a
    /// loss.
    pub phase: zext_declaration_phase_t,
    /// Zero.
    pub reserved_tail: [u8; 7],
}

// The layout `zext/routing.h` declares: every member after `reserved_size` at one offset on
// every target but the two that follow a pointer.
const _: () = {
    use core::mem::{offset_of, size_of};
    // Stated whole for each word size: an offset added up is arithmetic the crate denies.
    let wide = size_of::<usize>() == 8;
    assert!(ZID_MAX == 16);
    assert!(offset_of!(zext_declaration_event_t, struct_size) == 0);
    assert!(offset_of!(zext_declaration_event_t, kind) == 8);
    assert!(offset_of!(zext_declaration_event_t, entity) == 9);
    assert!(offset_of!(zext_declaration_event_t, zid_len) == 10);
    assert!(offset_of!(zext_declaration_event_t, reserved) == 11);
    assert!(offset_of!(zext_declaration_event_t, id) == 16);
    assert!(offset_of!(zext_declaration_event_t, keyexpr) == 24);
    assert!(offset_of!(zext_declaration_event_t, keyexpr_len) == if wide { 32 } else { 28 });
    assert!(offset_of!(zext_declaration_event_t, zid) == if wide { 40 } else { 32 });
    assert!(offset_of!(zext_declaration_event_t, phase) == if wide { 56 } else { 48 });
    assert!(offset_of!(zext_declaration_event_t, reserved_tail) == if wide { 57 } else { 49 });
    assert!(size_of::<zext_declaration_event_t>() == if wide { 64 } else { 56 });
};

/// How a listener is declared (`zext_declare_declaration_listener`). Sized by its first field, as
/// the program compiled it: a later build appends its fields at the end, a field past the
/// program's `struct_size` read as its absent value.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_declaration_listener_options_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_options`).
    pub struct_size: usize,
    /// The key expression a declaration must intersect to be told, borrowed for the call; null
    /// for every key.
    pub keyexpr: *const crate::abi::z_loaned_keyexpr_t,
}

impl Default for zext_declaration_listener_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            keyexpr: core::ptr::null(),
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct (every key).
unsafe impl crate::sized_in::SizedIn for zext_declaration_listener_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The key the options `options` narrow a listener to (null options: every key), borrowed for as
/// long as the program lends it: `Z_EINVAL` for a key that is not UTF-8, and the size rule's
/// codes for a struct the program sized wrongly (`crate::sized_in::read_in`).
///
/// # Safety
/// `options` is null or points at options of their `struct_size`, whose `keyexpr` is null or a
/// live loaned key expression.
unsafe fn listener_key<'a>(
    options: *const zext_declaration_listener_options_t,
) -> Result<Option<&'a str>, ZResult> {
    if options.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller's.
    let options = unsafe { crate::sized_in::read_in(options) }?;
    if options.keyexpr.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller's: a live loaned key expression.
    match unsafe { crate::keyexpr::keyexpr_str(options.keyexpr) } {
        Some(key) => Ok(Some(key)),
        None => Err(Z_EINVAL),
    }
}

/// The phase code of `event`.
fn phase_code(event: &DeclWatchEvent<'_>) -> zext_declaration_phase_t {
    match event.phase() {
        Some(DeclPhase::Initial) => ZEXT_DECLARATION_PHASE_INITIAL,
        Some(DeclPhase::Live) => ZEXT_DECLARATION_PHASE_LIVE,
        None => ZEXT_DECLARATION_PHASE_UNSTATED,
    }
}

/// An owned declaration listener: `_handle` is null when it holds none. Undeclaring it stops the
/// listener. Its words hold an entity's handle (`crate::entity_handle`): the session's engine,
/// which `_handle` leads with, and the listener's row there, its callback held in the engine's
/// row. Three words, as a matching listener's, so an entity's handle fits on every target (an
/// entity's facts hold it to that); the words are the program's to read, as the header declares
/// them, and the library's alone to write.
#[repr(C)]
pub struct zext_owned_declaration_listener_t {
    pub _handle: *mut c_void,
    pub _pad: [*mut c_void; 2],
}

/// A loaned declaration listener, the owned one's words.
#[repr(C)]
pub struct zext_loaned_declaration_listener_t {
    pub _handle: *mut c_void,
    pub _pad: [*mut c_void; 2],
}

/// A moved declaration listener.
#[repr(C)]
pub struct zext_moved_declaration_listener_t {
    pub _this: zext_owned_declaration_listener_t,
}

impl zext_owned_declaration_listener_t {
    /// A listener that holds none.
    pub(crate) const fn null_value() -> Self {
        Self {
            _handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 2],
        }
    }
}

// A listener's block holds an entity's handle, let go of by the one release of every entity; its
// undeclaration answers the program nothing, so what the release found is not read.
crate::abi::impl_type_facts!(zext_owned_declaration_listener_t, entity);

/// The program's closure, held by the door until the engine's row takes its parts
/// ([`watch_sink`]); dropped before that, it runs the closure's drop once.
type WatchClosure = CClosure<zext_closure_declaration_event_callback_t>;

/// The plane an entity code names, or `None` for a kind no listener is of (a publisher, a
/// querier) or a code no kind has.
fn plane_of(entity: zext_entity_kind_t) -> Option<DeclPlane> {
    match entity {
        ZEXT_ENTITY_SUBSCRIBER => Some(DeclPlane::Subscribers),
        ZEXT_ENTITY_QUERYABLE => Some(DeclPlane::Queryables),
        ZEXT_ENTITY_LIVELINESS_TOKEN => Some(DeclPlane::Tokens),
        _ => None,
    }
}

/// The record the call is handed for `event`, on a listener of `entity`. Its key points into
/// `event`, so it is valid for as long as the event is borrowed.
fn record_of(entity: zext_entity_kind_t, event: &DeclWatchEvent<'_>) -> zext_declaration_event_t {
    let kind = match event {
        DeclWatchEvent::Declared { .. } => ZEXT_DECLARATION_DECLARED,
        DeclWatchEvent::Undeclared { .. } => ZEXT_DECLARATION_UNDECLARED,
        DeclWatchEvent::Synced { .. } => ZEXT_DECLARATION_SYNCED,
        DeclWatchEvent::Lost { .. } => ZEXT_DECLARATION_LOST,
    };
    let (keyexpr, keyexpr_len) = match event.keyexpr() {
        Some(key) => (key.as_ptr().cast::<c_char>(), key.len()),
        None => (core::ptr::null(), 0),
    };
    let (zid, zid_len) = match event.peer_zid() {
        Some(zid) => (zid.to_padded(), zid.as_slice().len() as u8),
        None => ([0u8; ZID_MAX], 0),
    };
    zext_declaration_event_t {
        struct_size: core::mem::size_of::<zext_declaration_event_t>(),
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        kind,
        entity,
        zid_len,
        reserved: [0; 5],
        id: event.declaration_id().or(event.lost()).unwrap_or(0),
        keyexpr,
        keyexpr_len,
        zid,
        phase: phase_code(event),
        reserved_tail: [0; 7],
    }
}

/// A C declaration event callback as the port holds it ([`wz_capi_port::CCall`]).
fn erase_event_call(
    call: unsafe extern "C" fn(*const crate::closures::zext_declaration_event_t, *mut c_void),
) -> CCall {
    // SAFETY: the two differ in the pointee of the first argument alone, and pointers to sized
    // types are passed alike, so the function is called as it was written to be.
    unsafe {
        core::mem::transmute::<
            unsafe extern "C" fn(*const crate::closures::zext_declaration_event_t, *mut c_void),
            CCall,
        >(call)
    }
}

/// The entity code of the kind a listener of `plane` is of, which [`plane_of`] reads back. The
/// tokio engine's form names it in its marshal (`marshal_of`).
#[cfg(not(feature = "engine-tokio"))]
fn entity_of(plane: DeclPlane) -> zext_entity_kind_t {
    match plane {
        DeclPlane::Subscribers => ZEXT_ENTITY_SUBSCRIBER,
        DeclPlane::Queryables => ZEXT_ENTITY_QUERYABLE,
        DeclPlane::Tokens => ZEXT_ENTITY_LIVELINESS_TOKEN,
    }
}

/// How the engine calls a C declaration closure of a listener of the entity kind `entity`: the
/// event's record handed by pointer, marked as one of the program's callbacks, so an undeclare it
/// makes of its own listener returns at once rather than waiting on itself. An unwind out of the
/// C callback is caught here rather than crossing into the thread that delivers.
///
/// # Safety
/// `call` is a C declaration callback [`erase_event_call`] erased, and `context` its context,
/// alive until its drop runs, which comes after the last call.
pub(crate) unsafe fn marshal_event(
    call: CCall,
    context: *mut c_void,
    entity: zext_entity_kind_t,
    event: &DeclWatchEvent<'_>,
) {
    // SAFETY: the caller's: `call` was erased from this type, and is called only as it.
    let call = unsafe {
        core::mem::transmute::<
            CCall,
            unsafe extern "C" fn(*const crate::closures::zext_declaration_event_t, *mut c_void),
        >(call)
    };
    let record = record_of(entity, event);
    InCallback::run(&mut || {
        // SAFETY: the caller's: the event the closure family names opaquely is this record, which
        // outlives the call.
        let _ = catch(|| unsafe {
            call(
                core::ptr::from_ref(&record).cast::<crate::closures::zext_declaration_event_t>(),
                context,
            )
        });
    });
}

/// [`marshal_event`] of a listener of the entity kind `ENTITY`, as the port's sink holds it.
///
/// # Safety
/// As [`marshal_event`]'s.
#[cfg(feature = "engine-tokio")]
unsafe fn marshal_planed<const ENTITY: zext_entity_kind_t>(
    call: CCall,
    context: *mut c_void,
    event: &DeclWatchEvent<'_>,
) {
    // SAFETY: the caller's.
    unsafe { marshal_event(call, context, ENTITY, event) }
}

/// The marshal of a listener of `plane` as the port's sink holds it: each event told with the
/// entity code of the plane's kind.
#[cfg(feature = "engine-tokio")]
fn marshal_of(plane: DeclPlane) -> wz_capi_port::DeclWatchMarshal {
    match plane {
        DeclPlane::Subscribers => marshal_planed::<ZEXT_ENTITY_SUBSCRIBER>,
        DeclPlane::Queryables => marshal_planed::<ZEXT_ENTITY_QUERYABLE>,
        DeclPlane::Tokens => marshal_planed::<ZEXT_ENTITY_LIVELINESS_TOKEN>,
    }
}

/// The engine's callback of the program's closure `closure` for a listener of `plane`: the row
/// holds its parts and the entity code of the plane's kind, calls it through [`marshal_event`]
/// and runs its `drop(context)` once, after its last call. Nothing is allocated.
#[cfg(not(feature = "engine-tokio"))]
fn watch_sink(closure: WatchClosure, plane: DeclPlane) -> crate::session::DeclWatch {
    let (context, call, drop) = closure.into_c_parts();
    // SAFETY: the program's closure may be called from any thread the session hands its callbacks
    // out on, as the module doc says, and its own C function is called with its own context; the
    // row runs its drop once, after the last call.
    unsafe {
        crate::callbacks::PicoWatch::c(call.map(erase_event_call), context, drop, entity_of(plane))
    }
}

/// See the cooperative engine's form: the port's sink, called through [`marshal_of`].
#[cfg(feature = "engine-tokio")]
fn watch_sink(closure: WatchClosure, plane: DeclPlane) -> crate::session::DeclWatch {
    let (context, call, drop) = closure.into_c_parts();
    // SAFETY: as the cooperative engine's form; the port's row runs the drop once, after the
    // last call.
    unsafe {
        wz_capi_port::DeclWatchSink::c(
            marshal_of(plane),
            call.map(erase_event_call),
            context,
            drop,
            None,
        )
    }
}

/// The defaults [`zext_declaration_listener_options_default`] writes.
static LISTENER_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::Defaults::sized::<zext_declaration_listener_options_t>(&[]);

/// Fill in the default listener options: every key.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes, which the defaults go no further
/// than (`crate::option_defaults::write_defaults`).
#[no_mangle]
pub unsafe extern "C" fn zext_declaration_listener_options_default(
    options: *mut zext_declaration_listener_options_t,
) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), &LISTENER_DEFAULTS) };
}

/// The moved closure at `callback`, taken out and its source left null, as one this library
/// holds from here: dropping it runs the closure's drop. `None` for a null `callback`.
///
/// # Safety
/// `callback` is null or a valid moved closure.
unsafe fn take_closure(
    callback: *mut zext_moved_closure_declaration_event_t,
) -> Option<WatchClosure> {
    if callback.is_null() {
        return None;
    }
    // SAFETY: the caller's: a valid moved closure, nulled as it is taken.
    let taken = unsafe {
        core::ptr::replace(
            core::ptr::addr_of_mut!((*callback)._this),
            zext_owned_closure_declaration_event_t {
                context: core::ptr::null_mut(),
                call: None,
                drop: None,
            },
        )
    };
    Some(WatchClosure::uncounted(
        taken.context,
        taken.call,
        taken.drop,
    ))
}

/// Listen to what the peers of `session` declare and retract of the kind `entity` names
/// (`ZEXT_ENTITY_SUBSCRIBER`, `_QUERYABLE` or `_LIVELINESS_TOKEN`), as `options` say (null:
/// the defaults), telling each event to `callback`, and write the listener to `listener`.
/// Narrowed to the key expression the options name, a listener is told a declaration on a key
/// that intersects it and the retraction of each such declaration, judged by the key it was
/// declared on.
///
/// `callback` is consumed on every path: on a refusal its drop runs before this returns, and
/// `listener` is left holding none. `Z_ERR_NULL` for a null `listener`, `callback` or session,
/// or a closure with no call; `Z_EINVAL` for an `entity` no listener is of, a key that is not
/// UTF-8, or options whose `struct_size` is under the struct's first version;
/// `Z_ERR_SESSION_CLOSED` for a closed session; `ZEXT_ERR_UNSUPPORTED` when the session's engine
/// does not listen, this build hears no declaration of that kind, options longer than this build's
/// carry a byte set past it (`crate::sized_in`), or a listener of tokens is narrowed to a key,
/// whose retractions name no key the library could judge them by;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the session holds as many listeners as its
/// `MAX_DECL_WATCHES` admits, as many observers of what a peer declares as its bound allows, or
/// for a key longer than any the session holds.
///
/// # Safety
/// `session` is a loaned session of this library or null; `listener` is writable or null;
/// `callback` is null or a valid moved closure whose call and drop are safe to run as the module
/// doc says for as long as the listener holds it; `options` is null or points at options of
/// their `struct_size`, whose key expression is null or live for the call.
#[no_mangle]
pub unsafe extern "C" fn zext_declare_declaration_listener(
    session: *const z_loaned_session_t,
    listener: *mut zext_owned_declaration_listener_t,
    entity: zext_entity_kind_t,
    callback: *mut zext_moved_closure_declaration_event_t,
    options: *const zext_declaration_listener_options_t,
) -> ZResult {
    guarded(|| {
        // From here the closure owns its drop: every return below that does not hand it to the
        // engine releases it, which runs the program's drop.
        let closure = take_closure(callback);
        if listener.is_null() {
            return Z_ERR_NULL;
        }
        *listener = zext_owned_declaration_listener_t::null_value();
        let Some(closure) = closure.filter(|closure| closure.call.is_some()) else {
            return Z_ERR_NULL;
        };
        let key = match listener_key(options) {
            Ok(keyexpr) => DeclWatchKey { keyexpr },
            Err(code) => return code,
        };
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        let Some(plane) = plane_of(entity) else {
            return Z_EINVAL;
        };
        if handle.is_closed() {
            return Z_ERR_SESSION_CLOSED;
        }
        let engine = engine_held(handle);
        match wz_capi_port::SessionEngine::declare_decl_watch(
            EngineHold::as_ref(engine),
            plane,
            key,
            watch_sink(closure, plane),
        ) {
            Ok(row) => {
                // The block holds an entity's handle, its facts holding its size to one.
                listener
                    .cast::<EntityHandle>()
                    .write(EntityHandle::keyless(engine, row));
                Z_OK
            }
            // The refusal let go of the callback, and so of the closure.
            Err(refusal) => refusal_code(refusal, Door::DeclWatch),
        }
    })
}

crate::abi::retire_doors! {
    /// Stop the listener `listener` holds and leave it holding none: no event is told after this
    /// returns, and the closure's drop has run by then, unless this is called from inside the
    /// listener's own call, when it runs as the call returns. A null `listener`, or one that holds
    /// none, is left as it is; a listener whose session was closed has been released by the close
    /// already, and its block lets go of the engine. The one release of every entity.
    zext_undeclare_declaration_listener(
        zext_moved_declaration_listener_t => zext_owned_declaration_listener_t
    );
    /// End a listener: [`zext_undeclare_declaration_listener`], as a pico entity's drop is its
    /// undeclaration.
    zext_declaration_listener_drop(
        zext_moved_declaration_listener_t => zext_owned_declaration_listener_t
    );
}

/// Borrow an owned listener: the same words, read as the loaned form.
///
/// # Safety
/// `listener` is null or an owned listener.
#[no_mangle]
pub unsafe extern "C" fn zext_declaration_listener_loan(
    listener: *const zext_owned_declaration_listener_t,
) -> *const zext_loaned_declaration_listener_t {
    listener.cast()
}

/// Move an owned listener: the same words, read as the moved form.
///
/// # Safety
/// `listener` is null or an owned listener.
#[no_mangle]
pub unsafe extern "C" fn zext_declaration_listener_move(
    listener: *mut zext_owned_declaration_listener_t,
) -> *mut zext_moved_declaration_listener_t {
    listener.cast()
}

/// Leave an owned listener holding none, whatever it held: for a slot the program has not
/// written yet. A null `listener` is left alone.
///
/// # Safety
/// `listener` is null or a writable owned listener.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_declaration_listener_null(
    listener: *mut zext_owned_declaration_listener_t,
) {
    crate::abi::obj_null(
        listener.cast(),
        <zext_owned_declaration_listener_t>::facts(),
    );
}

/// Whether an owned listener holds one; `false` for a null `listener`.
///
/// # Safety
/// `listener` is null or an owned listener.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_declaration_listener_check(
    listener: *const zext_owned_declaration_listener_t,
) -> bool {
    crate::abi::obj_check(listener.cast())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity_kind::{ZEXT_ENTITY_PUBLISHER, ZEXT_ENTITY_QUERIER};
    use wz_session_core::callbacks::DeclWatchCallback;

    const PEER: [u8; 5] = [0x10, 0x20, 0x00, 0x30, 0x40];

    /// The event as the closure family names it, which a call casts to the record.
    type ClosureEvent = crate::closures::zext_declaration_event_t;

    /// A moved closure of `call`, `drop` and `context`, as a program builds one.
    fn closure_of(
        call: zext_closure_declaration_event_callback_t,
        drop: crate::pubsub::z_closure_drop_callback_t,
        context: *mut c_void,
    ) -> zext_moved_closure_declaration_event_t {
        zext_moved_closure_declaration_event_t {
            _this: zext_owned_closure_declaration_event_t {
                context,
                call,
                drop,
            },
        }
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn the_event_has_the_layout_the_header_declares() {
        use core::mem::{offset_of, size_of};
        assert_eq!(size_of::<zext_declaration_event_t>(), 64);
        assert_eq!(offset_of!(zext_declaration_event_t, kind), 8);
        assert_eq!(offset_of!(zext_declaration_event_t, entity), 9);
        assert_eq!(offset_of!(zext_declaration_event_t, zid_len), 10);
        assert_eq!(offset_of!(zext_declaration_event_t, reserved), 11);
        assert_eq!(offset_of!(zext_declaration_event_t, id), 16);
        assert_eq!(offset_of!(zext_declaration_event_t, keyexpr), 24);
        assert_eq!(offset_of!(zext_declaration_event_t, keyexpr_len), 32);
        assert_eq!(offset_of!(zext_declaration_event_t, zid), 40);
        assert_eq!(offset_of!(zext_declaration_event_t, phase), 56);
        assert_eq!(offset_of!(zext_declaration_event_t, reserved_tail), 57);
        assert_eq!(size_of::<zext_owned_declaration_listener_t>(), 24);
        assert_eq!(size_of::<zext_moved_declaration_listener_t>(), 24);
        assert_eq!(size_of::<zext_declaration_listener_options_t>(), 16);
        assert_eq!(offset_of!(zext_declaration_listener_options_t, keyexpr), 8);
    }

    /// The event is sized by its first field, a `size_t`, on every target, and its last field
    /// ends the struct, so a field a later build appends lies past every byte this build fills.
    /// Turned red by a field put before `struct_size`, or a `struct_size` narrower than a word.
    #[test]
    fn the_event_is_sized_by_its_first_field() {
        use core::mem::{offset_of, size_of};
        assert_eq!(offset_of!(zext_declaration_event_t, struct_size), 0);
        assert_eq!(
            offset_of!(zext_declaration_event_t, reserved_size),
            size_of::<usize>(),
            "struct_size is a size_t"
        );
        assert_eq!(
            offset_of!(zext_declaration_event_t, kind),
            8,
            "struct_size and reserved_size take eight bytes on every target"
        );
        assert_eq!(
            offset_of!(zext_declaration_event_t, reserved_tail) + 7,
            size_of::<zext_declaration_event_t>(),
            "no tail padding"
        );
        assert_eq!(
            offset_of!(zext_declaration_event_t, phase),
            offset_of!(zext_declaration_event_t, zid) + ZID_MAX,
            "the phase is appended past every field of the first version"
        );
    }

    #[test]
    fn each_entity_code_names_its_plane_and_no_other_code_names_one() {
        assert_eq!(
            plane_of(ZEXT_ENTITY_SUBSCRIBER),
            Some(DeclPlane::Subscribers)
        );
        assert_eq!(plane_of(ZEXT_ENTITY_QUERYABLE), Some(DeclPlane::Queryables));
        assert_eq!(
            plane_of(ZEXT_ENTITY_LIVELINESS_TOKEN),
            Some(DeclPlane::Tokens)
        );
        assert_eq!(
            plane_of(ZEXT_ENTITY_PUBLISHER),
            None,
            "no listener of publishers"
        );
        assert_eq!(
            plane_of(ZEXT_ENTITY_QUERIER),
            None,
            "no listener of queriers"
        );
        assert_eq!(plane_of(5), None);
        assert_eq!(plane_of(u8::MAX), None);
    }

    /// Every event the library hands the callback states its own size, so a program reads each
    /// member of this layout, and none a later header appends past it. Turned red by a record
    /// whose `struct_size` leaves a member of this layout out, or one that claims more bytes than
    /// the library filled.
    #[test]
    fn every_event_states_the_bytes_the_library_filled() {
        use core::mem::{offset_of, size_of};
        let key = "demo/watch/sub";
        let records = [
            record_of(
                ZEXT_ENTITY_QUERYABLE,
                &DeclWatchEvent::Declared {
                    id: 41,
                    keyexpr: key,
                    peer: Some(&PEER),
                    phase: DeclPhase::Live,
                },
            ),
            record_of(
                ZEXT_ENTITY_SUBSCRIBER,
                &DeclWatchEvent::Undeclared {
                    id: 7,
                    keyexpr: key,
                    peer: None,
                },
            ),
            record_of(
                ZEXT_ENTITY_LIVELINESS_TOKEN,
                &DeclWatchEvent::Synced { peer: None },
            ),
            record_of(ZEXT_ENTITY_QUERYABLE, &DeclWatchEvent::Lost { count: 5 }),
        ];
        let last_end = offset_of!(zext_declaration_event_t, reserved_tail) + 7;
        for record in records {
            assert_eq!(record.struct_size, size_of::<zext_declaration_event_t>());
            assert!(last_end <= record.struct_size, "every member is filled");
        }
    }

    #[test]
    fn a_declaration_is_told_with_its_key_and_its_peer() {
        let key = "demo/watch/sub";
        let record = record_of(
            ZEXT_ENTITY_QUERYABLE,
            &DeclWatchEvent::Declared {
                id: 41,
                keyexpr: key,
                peer: Some(&PEER),
                phase: DeclPhase::Initial,
            },
        );
        assert_eq!(record.kind, ZEXT_DECLARATION_DECLARED);
        assert_eq!(
            record.phase, ZEXT_DECLARATION_PHASE_INITIAL,
            "held when the watch came"
        );
        assert_eq!(record.reserved_tail, [0; 7]);
        assert_eq!(record.entity, ZEXT_ENTITY_QUERYABLE);
        assert_eq!(record.id, 41);
        assert_eq!(record.keyexpr, key.as_ptr().cast::<c_char>());
        assert_eq!(record.keyexpr_len, key.len());
        assert_eq!(usize::from(record.zid_len), PEER.len());
        assert_eq!(&record.zid[..PEER.len()], &PEER[..]);
        assert!(record.zid[PEER.len()..].iter().all(|b| *b == 0));
        assert_eq!(
            (record.reserved, record.struct_size),
            ([0; 5], core::mem::size_of::<zext_declaration_event_t>()),
            "the struct states the bytes the library filled"
        );
    }

    /// A retraction is told with the key its declaration was made on where the engine names it,
    /// and with none where it does not (a token's); every retraction is live. Turned red by a
    /// retraction's key dropped, or an unknown key told as an empty one rather than null.
    #[test]
    fn a_retraction_is_told_with_the_key_it_was_declared_on_where_one_is_known() {
        let key = "demo/watch/sub";
        let keyed = record_of(
            ZEXT_ENTITY_SUBSCRIBER,
            &DeclWatchEvent::Undeclared {
                id: 7,
                keyexpr: key,
                peer: None,
            },
        );
        assert_eq!(keyed.kind, ZEXT_DECLARATION_UNDECLARED);
        assert_eq!(keyed.keyexpr, key.as_ptr().cast::<c_char>());
        assert_eq!(keyed.keyexpr_len, key.len());
        assert_eq!(keyed.phase, ZEXT_DECLARATION_PHASE_LIVE);
        let token = record_of(
            ZEXT_ENTITY_LIVELINESS_TOKEN,
            &DeclWatchEvent::Undeclared {
                id: 8,
                keyexpr: "",
                peer: None,
            },
        );
        assert!(token.keyexpr.is_null(), "a key the engine does not know");
        assert_eq!(token.keyexpr_len, 0);
    }

    /// The watch options are sized by the program: the default door writes no further than its
    /// `struct_size`, and their reading follows the size rule, every key with no key expression.
    /// Turned red by a default that writes the whole struct whatever its size, or options read
    /// whole.
    #[test]
    fn the_watch_options_are_read_and_defaulted_no_further_than_their_size() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            &LISTENER_DEFAULTS,
            &zext_declaration_listener_options_t::default(),
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_declaration_listener_options_default(at) },
        );
        crate::sized_in::the_size_rule_holds(
            &zext_declaration_listener_options_t::default(),
            Z_OK,
            |at| {
                // SAFETY: the rule's buffers hold their `struct_size` bytes, with no key expression.
                match unsafe { listener_key(at) } {
                    Ok(None) => Z_OK,
                    Ok(Some(_)) => Z_EINVAL,
                    Err(code) => code,
                }
            },
        );
        // SAFETY: null options.
        assert_eq!(unsafe { listener_key(core::ptr::null()) }, Ok(None));
    }

    #[test]
    fn an_undeclaration_and_a_sync_name_no_key_and_an_unknown_peer_has_no_bytes() {
        let undeclared = record_of(
            ZEXT_ENTITY_SUBSCRIBER,
            &DeclWatchEvent::Undeclared {
                id: 7,
                keyexpr: "",
                peer: None,
            },
        );
        assert_eq!(undeclared.kind, ZEXT_DECLARATION_UNDECLARED);
        assert_eq!(undeclared.id, 7);
        assert!(undeclared.keyexpr.is_null());
        assert_eq!(undeclared.keyexpr_len, 0);
        assert_eq!(undeclared.zid_len, 0, "no peer is named");
        assert_eq!(undeclared.zid, [0u8; ZID_MAX]);

        let synced = record_of(
            ZEXT_ENTITY_LIVELINESS_TOKEN,
            &DeclWatchEvent::Synced { peer: Some(&PEER) },
        );
        assert_eq!(synced.kind, ZEXT_DECLARATION_SYNCED);
        assert_eq!(synced.entity, ZEXT_ENTITY_LIVELINESS_TOKEN);
        assert_eq!(synced.id, 0, "a sync is about no one declaration");
        assert!(synced.keyexpr.is_null());
        assert_eq!(usize::from(synced.zid_len), PEER.len());

        let not_a_zid = record_of(
            ZEXT_ENTITY_LIVELINESS_TOKEN,
            &DeclWatchEvent::Synced {
                peer: Some(&[0, 0, 0]),
            },
        );
        assert_eq!(
            not_a_zid.zid_len, 0,
            "bytes that are no zenoh id name no peer"
        );
    }

    #[test]
    fn a_loss_is_told_with_its_count_and_no_key_or_peer() {
        let lost = record_of(ZEXT_ENTITY_QUERYABLE, &DeclWatchEvent::Lost { count: 5 });
        assert_eq!(lost.kind, ZEXT_DECLARATION_LOST);
        assert_eq!(lost.entity, ZEXT_ENTITY_QUERYABLE);
        assert_eq!(lost.id, 5, "the count of events lost");
        assert!(lost.keyexpr.is_null());
        assert_eq!(lost.keyexpr_len, 0);
        assert_eq!(lost.zid_len, 0, "a loss names no peer");
        assert_eq!(lost.zid, [0u8; ZID_MAX]);
        assert_eq!(
            lost.phase, ZEXT_DECLARATION_PHASE_UNSTATED,
            "a loss may span both"
        );
    }

    /// A listener's block is the program's three words, which lead with the session's engine and
    /// hold an entity's handle on every target, as `zext/routing.h` declares them: the loaned and
    /// the moved forms are the same words, and the facts of the kind are an entity's, released by
    /// the one release of every entity. Turned red by a block that no longer holds an entity's
    /// handle, words that differ from the header's, or facts that are not an entity's.
    #[test]
    fn a_listeners_block_holds_an_entitys_handle_in_the_headers_three_words() {
        use core::mem::{align_of, offset_of, size_of};
        let words = 3 * size_of::<*mut c_void>();
        assert_eq!(size_of::<zext_owned_declaration_listener_t>(), words);
        assert_eq!(size_of::<zext_loaned_declaration_listener_t>(), words);
        assert_eq!(size_of::<zext_moved_declaration_listener_t>(), words);
        assert_eq!(
            align_of::<zext_owned_declaration_listener_t>(),
            align_of::<*mut c_void>()
        );
        assert_eq!(offset_of!(zext_owned_declaration_listener_t, _handle), 0);
        assert_eq!(
            offset_of!(zext_owned_declaration_listener_t, _pad),
            size_of::<*mut c_void>()
        );
        assert!(
            size_of::<EntityHandle>() <= words,
            "an entity's handle fits"
        );
        assert!(align_of::<EntityHandle>() <= align_of::<zext_owned_declaration_listener_t>());
        assert_eq!(
            <zext_owned_declaration_listener_t>::facts().undeclare_answer(),
            Some(crate::entity_handle::UndeclareAnswer::Found),
            "an entity's facts"
        );
    }

    /// The engine's callback tells each event to the program's closure with its context and the
    /// entity code of the listener's kind, and letting it go runs the closure's drop once. Turned
    /// red by a callback that tells nothing, one that tells another kind's code, or a release that
    /// is not the closure's drop.
    #[test]
    fn a_watchs_callback_tells_the_c_closure_and_drops_it_once() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        static SEEN: AtomicUsize = AtomicUsize::new(0);
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn on_event(event: *const ClosureEvent, ctx: *mut c_void) {
            let event = event.cast::<zext_declaration_event_t>();
            if ctx as usize == 0x5a
                && (*event).entity == ZEXT_ENTITY_QUERYABLE
                && (*event).kind == ZEXT_DECLARATION_UNDECLARED
                && (*event).id == 3
            {
                SEEN.fetch_add(1, Ordering::SeqCst);
            }
        }
        unsafe extern "C" fn on_drop(ctx: *mut c_void) {
            if ctx as usize == 0x5a {
                DROPS.fetch_add(1, Ordering::SeqCst);
            }
        }

        let sink = watch_sink(
            WatchClosure::uncounted(0x5a as *mut c_void, Some(on_event), Some(on_drop)),
            DeclPlane::Queryables,
        );
        for _ in 0..2 {
            sink.hand(DeclWatchEvent::Undeclared {
                id: 3,
                keyexpr: "",
                peer: None,
            });
        }
        assert_eq!(SEEN.load(Ordering::SeqCst), 2);
        assert_eq!(DROPS.load(Ordering::SeqCst), 0);
        drop(sink);
        assert_eq!(DROPS.load(Ordering::SeqCst), 1, "the C drop ran once");
    }

    /// Each plane's listener tells its own kind's entity code, which names the plane back. Turned
    /// red by a plane whose row names another kind.
    #[test]
    fn each_planes_marshal_tells_its_own_entity_code() {
        use core::sync::atomic::{AtomicU8, Ordering};
        static TOLD: AtomicU8 = AtomicU8::new(u8::MAX);
        unsafe extern "C" fn note(event: *const ClosureEvent, _: *mut c_void) {
            TOLD.store(
                (*event.cast::<zext_declaration_event_t>()).entity,
                Ordering::SeqCst,
            );
        }
        for (plane, code) in [
            (DeclPlane::Subscribers, ZEXT_ENTITY_SUBSCRIBER),
            (DeclPlane::Queryables, ZEXT_ENTITY_QUERYABLE),
            (DeclPlane::Tokens, ZEXT_ENTITY_LIVELINESS_TOKEN),
        ] {
            assert_eq!(plane_of(code), Some(plane), "the code names the plane back");
            let sink = watch_sink(
                WatchClosure::uncounted(core::ptr::null_mut(), Some(note), None),
                plane,
            );
            sink.hand(DeclWatchEvent::Synced { peer: None });
            assert_eq!(TOLD.load(Ordering::SeqCst), code, "{plane:?}");
        }
    }

    /// A watch's block holds an entity's handle: its session's engine, one count of it, and its
    /// row there, a watch's; its undeclaration lets the closure go once and the count back,
    /// leaving the block null, and a second finds nothing to do. A declare past the watches the
    /// session's limit admits is refused, its block null and the program's drop run, and takes no
    /// count. The CONTROL is the session's count of its engine before the declarations. Turned red
    /// by a handle that keeps no count or one too many, a row that names no watch, an
    /// undeclaration that leaves the closure held, or a refusal that keeps the closure.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_watchs_handle_holds_its_engine_and_its_row() {
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };
        use core::sync::atomic::{AtomicUsize, Ordering};
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn on_event(_: *const ClosureEvent, _: *mut c_void) {}
        unsafe extern "C" fn on_drop(_: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let before = EngineHold::holders(&engine);
        let declare = |watch: &mut zext_owned_declaration_listener_t| {
            // SAFETY: a live session, a local watch and functions that touch no context.
            unsafe {
                zext_declare_declaration_listener(
                    loaned,
                    watch,
                    ZEXT_ENTITY_SUBSCRIBER,
                    &mut closure_of(Some(on_event), Some(on_drop), core::ptr::null_mut()),
                    core::ptr::null(),
                )
            }
        };

        let mut watch = zext_owned_declaration_listener_t::null_value();
        assert_eq!(declare(&mut watch), Z_OK);
        assert!(!watch._handle.is_null(), "the block leads with its engine");
        assert_eq!(
            EngineHold::holders(&engine),
            before + 1,
            "the block holds one count of the engine"
        );
        // SAFETY: the block holds the entity's handle the declare wrote.
        let row = unsafe { &*core::ptr::from_ref(&watch).cast::<EntityHandle>() }.row();
        assert!(row.as_decl_watch().is_some(), "its row is a watch's");

        // Every watch the session admits held, the next declare is refused and lets go of the
        // program's context.
        let mut held = alloc::vec::Vec::new();
        let refused = loop {
            let mut more = zext_owned_declaration_listener_t::null_value();
            let code = declare(&mut more);
            if code != Z_OK {
                assert!(more._handle.is_null(), "a refused watch is left empty");
                break code;
            }
            held.push(more);
            assert!(held.len() <= 64, "the session's limit bounds the watches");
        };
        assert_eq!(refused, crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            1,
            "the refused watch's drop ran"
        );
        assert_eq!(EngineHold::holders(&engine), before + 1 + held.len());
        for mut more in held {
            // SAFETY: `more` holds a watch declared above.
            unsafe { zext_declaration_listener_drop(zext_declaration_listener_move(&mut more)) };
        }

        let drops = DROPS.load(Ordering::SeqCst);
        // SAFETY: `watch` holds the watch declared above.
        unsafe { zext_undeclare_declaration_listener(zext_declaration_listener_move(&mut watch)) };
        assert!(watch._handle.is_null(), "the block is null");
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            drops + 1,
            "the dropped watch's drop ran"
        );
        assert_eq!(EngineHold::holders(&engine), before);
        // SAFETY: as above; the block holds none now.
        unsafe { zext_undeclare_declaration_listener(zext_declaration_listener_move(&mut watch)) };
        assert_eq!(DROPS.load(Ordering::SeqCst), drops + 1, "nothing more");

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The doors take the program's context on every path: each refusal runs its drop once,
    /// before it returns, and leaves the watch null.
    #[test]
    fn every_refusal_runs_the_programs_drop_once_and_leaves_the_watch_null() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn on_event(_: *const ClosureEvent, _: *mut c_void) {}
        unsafe extern "C" fn on_drop(_: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }

        // A watch that holds something stale, which a refusal must not leave behind.
        let mut stale = 0u8;
        // SAFETY: every pointer is null or a local the call may write; no session is named.
        unsafe {
            let mut watch = zext_owned_declaration_listener_t {
                _handle: core::ptr::addr_of_mut!(stale).cast::<c_void>(),
                _pad: [core::ptr::addr_of_mut!(stale).cast::<c_void>(); 2],
            };
            assert_eq!(
                zext_declare_declaration_listener(
                    core::ptr::null(),
                    &mut watch,
                    ZEXT_ENTITY_SUBSCRIBER,
                    &mut closure_of(Some(on_event), Some(on_drop), core::ptr::null_mut()),
                    core::ptr::null(),
                ),
                Z_ERR_NULL,
                "no session"
            );
            assert!(watch._handle.is_null(), "a refused listener holds none");
            assert_eq!(DROPS.load(Ordering::SeqCst), 1);

            assert_eq!(
                zext_declare_declaration_listener(
                    core::ptr::null(),
                    &mut watch,
                    ZEXT_ENTITY_SUBSCRIBER,
                    &mut closure_of(None, Some(on_drop), core::ptr::null_mut()),
                    core::ptr::null(),
                ),
                Z_ERR_NULL,
                "a closure with no call"
            );
            assert_eq!(DROPS.load(Ordering::SeqCst), 2);

            assert_eq!(
                zext_declare_declaration_listener(
                    core::ptr::null(),
                    &mut watch,
                    ZEXT_ENTITY_SUBSCRIBER,
                    core::ptr::null_mut(),
                    core::ptr::null(),
                ),
                Z_ERR_NULL,
                "no closure"
            );
            assert_eq!(DROPS.load(Ordering::SeqCst), 2, "no closure, no drop");

            // The closure is taken whatever the door answers: its source is left null.
            let mut moved = closure_of(Some(on_event), Some(on_drop), core::ptr::null_mut());
            assert_eq!(
                zext_declare_declaration_listener(
                    core::ptr::null(),
                    &mut watch,
                    ZEXT_ENTITY_SUBSCRIBER,
                    &mut moved,
                    core::ptr::null(),
                ),
                Z_ERR_NULL
            );
            assert!(moved._this.call.is_none() && moved._this.drop.is_none());
            assert_eq!(DROPS.load(Ordering::SeqCst), 3);

            assert_eq!(
                zext_declare_declaration_listener(
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    ZEXT_ENTITY_SUBSCRIBER,
                    &mut closure_of(Some(on_event), Some(on_drop), core::ptr::null_mut()),
                    core::ptr::null(),
                ),
                Z_ERR_NULL,
                "no listener to write"
            );
            assert_eq!(DROPS.load(Ordering::SeqCst), 4);

            // A null listener and an empty one are left as they are, by either door.
            zext_undeclare_declaration_listener(core::ptr::null_mut());
            zext_undeclare_declaration_listener(zext_declaration_listener_move(&mut watch));
            zext_declaration_listener_drop(zext_declaration_listener_move(&mut watch));
            assert!(watch._handle.is_null());
            assert_eq!(DROPS.load(Ordering::SeqCst), 4);
        }
    }

    /// The listener's L2 forms: null leaves it holding none, all three words of it, check reads
    /// whether it holds one, loan and move hand back the same words. Turned red by a null that
    /// leaves a word, a check that reads anything but the leading word, or a loan or move that is
    /// not the owned listener itself.
    #[test]
    fn the_listeners_handle_forms_read_and_write_its_words() {
        let mut word = 0u8;
        let at_word = core::ptr::addr_of_mut!(word).cast::<c_void>();
        let mut listener = zext_owned_declaration_listener_t {
            _handle: at_word,
            _pad: [at_word; 2],
        };
        let at = core::ptr::addr_of_mut!(listener) as usize;
        // SAFETY: a local listener, read and written in place; null pointers are the cases under
        // test.
        unsafe {
            assert!(zext_internal_declaration_listener_check(&listener));
            assert_eq!(zext_declaration_listener_loan(&listener) as usize, at);
            assert_eq!(zext_declaration_listener_move(&mut listener) as usize, at);
            zext_internal_declaration_listener_null(&mut listener);
            assert!(listener._handle.is_null());
            assert!(listener._pad.iter().all(|word| word.is_null()));
            assert!(!zext_internal_declaration_listener_check(&listener));
            assert!(!zext_internal_declaration_listener_check(core::ptr::null()));
            zext_internal_declaration_listener_null(core::ptr::null_mut());
        }
    }
}
