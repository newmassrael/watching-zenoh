// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_get` and `zext_liveliness_get`: a get of either kind with what wz adds to its upstream
//! twin, in one sized options struct per door (rule N1 of `docs/design/zext-conventions.md`).
//!
//! `zext_get`'s options (`zext_get_options_t`) state the set of links the get is asked on
//! (`switch-doors`, `crate::link_sets`), the one node it is asked of and, where no link reaches
//! it, whether the groups holding it are asked (`get-to-peer`, `crate::get_to_peer`), and where
//! its end is told (`get-options`); the door is in a build with any
//! of the three, and a member whose capability the build lacks, set, is refused with
//! `ZEXT_ERR_UNSUPPORTED` once the closure is consumed. `zext_liveliness_get`'s
//! (`zext_liveliness_get_options_t`) state where its end is told (`get-options`), the set of
//! links its Interest is sent on (`switch-doors`) and the one node it is asked of (`get-to-peer`),
//! each refused as `zext_get`'s is in a build without it. Each door with no options is its
//! upstream twin.
//!
//! zenoh-pico ends a get with the drop of its reply closure and says no more, so a program cannot
//! tell a get its peers answered from one whose deadline cut it short, one it cancelled or one its
//! session's close ended. A program that states `ended` has it called once, with the closure's
//! context and the get's end, before the closure's drop, on every path the closure is consumed on.
//!
//! The end is the engine's, told as it lets the get's callback go: what it made of the get, one of
//! a closed set (`wz_capi_port::PortReply::accept`, `refuse`, `note_end`). A get the call
//! answers an error for is refused, or cancelled for a token cancelled before the call, whatever
//! became of a row the engine had begun for it, since the engine marks the refusal in the hold that
//! decides it; a get that reached nobody is answered; any other is told the end its row noted. An
//! engine that keeps no end of a get (`wz_capi_port::SessionApi::tells_get_ends`) is refused
//! with `ZEXT_ERR_UNSUPPORTED`, the get not asked.
//!
//! The door tells the end itself only of a get whose end it did not hand on to the get's
//! callback: one refused before its callback was made, which no engine was handed. It reads
//! nothing of a get it handed on after the call: the engine may have ended the get and let its
//! callback go before it returns, as zenoh-pico unregisters a query whose send failed within the
//! call (`vendor/zenoh-pico/src/net/primitives.c` @
//! `_Z_CLEAN_RETURN_IF_ERR(ret, _z_unregister_pending_query(zn, qid));`).

#[cfg(feature = "get-options")]
use crate::result::Z_ERR_CANCELLED;
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
use crate::result::{ZResult, Z_OK};

#[cfg(feature = "get-options")]
use crate::pubsub::z_closure_drop_callback_t;
#[cfg(feature = "get-options")]
use core::cell::Cell;
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
use core::ffi::c_void;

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

/// How a get's destination no link reaches is asked (`ZEXT_GET_FALLBACK_*`).
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
pub type zext_get_fallback_t = u8;
/// `fallback`: a destination no link reaches is asked of nobody.
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
pub const ZEXT_GET_FALLBACK_NONE: zext_get_fallback_t = 0;
/// `fallback`: a destination no link reaches is asked of each group whose members include it,
/// and that member's replies and Final alone are taken (`get-to-peer`).
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
pub const ZEXT_GET_FALLBACK_GROUP: zext_get_fallback_t = 1;
/// `fallback`: a destination no link reaches is asked of each group whose members include it, as
/// under `ZEXT_GET_FALLBACK_GROUP`, and the replies and Finals of every member of those groups are
/// taken (`get-to-peer`).
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
pub const ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER: zext_get_fallback_t = 2;

