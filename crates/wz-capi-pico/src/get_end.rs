// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_get` and `zext_liveliness_get`: a get of either kind with what wz adds to its upstream
//! twin, in one sized options struct per door (rule N1 of `docs/design/zext-conventions.md`).
//!
//! `zext_get`'s options (`zext_get_options_t`) state the set of links the get is asked on
//! (`switch-doors`, `crate::link_sets`), the one node it is asked of (`get-to-peer`,
//! `crate::get_to_peer`) and where its end is told (`get-options`); the door is in a build with any
//! of the three, and a member whose capability the build lacks, set, is refused with
//! `ZEXT_ERR_UNSUPPORTED` once the closure is consumed. `zext_liveliness_get`'s
//! (`zext_liveliness_get_options_t`) state where its end is told (`get-options`). Each door with no
//! options is its upstream twin.
//!
//! zenoh-pico ends a get with the drop of its reply closure and says no more, so a program cannot
//! tell a get its peers answered from one whose deadline cut it short, one it cancelled or one its
//! session's close ended. A program that states `ended` has it called once, with the closure's
//! context and the get's end, before the closure's drop, on every path the closure is consumed on.
//!
//! The end is the engine's, noted as it retires the get's row
//! (`wz_capi_port::ReplyCallback::note_end`), unless the call answered an error: then the get was
//! refused, or cancelled for a token cancelled before the call, whatever became of a row the engine
//! had begun for it. A get that reached nobody, of which the engine notes nothing, is answered. An
//! engine that keeps no end of a get (`wz_capi_port::SessionEngine::tells_get_ends`) is refused
//! with `ZEXT_ERR_UNSUPPORTED`, the get not asked.
//!
//! While the door runs, the get's place is held twice: by the engine's callback and by the door,
//! which reads the call's answer. Whichever lets go last tells the end and runs the drop
//! ([`ToldEnd`]), so the end the door settles is never told late, nor the drop run before it.

#[cfg(feature = "get-options")]
use crate::result::Z_ERR_CANCELLED;
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
use crate::result::{ZResult, Z_OK};

#[cfg(feature = "get-options")]
use core::cell::Cell;
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
use core::ffi::c_void;
#[cfg(feature = "get-options")]
use core::sync::atomic::{AtomicU8, Ordering};

#[cfg(feature = "get-options")]
use crate::get_row::GetRecord;
#[cfg(feature = "get-options")]
use crate::pubsub::z_closure_drop_callback_t;

/// How a get ended, as `ended` is told it. A later release may add an end: a program reads one it
/// does not know as an end it cannot name.
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
pub type zext_get_end_t = u8;
/// Every asked leg is over, its Final come or the link it went out on gone, or it reached nobody.
#[cfg(feature = "get-options")]
pub const ZEXT_GET_ANSWERED: zext_get_end_t = 0;
/// Its deadline passed first.
#[cfg(feature = "get-options")]
pub const ZEXT_GET_TIMED_OUT: zext_get_end_t = 1;
/// Its cancellation token, or its querier's undeclaration.
#[cfg(feature = "get-options")]
pub const ZEXT_GET_CANCELLED: zext_get_end_t = 2;
/// Its session closed under it.
#[cfg(feature = "get-options")]
pub const ZEXT_GET_CLOSED: zext_get_end_t = 3;
/// The call refused it: it answered an error.
#[cfg(feature = "get-options")]
pub const ZEXT_GET_REFUSED: zext_get_end_t = 4;

/// What a wz door adds to its upstream twin's one body of a get (`crate::get::get_door_told`):
/// where the get's end is told (`get-options`), and a refusal of the door's own read before the get
/// is asked. Nothing in a build without `zext_get`, where every door is a twin.
#[derive(Clone, Copy)]
pub(crate) struct GetExt {
    #[cfg(feature = "get-options")]
    door: *const DoorTold,
    #[cfg(any(
        feature = "get-options",
        feature = "get-to-peer",
        feature = "switch-doors"
    ))]
    refused: ZResult,
}

impl GetExt {
    /// An upstream twin's: no end told, nothing refused.
    pub(crate) const NONE: Self = Self {
        #[cfg(feature = "get-options")]
        door: core::ptr::null(),
        #[cfg(any(
            feature = "get-options",
            feature = "get-to-peer",
            feature = "switch-doors"
        ))]
        refused: Z_OK,
    };

    /// The code the door refused the get with before it was asked; `Z_OK` for none.
    #[cfg(any(
        feature = "get-options",
        feature = "get-to-peer",
        feature = "switch-doors"
    ))]
    pub(crate) fn refused(&self) -> ZResult {
        self.refused
    }

    /// Where the get's end is told, when the door tells one.
    ///
    /// # Safety
    /// The door's `DoorTold` stands for `'a`, as it does for the call it was made for.
    #[cfg(feature = "get-options")]
    pub(crate) unsafe fn door<'a>(&self) -> Option<&'a DoorTold> {
        // SAFETY: the caller's.
        unsafe { self.door.as_ref() }
    }
}

/// How a get is told it ended: the program's `ended`, called with the end and the closure's
/// context, the context last as every callback's.
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
pub type zext_get_end_fn = unsafe extern "C" fn(end: zext_get_end_t, context: *mut c_void);

