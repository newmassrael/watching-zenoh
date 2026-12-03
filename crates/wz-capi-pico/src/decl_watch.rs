// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_decl_watch_declare` and `zext_decl_watch_drop`: what the peers of a session declare
//! and retract, told to a C program (the declaration watch).
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h` (the
//! extension namespace, apart from the drop-in headers). It is in a build with either of the
//! capabilities `remote-declaration-watch` and `declarations-synced-event`, both off by default:
//!
//! * every build with the door tells a watch each subscriber, queryable or liveliness token a
//!   peer declares (`ZEXT_DECL_DECLARED`, with the id the peer declared it under and its key
//!   expression, and whether the peer held it when the watch was declared or declared it after,
//!   `phase`) and each one it retracts (`ZEXT_DECL_UNDECLARED`, with the id and, for a subscriber
//!   or a queryable, the key it was declared on, which the peer's table of what it declared names;
//!   the wire names none, so a token's retraction has no key);
//! * a watch declared with options (`zext_decl_watch_declare_with_options`) may be narrowed to a
//!   key expression: it is told a declaration on a key that intersects it, and the retraction of
//!   each such declaration, judged by the key it was declared on;
//! * with `remote-declaration-watch` each event names the peer, as the zenoh id its link's
//!   handshake gave (`zid` and `zid_len`); without it `zid_len` is 0, the peer unknown;
//! * with `declarations-synced-event` a watch is told once per establishment of a link that the
//!   peer has sent everything it held when the link came up (`ZEXT_DECL_SYNCED`); without it
//!   that event is never told;
//! * a watch whose events the library had no room to hold is told how many it lost
//!   (`ZEXT_DECL_LOST`, the count in `id`) ahead of its next event.
//!
//! What a watch hears, and what it does not, is the port's ([`wz_capi_port::decl_watch`]): of
//! subscribers and queryables, what each peer holds when the watch is declared, told first as
//! declarations, then the peers' declarations from then on, on every link the session holds and
//! every link that comes up later; of tokens, what comes after; and no undeclaration for what a
//! peer held on a link that was lost.
//! Both engines watch: the tokio engine on each of its faces, the cooperative engine from the
//! dispatch of what each link of the session receives.
//!
//! The callback runs where the session hands out its callbacks, the drive of its links, never
//! under a lock of the library, so it may call into the session; the event and the key it points
//! to are valid only for the call. `drop(context)` runs once, after the last call: when the watch
//! is dropped, or when the session is closed if that comes first. A program may free what the
//! callback reads once `zext_decl_watch_drop` returns, as after an undeclare of pico's own
//! entities; dropped from inside the callback, the drop runs when the callback returns.

use core::ffi::{c_char, c_void};

use wz_capi_port::{
    DeclPhase, DeclPlane, DeclWatchEvent, DeclWatchId, DeclWatchKey, DeclWatchSink,
};
use wz_session_core::session_zid::ZID_MAX;

use crate::ffi::{catch, guarded, CClosure, InCallback};
use crate::object_slot::{
    closures_of, count_in_entity, kept_at, retire_entity, Answering, Kind, Slot,
};
use crate::refusal::{refusal_code, Door};
use crate::result::{
    ZResult, Z_ERR_INVALID, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use crate::session::{engine_held, session_handle, z_loaned_session_t, EngineHold};

/// The peer declared an entity.
pub const ZEXT_DECL_DECLARED: u8 = 0;
/// The peer retracted an entity it had declared.
pub const ZEXT_DECL_UNDECLARED: u8 = 1;
/// The peer has sent every declaration it held when its link came up.
pub const ZEXT_DECL_SYNCED: u8 = 2;
/// The library had no room to hold events the watch was owed: `id` counts those lost.
pub const ZEXT_DECL_LOST: u8 = 3;

/// A watch of the peers' subscribers.
pub const ZEXT_DECL_SUBSCRIBER: u8 = 0;
/// A watch of the peers' queryables.
pub const ZEXT_DECL_QUERYABLE: u8 = 1;
/// A watch of the peers' liveliness tokens.
pub const ZEXT_DECL_TOKEN: u8 = 2;

/// An event that states no phase: a loss, which may span both.
pub const ZEXT_DECL_PHASE_UNSTATED: u8 = 0;
/// A declaration the peer held when the watch was declared, told in the watch's catch-up ahead
/// of every live event.
pub const ZEXT_DECL_PHASE_INITIAL: u8 = 1;
/// A declaration made, or a retraction or a sync told, after the watch was declared.
pub const ZEXT_DECL_PHASE_LIVE: u8 = 2;

/// One event of a declaration watch, as the callback reads it. 64 bytes on a 64-bit target, 48 on
/// a 32-bit one; the reserved bytes are zero. Sized by its first field: `struct_size` states the
/// bytes the library filled, and a later build appends its fields at the end, so a program built
/// against a later struct reads a field only when it ends at or under `struct_size`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct zext_decl_event_t {
    /// The bytes of this struct the library filled: its size.
    pub struct_size: usize,
    /// `ZEXT_DECL_DECLARED`, `_UNDECLARED`, `_SYNCED` or `_LOST`.
    pub kind: u8,
    /// The kind of entity the watch was declared for: `ZEXT_DECL_SUBSCRIBER`, `_QUERYABLE` or
    /// `_TOKEN`.
    pub entity: u8,
    /// How many bytes of `zid` name the peer; 0 when the peer is not known (a build without
    /// `remote-declaration-watch`, or a link that no longer held its identity).
    pub zid_len: u8,
    /// Zero.
    pub reserved: u8,
    /// The id the peer declared the entity under, which its undeclaration names again; 0 for
    /// `ZEXT_DECL_SYNCED`; how many events were lost for `ZEXT_DECL_LOST`.
    pub id: u64,
    /// The key expression of a `ZEXT_DECL_DECLARED`, and of the declaration a
    /// `ZEXT_DECL_UNDECLARED` retracts where the library knows it (a subscriber's or a
    /// queryable's), not NUL-terminated and valid only for the call; null for the others.
    pub keyexpr: *const c_char,
    /// The length of `keyexpr` in bytes; 0 when it is null.
    pub keyexpr_len: usize,
    /// The peer's zenoh id in the layout of `z_id_t`, zero past `zid_len`.
    pub zid: [u8; ZID_MAX],
    /// `ZEXT_DECL_PHASE_INITIAL` for a declaration the peer held when the watch was declared,
    /// `ZEXT_DECL_PHASE_LIVE` for one made after and for a retraction or a sync,
    /// `ZEXT_DECL_PHASE_UNSTATED` for a loss.
    pub phase: u8,
    /// Zero.
    pub reserved_tail: [u8; 7],
}

/// How a watch is declared (`zext_decl_watch_declare_with_options`). Sized by its first field, as
/// the program compiled it: a later build appends its fields at the end, a field past the
/// program's `struct_size` read as its absent value.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_decl_watch_options_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_options`).
    pub struct_size: usize,
    /// The key expression a declaration must intersect to be told, borrowed for the call; null
    /// for every key.
    pub keyexpr: *const crate::abi::z_loaned_keyexpr_t,
}