/// What a wz door adds to its upstream twin's door of a get (`crate::get::get_on_session`,
/// `crate::get::snapshot_on_session`):
/// where the get's end is told (`get-options`), and a refusal of the door's own read before the get
/// is asked. Nothing in a build without `zext_get`, where every door is a twin.
#[derive(Clone, Copy)]
pub(crate) struct GetExt {
    #[cfg(feature = "get-options")]
    door: *const DoorTold,
    /// The program's report of the get's sends, read on the door's frame (`link-report`).
    #[cfg(feature = "link-report")]
    report: *const crate::link_report::ReportOut,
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
        #[cfg(feature = "link-report")]
        report: core::ptr::null(),
        #[cfg(any(
            feature = "get-options",
            feature = "get-to-peer",
            feature = "switch-doors"
        ))]
        refused: Z_OK,
    };

    /// A wz door's, nothing told yet: the get refused with `refused` once its closure is consumed,
    /// `Z_OK` for none.
    #[cfg(any(
        feature = "get-options",
        feature = "get-to-peer",
        feature = "switch-doors"
    ))]
    pub(crate) const fn refusing(refused: ZResult) -> Self {
        // Set on a copy of `NONE` rather than by a struct update: in a build whose only field is
        // `refused` (`get-to-peer` without `get-options` or `link-report`) an update has nothing
        // left to take, which clippy refuses (`needless_update`).
        let mut ext = Self::NONE;
        ext.refused = refused;
        ext
    }

    /// This door's with the program's report of the get's sends, when it read one.
    #[cfg(feature = "link-report")]
    pub(crate) fn reporting(self, report: Option<&crate::link_report::ReportOut>) -> Self {
        Self {
            report: report.map_or(core::ptr::null(), core::ptr::from_ref),
            ..self
        }
    }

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

    /// The program's report of the get's sends, when the door read one.
    ///
    /// # Safety
    /// The door's report stands for `'a`, as it does for the call it was read for.
    #[cfg(feature = "link-report")]
    pub(crate) unsafe fn report<'a>(&self) -> Option<&'a crate::link_report::ReportOut> {
        // SAFETY: the caller's.
        unsafe { self.report.as_ref() }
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
    /// How a destination no link reaches is asked: `ZEXT_GET_FALLBACK_NONE`, or
    /// `ZEXT_GET_FALLBACK_GROUP` with a destination (`get-to-peer`).
    pub fallback: zext_get_fallback_t,
    /// Zero.
    pub reserved: [u8; 7],
    /// Where what became of each send of the get is written, link by link; NULL for no report
    /// (`link-report`).
    pub link_report: *mut crate::link_report::zext_link_report_t,
    /// Zero: with it `link_report` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_link_report: [u8; 8 - core::mem::size_of::<usize>()],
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
            link_report: core::ptr::null_mut(),
            reserved_link_report: [0; 8 - core::mem::size_of::<usize>()],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its defaults (no set, no
// `ended`, no destination, no fallback, no report). A program built before the report ends its
// struct where `link_report` begins, and states none.
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
crate::sized_in::sized_in!(unsafe zext_get_options_t, reserved: [
    reserved_size,
    reserved,
    reserved_link_report,
]);

/// The wz options of `zext_liveliness_get`, read under the size rule (`crate::sized_in`); every
/// member's zero is its default.
#[cfg(all(feature = "get-options", feature = "liveliness-get"))]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_liveliness_get_options_t {
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// Told the get's end, once, before the closure's drop; none for NULL.
    pub ended: Option<zext_get_end_fn>,
    /// The one node the snapshot is asked of, by its zenoh id; NULL for every node, as the twin
    /// (`get-to-peer`).
    pub destination: *const crate::zid::z_id_t,
    /// Only `0`, none, is taken (`zext_liveliness_get`).
    pub fallback: zext_get_fallback_t,
    /// Zero.
    pub reserved: [u8; 7],
    /// The set of links the snapshot is asked on; one of no slot states none (`switch-doors`).
    pub links: crate::link_slots::zext_link_set_t,
}

#[cfg(all(feature = "get-options", feature = "liveliness-get"))]
impl Default for zext_liveliness_get_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            ended: None,
            destination: core::ptr::null(),
            fallback: 0,
            reserved: [0; 7],
            links: crate::link_slots::zext_link_set_t { slots: 0 },
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its defaults (no `ended`, no
// destination, no fallback, no set).
#[cfg(all(feature = "get-options", feature = "liveliness-get"))]
crate::sized_in::sized_in!(unsafe zext_liveliness_get_options_t, reserved: [
    reserved_size,
    reserved,
]);

#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
impl zext_get_options_t {
    /// How the options ask their destination where no link reaches it; `ZEXT_ERR_UNSUPPORTED` for
    /// options that ask what this build does not do: a fallback it does not ask (any but none, or
    /// the groups' with a destination under `get-to-peer`), a reserved byte set, or a member of a
    /// capability it lacks (`ended` without `get-options`, a set of links without
    /// `switch-doors`, a report without `link-report`); and `Z_EINVAL` for a value that names no
    /// fallback. A destination without `get-to-peer` is
    /// refused where it is addressed (`addressed_to`).
    fn fallback_asked(&self) -> Result<wz_session_core::peer_target::NodeFallback, ZResult> {
        use wz_session_core::peer_target::NodeFallback;
        let unread = self.reserved != [0; 7]
            || self.reserved_size.iter().any(|byte| *byte != 0)
            || self.reserved_link_report.iter().any(|byte| *byte != 0)
            || (cfg!(not(feature = "get-options")) && self.ended.is_some())
            || (cfg!(not(feature = "switch-doors")) && self.links.slots != 0)
            || (cfg!(not(feature = "link-report")) && !self.link_report.is_null());
        match self.fallback {
            _ if unread => Err(crate::result::ZEXT_ERR_UNSUPPORTED),
            ZEXT_GET_FALLBACK_NONE => Ok(NodeFallback::Nothing),
            ZEXT_GET_FALLBACK_GROUP
                if cfg!(feature = "get-to-peer") && !self.destination.is_null() =>
            {
                Ok(NodeFallback::Groups)
            }
            ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER
                if cfg!(feature = "get-to-peer") && !self.destination.is_null() =>
            {
                Ok(NodeFallback::GroupsEveryMember)
            }
            ZEXT_GET_FALLBACK_GROUP | ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER => {
                Err(crate::result::ZEXT_ERR_UNSUPPORTED)
            }
            _ => Err(crate::result::Z_EINVAL),
        }
    }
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
pub(crate) fn end_code(end: wz_capi_port::GetOutcome) -> zext_get_end_t {
    match end {
        wz_capi_port::GetOutcome::Short(short) if short.has(wz_capi_port::ShortOf::TIMED_OUT) => {
            ZEXT_GET_TIMED_OUT
        }
        // The program is told what cut a get short by the error reply before its end.
        wz_capi_port::GetOutcome::Answered | wz_capi_port::GetOutcome::Short(_) => {
            ZEXT_GET_ANSWERED
        }
        wz_capi_port::GetOutcome::Cancelled => ZEXT_GET_CANCELLED,
        wz_capi_port::GetOutcome::Closed => ZEXT_GET_CLOSED,
        wz_capi_port::GetOutcome::Refused => ZEXT_GET_REFUSED,
    }
}

/// The door's half of a told get, on its frame for the call: the program's `ended`, the closure's
/// context and drop, which the door took off the closure before it handed it on, and whether the
/// get's one body handed the end on to the get's callback, which then tells it.
#[cfg(feature = "get-options")]
pub(crate) struct DoorTold {
    ended: zext_get_end_fn,
    context: *mut c_void,
    drop: z_closure_drop_callback_t,
    handed: Cell<bool>,
}

#[cfg(feature = "get-options")]
impl DoorTold {
    /// The program's `ended` and the closure's drop, handed on to the get's callback, which tells
    /// the end as the engine lets it go and runs the drop after it; the door tells nothing then.
    pub(crate) fn hand_end(&self) -> (zext_get_end_fn, z_closure_drop_callback_t) {
        self.handed.set(true);
        (self.ended, self.drop)
    }

    /// The call answered `code`: a get whose end was not handed on is told so here, and its drop
    /// run; a handed one is its callback's to tell, and nothing of it is read.
    ///
    /// # Safety
    /// Called once, after the call.
    unsafe fn settle(&self, code: ZResult) {
        if self.handed.get() {
            return;
        }
        let end = settled_end(code).unwrap_or(ZEXT_GET_ANSWERED);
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

/// The get's callback, told its end through the door's half `ext` names, when it names one
/// (`crate::callbacks::PicoReply::told`): the end then reaches the program as the engine lets the
/// callback go, and the door tells nothing of it. An engine that keeps no end of a get
/// (`wz_capi_port::SessionApi::tells_get_ends`) refuses it with `ZEXT_ERR_UNSUPPORTED`, the get
/// not asked; the door tells that refusal itself, as one whose end it did not hand on.
#[cfg(feature = "get-options")]
#[inline(always)]
pub(crate) fn told_callback(
    callback: crate::session::Reply,
    ext: GetExt,
    engine: &crate::session::EngineHold,
) -> Result<crate::session::Reply, ZResult> {
    use wz_capi_port::SessionApi as _;
    // SAFETY: the door's half stands for the door's call, which this one is within.
    match unsafe { ext.door() } {
        Some(_) if !engine.tells_get_ends() => Err(crate::result::ZEXT_ERR_UNSUPPORTED),
        Some(door) => Ok(callback.told(door)),
        None => Ok(callback),
    }
}

/// Run a get door's body with its end told through `ended`, when the program states one and hands
/// a closure: the closure's drop taken off it, so it is run after the end, and the get settled with
/// the body's answer. The body is the door's upstream twin, handed what the door adds
/// ([`GetExt`]): `ext`, with the door's own refusal, which it answers once the closure is
/// consumed, and where the end is told. A NULL closure is told nothing: it has no context to tell.
///
/// # Safety
/// `callback` is null or a valid moved reply closure; `body` consumes it.
#[cfg(feature = "get-options")]
unsafe fn told_door(
    callback: *mut crate::get::z_moved_closure_reply_t,
    ended: Option<zext_get_end_fn>,
    ext: GetExt,
    body: impl FnOnce(GetExt) -> ZResult,
) -> ZResult {
    let (Some(ended), Some(moved)) = (ended, unsafe { callback.as_mut() }) else {
        return body(ext);
    };
    let door = DoorTold {
        ended,
        context: moved._this.context,
        drop: moved._this.drop.take(),
        handed: Cell::new(false),
    };
    let code = body(GetExt { door: &door, ..ext });
    // SAFETY: once, after the call.
    unsafe { door.settle(code) };
    code
}

/// A get door's body in a build that tells no end: `ended`, which the options refused, is not
/// called, and the body is handed `ext`, the door's own refusal alone.
#[cfg(all(
    any(feature = "get-to-peer", feature = "switch-doors"),
    not(feature = "get-options")
))]
fn told_door(
    _callback: *mut crate::get::z_moved_closure_reply_t,
    _ended: Option<zext_get_end_fn>,
    ext: GetExt,
    body: impl FnOnce(GetExt) -> ZResult,
) -> ZResult {
    body(ext)
}

/// `z_get` with what `ext` states beside its options (the module doc): the set of links it is
/// asked on, the one node it is asked of, admitted as `crate::get_to_peer::target_of` admits it,
/// and where its end is told. With NULL `ext`, `z_get`. `ext`'s own refusals (the size rule's
/// codes, `ZEXT_ERR_UNSUPPORTED` for a fallback this build does not ask, a reserved byte or a member
/// of a capability the build lacks set, `Z_EINVAL` for a value that names no fallback), a refused
/// destination and a refused set are answered once the closure and the options are consumed, `ended` told `ZEXT_GET_REFUSED` where the build tells an end.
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
        let mut refused = Z_OK;
        // NULL, and options the size rule refuses, ask nothing.
        let asked = match crate::sized_in::read_in(ext) {
            Ok(asked) => asked,
            Err(code) => {
                if !ext.is_null() {
                    refused = code;
                }
                zext_get_options_t::default()
            }
        };
        let fallback = asked.fallback_asked().unwrap_or_else(|code| {
            refused = code;
            Default::default()
        });
        // Read once nothing else refused the options, so a get refused for them writes no count.
        #[cfg(feature = "link-report")]
        let report = if refused == Z_OK && !asked.link_report.is_null() {
            crate::link_report::ReportOut::of(asked.link_report)
                .map_err(|code| refused = code)
                .ok()
        } else {
            None
        };
        let addressed = if asked.destination.is_null() {
            Ok(None)
        } else {
            addressed_to(zs, &*asked.destination)
        };
        let links = links_of(zs, asked.links);
        let door = GetExt::refusing(refused);
        #[cfg(feature = "link-report")]
        let door = door.reporting(report.as_ref());
        told_door(callback, asked.ended, door, |door| {
            crate::get::get_on_session(
                crate::get::OnSession {
                    zs,
                    keyexpr,
                    addressed,
                    fallback,
                    links,
                },
                options,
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
) -> Result<Option<wz_session_core::session_zid::SessionZid>, ZResult> {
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
) -> Result<Option<wz_session_core::session_zid::SessionZid>, ZResult> {
    Err(crate::result::ZEXT_ERR_UNSUPPORTED)
}

/// The set `links` states, admitted on the session `zs` names (`crate::link_sets`).
///
/// # Safety
/// `zs` is null or a live loan.
#[cfg(feature = "switch-doors")]
unsafe fn links_of(
    zs: *const crate::session::z_loaned_session_t,
    links: crate::link_slots::zext_link_set_t,
) -> crate::door_links::DoorLinks {
    // SAFETY: the caller's.
    unsafe { crate::link_sets::links_on(zs, links) }
}

/// A build without `switch-doors` asks every link: a set stated was refused with the options.
#[cfg(all(
    any(feature = "get-options", feature = "get-to-peer"),
    not(feature = "switch-doors")
))]
unsafe fn links_of(
    _zs: *const crate::session::z_loaned_session_t,
    _links: crate::link_slots::zext_link_set_t,
) -> crate::door_links::DoorLinks {
    crate::door_links::DoorLinks::NONE
}

/// `z_liveliness_get`, told how the get ended (the module doc). With NULL `ext`,
/// `z_liveliness_get`. A destination is the one node whose link the snapshot is asked on, admitted
/// as `zext_get`'s is, by the `targeted-query` policy: the tokens that node tells are handed, the
/// session's own where it names the session, and none where no link reaches it. `ext`'s other
/// refusals are answered as `zext_get` answers them.
///
/// A fallback is `ZEXT_ERR_UNSUPPORTED` with a destination or without: it states that the groups
/// holding the node are asked where no link reaches it, and a liveliness get addressed to one node
/// is asked of no group. A value that names no fallback is `Z_EINVAL`. zenoh-pico's twin has neither member.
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
        let mut refused = Z_OK;
        // NULL, and options the size rule refuses, ask nothing.
        let asked = match crate::sized_in::read_in(ext) {
            Ok(asked) => asked,
            Err(code) => {
                if !ext.is_null() {
                    refused = code;
                }
                zext_liveliness_get_options_t::default()
            }
        };
        let unread = asked.reserved != [0; 7]
            || asked.reserved_size.iter().any(|byte| *byte != 0)
            || (cfg!(not(feature = "switch-doors")) && asked.links.slots != 0);
        match asked.fallback {
            ZEXT_GET_FALLBACK_NONE if !unread => {}
            fallback if unread || fallback <= ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER => {
                refused = crate::result::ZEXT_ERR_UNSUPPORTED;
            }
            _ => refused = crate::result::Z_EINVAL,
        }
        let addressed = if asked.destination.is_null() {
            Ok(None)
        } else {
            addressed_to(zs, &*asked.destination)
        };
        let links = links_of(zs, asked.links);
        told_door(callback, asked.ended, GetExt::refusing(refused), |door| {
            crate::get::snapshot_on_session(
                crate::get::OnSession {
                    addressed,
                    links,
                    ..crate::get::OnSession::of(zs, keyexpr)
                },
                options,
                callback,
                door,
            )
        })
    })
}