/// The wz options of `zext_get`, read under the size rule (`crate::sized_in`); every member's
/// zero is its default.
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_get_options_t {
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The set of links the get is asked on; one of no slot states none (`switch-doors`).
    pub links: crate::link_slots::zext_link_set_t,
    /// Told the get's end, once, before the closure's drop; none for NULL (`get-options`).
    pub ended: Option<zext_get_end_fn>,
    /// The one node the get is asked of, by its zenoh id; NULL for every node, as the twin
    /// (`get-to-peer`).
    pub destination: *const crate::zid::z_id_t,
    /// How a destination no link reaches is asked; only `0`, none, is taken.
    pub fallback: u8,
    /// Zero.
    pub reserved: [u8; 7],
}

#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
impl Default for zext_get_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            links: crate::link_slots::zext_link_set_t { slots: 0 },
            ended: None,
            destination: core::ptr::null(),
            fallback: 0,
            reserved: [0; 7],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its defaults (no set, no
// `ended`, no destination, no fallback).
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
unsafe impl crate::sized_in::SizedIn for zext_get_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The wz options of `zext_liveliness_get`, read under the size rule (`crate::sized_in`); every
/// member's zero is its default.
#[cfg(all(feature = "get-options", feature = "liveliness-get"))]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_liveliness_get_options_t {
    pub struct_size: usize,
    /// Told the get's end, once, before the closure's drop; none for NULL.
    pub ended: Option<zext_get_end_fn>,
    /// Not NULL is refused: a snapshot is asked of every link.
    pub destination: *const crate::zid::z_id_t,
    /// Only `0`, none, is taken.
    pub fallback: u8,
    /// Zero.
    pub reserved: [u8; 7],
}