impl Default for zext_decl_watch_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            keyexpr: core::ptr::null(),
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct (every key).
unsafe impl crate::sized_in::SizedIn for zext_decl_watch_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The key the options `options` narrow a watch to (null options: every key), borrowed for as
/// long as the program lends it: `Z_ERR_INVALID` for a key that is not UTF-8, and the size rule's
/// codes for a struct the program sized wrongly (`crate::sized_in::read_in`).
///
/// # Safety
/// `options` is null or points at options of their `struct_size`, whose `keyexpr` is null or a
/// live loaned key expression.
unsafe fn watch_key<'a>(
    options: *const zext_decl_watch_options_t,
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
        None => Err(Z_ERR_INVALID),
    }
}

/// The phase code of `event`.
fn phase_code(event: &DeclWatchEvent<'_>) -> u8 {
    match event.phase() {
        Some(DeclPhase::Initial) => ZEXT_DECL_PHASE_INITIAL,
        Some(DeclPhase::Live) => ZEXT_DECL_PHASE_LIVE,
        None => ZEXT_DECL_PHASE_UNSTATED,
    }
}

/// What a watch tells: called with the program's `context` and the event.
pub type zext_decl_watch_fn =
    unsafe extern "C" fn(context: *mut c_void, event: *const zext_decl_event_t);

/// What runs once when a watch lets go of the program's `context`.
pub type zext_decl_watch_drop_fn = unsafe extern "C" fn(context: *mut c_void);