/// The defaults [`zext_get_options_default`] writes.
#[cfg(any(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "switch-doors"
))]
const GET_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized zext_get_options_t);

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
    unsafe { crate::option_defaults::write_defaults(this_.cast(), GET_DEFAULTS) };
}

/// The defaults [`zext_liveliness_get_options_default`] writes.
#[cfg(all(feature = "get-options", feature = "liveliness-get"))]
const LIVELINESS_GET_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized zext_liveliness_get_options_t);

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
    unsafe { crate::option_defaults::write_defaults(this_.cast(), LIVELINESS_GET_DEFAULTS) };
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
    fn asked(ext: *const zext_get_options_t) -> (ZResult, usize) {
        let drops = AtomicUsize::new(0);
        let mut callback = z_moved_closure_reply_t {
            _this: z_owned_closure_reply_t {
                context: core::ptr::from_ref(&drops).cast_mut().cast(),
                call: None,
                drop: Some(count_drop),
            },
        };
        // SAFETY: the closure and the options are live, the options of their `struct_size`; a null
        // session and key are refused once the closure is consumed.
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
            GET_DEFAULTS,
            &zext_get_options_t::default(),
            |a, b| {
                a.links == b.links
                    && a.ended.is_none() == b.ended.is_none()
                    && a.destination == b.destination
                    && a.fallback == b.fallback
                    && a.reserved == b.reserved
                    && a.link_report == b.link_report
                    && a.reserved_link_report == b.reserved_link_report
            },
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            |at| unsafe { zext_get_options_default(at) },
        );
        let (taken, _) = asked(core::ptr::null());
        crate::sized_in::the_size_rule_holds::<zext_get_options_t>(
            &zext_get_options_t::default(),
            taken,
            |at| {
                let (code, dropped) = asked(at);
                assert_eq!(dropped, 1);
                code
            },
        );
    }

    /// The liveliness get reads its options no further than their size, its closure spent whatever
    /// it answers. Turned red by options read whole, a reserved byte taken, or a refusal that keeps
    /// the closure.
    #[cfg(all(feature = "get-options", feature = "liveliness-get"))]
    #[test]
    fn a_liveliness_get_reads_its_options_no_further_than_their_size() {
        let asked = |ext: *const zext_liveliness_get_options_t| {
            let drops = AtomicUsize::new(0);
            let mut callback = z_moved_closure_reply_t {
                _this: z_owned_closure_reply_t {
                    context: core::ptr::from_ref(&drops).cast_mut().cast(),
                    call: None,
                    drop: Some(count_drop),
                },
            };
            // SAFETY: the closure is live and the options hold their `struct_size` bytes, or are
            // null; a null session and key are refused once the closure is consumed.
            let code = unsafe {
                zext_liveliness_get(
                    core::ptr::null(),
                    core::ptr::null(),
                    &mut callback,
                    core::ptr::null_mut(),
                    ext,
                )
            };
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            code
        };
        let taken = asked(core::ptr::null());
        crate::sized_in::the_size_rule_holds::<zext_liveliness_get_options_t>(
            &zext_liveliness_get_options_t::default(),
            taken,
            asked,
        );
    }

    /// The report lies last, where a program built before it ended its struct, which the base
    /// keeps, and takes 8 bytes on every target with no implicit hole. Turned red by a base past
    /// the report (a program built before it refused with `Z_EINVAL`), by a report moved before
    /// the members such a program sets, or on a 32-bit target by a struct without
    /// `reserved_link_report` (a hole after the report).
    #[test]
    fn the_options_hold_the_report_last_where_the_earlier_struct_ended() {
        use core::mem::{offset_of, size_of};
        let pointer = size_of::<usize>();
        let report = offset_of!(zext_get_options_t, link_report);
        assert_eq!(report, 24 + 2 * pointer);
        assert_eq!(crate::struct_bases::zext_get_options_t, report);
        assert_eq!(
            offset_of!(zext_get_options_t, reserved_link_report),
            report + pointer
        );
        assert_eq!(size_of::<zext_get_options_t>(), report + 8);
    }

    /// Defaults ask nothing of the door, which answers as `z_get` answers no session; each member
    /// of a capability the build lacks, set, is `ZEXT_ERR_UNSUPPORTED` with the closure dropped
    /// once. Turned red by a member read in a build without its capability (`fallback_asked`,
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
        if cfg!(not(feature = "link-report")) {
            // Never read in such a build, so it need point at no report.
            let ext = zext_get_options_t {
                link_report: core::ptr::NonNull::dangling().as_ptr(),
                ..zext_get_options_t::default()
            };
            assert_eq!(asked(&ext), unsupported, "a report");
        }
        let ext = zext_get_options_t {
            fallback: 1,
            ..zext_get_options_t::default()
        };
        assert_eq!(asked(&ext), unsupported, "a fallback");
        let mut ext = zext_get_options_t::default();
        if let Some(byte) = ext.reserved_link_report.first_mut() {
            *byte = 1;
            assert_eq!(asked(&ext), unsupported, "a byte of the report's room");
        }
    }

    /// A report the door cannot fill refuses the get with the code its read answered, the closure
    /// dropped once and nothing written to the report; one it can fill is the CONTROL, its counts
    /// written though the get, of no session, asked nothing; one beside options refused for another
    /// member is not read. Turned red by a report's refusal lost, by counts not written on a path
    /// the report was read on, or by a report read past a refusal (`zext_get`).
    #[cfg(feature = "link-report")]
    #[test]
    fn a_report_the_door_cannot_fill_refuses_the_get() {
        use crate::link_report::zext_link_report_t;
        let mut report = zext_link_report_t {
            struct_size: core::mem::size_of::<zext_link_report_t>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            entries: core::ptr::null_mut(),
            capacity: 1,
            count: 7,
            past_capacity: 7,
            group_entries: 0,
            reserved_group_entries: [0; 7],
        };
        let ext = zext_get_options_t {
            link_report: &mut report,
            ..zext_get_options_t::default()
        };
        assert_eq!(asked(&ext), (crate::result::Z_EINVAL, 1));
        assert_eq!((report.count, report.past_capacity), (7, 7));
        report.capacity = 0;
        let ext = zext_get_options_t {
            link_report: &mut report,
            ..zext_get_options_t::default()
        };
        let (code, dropped) = asked(&ext);
        assert_ne!(code, crate::result::Z_EINVAL, "CONTROL");
        assert_eq!(dropped, 1);
        assert_eq!((report.count, report.past_capacity), (0, 0));
        (report.count, report.past_capacity) = (7, 7);
        let ext = zext_get_options_t {
            link_report: &mut report,
            reserved: [1; 7],
            ..zext_get_options_t::default()
        };
        assert_eq!(asked(&ext), (crate::result::ZEXT_ERR_UNSUPPORTED, 1));
        assert_eq!((report.count, report.past_capacity), (7, 7));
    }

    /// Each groups' fallback is read with a destination in a build that addresses gets, and
    /// `ZEXT_ERR_UNSUPPORTED` without a destination and in a build that cannot address one; a value
    /// that names none is `Z_EINVAL`, with a destination and without, and none with a destination is
    /// the CONTROL. Turned red by
    /// `fallback_asked` taking a groups' fallback without a destination, refusing it with one
    /// under `get-to-peer`, or reading the every-member one as the node's alone.
    #[test]
    fn the_groups_fallback_is_read_only_with_a_destination() {
        use crate::result::ZEXT_ERR_UNSUPPORTED;
        use wz_session_core::peer_target::NodeFallback;
        let node = crate::zid::z_id_t {
            id: [7; crate::zid::Z_ID_SIZE],
        };
        let read = |fallback: u8, destination: *const crate::zid::z_id_t| {
            zext_get_options_t {
                destination,
                fallback,
                ..zext_get_options_t::default()
            }
            .fallback_asked()
        };
        assert_eq!(
            read(ZEXT_GET_FALLBACK_NONE, &node),
            Ok(NodeFallback::Nothing),
            "CONTROL: no fallback, a destination"
        );
        assert_eq!(
            read(ZEXT_GET_FALLBACK_GROUP, &node),
            if cfg!(feature = "get-to-peer") {
                Ok(NodeFallback::Groups)
            } else {
                Err(ZEXT_ERR_UNSUPPORTED)
            },
            "the groups' with a destination"
        );
        assert_eq!(
            read(ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER, &node),
            if cfg!(feature = "get-to-peer") {
                Ok(NodeFallback::GroupsEveryMember)
            } else {
                Err(ZEXT_ERR_UNSUPPORTED)
            },
            "every member's with a destination"
        );
        for fallback in [
            ZEXT_GET_FALLBACK_GROUP,
            ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER,
        ] {
            assert_eq!(
                read(fallback, core::ptr::null()),
                Err(ZEXT_ERR_UNSUPPORTED),
                "no destination to fall back from: {fallback}"
            );
        }
        for destination in [core::ptr::null(), core::ptr::from_ref(&node)] {
            assert_eq!(
                read(ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER + 1, destination),
                Err(crate::result::Z_EINVAL)
            );
        }
    }
}