#[cfg(all(feature = "get-options", feature = "liveliness-get"))]
impl Default for zext_liveliness_get_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            ended: None,
            destination: core::ptr::null(),
            fallback: 0,
            reserved: [0; 7],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its defaults (no `ended`, no
// destination, no fallback).
#[cfg(all(feature = "get-options", feature = "liveliness-get"))]
unsafe impl crate::sized_in::SizedIn for zext_liveliness_get_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// What a get asks of `zext_get`'s options, read: its end told through `ended`, the node it is
/// addressed to and the set of links it is asked on.
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
struct ReadOptions {
    ended: Option<zext_get_end_fn>,
    destination: *const crate::zid::z_id_t,
    #[cfg(feature = "switch-doors")]
    links: crate::link_slots::zext_link_set_t,
    /// `ZEXT_ERR_UNSUPPORTED` for options that ask what this build does not do, which the door
    /// answers once the closure is consumed, with `ended` told where the build tells it; `Z_OK`
    /// otherwise.
    refused: ZResult,
}

#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
impl ReadOptions {
    /// What `options` ask, refused when they set a fallback, a reserved byte or a member of a
    /// capability the build lacks.
    fn of(options: &zext_get_options_t) -> Self {
        let unread = options.fallback != 0
            || options.reserved != [0; 7]
            || options.reserved_size.iter().any(|byte| *byte != 0)
            || (cfg!(not(feature = "get-options")) && options.ended.is_some())
            || (cfg!(not(feature = "switch-doors")) && options.links.slots != 0);
        let refused = if unread {
            crate::result::ZEXT_ERR_UNSUPPORTED
        } else {
            Z_OK
        };
        Self {
            ended: options.ended,
            destination: options.destination,
            #[cfg(feature = "switch-doors")]
            links: options.links,
            refused,
        }
    }
}

/// `zext_get`'s options at `ext`, or the size rule's code the door refuses options it cannot
/// read with; none for NULL. Options read that set a fallback, which no engine of this build asks,
/// a reserved byte, or a member of a capability the build lacks (`ended` without `get-options`, a
/// set of links without `switch-doors`), are refused ([`ReadOptions::refused`]); a destination
/// without `get-to-peer` is refused where it is addressed (`addressed_to`).
///
/// # Safety
/// `ext` is null or points at options of their `struct_size`.
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
unsafe fn read_options(ext: *const zext_get_options_t) -> Result<Option<ReadOptions>, ZResult> {
    if ext.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller's.
    let options = unsafe { crate::sized_in::read_in(ext) }?;
    Ok(Some(ReadOptions::of(&options)))
}

/// The end a door's call settles its get with when it answered `code`: refused for an error,
/// cancelled for a token cancelled before the call; none for `Z_OK`, which leaves the engine's.
#[cfg(feature = "get-options")]
fn settled_end(code: ZResult) -> Option<zext_get_end_t> {
    match code {
        Z_OK => None,
        Z_ERR_CANCELLED => Some(ZEXT_GET_CANCELLED),
        _ => Some(ZEXT_GET_REFUSED),
    }
}

/// The byte `ended` is told for the end an engine noted.
#[cfg(feature = "get-options")]
fn end_code(end: wz_capi_port::GetOutcome) -> zext_get_end_t {
    match end {
        wz_capi_port::GetOutcome::Answered => ZEXT_GET_ANSWERED,
        wz_capi_port::GetOutcome::TimedOut => ZEXT_GET_TIMED_OUT,
        wz_capi_port::GetOutcome::Cancelled => ZEXT_GET_CANCELLED,
        wz_capi_port::GetOutcome::Closed => ZEXT_GET_CLOSED,
        wz_capi_port::GetOutcome::Refused => ZEXT_GET_REFUSED,
    }
}

/// The door's half of a told get, on its frame for the call: the program's `ended`, the closure's
/// context and drop, which the door took off the closure before it handed it on, and the get's
/// place once the get's one body made it.
#[cfg(feature = "get-options")]
pub(crate) struct DoorTold {
    ended: zext_get_end_fn,
    context: *mut c_void,
    drop: z_closure_drop_callback_t,
    place: Cell<*mut GetRecord>,
}

#[cfg(feature = "get-options")]
impl DoorTold {
    /// The end told through this door, as the get's place keeps it.
    pub(crate) fn told_end(&self) -> ToldEnd {
        ToldEnd {
            ended: self.ended,
            context: self.context,
            drop: self.drop,
            end: AtomicU8::new(UNNOTED),
            holds: AtomicU8::new(2),
        }
    }

    /// The get's place, made by the get's one body, which the door lets go of as it settles.
    pub(crate) fn placed(&self, place: *mut GetRecord) {
        self.place.set(place);
    }

    /// Settle the get with the call's answer `code` and let go of the door's hold: the end told
    /// here when the place's callback was let go of already, or when no place was made, which is a
    /// get refused before it was placed.
    ///
    /// # Safety
    /// Called once, after the call; the place, when made, holds the door's hold.
    unsafe fn settle(&self, code: ZResult) {
        let place = self.place.get();
        if place.is_null() {
            let end = settled_end(code).unwrap_or(ZEXT_GET_ANSWERED);
            // SAFETY: the program's contract: `ended` and `drop` with their context, once each,
            // the end before the drop.
            unsafe {
                (self.ended)(end, self.context);
                if let Some(drop) = self.drop {
                    drop(self.context);
                }
            }
            return;
        }
        // SAFETY: the caller's: the place holds the door's hold, let go of here, once.
        unsafe { crate::get::door_lets_go(place, code) };
    }
}

/// No end noted yet.
#[cfg(feature = "get-options")]
const UNNOTED: u8 = 0x7f;
/// Set beside the end the door's call settled, which no engine's note replaces.
#[cfg(feature = "get-options")]
const SETTLED: u8 = 0x80;

/// How a told get's end reaches its program, kept in the get's place: the program's `ended`, the
/// closure's context and drop, the end noted so far, and the two holds of the place, the engine's
/// callback's and the door's. The last of them let go of tells the end and runs the drop.
#[cfg(feature = "get-options")]
pub(crate) struct ToldEnd {
    ended: zext_get_end_fn,
    context: *mut c_void,
    drop: z_closure_drop_callback_t,
    end: AtomicU8,
    holds: AtomicU8,
}

// SAFETY: the context is the program's closure's, which the closure's own argument hands to any
// thread (`crate::get::reply_callback`); the rest is atomic or never written after it is made.
#[cfg(feature = "get-options")]
unsafe impl Send for ToldEnd {}
// SAFETY: as `Send`.
#[cfg(feature = "get-options")]
unsafe impl Sync for ToldEnd {}

#[cfg(feature = "get-options")]
impl ToldEnd {
    /// The end an engine noted as it retired the get; none replaces an end the door settled.
    pub(crate) fn note(&self, end: wz_capi_port::GetOutcome) {
        let code = end_code(end);
        let _ = self
            .end
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |held| {
                (held & SETTLED == 0).then_some(code)
            });
    }

    /// The call answered `code`: an error is the get's end, whatever the engine noted or notes.
    pub(crate) fn settle(&self, code: ZResult) {
        if let Some(end) = settled_end(code) {
            self.end.store(end | SETTLED, Ordering::Release);
        }
    }

    /// Let go of one of the two holds: whether it was the last, whose letting go tells the end.
    pub(crate) fn let_go(&self) -> bool {
        self.holds.fetch_sub(1, Ordering::AcqRel) == 1
    }

    /// Tell the end and run the closure's drop, by the hold let go of last.
    ///
    /// # Safety
    /// Called once, after the last hold was let go of.
    pub(crate) unsafe fn tell(&self) {
        let end = match self.end.load(Ordering::Acquire) & !SETTLED {
            UNNOTED => ZEXT_GET_ANSWERED,
            end => end,
        };
        // SAFETY: the program's contract: `ended` and `drop` with their context, once each, the
        // end before the drop.
        unsafe {
            (self.ended)(end, self.context);
            if let Some(drop) = self.drop {
                drop(self.context);
            }
        }
    }
}