/// An owned declaration watch: `_val` is null when it holds none. Dropping it with
/// `zext_decl_watch_drop` stops the watch. The field is the program's to read, as the header
/// declares it, and the library's alone to write.
#[repr(C)]
pub struct zext_owned_decl_watch_t {
    pub _val: *mut c_void,
}

/// The program's callback, its context and its drop, kept in the watch's place ([`WatchPlace`])
/// and called there by the raw callback the engine holds ([`watch_sink_at`]). The engine calls it
/// where the session dispatches what its links receive, and lets it go after its last call, which
/// runs the program's `drop(context)` once.
type WatchClosure = CClosure<Option<zext_decl_watch_fn>>;

/// Behind a [`zext_owned_decl_watch_t`]: the engine the watch is declared on and its id there,
/// which the watch's drop retracts. It lies in the watch's place, a place of the session's own for
/// the kind (`crate::object_slot::Kind::DeclWatch`).
pub(crate) struct WatchState {
    engine: EngineHold,
    id: DeclWatchId,
}

/// What a watch's place keeps past its handle, for the callback the engine holds: the program's
/// closure, which the engine's release takes out, and the entity code each event is told with.
pub(crate) struct WatchKept {
    closure: WatchClosure,
    entity: u8,
}

// The engine's release takes the closure out, so the place ends nothing of the part.
impl crate::object_slot::KeptPast for WatchKept {}

/// A declaration watch's place: its handle's state, and what the engine's callback reads past it;
/// the last of the handle and the closure gives the place back (`crate::object_slot::Answering`).
pub(crate) type WatchPlace = Answering<WatchState, WatchKept>;

/// The plane an entity code names, or `None` for a code that is none of the three.
fn plane_of(entity: u8) -> Option<DeclPlane> {
    match entity {
        ZEXT_DECL_SUBSCRIBER => Some(DeclPlane::Subscribers),
        ZEXT_DECL_QUERYABLE => Some(DeclPlane::Queryables),
        ZEXT_DECL_TOKEN => Some(DeclPlane::Tokens),
        _ => None,
    }
}

/// The record the callback is handed for `event`, on a watch of `entity`. Its key points into
/// `event`, so it is valid for as long as the event is borrowed.
fn record_of(entity: u8, event: &DeclWatchEvent<'_>) -> zext_decl_event_t {
    let kind = match event {
        DeclWatchEvent::Declared { .. } => ZEXT_DECL_DECLARED,
        DeclWatchEvent::Undeclared { .. } => ZEXT_DECL_UNDECLARED,
        DeclWatchEvent::Synced { .. } => ZEXT_DECL_SYNCED,
        DeclWatchEvent::Lost { .. } => ZEXT_DECL_LOST,
    };
    let (keyexpr, keyexpr_len) = match event.keyexpr() {
        Some(key) => (key.as_ptr().cast::<c_char>(), key.len()),
        None => (core::ptr::null(), 0),
    };
    let (zid, zid_len) = match event.peer_zid() {
        Some(zid) => (zid.to_padded(), zid.as_slice().len() as u8),
        None => ([0u8; ZID_MAX], 0),
    };
    zext_decl_event_t {
        struct_size: core::mem::size_of::<zext_decl_event_t>(),
        kind,
        entity,
        zid_len,
        reserved: 0,
        id: event.declaration_id().or(event.lost()).unwrap_or(0),
        keyexpr,
        keyexpr_len,
        zid,
        phase: phase_code(event),
        reserved_tail: [0; 7],
    }
}

/// Hand `event` to the program's callback.
fn tell(closure: &WatchClosure, entity: u8, event: &DeclWatchEvent<'_>) {
    let Some(call) = closure.call else {
        return;
    };
    let record = record_of(entity, event);
    let context = closure.context.0;
    let Some(_in_callback) = InCallback::enter() else {
        return;
    };
    // SAFETY: the program's callback, called as its declaration says, with a record that outlives
    // the call.
    let _ = catch(|| unsafe { call(context, &record) });
}