#[cfg(all(test, feature = "get-options"))]
mod tests {
    use super::*;
    use crate::get::{z_moved_closure_reply_t, z_owned_closure_reply_t};
    use crate::result::{ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL};
    use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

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
            handed: Cell::new(false),
        }
    }

    /// A door whose get's end it did not hand on tells the call's answer, before the drop: an
    /// error refused, a token cancelled before the call cancelled. Turned red by a door that skips
    /// `ended` or the drop, or tells after the drop (`DoorTold::settle`).
    #[test]
    fn a_door_tells_a_get_whose_end_it_did_not_hand_on() {
        for (code, told) in [
            (crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY, ZEXT_GET_REFUSED),
            (Z_ERR_CANCELLED, ZEXT_GET_CANCELLED),
        ] {
            let seen = Seen::leaked();
            // SAFETY: once, after the call the door stands for.
            unsafe { door(seen).settle(code) };
            assert_eq!((seen.told(), seen.end(), seen.dropped()), (1, told, 1));
            assert_eq!(seen.told_after_drop.load(Ordering::SeqCst), 0);
        }
    }

    /// On the cooperative engine a told get's callback holds its end: the door that handed it on
    /// tells nothing, and the callback's drop tells the end the engine noted, once, then runs the
    /// closure's drop; a refusal noted first stands over a later end, and a callback taken and let
    /// go of with no end noted is told closed. Turned red by a door that tells a get it handed on
    /// (`DoorTold::settle`), by an end told after the drop or twice (`ToldReply`'s drop), or by
    /// a refusal a later end replaces.
    #[test]
    fn a_told_gets_callback_tells_its_end_once_before_the_closures_drop() {
        use wz_capi_port::{GetOutcome, PortReply as _};
        // The closure as the door hands it on: its drop taken off it, which the door holds.
        let callback = |seen: &'static Seen| {
            crate::get::reply_callback(
                crate::get::CReplyClosure::uncounted(seen.context(), None, None),
                None,
            )
        };
        for (marks, told) in [
            (&[GetOutcome::TIMED_OUT][..], ZEXT_GET_TIMED_OUT),
            (
                &[GetOutcome::Short(
                    wz_capi_port::ShortOf::TIMED_OUT.with(wz_capi_port::ShortOf::CUT),
                )],
                ZEXT_GET_TIMED_OUT,
            ),
            (&[GetOutcome::CUT], ZEXT_GET_ANSWERED),
            (&[GetOutcome::Answered][..], ZEXT_GET_ANSWERED),
            (&[][..], ZEXT_GET_CLOSED),
        ] {
            let seen = Seen::leaked();
            let half = door(seen);
            let held = callback(seen).told(&half);
            held.accept();
            // SAFETY: once, after the call the door stands for.
            unsafe { half.settle(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY) };
            assert_eq!(
                (seen.told(), seen.dropped()),
                (0, 0),
                "the get handed on is its callback's to tell"
            );
            for end in marks {
                held.note_end(*end);
            }
            drop(held);
            assert_eq!((seen.told(), seen.end(), seen.dropped()), (1, told, 1));
            assert_eq!(seen.told_after_drop.load(Ordering::SeqCst), 0);
        }

        let seen = Seen::leaked();
        let half = door(seen);
        let held = callback(seen).told(&half);
        held.accept();
        held.refuse();
        held.note_end(GetOutcome::Answered);
        drop(held);
        // SAFETY: once, after the call.
        unsafe { half.settle(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY) };
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_REFUSED, 1),
            "a refusal stands over a later end"
        );

        let seen = Seen::leaked();
        let half = door(seen);
        drop(callback(seen).told(&half));
        // SAFETY: once, after the call.
        unsafe { half.settle(Z_OK) };
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_REFUSED, 1),
            "a get no engine took is refused"
        );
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

        // A fallback with no destination to fall back from.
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

    /// A liveliness get's fallback is refused, told, before the drop, with a destination or without
    /// one: no group is asked for its tokens. A destination alone is read by the door, which here
    /// finds no session to admit it on, and is refused by name in a build that addresses no get.
    /// Turned red by a fallback taken and dropped, or a destination refused where the build
    /// addresses one.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn a_liveliness_gets_fallback_is_refused_and_its_destination_read() {
        let node = crate::zid::z_id_t {
            id: [7; crate::zid::Z_ID_SIZE],
        };
        let asked = |fallback: u8, destination: *const crate::zid::z_id_t| {
            let seen = Seen::leaked();
            let mut callback = moved(seen);
            let ext = zext_liveliness_get_options_t {
                ended: Some(seen_ended),
                destination,
                fallback,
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
            assert_eq!(
                (seen.told(), seen.end(), seen.dropped()),
                (1, ZEXT_GET_REFUSED, 1)
            );
            code
        };
        for destination in [core::ptr::null(), core::ptr::from_ref(&node)] {
            for named in [
                ZEXT_GET_FALLBACK_GROUP,
                ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER,
            ] {
                assert_eq!(asked(named, destination), ZEXT_ERR_UNSUPPORTED);
            }
            let unnamed = ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER + 1;
            assert_eq!(asked(unnamed, destination), Z_EINVAL);
        }
        let to_node = if cfg!(feature = "get-to-peer") {
            Z_ERR_NULL
        } else {
            ZEXT_ERR_UNSUPPORTED
        };
        assert_eq!(asked(ZEXT_GET_FALLBACK_NONE, &node), to_node);
    }

    /// The liveliness get's defaults set none of its members, written no further than
    /// `struct_size`. Turned red by a default that states a member.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_liveliness_options_keep_the_size_rule() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            LIVELINESS_GET_DEFAULTS,
            &zext_liveliness_get_options_t::default(),
            |a, b| {
                a.reserved_size == b.reserved_size
                    && a.ended.is_none() == b.ended.is_none()
                    && a.destination == b.destination
                    && a.fallback == b.fallback
                    && a.reserved == b.reserved
                    && a.links == b.links
            },
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            |at| unsafe { zext_liveliness_get_options_default(at) },
        );
    }

    /// The set of links lies last, past an 8-byte `struct_size`, with no implicit hole. Turned
    /// red on a 32-bit target by a struct without `reserved_size` (its `ended` at 4, a hole
    /// before `links`), and on any target by a set moved before the members a program built
    /// against the earlier form sets.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_liveliness_options_hold_the_set_last_with_no_hole() {
        use core::mem::{offset_of, size_of};
        let pointer = size_of::<usize>();
        assert_eq!(offset_of!(zext_liveliness_get_options_t, ended), 8);
        assert_eq!(
            offset_of!(zext_liveliness_get_options_t, destination),
            8 + pointer
        );
        assert_eq!(
            offset_of!(zext_liveliness_get_options_t, fallback),
            8 + 2 * pointer
        );
        assert_eq!(
            offset_of!(zext_liveliness_get_options_t, links),
            16 + 2 * pointer
        );
        assert_eq!(size_of::<zext_liveliness_get_options_t>(), 24 + 2 * pointer);
    }

    /// A set of links on a build whose doors state none is refused, told, before the drop; the
    /// CONTROL is the same options with no set, which the door does not refuse for the set (it
    /// answers `Z_ERR_NULL` for the missing session). Turned red by a set read in such a build.
    #[cfg(all(feature = "liveliness-get", not(feature = "switch-doors")))]
    #[test]
    fn a_liveliness_get_on_a_set_is_refused_where_no_door_states_one() {
        let asked = |links: u64| {
            let seen = Seen::leaked();
            let mut callback = moved(seen);
            let ext = zext_liveliness_get_options_t {
                ended: Some(seen_ended),
                links: crate::link_slots::zext_link_set_t { slots: links },
                ..zext_liveliness_get_options_t::default()
            };
            // SAFETY: the closure and the options are live; no session is needed for a refusal
            // of the options.
            let code = unsafe {
                zext_liveliness_get(
                    core::ptr::null(),
                    core::ptr::null(),
                    &mut callback,
                    core::ptr::null_mut(),
                    &ext,
                )
            };
            (code, seen.told(), seen.end(), seen.dropped())
        };
        assert_eq!(asked(1), (ZEXT_ERR_UNSUPPORTED, 1, ZEXT_GET_REFUSED, 1));
        let control = asked(0);
        assert_ne!(control.0, ZEXT_ERR_UNSUPPORTED, "CONTROL: no set");
        assert_eq!(control.3, 1);
    }

    /// A told get on the cooperative engine, through the one body every get shares, is told what
    /// the engine made of it as the engine lets its callback go, whenever that is: the end it
    /// noted, after the door returned; its refusal, made before the call answered an error, though
    /// the engine let go of the callback later; the end of a get let go of within the call; a get
    /// cancelled for a token cancelled before the call; and a get the engine let go of without
    /// taking it, refused. Nothing is told after the drop. Turned red by a door that tells or reads
    /// a get it handed on after the call (`DoorTold::settle`), or by a callback that tells its
    /// end twice or never (`ToldReply`'s drop).
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_told_get_is_told_what_its_engine_made_of_it_as_its_callback_goes() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        use wz_capi_port::cancellation::{CancellationToken, TokenRef};
        use wz_capi_port::{GetOutcome, PortReply as _, Refusal, SessionApi as _};

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        assert!(
            engine.tells_get_ends(),
            "the cooperative engine keeps a get's end"
        );
        /// A told get of `seen`'s on `engine`, handed to `issue` as the one get body hands its
        /// callback to the engine's issue, the engine's answer read as that body reads it.
        fn ask(
            engine: &crate::session::EngineHold,
            seen: &'static Seen,
            token: Option<TokenRef>,
            issue: &mut dyn FnMut(
                Option<TokenRef>,
                crate::session::Reply,
            ) -> Result<usize, Refusal>,
        ) -> ZResult {
            let mut callback = moved(seen);
            let at: *mut z_moved_closure_reply_t = &mut callback;
            // SAFETY: the closure at `at` is live, and the body consumes it.
            unsafe {
                told_door(at, Some(seen_ended), GetExt::NONE, |ext| {
                    let closure = crate::get::adopt_reply_closure(at);
                    let callback = crate::get::reply_callback(closure, None);
                    let asked = told_callback(callback, ext, engine).and_then(|callback| {
                        issue(token, callback).map_err(|refused| {
                            crate::refusal::refusal_code(refused, crate::refusal::Door::Get)
                        })
                    });
                    match asked {
                        Ok(_) => Z_OK,
                        Err(code) => code,
                    }
                })
            }
        }

        let seen = Seen::leaked();
        let mut held: Option<crate::session::Reply> = None;
        let code = ask(&engine, seen, None, &mut |_, callback| {
            callback.note_end(GetOutcome::TIMED_OUT);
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

        let seen = Seen::leaked();
        let code = ask(&engine, seen, None, &mut |_, callback| {
            callback.accept();
            callback.refuse();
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

        let seen = Seen::leaked();
        let code = ask(&engine, seen, None, &mut |_, callback| {
            callback.note_end(GetOutcome::Cancelled);
            drop(callback);
            Ok(0)
        });
        assert_eq!(code, Z_OK);
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_CANCELLED, 1)
        );

        let token = CancellationToken::new().expect("a token place is free");
        token.cancel();
        let seen = Seen::leaked();
        let code = ask(
            &engine,
            seen,
            Some(TokenRef::shared(token.clone())),
            &mut |_, callback| {
                callback.accept();
                callback.note_end(GetOutcome::Cancelled);
                Err(Refusal::Cancelled)
            },
        );
        assert_eq!(code, Z_ERR_CANCELLED);
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_CANCELLED, 1)
        );

        let seen = Seen::leaked();
        let code = ask(&engine, seen, None, &mut |_, _| Err(Refusal::TableFull));
        assert_ne!(code, Z_OK);
        assert_eq!(
            (seen.told(), seen.end(), seen.dropped()),
            (1, ZEXT_GET_REFUSED, 1),
            "a get no engine took"
        );
        assert_eq!(seen.told_after_drop.load(Ordering::SeqCst), 0);

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A told query and a told liveliness snapshot are asked by the one body, neither in a place
    /// of the session's: the session lays out no place of either kind, the engine is handed the
    /// get's callback, which holds the end, and its drop tells the end once, before the closure's
    /// drop. Turned red by a body that takes a place for a told get, or a session that lays one out.
    #[cfg(all(feature = "peer", feature = "liveliness-get"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_told_query_and_a_told_snapshot_take_no_place() {
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        let placeless = |kind: Kind| Slot::<u64>::take_entity(&engine, kind).is_none();
        for kind in [Kind::Get, Kind::LivelinessGet] {
            assert!(placeless(kind), "the session lays out no place of {kind:?}");
            let seen = Seen::leaked();
            let mut callback = moved(seen);
            let at: *mut z_moved_closure_reply_t = &mut callback;
            let mut held: Option<crate::session::Reply> = None;
            // SAFETY: the closure at `at` is live, and the body consumes it.
            let code = unsafe {
                told_door(at, Some(seen_ended), GetExt::NONE, |ext| {
                    let closure = crate::get::adopt_reply_closure(at);
                    let callback = crate::get::reply_callback(closure, None);
                    match told_callback(callback, ext, &engine) {
                        Ok(callback) => {
                            held = Some(callback);
                            Z_OK
                        }
                        Err(code) => code,
                    }
                })
            };
            assert_eq!(code, Z_OK, "a told {kind:?} is asked with no place");
            assert_eq!(seen.told(), 0, "the engine holds the get");
            drop(held.take());
            assert_eq!(
                (seen.told(), seen.dropped()),
                (1, 1),
                "its end is the callback's"
            );
            assert_eq!(seen.told_after_drop.load(Ordering::SeqCst), 0);
        }

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }
}