/// Run a get door's body with its end told through `ended`, when the program states one and hands
/// a closure: the closure's drop taken off it, so it is run after the end, and the get settled with
/// the body's answer. The body is the door's upstream twin, handed what the door adds
/// ([`GetExt`]) and `refused`, the door's own refusal, which it answers once the closure is
/// consumed. A NULL closure is told nothing: it has no context to tell.
///
/// # Safety
/// `callback` is null or a valid moved reply closure; `body` consumes it.
#[cfg(feature = "get-options")]
unsafe fn told_door(
    callback: *mut crate::get::z_moved_closure_reply_t,
    ended: Option<zext_get_end_fn>,
    refused: ZResult,
    body: impl FnOnce(GetExt) -> ZResult,
) -> ZResult {
    let ext = GetExt {
        door: core::ptr::null(),
        refused,
    };
    let (Some(ended), Some(moved)) = (ended, unsafe { callback.as_mut() }) else {
        return body(ext);
    };
    let door = DoorTold {
        ended,
        context: moved._this.context,
        drop: moved._this.drop.take(),
        place: Cell::new(core::ptr::null_mut()),
    };
    let code = body(GetExt { door: &door, ..ext });
    // SAFETY: once, after the call.
    unsafe { door.settle(code) };
    code
}

/// A get door's body in a build that tells no end: `ended`, which the options refused, is not
/// called, and the body is handed the door's own refusal alone.
#[cfg(all(
    any(feature = "get-to-peer", feature = "switch-doors"),
    not(feature = "get-options")
))]
fn told_door(
    _callback: *mut crate::get::z_moved_closure_reply_t,
    _ended: Option<zext_get_end_fn>,
    refused: ZResult,
    body: impl FnOnce(GetExt) -> ZResult,
) -> ZResult {
    body(GetExt { refused })
}

/// `z_get` with what `ext` states beside its options (the module doc): the set of links it is
/// asked on, the one node it is asked of, admitted as `crate::get_to_peer::target_of` admits it,
/// and where its end is told. With NULL `ext`, `z_get`. `ext`'s own refusals (the size rule's
/// codes, `ZEXT_ERR_UNSUPPORTED` for a fallback, a reserved byte or a member of a capability the
/// build lacks set), a refused destination and a refused set are answered once the closure and the
/// options are consumed, `ended` told `ZEXT_GET_REFUSED` where the build tells an end.
///
/// # Safety
/// As `z_get`; `ext` is null or points at options of their `struct_size`.
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
#[no_mangle]
pub unsafe extern "C" fn zext_get(
    zs: *const crate::session::z_loaned_session_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    parameters: *const core::ffi::c_char,
    callback: *mut crate::get::z_moved_closure_reply_t,
    options: *mut crate::get::z_get_options_t,
    ext: *const zext_get_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let len = crate::abi::c_str_len(parameters);
        let (read, refused) = match read_options(ext) {
            Ok(read) => {
                let refused = read.as_ref().map_or(Z_OK, |read| read.refused);
                (read, refused)
            }
            Err(code) => (None, code),
        };
        let ended = read.as_ref().and_then(|read| read.ended);
        let addressed = match read.as_ref().map(|read| read.destination) {
            Some(destination) if !destination.is_null() => addressed_to(zs, &*destination),
            _ => Ok(None),
        };
        let links = links_of(zs, read.as_ref());
        told_door(callback, ended, refused, |door| {
            crate::get::get_door_told(
                crate::get::GetFrom::Session {
                    zs,
                    keyexpr,
                    options,
                    addressed,
                    links,
                },
                parameters,
                len,
                callback,
                door,
            )
        })
    })
}

/// The node `destination` names, admitted by the `targeted-query` policy of the session `zs`
/// names.
///
/// # Safety
/// `zs` is null or a live loan.
#[cfg(feature = "get-to-peer")]
unsafe fn addressed_to(
    zs: *const crate::session::z_loaned_session_t,
    destination: &crate::zid::z_id_t,
) -> Result<Option<crate::prelude::Vec<u8>>, ZResult> {
    // SAFETY: the caller's.
    unsafe { crate::get_to_peer::target_of(zs, Some(destination)) }
}

/// A build without `get-to-peer` addresses no get.
#[cfg(all(
    any(feature = "get-options", feature = "switch-doors"),
    not(feature = "get-to-peer")
))]
unsafe fn addressed_to(
    _zs: *const crate::session::z_loaned_session_t,
    _destination: &crate::zid::z_id_t,
) -> Result<Option<crate::prelude::Vec<u8>>, ZResult> {
    Err(crate::result::ZEXT_ERR_UNSUPPORTED)
}

/// The set of links `read` states, admitted on the session `zs` names (`crate::link_sets`).
///
/// # Safety
/// `zs` is null or a live loan.
#[cfg(feature = "switch-doors")]
unsafe fn links_of(
    zs: *const crate::session::z_loaned_session_t,
    read: Option<&ReadOptions>,
) -> crate::door_links::DoorLinks {
    match read {
        // SAFETY: the caller's.
        Some(read) => unsafe { crate::link_sets::links_on(zs, read.links) },
        None => crate::door_links::DoorLinks::NONE,
    }
}

/// A build without `switch-doors` asks every link: a set stated was refused with the options.
#[cfg(all(
    any(feature = "get-options", feature = "get-to-peer"),
    not(feature = "switch-doors")
))]
unsafe fn links_of(
    _zs: *const crate::session::z_loaned_session_t,
    _read: Option<&ReadOptions>,
) -> crate::door_links::DoorLinks {
    crate::door_links::DoorLinks::NONE
}