/// Watch what the peers of `session` declare and retract of the kind `entity` names
/// (`ZEXT_DECL_SUBSCRIBER`, `_QUERYABLE` or `_TOKEN`), telling each event to `call` with
/// `context`, and write the watch to `watch`.
///
/// The library takes `context` on every path: on a refusal `drop(context)` runs (when `drop` is
/// not null) before this returns, and `watch` is left null. `Z_ERR_NULL` for a null `watch`,
/// `call` or session; `Z_ERR_INVALID` for an `entity` that is none of the three;
/// `Z_ERR_SESSION_CLOSED` for a closed session; `ZEXT_ERR_UNSUPPORTED` when the session's engine
/// does not watch, or this build hears no declaration of that kind; `_Z_ERR_SYSTEM_OUT_OF_MEMORY`
/// when the session holds as many watches as its `MAX_DECL_WATCHES` admits, or as many observers
/// of what a peer declares as its bound allows.
///
/// # Safety
/// `session` is a loaned session of this library or null; `watch` is writable or null; `call` and
/// `drop` are safe to call as the module doc says, with `context`, for as long as the watch holds
/// it.
#[no_mangle]
pub unsafe extern "C" fn zext_decl_watch_declare(
    session: *const z_loaned_session_t,
    watch: *mut zext_owned_decl_watch_t,
    entity: u8,
    call: Option<zext_decl_watch_fn>,
    drop: Option<zext_decl_watch_drop_fn>,
    context: *mut c_void,
) -> ZResult {
    // SAFETY: the caller's, with no options.
    unsafe {
        zext_decl_watch_declare_with_options(
            session,
            watch,
            entity,
            core::ptr::null(),
            call,
            drop,
            context,
        )
    }
}

/// Fill in the default watch options: every key.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than
/// (`crate::sized_options::write_default`).
#[no_mangle]
pub unsafe extern "C" fn zext_decl_watch_options_default(this_: *mut zext_decl_watch_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::sized_options::write_default(this_, &zext_decl_watch_options_t::default()) };
}

/// [`zext_decl_watch_declare`], declared as `options` say (null: the defaults): narrowed to the
/// key expression they name, a watch is told a declaration on a key that intersects it and the
/// retraction of each such declaration, judged by the key it was declared on.
///
/// Refused as `zext_decl_watch_declare` is, and besides: `Z_ERR_INVALID` for a key that is not
/// UTF-8; `Z_EINVAL` for options whose `struct_size` is under the struct's first version, and
/// `ZEXT_ERR_UNSUPPORTED` for options longer than this build's with a byte set past it
/// (`crate::sized_in`); `ZEXT_ERR_UNSUPPORTED` for a keyed watch of tokens, whose retractions
/// name no key the library could judge them by; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for a key longer
/// than any the session holds.
///
/// # Safety
/// As `zext_decl_watch_declare`; `options` is null or points at options of their
/// `struct_size`, whose key expression is null or live for the call.
#[no_mangle]
pub unsafe extern "C" fn zext_decl_watch_declare_with_options(
    session: *const z_loaned_session_t,
    watch: *mut zext_owned_decl_watch_t,
    entity: u8,
    options: *const zext_decl_watch_options_t,
    call: Option<zext_decl_watch_fn>,
    drop: Option<zext_decl_watch_drop_fn>,
    context: *mut c_void,
) -> ZResult {
    guarded(|| {
        // From here the closure owns `drop(context)`: every return below that does not hand it to
        // the engine releases it, which runs the program's drop.
        let closure = WatchClosure::uncounted(context, call, drop);
        if watch.is_null() {
            return Z_ERR_NULL;
        }
        (*watch)._val = core::ptr::null_mut();
        if call.is_none() {
            return Z_ERR_NULL;
        }
        let key = match watch_key(options) {
            Ok(keyexpr) => DeclWatchKey { keyexpr },
            Err(code) => return code,
        };
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        let Some(plane) = plane_of(entity) else {
            return Z_ERR_INVALID;
        };
        if handle.is_closed() {
            return Z_ERR_SESSION_CLOSED;
        }
        let engine = engine_held(handle);
        let Some(place) = Slot::<WatchPlace>::take_entity(engine, Kind::DeclWatch) else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        let object = place
            .fill_answering(
                WatchState {
                    engine: crate::session::EngineHold::clone(engine),
                    id: 0,
                },
                WatchKept { closure, entity },
            )
            .cast::<WatchState>();
        // The closure lies in the place now, counted there before the engine can call it or let
        // it go.
        let kept = kept_at::<WatchState, WatchKept>(object);
        count_in_entity::<WatchState, WatchKept, _>(object, &mut (*kept).closure);
        match wz_capi_port::SessionEngine::declare_decl_watch(
            crate::session::EngineHold::as_ref(engine),
            plane,
            key,
            watch_sink_at(object),
        ) {
            Ok(id) => {
                (*object).id = id;
                (*watch)._val = object.cast::<c_void>();
                Z_OK
            }
            Err(refusal) => {
                // The refusal let go of the callback, and so of the closure; the place goes back
                // with the state.
                retire_entity::<WatchState, WatchKept>(object);
                refusal_code(refusal, Door::DeclWatch)
            }
        }
    })
}

/// Stop the watch `watch` holds and leave it null: no event is told after this returns, and the
/// program's `drop(context)` has run by then, unless this is called from inside the watch's own
/// callback, when it runs as the callback returns. A null `watch`, or one that holds none, is left
/// as it is; a watch whose session was closed has been released by the close already.
///
/// # Safety
/// `watch` is null or a watch this library wrote.
#[no_mangle]
pub unsafe extern "C" fn zext_decl_watch_drop(watch: *mut zext_owned_decl_watch_t) {
    let _ = guarded(|| {
        if watch.is_null() {
            return Z_OK;
        }
        let val = core::mem::replace(&mut (*watch)._val, core::ptr::null_mut());
        if val.is_null() {
            return Z_OK;
        }
        // A non-null `_val` is the object `zext_decl_watch_declare` placed, let go of once: the
        // slot is null from the line above.
        let object = val.cast::<WatchState>();
        wz_capi_port::SessionEngine::undeclare_decl_watch(
            crate::session::EngineHold::as_ref(&(*object).engine),
            (*object).id,
        );
        closures_of::<WatchState, WatchKept>(object).wait_none();
        retire_entity::<WatchState, WatchKept>(object);
        Z_OK
    });
}

/// The callback the engine holds for the watch whose state is at `object`: a raw one whose
/// context is the place, telling each event to the closure kept there through a shared borrow, and
/// whose release takes the closure out and drops it once, after the last call: its C
/// `drop(context)` runs, and the place goes back if the handle let go of it first. Nothing is
/// allocated.
///
/// # Safety
/// `object` is the object of a live place filled for an `Answering<T, WatchKept>` whose closure
/// is counted in it and taken out by nothing but the callback made here.
unsafe fn watch_sink_at<T>(object: *mut T) -> DeclWatchSink {
    /// # Safety
    /// `context` is the object of a place whose closure the release has not taken out.
    unsafe fn call<T>(context: *mut c_void, event: &DeclWatchEvent<'_>) {
        // SAFETY: the caller's: what is kept stands in the place and is only read here.
        let kept = unsafe { &*kept_at::<T, WatchKept>(context.cast::<T>()) };
        tell(&kept.closure, kept.entity, event);
    }
    /// # Safety
    /// As `call`'s, and nothing calls either again.
    unsafe fn release<T>(context: *mut c_void) {
        // SAFETY: the caller's: the closure is taken out once, here, and dropped out of the place,
        // as its drop may give the place back.
        let closure = unsafe {
            core::ptr::read(core::ptr::addr_of!(
                (*kept_at::<T, WatchKept>(context.cast::<T>())).closure
            ))
        };
        drop(closure);
    }
    // SAFETY: `call` borrows what the place keeps, which stands until `release` takes the closure
    // out once, after the last call, as the closure is counted in the place.
    unsafe { DeclWatchSink::raw(call::<T>, object.cast::<c_void>(), Some(release::<T>)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEER: [u8; 5] = [0x10, 0x20, 0x00, 0x30, 0x40];

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn the_event_has_the_layout_the_header_declares() {
        use core::mem::{offset_of, size_of};
        assert_eq!(size_of::<zext_decl_event_t>(), 64);
        assert_eq!(offset_of!(zext_decl_event_t, kind), 8);
        assert_eq!(offset_of!(zext_decl_event_t, entity), 9);
        assert_eq!(offset_of!(zext_decl_event_t, zid_len), 10);
        assert_eq!(offset_of!(zext_decl_event_t, reserved), 11);
        assert_eq!(offset_of!(zext_decl_event_t, id), 16);
        assert_eq!(offset_of!(zext_decl_event_t, keyexpr), 24);
        assert_eq!(offset_of!(zext_decl_event_t, keyexpr_len), 32);
        assert_eq!(offset_of!(zext_decl_event_t, zid), 40);
        assert_eq!(offset_of!(zext_decl_event_t, phase), 56);
        assert_eq!(offset_of!(zext_decl_event_t, reserved_tail), 57);
        assert_eq!(size_of::<zext_owned_decl_watch_t>(), 8);
        assert_eq!(size_of::<zext_decl_watch_options_t>(), 16);
        assert_eq!(offset_of!(zext_decl_watch_options_t, keyexpr), 8);
    }

    /// The event is sized by its first field, a `size_t`, on every target, and its last field
    /// ends the struct, so a field a later build appends lies past every byte this build fills.
    /// Turned red by a field put before `struct_size`, or a `struct_size` narrower than a word.
    #[test]
    fn the_event_is_sized_by_its_first_field() {
        use core::mem::{offset_of, size_of};
        assert_eq!(offset_of!(zext_decl_event_t, struct_size), 0);
        assert_eq!(
            offset_of!(zext_decl_event_t, kind),
            size_of::<usize>(),
            "struct_size is a size_t"
        );
        assert_eq!(
            offset_of!(zext_decl_event_t, reserved_tail) + 7,
            size_of::<zext_decl_event_t>(),
            "no tail padding"
        );
        assert_eq!(
            offset_of!(zext_decl_event_t, phase),
            offset_of!(zext_decl_event_t, zid) + ZID_MAX,
            "the phase is appended past every field of the first version"
        );
    }

    #[test]
    fn each_entity_code_names_its_plane_and_no_other_code_names_one() {
        assert_eq!(plane_of(ZEXT_DECL_SUBSCRIBER), Some(DeclPlane::Subscribers));
        assert_eq!(plane_of(ZEXT_DECL_QUERYABLE), Some(DeclPlane::Queryables));
        assert_eq!(plane_of(ZEXT_DECL_TOKEN), Some(DeclPlane::Tokens));
        assert_eq!(plane_of(3), None);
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
                ZEXT_DECL_QUERYABLE,
                &DeclWatchEvent::Declared {
                    id: 41,
                    keyexpr: key,
                    peer: Some(&PEER),
                    phase: DeclPhase::Live,
                },
            ),
            record_of(
                ZEXT_DECL_SUBSCRIBER,
                &DeclWatchEvent::Undeclared {
                    id: 7,
                    keyexpr: key,
                    peer: None,
                },
            ),
            record_of(ZEXT_DECL_TOKEN, &DeclWatchEvent::Synced { peer: None }),
            record_of(ZEXT_DECL_QUERYABLE, &DeclWatchEvent::Lost { count: 5 }),
        ];
        let last_end = offset_of!(zext_decl_event_t, reserved_tail) + 7;
        for record in records {
            assert_eq!(record.struct_size, size_of::<zext_decl_event_t>());
            assert!(last_end <= record.struct_size, "every member is filled");
        }
    }

    #[test]
    fn a_declaration_is_told_with_its_key_and_its_peer() {
        let key = "demo/watch/sub";
        let record = record_of(
            ZEXT_DECL_QUERYABLE,
            &DeclWatchEvent::Declared {
                id: 41,
                keyexpr: key,
                peer: Some(&PEER),
                phase: DeclPhase::Initial,
            },
        );
        assert_eq!(record.kind, ZEXT_DECL_DECLARED);
        assert_eq!(
            record.phase, ZEXT_DECL_PHASE_INITIAL,
            "held when the watch came"
        );
        assert_eq!(record.reserved_tail, [0; 7]);
        assert_eq!(record.entity, ZEXT_DECL_QUERYABLE);
        assert_eq!(record.id, 41);
        assert_eq!(record.keyexpr, key.as_ptr().cast::<c_char>());
        assert_eq!(record.keyexpr_len, key.len());
        assert_eq!(usize::from(record.zid_len), PEER.len());
        assert_eq!(&record.zid[..PEER.len()], &PEER[..]);
        assert!(record.zid[PEER.len()..].iter().all(|b| *b == 0));
        assert_eq!(
            (record.reserved, record.struct_size),
            (0, core::mem::size_of::<zext_decl_event_t>()),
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
            ZEXT_DECL_SUBSCRIBER,
            &DeclWatchEvent::Undeclared {
                id: 7,
                keyexpr: key,
                peer: None,
            },
        );
        assert_eq!(keyed.kind, ZEXT_DECL_UNDECLARED);
        assert_eq!(keyed.keyexpr, key.as_ptr().cast::<c_char>());
        assert_eq!(keyed.keyexpr_len, key.len());
        assert_eq!(keyed.phase, ZEXT_DECL_PHASE_LIVE);
        let token = record_of(
            ZEXT_DECL_TOKEN,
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
            &zext_decl_watch_options_t::default(),
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_decl_watch_options_default(at) },
        );
        crate::sized_in::the_size_rule_holds(&zext_decl_watch_options_t::default(), Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes, with no key expression.
            match unsafe { watch_key(at) } {
                Ok(None) => Z_OK,
                Ok(Some(_)) => Z_ERR_INVALID,
                Err(code) => code,
            }
        });
        // SAFETY: null options.
        assert_eq!(unsafe { watch_key(core::ptr::null()) }, Ok(None));
    }

    #[test]
    fn an_undeclaration_and_a_sync_name_no_key_and_an_unknown_peer_has_no_bytes() {
        let undeclared = record_of(
            ZEXT_DECL_SUBSCRIBER,
            &DeclWatchEvent::Undeclared {
                id: 7,
                keyexpr: "",
                peer: None,
            },
        );
        assert_eq!(undeclared.kind, ZEXT_DECL_UNDECLARED);
        assert_eq!(undeclared.id, 7);
        assert!(undeclared.keyexpr.is_null());
        assert_eq!(undeclared.keyexpr_len, 0);
        assert_eq!(undeclared.zid_len, 0, "no peer is named");
        assert_eq!(undeclared.zid, [0u8; ZID_MAX]);

        let synced = record_of(
            ZEXT_DECL_TOKEN,
            &DeclWatchEvent::Synced { peer: Some(&PEER) },
        );
        assert_eq!(synced.kind, ZEXT_DECL_SYNCED);
        assert_eq!(synced.entity, ZEXT_DECL_TOKEN);
        assert_eq!(synced.id, 0, "a sync is about no one declaration");
        assert!(synced.keyexpr.is_null());
        assert_eq!(usize::from(synced.zid_len), PEER.len());

        let not_a_zid = record_of(
            ZEXT_DECL_TOKEN,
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
        let lost = record_of(ZEXT_DECL_QUERYABLE, &DeclWatchEvent::Lost { count: 5 });
        assert_eq!(lost.kind, ZEXT_DECL_LOST);
        assert_eq!(lost.entity, ZEXT_DECL_QUERYABLE);
        assert_eq!(lost.id, 5, "the count of events lost");
        assert!(lost.keyexpr.is_null());
        assert_eq!(lost.keyexpr_len, 0);
        assert_eq!(lost.zid_len, 0, "a loss names no peer");
        assert_eq!(lost.zid, [0u8; ZID_MAX]);
        assert_eq!(lost.phase, ZEXT_DECL_PHASE_UNSTATED, "a loss may span both");
    }

    /// The engine's callback tells each event to the C closure kept in the watch's place, with the
    /// program's context and the watch's entity code, and letting it go takes the closure out and
    /// runs the C drop once. Turned red by a callback that tells nothing, one that tells the wrong
    /// entity, or one whose release is not the closure's drop.
    #[test]
    fn a_watchs_callback_tells_the_c_closure_and_drops_it_once() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        static SEEN: AtomicUsize = AtomicUsize::new(0);
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn on_event(ctx: *mut c_void, event: *const zext_decl_event_t) {
            if ctx as usize == 0x5a
                && (*event).entity == ZEXT_DECL_QUERYABLE
                && (*event).kind == ZEXT_DECL_UNDECLARED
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

        let mut place = Answering::keeping(
            0_u8,
            WatchKept {
                closure: WatchClosure::uncounted(
                    0x5a as *mut c_void,
                    Some(on_event),
                    Some(on_drop),
                ),
                entity: ZEXT_DECL_QUERYABLE,
            },
        );
        // SAFETY: `place` holds an `Answering<u8, WatchKept>` that outlives the callback, whose
        // closure only the callback takes out.
        let sink = unsafe { watch_sink_at(core::ptr::from_mut(&mut place).cast::<u8>()) };
        for _ in 0..2 {
            sink.call(DeclWatchEvent::Undeclared {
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

    /// A watch holds a place of its session's for the kind from its declare to its drop, and a
    /// declare that finds every place held is refused with nothing declared and the program's
    /// drop run once. Turned red by a watch that takes no place (one past the session's limit
    /// admitted), or one whose drop does not give it back.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_watch_holds_a_place_of_its_session_until_it_is_dropped() {
        use crate::session::{
            engine_held, listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };
        use core::sync::atomic::{AtomicUsize, Ordering};
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn on_event(_: *mut c_void, _: *const zext_decl_event_t) {}
        unsafe extern "C" fn on_drop(_: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        // How many watch places `engine` has free: each claimed, then all given back.
        let free = |engine: &EngineHold| {
            let claimed: alloc::vec::Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::DeclWatch)).collect();
            claimed.len()
        };
        let places = free(&engine);
        assert!(places >= 1, "the session's limit admits a watch");
        let declare = |watch: &mut zext_owned_decl_watch_t| {
            // SAFETY: a live session, a local watch and functions that touch no context.
            unsafe {
                zext_decl_watch_declare(
                    loaned,
                    watch,
                    ZEXT_DECL_SUBSCRIBER,
                    Some(on_event),
                    Some(on_drop),
                    core::ptr::null_mut(),
                )
            }
        };

        let mut watch = zext_owned_decl_watch_t {
            _val: core::ptr::null_mut(),
        };
        assert_eq!(declare(&mut watch), Z_OK);
        assert_eq!(free(&engine), places - 1, "the watch holds one place");

        // Every place held, the next declare is refused and lets go of the program's context.
        let held: alloc::vec::Vec<Slot<u64>> =
            core::iter::from_fn(|| Slot::<u64>::take_entity(&engine, Kind::DeclWatch)).collect();
        let mut refused = zext_owned_decl_watch_t {
            _val: core::ptr::null_mut(),
        };
        assert_eq!(declare(&mut refused), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert!(refused._val.is_null());
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            1,
            "the refused watch's drop ran"
        );
        drop(held);

        // SAFETY: `watch` holds the watch declared above.
        unsafe { zext_decl_watch_drop(&mut watch) };
        assert!(watch._val.is_null());
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            2,
            "the dropped watch's drop ran"
        );
        assert_eq!(free(&engine), places, "its place went back");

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
        unsafe extern "C" fn on_event(_: *mut c_void, _: *const zext_decl_event_t) {}
        unsafe extern "C" fn on_drop(_: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }

        // A watch that holds something stale, which a refusal must not leave behind.
        let mut stale = 0u8;
        // SAFETY: every pointer is null or a local the call may write; no session is named.
        unsafe {
            let mut watch = zext_owned_decl_watch_t {
                _val: core::ptr::addr_of_mut!(stale).cast::<c_void>(),
            };
            assert_eq!(
                zext_decl_watch_declare(
                    core::ptr::null(),
                    &mut watch,
                    ZEXT_DECL_SUBSCRIBER,
                    Some(on_event),
                    Some(on_drop),
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL,
                "no session"
            );
            assert!(watch._val.is_null(), "a refused watch is null");
            assert_eq!(DROPS.load(Ordering::SeqCst), 1);

            assert_eq!(
                zext_decl_watch_declare(
                    core::ptr::null(),
                    &mut watch,
                    ZEXT_DECL_SUBSCRIBER,
                    None,
                    Some(on_drop),
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL,
                "no callback"
            );
            assert_eq!(DROPS.load(Ordering::SeqCst), 2);

            assert_eq!(
                zext_decl_watch_declare(
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    ZEXT_DECL_SUBSCRIBER,
                    Some(on_event),
                    Some(on_drop),
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL,
                "no watch to write"
            );
            assert_eq!(DROPS.load(Ordering::SeqCst), 3);

            // A null watch and an empty one are left as they are.
            zext_decl_watch_drop(core::ptr::null_mut());
            zext_decl_watch_drop(&mut watch);
            assert!(watch._val.is_null());
            assert_eq!(DROPS.load(Ordering::SeqCst), 3);
        }
    }
}