/// `z_liveliness_get`, told how the get ended (the module doc). With NULL `ext`,
/// `z_liveliness_get`. A destination is `ZEXT_ERR_UNSUPPORTED`: a snapshot is asked of every
/// link. `ext`'s other refusals are answered as `zext_get` answers them.
///
/// # Safety
/// As `z_liveliness_get`; `ext` is null or points at options of their `struct_size`.
#[cfg(all(feature = "get-options", feature = "liveliness-get"))]
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_get(
    zs: *const crate::session::z_loaned_session_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    callback: *mut crate::get::z_moved_closure_reply_t,
    options: *mut crate::liveliness::z_liveliness_get_options_t,
    ext: *const zext_liveliness_get_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let (ended, refused) = if ext.is_null() {
            (None, Z_OK)
        } else {
            match crate::sized_in::read_in(ext) {
                Ok(read) => {
                    let refused = if read.fallback != 0
                        || read.reserved != [0; 7]
                        || !read.destination.is_null()
                    {
                        crate::result::ZEXT_ERR_UNSUPPORTED
                    } else {
                        Z_OK
                    };
                    (read.ended, refused)
                }
                Err(code) => (None, code),
            }
        };
        told_door(callback, ended, refused, |door| {
            crate::get::get_door_told(
                crate::get::GetFrom::Liveliness {
                    zs,
                    keyexpr,
                    options,
                },
                core::ptr::null(),
                0,
                callback,
                door,
            )
        })
    })
}

/// Write the defaults of `zext_get_options_t` (none of its members set) no further than its
/// `struct_size`.
///
/// # Safety
/// `this_` is null or points at options of their `struct_size`.
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
#[no_mangle]
pub unsafe extern "C" fn zext_get_options_default(this_: *mut zext_get_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::sized_options::write_default(this_, &zext_get_options_t::default()) };
}

/// Write the defaults of `zext_liveliness_get_options_t` (none of its members set) no further than
/// its `struct_size`.
///
/// # Safety
/// `this_` is null or points at options of their `struct_size`.
#[cfg(all(feature = "get-options", feature = "liveliness-get"))]
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_get_options_default(
    this_: *mut zext_liveliness_get_options_t,
) {
    // SAFETY: the caller's.
    unsafe {
        crate::sized_options::write_default(this_, &zext_liveliness_get_options_t::default())
    };
}

/// `zext_get`'s refusals of a member whose capability the build lacks, in each build that has the
/// door: the closure is consumed and nothing is asked.
#[cfg(all(
    test,
    any(
        feature = "get-options",
        feature = "get-to-peer",
        feature = "switch-doors"
    )
))]
mod members {
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::get::{z_moved_closure_reply_t, z_owned_closure_reply_t};

    unsafe extern "C" fn count_drop(context: *mut c_void) {
        // SAFETY: the context is a live counter of the test's frame.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }

    /// The code `zext_get` answers on no session for `ext`, and the drops its closure saw.
    fn asked(ext: &zext_get_options_t) -> (ZResult, usize) {
        let drops = AtomicUsize::new(0);
        let mut callback = z_moved_closure_reply_t {
            _this: z_owned_closure_reply_t {
                context: core::ptr::from_ref(&drops).cast_mut().cast(),
                call: None,
                drop: Some(count_drop),
            },
        };
        // SAFETY: the closure and the options are live; a null session and key are refused once
        // the closure is consumed.
        let code = unsafe {
            zext_get(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
                &mut callback,
                core::ptr::null_mut(),
                ext,
            )
        };
        (code, drops.load(Ordering::SeqCst))
    }

    /// The defaults set none of the members, written no further than `struct_size`, and the
    /// options are read under the size rule.
    #[test]
    fn the_options_keep_the_size_rule() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            &zext_get_options_t::default(),
            |a, b| {
                a.links == b.links
                    && a.ended.is_none() == b.ended.is_none()
                    && a.destination == b.destination
                    && a.fallback == b.fallback
                    && a.reserved == b.reserved
            },
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            |at| unsafe { zext_get_options_default(at) },
        );
        crate::sized_in::the_size_rule_holds(&zext_get_options_t::default(), Z_OK, |at| {
            // SAFETY: as above.
            unsafe { read_options(at) }.map_or_else(|code| code, |_| Z_OK)
        });
    }

    /// Defaults ask nothing of the door, which answers as `z_get` answers no session; each member
    /// of a capability the build lacks, set, is `ZEXT_ERR_UNSUPPORTED` with the closure dropped
    /// once. Turned red by a member read in a build without its capability (`read_options`,
    /// `addressed_to`), or a refusal that keeps the closure.
    #[test]
    fn a_member_of_a_capability_the_build_lacks_is_refused() {
        let (control, dropped) = asked(&zext_get_options_t::default());
        assert_ne!(control, crate::result::ZEXT_ERR_UNSUPPORTED, "CONTROL");
        assert_eq!(dropped, 1);
        let unsupported = (crate::result::ZEXT_ERR_UNSUPPORTED, 1);
        let node = crate::zid::z_id_t {
            id: [7; crate::zid::Z_ID_SIZE],
        };
        if cfg!(not(feature = "switch-doors")) {
            let ext = zext_get_options_t {
                links: crate::link_slots::zext_link_set_t { slots: 1 },
                ..zext_get_options_t::default()
            };
            assert_eq!(asked(&ext), unsupported, "a set of links");
        }
        if cfg!(not(feature = "get-to-peer")) {
            let ext = zext_get_options_t {
                destination: &node,
                ..zext_get_options_t::default()
            };
            assert_eq!(asked(&ext), unsupported, "a destination");
        }
        if cfg!(not(feature = "get-options")) {
            unsafe extern "C" fn ended(_end: zext_get_end_t, _context: *mut c_void) {}
            let ext = zext_get_options_t {
                ended: Some(ended),
                ..zext_get_options_t::default()
            };
            assert_eq!(asked(&ext), unsupported, "an end told");
        }
        let ext = zext_get_options_t {
            fallback: 1,
            ..zext_get_options_t::default()
        };
        assert_eq!(asked(&ext), unsupported, "a fallback");
    }
}

#[cfg(all(test, feature = "get-options"))]
mod tests {
    use super::*;
    use crate::get::{z_moved_closure_reply_t, z_owned_closure_reply_t};
    use crate::result::{ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL};
    use core::sync::atomic::AtomicUsize;

    /// What one get's program saw: each end it was told, and its drops, with whether an end came
    /// after a drop.
    #[derive(Default)]
    struct Seen {
        told: AtomicUsize,
        dropped: AtomicUsize,
        told_after_drop: AtomicUsize,
        last: AtomicU8,
    }

    impl Seen {
        fn leaked() -> &'static Seen {
            crate::prelude::Box::leak(crate::prelude::Box::default())
        }
        fn context(&'static self) -> *mut c_void {
            core::ptr::from_ref(self).cast_mut().cast()
        }
        fn told(&self) -> usize {
            self.told.load(Ordering::SeqCst)
        }
        fn dropped(&self) -> usize {
            self.dropped.load(Ordering::SeqCst)
        }
        fn end(&self) -> zext_get_end_t {
            self.last.load(Ordering::SeqCst)
        }
    }

    unsafe extern "C" fn seen_ended(end: zext_get_end_t, context: *mut c_void) {
        // SAFETY: the context is a leaked `Seen`.
        let seen = unsafe { &*context.cast::<Seen>() };
        if seen.dropped() != 0 {
            seen.told_after_drop.fetch_add(1, Ordering::SeqCst);
        }
        seen.last.store(end, Ordering::SeqCst);
        seen.told.fetch_add(1, Ordering::SeqCst);
    }

    unsafe extern "C" fn seen_drop(context: *mut c_void) {
        // SAFETY: the context is a leaked `Seen`.
        unsafe { &*context.cast::<Seen>() }
            .dropped
            .fetch_add(1, Ordering::SeqCst);
    }

    fn moved(seen: &'static Seen) -> z_moved_closure_reply_t {
        z_moved_closure_reply_t {
            _this: z_owned_closure_reply_t {
                context: seen.context(),
                call: None,
                drop: Some(seen_drop),
            },
        }
    }

    fn door(seen: &'static Seen) -> DoorTold {
        DoorTold {
            ended: seen_ended,
            context: seen.context(),
            drop: Some(seen_drop),
            place: Cell::new(core::ptr::null_mut()),
        }
    }

    /// An end the call settles is the get's whatever the engine noted before or notes after, an
    /// engine's note is the end of a get the call answered `Z_OK` for, and a get noted nothing is
    /// answered; the end is told once, by the hold let go of last, before the drop. Turned red by a
    /// note that replaces a settled end (`ToldEnd::note`), a settle that keeps the engine's end
    /// for an error, or a hold that tells the end before the other is let go of.
    #[test]
    fn the_end_told_is_the_calls_refusal_else_the_engines_note() {
        let cases: [(
            Option<wz_capi_port::GetOutcome>,
            ZResult,
            Option<wz_capi_port::GetOutcome>,
            u8,
        ); 5] = [
            (
                Some(wz_capi_port::GetOutcome::TimedOut),
                Z_OK,
                None,
                ZEXT_GET_TIMED_OUT,
            ),
            (None, Z_OK, None, ZEXT_GET_ANSWERED),
            (
                Some(wz_capi_port::GetOutcome::Answered),
                crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
                Some(wz_capi_port::GetOutcome::Closed),
                ZEXT_GET_REFUSED,
            ),
            (None, Z_ERR_CANCELLED, None, ZEXT_GET_CANCELLED),
            (
                None,
                Z_OK,
                Some(wz_capi_port::GetOutcome::Closed),
                ZEXT_GET_CLOSED,
            ),
        ];
        for (before, code, after, told) in cases {
            let seen = Seen::leaked();
            let end = door(seen).told_end();
            if let Some(noted) = before {
                end.note(noted);
            }
            end.settle(code);
            assert!(!end.let_go(), "the first hold let go of tells nothing");
            if let Some(noted) = after {
                end.note(noted);
            }
            assert_eq!(seen.told(), 0, "nothing told while a hold stands");
            assert!(end.let_go(), "the second hold is the last");
            // SAFETY: the last hold was let go of just above.
            unsafe { end.tell() };
            assert_eq!((seen.told(), seen.end(), seen.dropped()), (1, told, 1));
            assert_eq!(seen.told_after_drop.load(Ordering::SeqCst), 0);
        }
    }

    /// A door refused before the get was placed tells the refusal itself, before the drop, and
    /// a door that refuses the options it cannot read tells nothing, the closure dropped as it was
    /// handed; a NULL closure is told nothing. Turned red by a refusal that skips `ended`, by an
    /// end told after the drop, or by options read past a short `struct_size`.
    #[test]
    fn a_get_refused_before_it_is_placed_is_told_so_before_its_drop() {
        let options = || zext_get_options_t {
            ended: Some(seen_ended),
            ..zext_get_options_t::default()
        };
        // No session: the get is refused once its closure is adopted.
        let seen = Seen::leaked();
        let mut callback = moved(seen);
        let ext = options();
        // SAFETY: the closure and the options are live; a null session and key are the refusal
        // under test.
        let code = unsafe {
            zext_get(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
                &mut callback,
                core::ptr::null_mut(),
                &ext,
            )
        };
        assert_ne!(code, Z_OK);
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_REFUSED, 1)
        );
        assert_eq!(
            seen.told_after_drop.load(Ordering::SeqCst),
            0,
            "told before the drop"
        );

        // A fallback no engine of this build asks.
        let seen = Seen::leaked();
        let mut callback = moved(seen);
        let ext = zext_get_options_t {
            fallback: 1,
            ..options()
        };
        // SAFETY: as above.
        let code = unsafe {
            zext_get(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
                &mut callback,
                core::ptr::null_mut(),
                &ext,
            )
        };
        assert_eq!(code, ZEXT_ERR_UNSUPPORTED);
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_REFUSED, 1)
        );

        // A reserved byte set.
        let seen = Seen::leaked();
        let mut callback = moved(seen);
        let mut ext = options();
        ext.reserved[6] = 1;
        // SAFETY: as above.
        let code = unsafe {
            zext_get(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
                &mut callback,
                core::ptr::null_mut(),
                &ext,
            )
        };
        assert_eq!(code, ZEXT_ERR_UNSUPPORTED);
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_REFUSED, 1)
        );

        // Options shorter than their base: nothing of them is read, `ended` included.
        let seen = Seen::leaked();
        let mut callback = moved(seen);
        let ext = zext_get_options_t {
            struct_size: core::mem::size_of::<usize>(),
            ..options()
        };
        // SAFETY: as above.
        let code = unsafe {
            zext_get(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
                &mut callback,
                core::ptr::null_mut(),
                &ext,
            )
        };
        assert_eq!(code, Z_EINVAL);
        assert_eq!(
            (seen.told(), seen.dropped()),
            (0, 1),
            "dropped, told nothing"
        );

        // No closure.
        let seen = Seen::leaked();
        let ext = options();
        // SAFETY: a null closure is the case under test.
        let code = unsafe {
            zext_get(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                &ext,
            )
        };
        assert_eq!(code, Z_ERR_NULL);
        assert_eq!((seen.told(), seen.dropped()), (0, 0));
    }

    /// A liveliness get asks every link: a destination is refused, told, before the drop.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn a_liveliness_get_to_one_node_is_refused_and_told_so() {
        let seen = Seen::leaked();
        let mut callback = moved(seen);
        let node = crate::zid::z_id_t {
            id: [7; crate::zid::Z_ID_SIZE],
        };
        let ext = zext_liveliness_get_options_t {
            ended: Some(seen_ended),
            destination: &node,
            ..zext_liveliness_get_options_t::default()
        };
        // SAFETY: the closure, the node and the options are live; no session is needed for a
        // refusal of the options.
        let code = unsafe {
            zext_liveliness_get(
                core::ptr::null(),
                core::ptr::null(),
                &mut callback,
                core::ptr::null_mut(),
                &ext,
            )
        };
        assert_eq!(code, ZEXT_ERR_UNSUPPORTED);
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_REFUSED, 1)
        );
    }

    /// The liveliness get's defaults set none of its members, written no further than
    /// `struct_size`. Turned red by a default that states a member.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_liveliness_options_keep_the_size_rule() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            &zext_liveliness_get_options_t::default(),
            |a, b| {
                a.ended.is_none() == b.ended.is_none()
                    && a.destination == b.destination
                    && a.fallback == b.fallback
                    && a.reserved == b.reserved
            },
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            |at| unsafe { zext_liveliness_get_options_default(at) },
        );
    }

    /// A told get on the cooperative engine, through the one body every get shares: the end the
    /// engine notes is told when its callback is let go of after the door returned; an error the
    /// call answers is told as refused though the engine noted an end and let go of its callback
    /// later; a get the engine let go of within the call is told by the door; a get the engine
    /// refused for a token cancelled before the call is told as cancelled; each place goes back
    /// once. Turned red by a door that
    /// tells before the engine lets go (`ToldEnd::let_go`), by an engine note that replaces the
    /// call's refusal, or by a place given back twice or never.
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
    fn a_told_get_is_told_by_whichever_of_door_and_engine_lets_go_last() {
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        use wz_capi_port::cancellation::{CancellationToken, TokenRef};
        use wz_capi_port::{GetOutcome, Refusal, ReplyCallback, SessionEngine as _};

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        assert!(
            engine.tells_get_ends(),
            "the cooperative engine keeps a get's end"
        );
        let free = |engine: &crate::session::EngineHold| {
            let claimed: crate::prelude::Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::Get)).collect();
            claimed.len()
        };
        let places = free(&engine);
        /// A told get of `seen`'s on `engine`, issued by `issue`.
        fn ask(
            engine: &crate::session::EngineHold,
            seen: &'static Seen,
            token: Option<TokenRef>,
            kind: Kind,
            issue: &mut crate::get::IssueGet<'_>,
        ) -> ZResult {
            let mut callback = moved(seen);
            let at: *mut z_moved_closure_reply_t = &mut callback;
            // SAFETY: the closure at `at` is live, and the body consumes it.
            unsafe {
                told_door(at, Some(seen_ended), Z_OK, |ext| {
                    let closure = crate::get::adopt_reply_closure(at);
                    crate::get::fan_get_told(
                        engine,
                        kind,
                        crate::get::reply_callback(closure, None),
                        "demo/get",
                        token,
                        ext,
                        issue,
                    )
                })
            }
        }

        let seen = Seen::leaked();
        let mut held: Option<ReplyCallback> = None;
        let code = ask(&engine, seen, None, Kind::Get, &mut |_, _, callback| {
            callback.note_end(GetOutcome::TimedOut);
            held = Some(callback);
            Ok(1)
        });
        assert_eq!(code, Z_OK);
        assert_eq!(seen.told(), 0, "the engine holds the get");
        drop(held.take());
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_TIMED_OUT, 1)
        );
        assert_eq!(free(&engine), places, "the place is back");

        let seen = Seen::leaked();
        let code = ask(&engine, seen, None, Kind::Get, &mut |_, _, callback| {
            callback.note_end(GetOutcome::Answered);
            held = Some(callback);
            Err(Refusal::TableFull)
        });
        assert_ne!(code, Z_OK);
        assert_eq!(seen.told(), 0, "the engine still holds the get");
        drop(held.take());
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_REFUSED, 1)
        );
        assert_eq!(free(&engine), places);

        let seen = Seen::leaked();
        let code = ask(&engine, seen, None, Kind::Get, &mut |_, _, callback| {
            callback.note_end(GetOutcome::Cancelled);
            drop(callback);
            Ok(0)
        });
        assert_eq!(code, Z_OK);
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_CANCELLED, 1)
        );
        assert_eq!(free(&engine), places);

        let token = CancellationToken::new().expect("a token place is free");
        token.cancel();
        let seen = Seen::leaked();
        let code = ask(
            &engine,
            seen,
            Some(TokenRef::shared(token.clone())),
            Kind::Get,
            &mut |_, _, _| Err(Refusal::Cancelled),
        );
        assert_eq!(code, Z_ERR_CANCELLED);
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_CANCELLED, 1)
        );
        assert_eq!(free(&engine), places);
        assert_eq!(seen.told_after_drop.load(Ordering::SeqCst), 0);

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A told query and a told liveliness snapshot are placed by the one body, each in a place of
    /// its own kind: the place is taken from the kind's pool, held while the engine holds the
    /// get's callback, and given back with it, the get told once. Turned red by a body that takes
    /// its place from one pool whatever the kind, or one that hands the engine a callback without
    /// holding the place.
    #[cfg(all(
        not(feature = "engine-tokio"),
        feature = "peer",
        feature = "liveliness-get"
    ))]
    #[test]
    fn a_told_query_and_a_told_snapshot_are_placed_by_one_body() {
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        use wz_capi_port::ReplyCallback;

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        let free = |kind: Kind| {
            let claimed: crate::prelude::Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(&engine, kind)).collect();
            claimed.len()
        };
        for kind in [Kind::Get, Kind::LivelinessGet] {
            let other = if kind == Kind::Get {
                Kind::LivelinessGet
            } else {
                Kind::Get
            };
            let (places, others) = (free(kind), free(other));
            assert!(places > 0, "the session's limit admits {kind:?}");
            let seen = Seen::leaked();
            let mut callback = moved(seen);
            let at: *mut z_moved_closure_reply_t = &mut callback;
            let mut held: Option<ReplyCallback> = None;
            // SAFETY: the closure at `at` is live, and the body consumes it.
            let code = unsafe {
                told_door(at, Some(seen_ended), Z_OK, |ext| {
                    let closure = crate::get::adopt_reply_closure(at);
                    crate::get::fan_get_told(
                        &engine,
                        kind,
                        crate::get::reply_callback(closure, None),
                        "demo/get",
                        None,
                        ext,
                        &mut |_, _, callback| {
                            held = Some(callback);
                            Ok(1)
                        },
                    )
                })
            };
            assert_eq!(code, Z_OK);
            assert_eq!(free(kind), places - 1, "the place is of {kind:?}");
            assert_eq!(free(other), others, "and of no other kind");
            assert_eq!(seen.told(), 0, "the engine holds the get");
            drop(held.take());
            assert_eq!(
                (seen.told(), seen.dropped()),
                (1, 1),
                "its end is the get's"
            );
            assert_eq!(free(kind), places, "and gives the place back");
        }

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }
}
