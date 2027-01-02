// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_open` and `zext_close`: `z_open` and `z_close` with one options struct of wz's each
//! (`zext_open_options_t`, `zext_close_options_t`), which hand the session its declarations: it
//! is opened with them as one step, and closed with them.
//!
//! Doors wz has and zenoh-pico does not, declared in `zext.h`. A program that opens a session and
//! then declares its entities lets each link come up between the two, so a peer is told the
//! entities one by one after the link's first replay. Here every entity is declared into the session
//! while the open makes it, before its engine is made (`crate::session::open_before_links`), and its
//! links are opened after: each link's first replay carries the whole set. Each entity is declared by
//! the facts its kind's own door declares by (`crate::door::declare_prepared`), so what that door
//! refuses is refused here, by its code. An entity is a tagged union (`zext_declaration_t`): its kind
//! names the member of `data` it reads, each typed as its kind's door takes it.
//!
//! The tokio engine opens no session held back and answers declarations `ZEXT_ERR_UNSUPPORTED`
//! (`docs/c-abi-engine-and-memory.md`, P5: its path of the C library goes); with none, each door
//! is the upstream one.

use core::ffi::c_void;

use crate::abi::{z_loaned_keyexpr_t, z_moved_config_t};
use crate::pubsub::{
    z_moved_closure_sample_t, z_owned_publisher_t, z_owned_subscriber_t, z_publisher_options_t,
};
use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_OK};
use crate::session::{open_before_links, BeforeLinks};
use crate::session::{
    open_stated, z_close, z_close_options_t, z_internal_session_null, z_loaned_session_t,
    z_open_options_t, z_owned_session_t, z_subscriber_options_t,
};

use crate::lent_query::z_moved_closure_query_t;
#[cfg(feature = "liveliness")]
use crate::liveliness::{z_liveliness_token_options_t, z_owned_liveliness_token_t};
#[cfg(feature = "queryable")]
use crate::query::{z_owned_queryable_t, z_queryable_options_t};
#[cfg(not(feature = "liveliness"))]
use unbuilt::{z_liveliness_token_options_t, z_owned_liveliness_token_t};
#[cfg(not(feature = "queryable"))]
use unbuilt::{z_owned_queryable_t, z_queryable_options_t};
#[cfg(feature = "close-keep-closing")]
use wz_capi_coop::{CloseRefusing, CloseWithin};

/// The types of a kind this build does not declare, which an element of that kind still points
/// at: the layout of `zext_declaration_t` is the same in every build, and such an element is
/// refused `ZEXT_ERR_UNSUPPORTED` before anything it points at is read.
#[cfg(any(not(feature = "queryable"), not(feature = "liveliness")))]
pub mod unbuilt {
    /// A queryable's options, in a build that declares no queryable.
    #[cfg(not(feature = "queryable"))]
    #[repr(C)]
    pub struct z_queryable_options_t {
        _opaque: [u8; 0],
    }
    /// A queryable's owned handle, in a build that declares no queryable.
    #[cfg(not(feature = "queryable"))]
    #[repr(C)]
    pub struct z_owned_queryable_t {
        _opaque: [u8; 0],
    }
    /// A token's options, in a build that declares no token.
    #[cfg(not(feature = "liveliness"))]
    #[repr(C)]
    pub struct z_liveliness_token_options_t {
        _opaque: [u8; 0],
    }
    /// A token's owned handle, in a build that declares no token.
    #[cfg(not(feature = "liveliness"))]
    #[repr(C)]
    pub struct z_owned_liveliness_token_t {
        _opaque: [u8; 0],
    }
}

/// The kind of entity an element names (`ZEXT_DECLARE_*`).
pub type zext_declaration_kind_t = u8;
/// A subscriber: the element reads `data.subscriber`.
pub const ZEXT_DECLARE_SUBSCRIBER: zext_declaration_kind_t = 0;
/// A queryable: the element reads `data.queryable`.
pub const ZEXT_DECLARE_QUERYABLE: zext_declaration_kind_t = 1;
/// A publisher: the element reads `data.publisher`.
pub const ZEXT_DECLARE_PUBLISHER: zext_declaration_kind_t = 2;
/// A liveliness token: the element reads `data.token`.
pub const ZEXT_DECLARE_TOKEN: zext_declaration_kind_t = 3;

/// A subscriber of a session opened with its declarations.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct zext_declaration_subscriber_t {
    /// The moved closure, consumed on every path.
    pub callback: *mut z_moved_closure_sample_t,
    /// The options; NULL for the defaults.
    pub options: *const z_subscriber_options_t,
    /// The owned handle, written when the open succeeds and left null otherwise.
    pub entity: *mut z_owned_subscriber_t,
}

/// A queryable of a session opened with its declarations.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct zext_declaration_queryable_t {
    /// The moved closure, consumed on every path.
    pub callback: *mut z_moved_closure_query_t,
    /// The options; NULL for the defaults.
    pub options: *const z_queryable_options_t,
    /// The owned handle, written when the open succeeds and left null otherwise.
    pub entity: *mut z_owned_queryable_t,
}

/// A publisher of a session opened with its declarations.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct zext_declaration_publisher_t {
    /// The options; NULL for the defaults.
    pub options: *const z_publisher_options_t,
    /// The owned handle, written when the open succeeds and left null otherwise.
    pub entity: *mut z_owned_publisher_t,
}

/// A liveliness token of a session opened with its declarations.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct zext_declaration_token_t {
    /// The options; NULL for the defaults.
    pub options: *const z_liveliness_token_options_t,
    /// The owned handle, written when the open succeeds and left null otherwise.
    pub entity: *mut z_owned_liveliness_token_t,
}

/// What an element states of its kind: the member its `kind` names.
#[repr(C)]
#[derive(Clone, Copy)]
pub union zext_declaration_data_t {
    /// `ZEXT_DECLARE_SUBSCRIBER`.
    pub subscriber: zext_declaration_subscriber_t,
    /// `ZEXT_DECLARE_QUERYABLE`.
    pub queryable: zext_declaration_queryable_t,
    /// `ZEXT_DECLARE_PUBLISHER`.
    pub publisher: zext_declaration_publisher_t,
    /// `ZEXT_DECLARE_TOKEN`.
    pub token: zext_declaration_token_t,
}

/// One entity of a session opened with its declarations (`zext_open`). Sized by the program
/// (`crate::sized`): every element of an array states the one size the program's struct has, and
/// a later build appends its fields at the end.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_declaration_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The key the entity is declared on.
    pub keyexpr: *const z_loaned_keyexpr_t,
    /// The member `kind` names.
    pub data: zext_declaration_data_t,
    /// `ZEXT_DECLARE_*`.
    pub kind: zext_declaration_kind_t,
    /// Zero.
    pub reserved: [u8; core::mem::size_of::<usize>() - 1],
}

// The layout `zext.h` declares: words, the member `kind` names three of them wide, and `kind` with
// the reserved bytes the last.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_declaration_t, keyexpr) == W);
    assert!(offset_of!(zext_declaration_t, data) == 2 * W);
    assert!(size_of::<zext_declaration_data_t>() == 3 * W);
    assert!(offset_of!(zext_declaration_t, kind) == 5 * W);
    assert!(offset_of!(zext_declaration_t, reserved) == 5 * W + 1);
    assert!(size_of::<zext_declaration_t>() == 6 * W);
};

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are one: a subscriber of no key, its
// closure, options and handle null, which every door refuses by name.
crate::sized_in::sized_in!(unsafe zext_declaration_t, reserved: [reserved]);

/// When `zext_open` opens the session's links (`ZEXT_OPEN_START_*`).
pub type zext_open_start_t = u8;
/// With the open, as `z_open` does.
pub const ZEXT_OPEN_START_NOW: zext_open_start_t = 0;
/// At `zext_session_start`: the open makes the session and declares into it, and opens no link
/// and starts no read task.
pub const ZEXT_OPEN_START_LATER: zext_open_start_t = 1;

/// What `zext_open` adds to `z_open`: the declarations, an array of `count` elements, declared
/// into the session before any of its links is opened, and when the links open. Sized by the
/// program (`crate::sized_in`); all zero is no declaration and `z_open`'s one step.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct zext_open_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The declarations; NULL for none.
    pub declarations: *mut zext_declaration_t,
    /// How many elements `declarations` holds.
    pub count: usize,
    /// `ZEXT_OPEN_START_*`.
    pub start: zext_open_start_t,
    /// Zero.
    pub reserved: [u8; core::mem::size_of::<usize>() - 1],
}

// The header's layout: the two members after the three words, with no padding on either width.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_open_options_t, start) == size_of::<[usize; 3]>());
    assert!(size_of::<zext_open_options_t>() == size_of::<[usize; 4]>());
};

impl zext_open_options_t {
    /// Whether the options ask for the links at `zext_session_start`: `Z_EINVAL` for a `start` no
    /// `ZEXT_OPEN_START_*` names, `ZEXT_ERR_UNSUPPORTED` for a reserved byte set.
    fn starts_later(&self) -> Result<bool, ZResult> {
        if self.reserved != [0; core::mem::size_of::<usize>() - 1] {
            return Err(ZEXT_ERR_UNSUPPORTED);
        }
        match self.start {
            ZEXT_OPEN_START_NOW => Ok(false),
            ZEXT_OPEN_START_LATER => Ok(true),
            _ => Err(Z_EINVAL),
        }
    }
}

/// What a step of `zext_close` that fails does (`ZEXT_CLOSE_*`).
pub type zext_close_failure_t = u8;
/// Every step is made and the session closed; the answer is the first step's that failed.
pub const ZEXT_CLOSE_CONTINUE: zext_close_failure_t = 0;
/// The first step that fails stops the close: the session stays open.
pub const ZEXT_CLOSE_KEEP_OPEN: zext_close_failure_t = 1;
/// The session is marked closing before the first step (`ZEXT_SESSION_CLOSING`), and the first
/// step that fails stops the close: the session stays closing, refusing a declaration or a get,
/// for a later call to close. With a `timeout_ms` other than 0 (`close-keep-closing`) the close
/// also waits for the session's threads under one deadline, and stays closing where they have not
/// ended by then.
#[cfg(feature = "session-state")]
pub const ZEXT_CLOSE_STAY_CLOSING: zext_close_failure_t = 2;

/// What `zext_close` does with what the session still owes its program (`ZEXT_CLOSE_PENDING_*`).
pub type zext_close_pending_t = u8;
/// The close ends a get still waiting and a query still held, as `z_close` does.
pub const ZEXT_CLOSE_PENDING_END: zext_close_pending_t = 0;
/// The close is refused while a get waits for its end or a query for its Final.
pub const ZEXT_CLOSE_PENDING_REFUSE: zext_close_pending_t = 1;
/// The close is refused while the program keeps a query it has not let go of; a get still waiting
/// is ended. Of a close under `ZEXT_CLOSE_STAY_CLOSING` with a `timeout_ms` other than 0 alone.
#[cfg(feature = "session-state")]
pub const ZEXT_CLOSE_PENDING_REFUSE_KEPT: zext_close_pending_t = 2;

/// The `timeout_ms` of a close that waits for the session's threads for as long as they take.
#[cfg(feature = "session-state")]
pub const ZEXT_CLOSE_WAIT_FOREVER: u32 = u32::MAX;

/// Where what a close left stands (`ZEXT_CLOSE_REPORT_*`).
pub type zext_close_report_state_t = u8;
/// Nothing is told: the session is not closed, or the call may not ask it.
pub const ZEXT_CLOSE_REPORT_NONE: zext_close_report_state_t = 0;
/// The session is closed, and a link of it is let go of later: the numbers are not known yet.
pub const ZEXT_CLOSE_REPORT_PENDING: zext_close_report_state_t = 1;
/// The close is over: the numbers are its own.
pub const ZEXT_CLOSE_REPORT_OVER: zext_close_report_state_t = 2;

/// What a close left behind, which `zext_close` writes: the numbers of the library's one line in the
/// log for it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct zext_close_report_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The messages answered as sent that never left this end, counted for each link one was for.
    pub messages_never_left: u64,
    /// Their bytes.
    pub bytes_never_left: u64,
    /// The bytes that left and that the host of a peer that lived had not acknowledged as the close
    /// gave up on it.
    pub bytes_unacknowledged: u64,
    /// `ZEXT_CLOSE_REPORT_*`.
    pub state: zext_close_report_state_t,
    /// Whether the system counts nothing of what some such peer's host acknowledged.
    pub unacknowledged_untold: bool,
    /// Zero.
    pub reserved: [u8; 6],
}

// The header's layout, one on either width.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_close_report_t, messages_never_left) == 8);
    assert!(offset_of!(zext_close_report_t, bytes_unacknowledged) == 24);
    assert!(offset_of!(zext_close_report_t, unacknowledged_untold) == 33);
    assert!(size_of::<zext_close_report_t>() == 40);
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_close_report_t);

/// The report a close's options name, found long enough; `None` where they name none.
///
/// # Safety
/// `report` is null or a struct of `struct_size` writable bytes, for as long as the answer is used.
unsafe fn report_asked(
    report: *mut zext_close_report_t,
) -> Result<Option<crate::sized::Out<zext_close_report_t>>, ZResult> {
    if report.is_null() {
        return Ok(None);
    }
    if !cfg!(feature = "link-facts") {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    // SAFETY: the caller's.
    unsafe { crate::sized::Out::of(report) }.map(Some)
}

impl zext_close_report_t {
    /// Nothing told.
    const NONE: Self = Self {
        struct_size: core::mem::size_of::<Self>(),
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        messages_never_left: 0,
        bytes_never_left: 0,
        bytes_unacknowledged: 0,
        state: ZEXT_CLOSE_REPORT_NONE,
        unacknowledged_untold: false,
        reserved: [0; 6],
    };

    /// What the engine's `report` tells.
    #[cfg(feature = "link-facts")]
    fn of(report: wz_capi_coop::CloseReport) -> Self {
        use wz_capi_coop::CloseReport;
        match report {
            CloseReport::Stands => Self::NONE,
            CloseReport::Pending => Self {
                state: ZEXT_CLOSE_REPORT_PENDING,
                ..Self::NONE
            },
            CloseReport::Over(left) => Self {
                messages_never_left: left.messages.into(),
                bytes_never_left: left.bytes,
                bytes_unacknowledged: left.unacknowledged.bytes().into(),
                state: ZEXT_CLOSE_REPORT_OVER,
                unacknowledged_untold: left.unacknowledged.untold(),
                ..Self::NONE
            },
        }
    }
}

/// What the close of `session` left, as it stands after the call that closes it.
///
/// # Safety
/// `session` is null or a live loan.
unsafe fn close_told(session: *const z_loaned_session_t) -> zext_close_report_t {
    #[cfg(feature = "link-facts")]
    {
        // SAFETY: the caller's.
        zext_close_report_t::of(unsafe { crate::session::close_report(session) })
    }
    #[cfg(not(feature = "link-facts"))]
    {
        let _ = session;
        zext_close_report_t::NONE
    }
}

/// What `zext_close` adds to `z_close`: the declarations, an array of `count` elements, whose
/// entities are undeclared before the session is closed, where the close says what it left, and what
/// a failed step and what is still pending do. Sized as [`zext_open_options_t`] is; all-zero members are `z_close`'s
/// behaviour.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct zext_close_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The declarations; NULL for none.
    pub declarations: *mut zext_declaration_t,
    /// How many elements `declarations` holds.
    pub count: usize,
    /// Where the close says what it left; NULL for none.
    pub report: *mut zext_close_report_t,
    /// Under `ZEXT_CLOSE_STAY_CLOSING`, how many milliseconds from the call that sets the close's
    /// deadline the close waits, over every call of it, for the session's threads and callbacks to
    /// end; `ZEXT_CLOSE_WAIT_FOREVER` for as long as they take, 0 for the close that waits as
    /// `z_close` does.
    pub timeout_ms: u32,
    /// What a step that fails does.
    pub on_failure: zext_close_failure_t,
    /// What a get or a query the session still owes its program does.
    pub pending: zext_close_pending_t,
    /// Zero.
    pub reserved: [u8; 2],
}

// The header's layout: the members after the four words, with no padding on either width.
const _: () = {
    use core::mem::{offset_of, size_of};
    const WORDS: usize = size_of::<[usize; 4]>();
    assert!(offset_of!(zext_close_options_t, report) == size_of::<[usize; 3]>());
    assert!(offset_of!(zext_close_options_t, timeout_ms) == WORDS);
    assert!(offset_of!(zext_close_options_t, on_failure) == WORDS + 4);
    assert!(offset_of!(zext_close_options_t, pending) == WORDS + 5);
    assert!(size_of::<zext_close_options_t>() == WORDS + 8);
};

impl zext_open_options_t {
    /// No declaration, in a struct of this build's size.
    pub(crate) const DEFAULT: Self = Self {
        struct_size: core::mem::size_of::<Self>(),
        declarations: core::ptr::null_mut(),
        count: 0,
        start: ZEXT_OPEN_START_NOW,
        reserved: [0; core::mem::size_of::<usize>() - 1],
    };
}

impl zext_close_options_t {
    /// No declaration and `z_close`'s behaviour, in a struct of this build's size.
    const DEFAULT: Self = Self {
        struct_size: core::mem::size_of::<Self>(),
        declarations: core::ptr::null_mut(),
        count: 0,
        report: core::ptr::null_mut(),
        timeout_ms: 0,
        on_failure: ZEXT_CLOSE_CONTINUE,
        pending: ZEXT_CLOSE_PENDING_END,
        reserved: [0; 2],
    };
}

/// What a step of `zext_close` that fails does (`ZEXT_CLOSE_*` of its `on_failure`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnFailure {
    /// Every step is made, and the close (`ZEXT_CLOSE_CONTINUE`).
    Continue,
    /// The step stops the close, the session open (`ZEXT_CLOSE_KEEP_OPEN`).
    KeepOpen,
    /// The session marked closing before the first step, and the step stops the close, the
    /// session left closing (`ZEXT_CLOSE_STAY_CLOSING`).
    #[cfg(feature = "session-state")]
    StayClosing,
}

impl OnFailure {
    /// Whether a step that fails stops the close.
    fn stops(self) -> bool {
        self != Self::Continue
    }
}

/// What `zext_close`'s options ask of the close beyond its undeclarations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CloseWay {
    /// What the first step that fails does.
    on_failure: OnFailure,
    /// What the session still owes its program refuses the close (`ZEXT_CLOSE_PENDING_REFUSE`),
    /// read by the close itself; a close that waits for the session's threads reads it in
    /// `waits`.
    refuse_pending: bool,
    /// What the close refuses for and how long it waits for the session's threads, under one
    /// deadline over every call of it (`ZEXT_CLOSE_STAY_CLOSING` with a `timeout_ms`); `None` for
    /// a close that waits for them as `z_close` does.
    #[cfg(feature = "close-keep-closing")]
    waits: Option<(CloseRefusing, CloseWithin)>,
}

impl CloseWay {
    /// The way `ext` states; `None` for a member whose value no `ZEXT_CLOSE_*` of this build
    /// names, a reserved byte set, and a `timeout_ms` or a `ZEXT_CLOSE_PENDING_REFUSE_KEPT` but of
    /// a close under `ZEXT_CLOSE_STAY_CLOSING` that waits for the session's threads, which a build
    /// without `close-keep-closing` reads none of: [`Self::refused`] says with what.
    fn of(ext: &zext_close_options_t) -> Option<Self> {
        if ext.reserved != [0; 2] {
            return None;
        }
        let on_failure = match ext.on_failure {
            ZEXT_CLOSE_CONTINUE => OnFailure::Continue,
            ZEXT_CLOSE_KEEP_OPEN => OnFailure::KeepOpen,
            #[cfg(feature = "session-state")]
            ZEXT_CLOSE_STAY_CLOSING => OnFailure::StayClosing,
            _ => return None,
        };
        #[cfg(feature = "close-keep-closing")]
        if on_failure == OnFailure::StayClosing && ext.timeout_ms != 0 {
            return Self::waiting(ext);
        }
        // A deadline is a close's that waits for the session's threads.
        let refuse_pending = match (ext.pending, ext.timeout_ms) {
            (ZEXT_CLOSE_PENDING_END, 0) => false,
            (ZEXT_CLOSE_PENDING_REFUSE, 0) => true,
            _ => return None,
        };
        Some(Self {
            on_failure,
            refuse_pending,
            #[cfg(feature = "close-keep-closing")]
            waits: None,
        })
    }

    /// What a close whose options `of` reads no way of is refused with, from their `on_failure`,
    /// `pending` and `reserved`: `ZEXT_ERR_UNSUPPORTED` for a reserved byte set, and in a
    /// build with `session-state` and without `close-keep-closing` for a close under
    /// `ZEXT_CLOSE_STAY_CLOSING` that waits for the session's threads, each member's value named;
    /// `Z_EINVAL` else.
    // Out of line where it reads the members again: no close such a build reads comes here, so
    // the common one carries a call alone. The members, not the options, so the options' address
    // escapes to no call and the caller keeps them in registers.
    #[cfg_attr(
        all(feature = "session-state", not(feature = "close-keep-closing")),
        cold,
        inline(never)
    )]
    #[cfg_attr(
        any(not(feature = "session-state"), feature = "close-keep-closing"),
        inline(always)
    )]
    fn refused(
        on_failure: zext_close_failure_t,
        pending: zext_close_pending_t,
        reserved: [u8; 2],
    ) -> ZResult {
        if reserved != [0; 2] {
            return ZEXT_ERR_UNSUPPORTED;
        }
        // Each value named and `of` still refused: a deadline, or a refusal for a kept query.
        #[cfg(all(feature = "session-state", not(feature = "close-keep-closing")))]
        if on_failure == ZEXT_CLOSE_STAY_CLOSING
            && matches!(
                pending,
                ZEXT_CLOSE_PENDING_END | ZEXT_CLOSE_PENDING_REFUSE | ZEXT_CLOSE_PENDING_REFUSE_KEPT
            )
        {
            return ZEXT_ERR_UNSUPPORTED;
        }
        #[cfg(any(not(feature = "session-state"), feature = "close-keep-closing"))]
        let _ = (on_failure, pending);
        Z_EINVAL
    }

    /// The way of a close under `ZEXT_CLOSE_STAY_CLOSING` with a `timeout_ms` that `ext` states.
    #[cfg(feature = "close-keep-closing")]
    fn waiting(ext: &zext_close_options_t) -> Option<Self> {
        let refusing = match ext.pending {
            ZEXT_CLOSE_PENDING_END => CloseRefusing::Nothing,
            ZEXT_CLOSE_PENDING_REFUSE => CloseRefusing::Unsettled,
            ZEXT_CLOSE_PENDING_REFUSE_KEPT => CloseRefusing::KeptQueries,
            _ => return None,
        };
        let within = match ext.timeout_ms {
            ZEXT_CLOSE_WAIT_FOREVER => CloseWithin::Forever,
            ms => CloseWithin::Ms(ms),
        };
        Some(Self {
            on_failure: OnFailure::StayClosing,
            refuse_pending: false,
            waits: Some((refusing, within)),
        })
    }

    /// Whether the close waits for the session's threads under a deadline of its own.
    fn waits_for_threads(&self) -> bool {
        #[cfg(feature = "close-keep-closing")]
        {
            self.waits.is_some()
        }
        #[cfg(not(feature = "close-keep-closing"))]
        {
            false
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are no declaration and the open
// of `z_open`.
crate::sized_in::sized_in!(unsafe zext_open_options_t, reserved: [reserved]);

// SAFETY: as above; all-zero members are `z_close`'s behaviour.
crate::sized_in::sized_in!(unsafe zext_close_options_t, reserved: [reserved]);

/// The defaults [`zext_open_options_default`] writes.
const OPEN_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized zext_open_options_t);

/// Fill `options` with no declaration, no further than its `struct_size`, which is kept; nothing
/// for a null one or a `struct_size` short of the base.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_open_options_default(options: *mut zext_open_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), OPEN_DEFAULTS) };
}

/// The defaults [`zext_close_options_default`] writes.
const CLOSE_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized zext_close_options_t);

/// Fill `options` with no declaration, as [`zext_open_options_default`] does.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_close_options_default(options: *mut zext_close_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), CLOSE_DEFAULTS) };
}

/// The kinds of entity, as an element names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Subscriber,
    #[cfg(feature = "queryable")]
    Queryable,
    Publisher,
    #[cfg(feature = "liveliness")]
    Token,
}

impl Kind {
    /// The kind `code` names: `Z_EINVAL` for no kind, `ZEXT_ERR_UNSUPPORTED` for one this
    /// build does not declare.
    fn of(code: zext_declaration_kind_t) -> Result<Self, ZResult> {
        match code {
            ZEXT_DECLARE_SUBSCRIBER => Ok(Self::Subscriber),
            #[cfg(feature = "queryable")]
            ZEXT_DECLARE_QUERYABLE => Ok(Self::Queryable),
            #[cfg(not(feature = "queryable"))]
            ZEXT_DECLARE_QUERYABLE => Err(crate::result::ZEXT_ERR_UNSUPPORTED),
            ZEXT_DECLARE_PUBLISHER => Ok(Self::Publisher),
            #[cfg(feature = "liveliness")]
            ZEXT_DECLARE_TOKEN => Ok(Self::Token),
            #[cfg(not(feature = "liveliness"))]
            ZEXT_DECLARE_TOKEN => Err(crate::result::ZEXT_ERR_UNSUPPORTED),
            _ => Err(Z_EINVAL),
        }
    }
}

/// What an element of a known kind states, its members read through the one its kind names: the
/// closure (null for a kind that takes none), the options and the owned handle.
#[derive(Clone, Copy)]
struct Parts {
    kind: Kind,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    // Read only by the declare doors, which the tokio engine never reaches.
    options: *const c_void,
    entity: *mut c_void,
}

impl Parts {
    /// What `element` states: `Kind::of`'s refusal for a kind it does not name or this build
    /// does not declare.
    fn of(element: &zext_declaration_t) -> Result<Self, ZResult> {
        let kind = Kind::of(element.kind)?;
        // SAFETY: each arm reads the member the element's kind names, which the program wrote;
        // every member is pointers, valid for any bits.
        let (callback, options, entity) = unsafe {
            match kind {
                Kind::Subscriber => {
                    let one = element.data.subscriber;
                    (one.callback.cast(), one.options.cast(), one.entity.cast())
                }
                #[cfg(feature = "queryable")]
                Kind::Queryable => {
                    let one = element.data.queryable;
                    (one.callback.cast(), one.options.cast(), one.entity.cast())
                }
                Kind::Publisher => {
                    let one = element.data.publisher;
                    (core::ptr::null_mut(), one.options.cast(), one.entity.cast())
                }
                #[cfg(feature = "liveliness")]
                Kind::Token => {
                    let one = element.data.token;
                    (core::ptr::null_mut(), one.options.cast(), one.entity.cast())
                }
            }
        };
        Ok(Self {
            kind,
            keyexpr: element.keyexpr,
            callback,
            options,
            entity,
        })
    }

    /// Whether the kind is declared with a closure the program moves in.
    fn takes_closure(&self) -> bool {
        match self.kind {
            Kind::Subscriber => true,
            #[cfg(feature = "queryable")]
            Kind::Queryable => true,
            Kind::Publisher => false,
            #[cfg(feature = "liveliness")]
            Kind::Token => false,
        }
    }
}

/// The elements of the program's array, read at the stride its first element states: `Z_ERR_NULL`
/// for a null array of a count, `Z_EINVAL` for a `struct_size` short of the base, not a stride
/// of the struct, or not the same in every element. Nothing of an array refused here is taken.
///
/// # Safety
/// `declarations` is null or an array of `count` elements of the size its first states.
unsafe fn elements(
    declarations: *mut zext_declaration_t,
    count: usize,
) -> Result<Elements, ZResult> {
    if count == 0 {
        return Ok(Elements {
            base: core::ptr::null_mut(),
            stride: 0,
            count: 0,
        });
    }
    if declarations.is_null() {
        return Err(Z_ERR_NULL);
    }
    let stride = (*declarations).struct_size;
    if stride < crate::struct_bases::zext_declaration_t
        || stride.checked_rem(core::mem::align_of::<zext_declaration_t>()) != Some(0)
    {
        return Err(Z_EINVAL);
    }
    let elements = Elements {
        base: declarations.cast::<u8>(),
        stride,
        count,
    };
    for at in 0..count {
        if elements.at(at).struct_size != stride {
            return Err(Z_EINVAL);
        }
    }
    Ok(elements)
}

/// The program's array of declarations, as [`elements`] read it.
struct Elements {
    base: *mut u8,
    stride: usize,
    count: usize,
}

impl Elements {
    /// Where the element at `at`, below the count, lies.
    fn place(&self, at: usize) -> *const u8 {
        self.base.wrapping_add(at.wrapping_mul(self.stride))
    }

    /// The element at `at`, below the count, as far as the program's struct goes: a field past it
    /// is zero, its absent value.
    ///
    /// # Safety
    /// The array is the program's, as [`elements`] judged its sizes.
    unsafe fn at(&self, at: usize) -> zext_declaration_t {
        let mut element = core::mem::MaybeUninit::<zext_declaration_t>::zeroed();
        // SAFETY: the element is `stride` bytes of the program's, which its `struct_size` states and
        // is no less than the base; all-zero bytes are an element (`SizedIn`), and the bytes read
        // over them are the program's.
        unsafe {
            crate::sized_in::read_judged(
                self.place(at),
                element.as_mut_ptr().cast::<u8>(),
                core::mem::size_of::<zext_declaration_t>(),
                crate::struct_bases::zext_declaration_t,
            );
            element.assume_init()
        }
    }

    /// Whether this build has every member the elements set: `ZEXT_ERR_UNSUPPORTED` for a byte set
    /// past its struct, or a reserved one.
    ///
    /// # Safety
    /// The array is the program's, as [`elements`] judged its sizes.
    unsafe fn known(&self) -> Result<(), ZResult> {
        for at in 0..self.count {
            // SAFETY: the element is `stride` bytes of the program's, which its `struct_size` states.
            let code = unsafe {
                crate::sized_in::judge_size(
                    self.place(at),
                    core::mem::size_of::<zext_declaration_t>(),
                    crate::struct_bases::zext_declaration_t,
                )
            };
            if code != Z_OK {
                return Err(code);
            }
            let element = self.at(at);
            if element.reserved != [0; core::mem::size_of::<usize>() - 1] {
                return Err(ZEXT_ERR_UNSUPPORTED);
            }
        }
        Ok(())
    }

    /// What every element states, judged before anything is taken: every member of it this build's
    /// ([`Self::known`]), its kind known and built, its key and its handle given, and a closure given
    /// exactly where its kind takes one.
    ///
    /// # Safety
    /// The array is the program's, as [`elements`] read it.
    unsafe fn judged(&self) -> Result<(), ZResult> {
        self.known()?;
        for at in 0..self.count {
            let element = self.at(at);
            let parts = Parts::of(&element)?;
            if parts.keyexpr.is_null()
                || parts.entity.is_null()
                || (parts.takes_closure() && parts.callback.is_null())
            {
                return Err(Z_ERR_NULL);
            }
        }
        Ok(())
    }

    /// Null the handle of each element from `from` on, none of which was handed to its declaration,
    /// and let go of what is moved in it, its closure or the encoding of a publisher's options: what
    /// an open that fails leaves of them.
    ///
    /// # Safety
    /// The array is the program's, as [`elements`] read it; no element from `from` on was handed
    /// to its declaration.
    unsafe fn forgo(&self, from: usize) {
        for at in from..self.count {
            let Ok(parts) = Parts::of(&self.at(at)) else {
                continue;
            };
            null_entity(parts.kind, parts.entity);
            if !parts.callback.is_null() {
                drop_closure(parts.kind, parts.callback);
            }
            if matches!(parts.kind, Kind::Publisher) {
                if let Some(options) = parts.options.cast::<z_publisher_options_t>().as_ref() {
                    drop(crate::encoding::take_moved_encoding(options.encoding));
                }
            }
        }
    }
}

/// Null the owned handle `entity` of `kind`.
///
/// # Safety
/// `entity` is a writable owned handle of `kind`.
unsafe fn null_entity(kind: Kind, entity: *mut c_void) {
    match kind {
        Kind::Subscriber => crate::pubsub::z_internal_subscriber_null(entity.cast()),
        #[cfg(feature = "queryable")]
        Kind::Queryable => crate::query::z_internal_queryable_null(entity.cast()),
        Kind::Publisher => crate::pubsub::z_internal_publisher_null(entity.cast()),
        #[cfg(feature = "liveliness")]
        Kind::Token => crate::liveliness::z_internal_liveliness_token_null(entity.cast()),
    }
}

/// Drop the moved closure `callback` of `kind`, which runs the program's drop of its context.
///
/// # Safety
/// `callback` is a moved closure of `kind`, not handed to any door.
unsafe fn drop_closure(kind: Kind, callback: *mut c_void) {
    match kind {
        Kind::Subscriber => crate::pubsub::z_closure_sample_drop(callback.cast()),
        #[cfg(feature = "queryable")]
        Kind::Queryable => crate::query::z_closure_query_drop(callback.cast()),
        // Judged to carry none.
        Kind::Publisher => {}
        #[cfg(feature = "liveliness")]
        Kind::Token => {}
    }
}

/// Declare the entity `element` states into the prepared session `into` as its kind's door
/// declares it into an open one ([`crate::door::declare_prepared`]): its handle written, null where
/// it is refused, and its closure consumed whatever is answered.
///
/// # Safety
/// The session `into` is still prepared and nothing else reaches it; `element` was judged
/// ([`Elements::judged`]).
unsafe fn declare_one(
    into: &crate::door::PreparedSession<'_>,
    element: Parts,
) -> Result<(), ZResult> {
    let (facts, moves) = match element.kind {
        Kind::Subscriber => (
            &crate::pubsub::SUBSCRIBER_FACTS,
            crate::pubsub::SUBSCRIBER_MOVES,
        ),
        #[cfg(feature = "queryable")]
        Kind::Queryable => (
            &crate::query::QUERYABLE_FACTS,
            crate::query::QUERYABLE_MOVES,
        ),
        Kind::Publisher => (
            &crate::pubsub::PUBLISHER_FACTS,
            crate::pubsub::PUBLISHER_MOVES,
        ),
        #[cfg(feature = "liveliness")]
        Kind::Token => (
            &crate::liveliness::TOKEN_FACTS,
            crate::liveliness::TOKEN_MOVES,
        ),
    };
    null_entity(element.kind, element.entity);
    crate::door::declare_prepared(
        (facts, moves),
        into,
        element.keyexpr,
        element.callback,
        element.options,
        element.entity,
    )
}

/// Undeclare the entity whose owned handle `entity` of `kind` holds, through its kind's door,
/// which leaves the handle null: what that door answers.
///
/// # Safety
/// `entity` is an owned handle of `kind`, null or live.
unsafe fn undeclare_one(kind: Kind, entity: *mut c_void) -> ZResult {
    match kind {
        Kind::Subscriber => {
            crate::pubsub::z_undeclare_subscriber(crate::pubsub::z_subscriber_move(entity.cast()))
        }
        #[cfg(feature = "queryable")]
        Kind::Queryable => {
            crate::query::z_undeclare_queryable(crate::query::z_queryable_move(entity.cast()))
        }
        Kind::Publisher => {
            crate::pubsub::z_undeclare_publisher(crate::pubsub::z_publisher_move(entity.cast()))
        }
        #[cfg(feature = "liveliness")]
        Kind::Token => crate::liveliness::z_liveliness_undeclare_token(
            crate::liveliness::z_liveliness_token_move(entity.cast()),
        ),
    }
}

/// The declarations an open makes into its session before the links open
/// ([`crate::session::BeforeLinks`]): how many were handed on, so a failure undoes those and
/// forgoes the rest.
struct Declaring<'a> {
    elements: &'a Elements,
    /// The elements handed to their declaration, from the first: each consumed its closure.
    handed: usize,
    /// Of those, the elements declared, from the first.
    declared: usize,
    /// Whether the session waits for the program's start.
    later: bool,
}

impl BeforeLinks for Declaring<'_> {
    unsafe fn declare(&mut self, handle: &crate::session::PicoSessionHandle) -> ZResult {
        let into = crate::door::PreparedSession::of(handle);
        for at in 0..self.elements.count {
            let Ok(element) = Parts::of(&self.elements.at(at)) else {
                return Z_EINVAL;
            };
            // The declaration consumes the closure whatever it answers.
            self.handed = self.handed.saturating_add(1);
            if let Err(code) = declare_one(&into, element) {
                return code;
            }
            self.declared = self.declared.saturating_add(1);
        }
        Z_OK
    }

    unsafe fn undo(&mut self) {
        for at in (0..self.declared).rev() {
            if let Ok(element) = Parts::of(&self.elements.at(at)) {
                let _ = crate::ffi::aside(|| undeclare_one(element.kind, element.entity));
            }
        }
        self.declared = 0;
    }

    fn starts_later(&self) -> bool {
        self.later
    }
}

/// Open a session from `config` and `options` as `z_open` does, with every entity of `ext`'s
/// declarations declared into it before any of its links is opened, so each link's first replay
/// carries the whole set; each element's handle is written when the open succeeds. `ext` NULL,
/// or a count of 0, is `z_open`.
///
/// A step that fails undoes every step before it, in reverse, and the session is not opened: every
/// handle is left null, every closure dropped and the config consumed, and the door answers the
/// failed step's code (`z_open`'s, or the kind's declare door's). Before anything is taken, the
/// config consumed: `Z_EINVAL` for an `ext` whose `struct_size` is short of the base, and
/// `ZEXT_ERR_UNSUPPORTED` for a longer one with a byte set past this build's; `Z_ERR_NULL` for a
/// null session, array (with a count), key, handle, or closure of a subscriber or queryable;
/// `Z_EINVAL` for an element's `struct_size` short of the base or not the same in every
/// element, a start no `ZEXT_OPEN_START_*` names, or a kind no `ZEXT_DECLARE_*` names; an array
/// refused for its sizes, or a null array, is left as it was. `ZEXT_ERR_UNSUPPORTED` for a reserved
/// byte set, a kind this build does not declare, and for declarations on the tokio engine.
///
/// # Safety
/// As `z_open`'s for `session`, `config` and `options`; `ext` is null or holds its
/// `struct_size` readable bytes, its `declarations` null or an array of `count` elements of the
/// size its first states, each as its kind's declare door reads it.
#[no_mangle]
pub unsafe extern "C" fn zext_open(
    session: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    options: *const z_open_options_t,
    ext: *const zext_open_options_t,
) -> ZResult {
    // Every behaviour: this open names none of them.
    crate::config::ConfigState::state_every(config);
    zext_open_stated(session, config, options, ext)
}

/// [`zext_open`] of a config that already states what its open carries (`crate::carried`).
///
/// # Safety
/// As [`zext_open`]'s.
pub(crate) unsafe fn zext_open_stated(
    session: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    options: *const z_open_options_t,
    ext: *const zext_open_options_t,
) -> ZResult {
    let refuse = |code| {
        forgo_open(session, config, ext);
        code
    };
    let stated = if ext.is_null() {
        zext_open_options_t::DEFAULT
    } else {
        match crate::sized_in::read_in(ext) {
            Ok(stated) => stated,
            Err(code) => {
                return crate::ffi::guarded(|| {
                    let _told = crate::ffi::HandsOn;
                    refuse(code)
                })
            }
        }
    };
    let later = stated.starts_later();
    if stated.count == 0 && later == Ok(false) {
        return open_stated(session, config, options);
    }
    crate::ffi::guarded(|| {
        let _told = crate::ffi::HandsOn;
        let judged = elements(stated.declarations, stated.count).and_then(|elements| {
            let later = later?;
            elements.judged()?;
            Ok((elements, later))
        });
        let (elements, later) = match judged {
            Ok(judged) => judged,
            Err(code) => return refuse(code),
        };
        if session.is_null() {
            return refuse(Z_ERR_NULL);
        }
        open_judged(session, config, options, &elements, later)
    })
}

/// What an open refused before it began leaves: its out-param null, the declarations `ext` hands it
/// let go of, and the config moved to it consumed, as `z_open` consumes one it refuses. An `ext` or
/// an array no open reads hands it none.
///
/// # Safety
/// As [`zext_open`]'s, none of what it is handed given to an open.
pub(crate) unsafe fn forgo_open(
    session: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    ext: *const zext_open_options_t,
) {
    if !session.is_null() {
        z_internal_session_null(session);
    }
    if !ext.is_null() {
        let elements = crate::sized_in::read_in(ext)
            .and_then(|stated| elements(stated.declarations, stated.count));
        if let Ok(elements) = elements {
            elements.forgo(0);
        }
    }
    if !config.is_null() {
        crate::config::z_config_drop(config);
    }
}

/// The open of [`zext_open`] once its array is judged and its session given: the
/// elements declared into the session as it is made, then its links opened. A failure forgoes every
/// element not handed to its declaration.
///
/// # Safety
/// As [`zext_open`]'s; `elements` was judged and `session` is not null.
unsafe fn open_judged(
    session: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    options: *const z_open_options_t,
    elements: &Elements,
    later: bool,
) -> ZResult {
    let mut declaring = Declaring {
        elements,
        handed: 0,
        declared: 0,
        later,
    };
    let code = open_before_links(session, config, options, &mut declaring);
    if code != Z_OK {
        elements.forgo(declaring.handed);
    }
    code
}

/// Undeclare the entities of `ext`'s declarations, the last first, each through its kind's
/// undeclare door, which leaves its handle null whatever it answers, then close `session` as
/// `z_close` does with `options`. Under `ZEXT_CLOSE_CONTINUE` every step is made and the code is
/// the first step's that did not answer `Z_OK`; under `ZEXT_CLOSE_KEEP_OPEN` the first such step
/// stops the close, the session open and the elements before it declared, and its code is the
/// answer: a later call with the same array passes over the handles left null and goes on. Under
/// `ZEXT_CLOSE_PENDING_REFUSE` a session that still owes its program a get's end or a query's
/// Final is refused with `ZEXT_ERR_CLOSE_PENDING`: before the first step, nothing undone; and at
/// the close, read under the hold every get begins in, the steps made and the session open. Under
/// `ZEXT_CLOSE_STAY_CLOSING` (`session-state`) the session is marked closing once the array is
/// read and before anything else, and a failed step or what is still owed stops the close as
/// under `ZEXT_CLOSE_KEEP_OPEN`, the session left closing: a declaration or a get is refused,
/// what it declared is served and what it asked goes on, so a later call closes it.
///
/// With a `timeout_ms` other than 0 (`close-keep-closing`) that close also waits for the
/// session's threads under one deadline before the first step: the first call that finds nothing
/// to refuse it sets the deadline, which every later call shares, ends the session's runs, so no
/// read task is armed or started and no query kept from there on, and waits until the deadline for
/// the threads and the calls of the session in flight. Refused with nothing done: `ZEXT_ERR_BUSY`
/// from a callback of the session's own and while another call of the close is under way. Refused
/// with the session left closing and no deadline set: `ZEXT_ERR_CLOSE_PENDING` where it owes what
/// `pending` refuses for, `ZEXT_CLOSE_PENDING_REFUSE_KEPT` refusing for a query the program keeps
/// alone. The session left closing past the deadline: `ZEXT_ERR_SESSION_CLOSING` where the
/// deadline passed first; a later call goes on.
///
/// `ext` NULL, or a count of 0 with no member set, is `z_close`. `Z_ERR_NULL` for a null
/// session, or a null array of a count; `Z_EINVAL` for an `ext` whose `struct_size` is short of
/// the base, or a member as `CloseWay::of` refuses it, or an array whose sizes `zext_open`
/// refuses; `ZEXT_ERR_UNSUPPORTED` for a reserved byte set, a longer `ext` or element with a byte
/// set past this build's, for a close that waits for the session's threads in a build without `close-keep-closing`,
/// and for a `report` in one without `link-facts`; nothing undeclared or closed on these. An element
/// whose handle is null is passed over.
///
/// A `report` is written whatever the close answers once it and the members beside it are taken, by what
/// the engine keeps of its one line in the log (`wz_capi_coop::Session::close_report`): so a second
/// close tells it again, and a close after a `z_close` tells that one's.
///
/// # Safety
/// `session` is null or a live loan; `options` null or close options; `ext` is null or holds
/// its `struct_size` readable bytes, its `declarations` null or an array of `count` elements of
/// the size its first states, each handle null or one of the kind the element names, its `report` null
/// or a struct of its `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_close(
    session: *mut z_loaned_session_t,
    options: *const z_close_options_t,
    ext: *const zext_close_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let ext = if ext.is_null() {
            zext_close_options_t::DEFAULT
        } else {
            match crate::sized_in::read_in(ext) {
                Ok(ext) => ext,
                Err(code) => return code,
            }
        };
        let Some(way) = CloseWay::of(&ext) else {
            return CloseWay::refused(ext.on_failure, ext.pending, ext.reserved);
        };
        let report = match report_asked(ext.report) {
            Ok(report) => report,
            Err(code) => return code,
        };
        let code = crate::ffi::step(|| close_as(session, options, &ext, way));
        if let Some(report) = report {
            crate::ffi::aside(|| {
                report.put(&close_told(session));
                Z_OK
            });
        }
        code
    })
}

/// [`zext_close`] the way its options `ext` state.
///
/// # Safety
/// As [`zext_close`]'s.
unsafe fn close_as(
    session: *mut z_loaned_session_t,
    options: *const z_close_options_t,
    ext: &zext_close_options_t,
    way: CloseWay,
) -> ZResult {
    if ext.count == 0 && !way.refuse_pending && !way.waits_for_threads() {
        return z_close(session, options.cast());
    }
    crate::ffi::guarded(|| {
        let _told = crate::ffi::HandsOn;
        if session.is_null() {
            return Z_ERR_NULL;
        }
        let elements = match elements(ext.declarations, ext.count) {
            Ok(elements) => elements,
            Err(code) => return code,
        };
        if let Err(code) = elements.known() {
            return code;
        }
        // A close waits for what the frames below this call hold, so its steps are not begun.
        if crate::session::is_in_program_call(session) {
            return crate::session::refused_in_call();
        }
        // Held until the session is closed or this call answers, so another call is refused
        // meanwhile. The hold marks the session closing as the line below does.
        #[cfg(feature = "close-keep-closing")]
        let _held = match way.waits {
            Some((refusing, within)) => {
                match crate::session::hold_close(session, refusing, within) {
                    Ok(held) if held.quiet() => Some(held),
                    Ok(_) => return crate::result::ZEXT_ERR_SESSION_CLOSING,
                    Err(code) => return code,
                }
            }
            None => None,
        };
        // Marked before what is owed is read, so no get begins between that reading and the
        // close, whichever of the two stops it.
        #[cfg(feature = "session-state")]
        if way.on_failure == OnFailure::StayClosing {
            crate::session::begin_closing(session);
        }
        // Each step waits for the session as its entity's own undeclaration does, which the close's time
        // does not bound: a close with no step makes none of those takes.
        let steps = elements.count != 0;
        // Read before the first step too, so a refusal in the common case undoes nothing.
        if steps && way.refuse_pending && !crate::session::is_settled(session) {
            return crate::result::ZEXT_ERR_CLOSE_PENDING;
        }
        // The steps are the close's: each entity's retraction goes, and no key's. Neither upstream
        // close retracts a declared key: zenoh-pico frees its table of them and sends nothing
        // (`vendor/zenoh-pico/src/session/utils.c` @ `_z_flush_local_resources(zn);`), and
        // zenoh's close takes the table out with the primitives the one sender of a key's
        // retraction needs (`zenoh/src/api/session.rs` @
        // `let _local_resources = std::mem::take(&mut state.local_resources);`).
        if steps {
            crate::session::begin_close_undeclarations(session, true);
        }
        let mut first = Z_OK;
        for at in (0..elements.count).rev() {
            let Ok(element) = Parts::of(&elements.at(at)) else {
                continue;
            };
            // A null pointer, or a block an earlier step left null: how a close stopped at a failed
            // step resumes.
            if !crate::abi::obj_check(element.entity.cast()) {
                continue;
            }
            let code = crate::ffi::step(|| undeclare_one(element.kind, element.entity));
            if code != Z_OK && way.on_failure.stops() {
                close_stopped(session, way.on_failure);
                return code;
            }
            if first == Z_OK {
                first = code;
            }
        }
        let closed = if way.refuse_pending {
            crate::ffi::step(|| crate::session::close_settled(session))
        } else {
            crate::ffi::step(|| z_close(session, options.cast()))
        };
        // Only a close that refused what is owed leaves the session standing.
        if steps && way.refuse_pending && closed != Z_OK {
            close_stopped(session, way.on_failure);
        }
        if first == Z_OK {
            first = closed;
        }
        first
    })
}

/// A close of `session` stopped, the session left as `on_failure` says: its undeclarations are
/// no close's again where it was left open, and stay the close's where it was left closing, whose
/// next call closes it.
///
/// # Safety
/// `session` is a live loan.
unsafe fn close_stopped(session: *const z_loaned_session_t, on_failure: OnFailure) {
    #[cfg(feature = "session-state")]
    if on_failure == OnFailure::StayClosing {
        return;
    }
    #[cfg(not(feature = "session-state"))]
    let _ = on_failure;
    crate::session::begin_close_undeclarations(session, false);
}

/// Start a session `zext_open` left prepared (`ZEXT_OPEN_START_LATER`): its links opened as
/// `z_open` would have opened them, each link's first telling of the session's declarations
/// carrying every one declared before, then the read task its open's options asked for.
/// `crate::session::start_prepared` says what each answer is.
///
/// # Safety
/// `session` is null or a loaned session of this library.
#[no_mangle]
pub unsafe extern "C" fn zext_session_start(session: *const z_loaned_session_t) -> ZResult {
    // SAFETY: the caller's.
    crate::ffi::guarded(|| unsafe {
        let _told = crate::ffi::HandsOn;
        crate::session::start_prepared(session)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use crate::abi::z_owned_config_t;
    use crate::pubsub::{
        z_closure_sample, z_closure_sample_move, z_internal_subscriber_check,
        z_owned_closure_sample_t, z_owned_subscriber_t,
    };

    unsafe extern "C" fn count_drop(context: *mut c_void) {
        (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
    }

    /// A sample closure that calls nothing and counts its drops in `drops`.
    pub(crate) fn counted_closure(drops: &AtomicUsize) -> z_owned_closure_sample_t {
        // SAFETY: `closure` is a live value of this frame; the context outlives every drop the
        // caller lets happen.
        unsafe {
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(
                    &mut closure,
                    None,
                    Some(count_drop),
                    core::ptr::from_ref(drops).cast_mut().cast(),
                ),
                Z_OK
            );
            closure
        }
    }

    /// A subscriber element on `key` of the size this build's struct has, stating `kind`.
    pub(crate) fn subscriber(
        kind: zext_declaration_kind_t,
        key: *const z_loaned_keyexpr_t,
        callback: *mut z_moved_closure_sample_t,
        entity: *mut z_owned_subscriber_t,
    ) -> zext_declaration_t {
        zext_declaration_t {
            struct_size: core::mem::size_of::<zext_declaration_t>(),
            kind,
            reserved: [0; core::mem::size_of::<usize>() - 1],
            keyexpr: key,
            data: zext_declaration_data_t {
                subscriber: zext_declaration_subscriber_t {
                    callback,
                    options: core::ptr::null(),
                    entity,
                },
            },
        }
    }

    /// A publisher element on `key` of the size this build's struct has.
    pub(crate) fn publisher(
        key: *const z_loaned_keyexpr_t,
        entity: *mut z_owned_publisher_t,
    ) -> zext_declaration_t {
        zext_declaration_t {
            struct_size: core::mem::size_of::<zext_declaration_t>(),
            kind: ZEXT_DECLARE_PUBLISHER,
            reserved: [0; core::mem::size_of::<usize>() - 1],
            keyexpr: key,
            data: zext_declaration_data_t {
                publisher: zext_declaration_publisher_t {
                    options: core::ptr::null(),
                    entity,
                },
            },
        }
    }

    /// `zext_open` with the `count` elements at `declarations`.
    pub(super) unsafe fn open_with(
        session: *mut z_owned_session_t,
        config: *mut z_moved_config_t,
        declarations: *mut zext_declaration_t,
        count: usize,
    ) -> ZResult {
        let ext = zext_open_options_t {
            declarations,
            count,
            ..zext_open_options_t::DEFAULT
        };
        zext_open(session, config, core::ptr::null(), &ext)
    }

    /// `zext_close` with the `count` elements at `declarations`.
    pub(super) unsafe fn close_with(
        session: *mut z_loaned_session_t,
        declarations: *mut zext_declaration_t,
        count: usize,
    ) -> ZResult {
        let ext = zext_close_options_t {
            declarations,
            count,
            ..zext_close_options_t::DEFAULT
        };
        zext_close(session, core::ptr::null(), &ext)
    }

    /// The start member names when the links open, 0 being the open's one step, and a value no `ZEXT_OPEN_START_*` names is refused with `Z_EINVAL`, a
    /// reserved byte set with `ZEXT_ERR_UNSUPPORTED`, before a session is made, the config consumed. Turned red by an unknown
    /// value read as a start.
    #[test]
    fn a_start_is_named_by_its_member_and_an_unknown_one_is_refused() {
        let with = |start, reserved: u8| zext_open_options_t {
            start,
            reserved: [reserved; core::mem::size_of::<usize>() - 1],
            ..zext_open_options_t::DEFAULT
        };
        assert_eq!(with(ZEXT_OPEN_START_NOW, 0).starts_later(), Ok(false));
        assert_eq!(with(ZEXT_OPEN_START_LATER, 0).starts_later(), Ok(true));
        assert_eq!(with(2, 0).starts_later(), Err(Z_EINVAL));
        // The bytes a 64-bit target's struct ends in; a 32-bit one's has none.
        #[cfg(target_pointer_width = "64")]
        assert_eq!(
            with(ZEXT_OPEN_START_LATER, 1).starts_later(),
            Err(ZEXT_ERR_UNSUPPORTED)
        );
        // SAFETY: every pointer is to a live value of this frame.
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(crate::config::z_config_default(&mut config), Z_OK);
            let mut session: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                zext_open(
                    &mut session,
                    crate::config::z_config_move(&mut config),
                    core::ptr::null(),
                    &with(2, 0),
                ),
                Z_EINVAL
            );
            assert!(!crate::config::z_internal_config_check(&config), "consumed");
            assert!(!crate::session::z_internal_session_check(&session));
            assert_eq!(zext_session_start(core::ptr::null()), Z_ERR_NULL);
        }
    }

    /// What an open that is refused leaves of its declarations is let go of: a subscriber's closure
    /// and the encoding moved in a publisher's options, for a start no `ZEXT_OPEN_START_*` names
    /// and for a null session. Turned red by a start refused before the array is read, or by a
    /// forgone publisher's options left as they are.
    #[test]
    fn a_refused_open_lets_go_of_the_closures_and_encodings_of_its_declarations() {
        let key = z_loaned_keyexpr_t::borrowed("demo/od".as_ptr(), "demo/od".len());
        for (start, expected) in [(2, Z_EINVAL), (ZEXT_OPEN_START_NOW, Z_ERR_NULL)] {
            let drops = AtomicUsize::new(0);
            let mut closure = counted_closure(&drops);
            let mut encoding = crate::encoding::z_owned_encoding_t::null_value();
            // SAFETY: every pointer is to a live value of this frame, of the kind its element
            // names.
            unsafe {
                assert_eq!(
                    crate::encoding::z_encoding_from_str(&mut encoding, c"text/plain;s".as_ptr()),
                    Z_OK
                );
                assert!(!crate::encoding::spent(&encoding), "CONTROL: it holds one");
                let mut options: z_publisher_options_t = core::mem::zeroed();
                crate::pubsub::z_publisher_options_default(&mut options);
                options.encoding = core::ptr::from_mut(&mut encoding).cast();
                let mut heard: z_owned_subscriber_t = core::mem::zeroed();
                let mut told: z_owned_publisher_t = core::mem::zeroed();
                let mut declarations = [
                    subscriber(
                        ZEXT_DECLARE_SUBSCRIBER,
                        &key,
                        z_closure_sample_move(&mut closure),
                        &mut heard,
                    ),
                    publisher(&key, &mut told),
                ];
                declarations[1].data.publisher.options = &options;
                let mut config: z_owned_config_t = core::mem::zeroed();
                assert_eq!(crate::config::z_config_default(&mut config), Z_OK);
                let ext = zext_open_options_t {
                    declarations: declarations.as_mut_ptr(),
                    count: declarations.len(),
                    start,
                    ..zext_open_options_t::DEFAULT
                };
                assert_eq!(
                    zext_open(
                        core::ptr::null_mut(),
                        crate::config::z_config_move(&mut config),
                        core::ptr::null(),
                        &ext,
                    ),
                    expected
                );
                assert!(
                    !crate::config::z_internal_config_check(&config),
                    "the config"
                );
            }
            assert_eq!(drops.load(Ordering::SeqCst), 1, "the closure, once");
            assert!(crate::encoding::spent(&encoding), "the encoding");
        }
    }

    /// The kinds an element names: each `ZEXT_DECLARE_*` the build declares, `Z_EINVAL` for a
    /// code none names, and `ZEXT_ERR_UNSUPPORTED` for a kind the build leaves out. Turned red by
    /// an unknown code read as a kind, or an unbuilt kind refused as unknown.
    #[test]
    fn a_kind_is_named_by_its_code_and_one_the_build_leaves_out_is_unsupported() {
        assert_eq!(Kind::of(ZEXT_DECLARE_SUBSCRIBER), Ok(Kind::Subscriber));
        assert_eq!(Kind::of(ZEXT_DECLARE_PUBLISHER), Ok(Kind::Publisher));
        assert_eq!(Kind::of(4), Err(Z_EINVAL));
        assert_eq!(Kind::of(u8::MAX), Err(Z_EINVAL));
        #[cfg(feature = "queryable")]
        assert_eq!(Kind::of(ZEXT_DECLARE_QUERYABLE), Ok(Kind::Queryable));
        #[cfg(not(feature = "queryable"))]
        assert_eq!(
            Kind::of(ZEXT_DECLARE_QUERYABLE),
            Err(crate::result::ZEXT_ERR_UNSUPPORTED)
        );
        #[cfg(feature = "liveliness")]
        assert_eq!(Kind::of(ZEXT_DECLARE_TOKEN), Ok(Kind::Token));
        #[cfg(not(feature = "liveliness"))]
        assert_eq!(
            Kind::of(ZEXT_DECLARE_TOKEN),
            Err(crate::result::ZEXT_ERR_UNSUPPORTED)
        );
    }

    /// A publisher element reads its own member, with no closure, and a subscriber its own. Turned
    /// red by a kind read through another kind's member.
    #[test]
    fn each_kind_reads_its_own_member() {
        let key = z_loaned_keyexpr_t::borrowed("demo/od".as_ptr(), "demo/od".len());
        let mut entity: z_owned_publisher_t = unsafe { core::mem::zeroed() };
        let element = publisher(&key, &mut entity);
        let parts = Parts::of(&element).expect("a publisher");
        assert_eq!(parts.kind, Kind::Publisher);
        assert!(parts.callback.is_null());
        assert!(!parts.takes_closure());
        assert_eq!(parts.entity, core::ptr::from_mut(&mut entity).cast());
        let mut sub: z_owned_subscriber_t = unsafe { core::mem::zeroed() };
        let callback = core::ptr::NonNull::<z_moved_closure_sample_t>::dangling().as_ptr();
        let element = subscriber(ZEXT_DECLARE_SUBSCRIBER, &key, callback, &mut sub);
        let parts = Parts::of(&element).expect("a subscriber");
        assert_eq!(parts.callback, callback.cast());
        assert!(parts.takes_closure());
    }

    /// Each thing the engine's report of a close says is its own member, and its numbers are told with the
    /// state that says the close is over alone. Turned red by two members told for each other, or by a
    /// state that is another's.
    #[cfg(feature = "link-facts")]
    #[test]
    fn a_closes_report_tells_each_number_by_its_own_member() {
        use wz_capi_coop::CloseReport;
        use wz_session_core::link::{NeverLeft, Unacknowledged};
        let told = |unacknowledged| {
            zext_close_report_t::of(CloseReport::Over(NeverLeft {
                messages: 3,
                bytes: 2_100,
                unacknowledged,
            }))
        };
        let over = zext_close_report_t {
            messages_never_left: 3,
            bytes_never_left: 2_100,
            bytes_unacknowledged: 700,
            state: ZEXT_CLOSE_REPORT_OVER,
            ..zext_close_report_t::NONE
        };
        assert_eq!(told(Unacknowledged::of(700)), over);
        assert_eq!(
            told(Unacknowledged::UNTOLD),
            zext_close_report_t {
                bytes_unacknowledged: 0,
                unacknowledged_untold: true,
                ..over
            }
        );
        assert_eq!(
            zext_close_report_t::of(CloseReport::Stands),
            zext_close_report_t::NONE
        );
        assert_eq!(
            zext_close_report_t::of(CloseReport::Pending),
            zext_close_report_t {
                state: ZEXT_CLOSE_REPORT_PENDING,
                ..zext_close_report_t::NONE
            }
        );
    }

    /// The close's members name a way each, 0 being `z_close`'s, and a value no `ZEXT_CLOSE_*` names is `Z_EINVAL` before the session is read, a reserved
    /// byte set `ZEXT_ERR_UNSUPPORTED`, and `Z_EINVAL` a deadline or the refusal for a kept query of a close that does not wait
    /// for the session's threads. The close that leaves the session closing is named in a build
    /// with `session-state` alone; one of a build without `close-keep-closing` answers that close
    /// with a deadline or the refusal for a kept query `ZEXT_ERR_UNSUPPORTED`. The CONTROL is a
    /// known way, which reaches the session and finds it null. Turned red by an unknown value read
    /// as a way, a deadline taken where no close waits for it, or a close with a deadline read as
    /// one without.
    #[test]
    fn a_close_way_is_named_by_its_members_and_an_unknown_one_is_refused() {
        let with = |on_failure, pending| zext_close_options_t {
            on_failure,
            pending,
            ..zext_close_options_t::DEFAULT
        };
        let timed = |on_failure, pending, timeout_ms| zext_close_options_t {
            timeout_ms,
            ..with(on_failure, pending)
        };
        // The answer `zext_close` gives of the options, before it reads the session.
        let way_of = |ext: &zext_close_options_t| {
            CloseWay::of(ext)
                .ok_or_else(|| CloseWay::refused(ext.on_failure, ext.pending, ext.reserved))
        };
        let way = |on_failure, refuse_pending| CloseWay {
            on_failure,
            refuse_pending,
            #[cfg(feature = "close-keep-closing")]
            waits: None,
        };
        assert_eq!(
            way_of(&with(ZEXT_CLOSE_CONTINUE, ZEXT_CLOSE_PENDING_END)),
            Ok(way(OnFailure::Continue, false))
        );
        assert_eq!(
            way_of(&with(ZEXT_CLOSE_KEEP_OPEN, ZEXT_CLOSE_PENDING_REFUSE)),
            Ok(way(OnFailure::KeepOpen, true))
        );
        assert!(!OnFailure::Continue.stops() && OnFailure::KeepOpen.stops());
        for refused in [
            with(3, ZEXT_CLOSE_PENDING_END),
            with(ZEXT_CLOSE_CONTINUE, 3),
            with(ZEXT_CLOSE_CONTINUE, 2),
            timed(ZEXT_CLOSE_CONTINUE, ZEXT_CLOSE_PENDING_END, 1),
            timed(ZEXT_CLOSE_KEEP_OPEN, ZEXT_CLOSE_PENDING_REFUSE, u32::MAX),
        ] {
            assert_eq!(way_of(&refused), Err(Z_EINVAL), "{refused:?}");
        }
        // Whatever way the other members name; a 32-bit target's struct has no byte to reserve.
        #[cfg(target_pointer_width = "64")]
        for on_failure in [ZEXT_CLOSE_CONTINUE, 2, 3] {
            let reserved = zext_close_options_t {
                reserved: [1; 2],
                ..timed(on_failure, ZEXT_CLOSE_PENDING_END, 250)
            };
            assert_eq!(way_of(&reserved), Err(ZEXT_ERR_UNSUPPORTED), "{reserved:?}");
        }
        // The way that leaves the session closing is named in the build that reads its state
        // alone, and unknown in any other.
        #[cfg(not(feature = "session-state"))]
        for unknown in [
            with(2, ZEXT_CLOSE_PENDING_END),
            timed(2, ZEXT_CLOSE_PENDING_REFUSE, 250),
        ] {
            assert_eq!(way_of(&unknown), Err(Z_EINVAL), "{unknown:?}");
        }
        #[cfg(feature = "session-state")]
        {
            assert_eq!(
                way_of(&with(ZEXT_CLOSE_STAY_CLOSING, ZEXT_CLOSE_PENDING_REFUSE)),
                Ok(way(OnFailure::StayClosing, true)),
                "CONTROL: with no deadline, the close that waits as z_close does"
            );
            for refused in [
                with(ZEXT_CLOSE_STAY_CLOSING, 3),
                with(ZEXT_CLOSE_CONTINUE, ZEXT_CLOSE_PENDING_REFUSE_KEPT),
                with(ZEXT_CLOSE_KEEP_OPEN, ZEXT_CLOSE_PENDING_REFUSE_KEPT),
            ] {
                assert_eq!(way_of(&refused), Err(Z_EINVAL), "{refused:?}");
            }
            let waiting = [
                timed(ZEXT_CLOSE_STAY_CLOSING, ZEXT_CLOSE_PENDING_END, 1),
                timed(ZEXT_CLOSE_STAY_CLOSING, ZEXT_CLOSE_PENDING_REFUSE, 250),
                timed(
                    ZEXT_CLOSE_STAY_CLOSING,
                    ZEXT_CLOSE_PENDING_REFUSE_KEPT,
                    ZEXT_CLOSE_WAIT_FOREVER,
                ),
            ];
            #[cfg(feature = "close-keep-closing")]
            {
                let ways = [
                    (CloseRefusing::Nothing, CloseWithin::Ms(1)),
                    (CloseRefusing::Unsettled, CloseWithin::Ms(250)),
                    (CloseRefusing::KeptQueries, CloseWithin::Forever),
                ];
                for (ext, waits) in waiting.iter().zip(ways) {
                    let read = way_of(ext);
                    assert_eq!(
                        read,
                        Ok(CloseWay {
                            on_failure: OnFailure::StayClosing,
                            refuse_pending: false,
                            waits: Some(waits),
                        }),
                        "{ext:?}"
                    );
                    assert!(read.is_ok_and(|way| way.waits_for_threads()));
                }
                // A refusal for a kept query is a close's that waits.
                assert_eq!(
                    way_of(&with(
                        ZEXT_CLOSE_STAY_CLOSING,
                        ZEXT_CLOSE_PENDING_REFUSE_KEPT
                    )),
                    Err(Z_EINVAL)
                );
            }
            #[cfg(not(feature = "close-keep-closing"))]
            for ext in waiting.iter().chain(&[with(
                ZEXT_CLOSE_STAY_CLOSING,
                ZEXT_CLOSE_PENDING_REFUSE_KEPT,
            )]) {
                assert_eq!(
                    way_of(ext),
                    Err(crate::result::ZEXT_ERR_UNSUPPORTED),
                    "{ext:?}"
                );
            }
        }
        // SAFETY: the options are a live value of this frame; a null session is never read.
        unsafe {
            assert_eq!(
                zext_close(
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    &with(7, ZEXT_CLOSE_PENDING_END)
                ),
                Z_EINVAL
            );
            assert_eq!(
                zext_close(
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    &with(ZEXT_CLOSE_CONTINUE, ZEXT_CLOSE_PENDING_REFUSE)
                ),
                Z_ERR_NULL,
                "CONTROL: a known way reaches the session"
            );
            #[cfg(feature = "close-keep-closing")]
            assert_eq!(
                zext_close(
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    &timed(ZEXT_CLOSE_STAY_CLOSING, ZEXT_CLOSE_PENDING_END, 1)
                ),
                Z_ERR_NULL,
                "CONTROL: so does one that waits for the session's threads"
            );
        }
    }

    /// The array is read at the stride its first element states: an empty array of no pointer is
    /// none, a null array of a count is `Z_ERR_NULL`, a size short of the base, not a stride of
    /// it, or not the same in every element is `Z_EINVAL`, and a larger struct a later program
    /// was compiled with is read at its own stride. Turned red by an element read at the library's
    /// size instead of the program's, or a size that differs between elements taken.
    #[test]
    fn the_array_is_read_at_the_stride_its_elements_state() {
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct Wider {
            base: zext_declaration_t,
            later: u64,
        }
        let key = z_loaned_keyexpr_t::borrowed("demo/od".as_ptr(), "demo/od".len());
        let base = publisher(&key, core::ptr::null_mut());
        // SAFETY: every array is a live value of this frame, of the count handed.
        unsafe {
            let none = elements(core::ptr::null_mut(), 0).expect("an empty array");
            assert_eq!(none.count, 0);
            assert_eq!(elements(core::ptr::null_mut(), 1).err(), Some(Z_ERR_NULL));

            let mut short = [base];
            short[0].struct_size = core::mem::size_of::<usize>();
            assert_eq!(elements(short.as_mut_ptr(), 1).err(), Some(Z_EINVAL));

            let mut odd = [Wider { base, later: 0 }; 2];
            odd[0].base.struct_size = core::mem::size_of::<zext_declaration_t>() + 1;
            odd[1].base.struct_size = odd[0].base.struct_size;
            assert_eq!(elements(odd.as_mut_ptr().cast(), 1).err(), Some(Z_EINVAL));

            let mut mixed = [Wider { base, later: 0 }; 2];
            mixed[0].base.struct_size = core::mem::size_of::<Wider>();
            assert_eq!(
                elements(mixed.as_mut_ptr().cast(), 2).err(),
                Some(Z_EINVAL),
                "the second states the library's size, the first a wider one"
            );

            let mut wider = [Wider { base, later: 7 }; 2];
            for one in &mut wider {
                one.base.struct_size = core::mem::size_of::<Wider>();
            }
            wider[1].base.kind = ZEXT_DECLARE_SUBSCRIBER;
            let read = elements(wider.as_mut_ptr().cast(), 2).expect("a wider struct");
            assert_eq!(read.stride, core::mem::size_of::<Wider>());
            assert_eq!(
                read.at(1).kind,
                ZEXT_DECLARE_SUBSCRIBER,
                "the second element, at the program's stride"
            );
            assert_eq!(
                wider[0].later, 7,
                "the program's bytes past the struct are its own"
            );
        }
    }

    /// What an element states is judged before anything is taken: a null key or handle and a
    /// subscriber without a closure are `Z_ERR_NULL`, a kind no code names is `Z_EINVAL`, a reserved
    /// byte set `ZEXT_ERR_UNSUPPORTED`, and every element of a refused array has its handle nulled and its closure
    /// dropped once, the config consumed and the session left null. Turned red by an array
    /// declared in part before its refusal, a reserved byte taken, or a closure the refusal leaves
    /// undropped.
    #[test]
    fn an_array_refused_by_what_it_states_takes_nothing_and_drops_every_closure() {
        let key = z_loaned_keyexpr_t::borrowed("demo/od".as_ptr(), "demo/od".len());
        let drops = AtomicUsize::new(0);
        // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
        unsafe {
            for (refused_kind, refused_key, reserved, expected) in [
                (ZEXT_DECLARE_SUBSCRIBER, core::ptr::null(), 0u8, Z_ERR_NULL),
                (4u8, &key as *const z_loaned_keyexpr_t, 0, Z_EINVAL),
                (
                    ZEXT_DECLARE_SUBSCRIBER,
                    &key as *const z_loaned_keyexpr_t,
                    1,
                    ZEXT_ERR_UNSUPPORTED,
                ),
            ] {
                drops.store(0, Ordering::SeqCst);
                let mut first_closure = counted_closure(&drops);
                let mut second_closure = counted_closure(&drops);
                let mut first: z_owned_subscriber_t = core::mem::zeroed();
                let mut second: z_owned_subscriber_t = core::mem::zeroed();
                let mut declarations = [
                    subscriber(
                        ZEXT_DECLARE_SUBSCRIBER,
                        &key,
                        z_closure_sample_move(&mut first_closure),
                        &mut first,
                    ),
                    subscriber(
                        refused_kind,
                        refused_key,
                        z_closure_sample_move(&mut second_closure),
                        &mut second,
                    ),
                ];
                declarations[1].reserved[2] = reserved;
                let mut config: z_owned_config_t = core::mem::zeroed();
                assert_eq!(crate::config::z_config_default(&mut config), Z_OK);
                let mut session: z_owned_session_t = core::mem::zeroed();
                assert_eq!(
                    open_with(
                        &mut session,
                        crate::config::z_config_move(&mut config),
                        declarations.as_mut_ptr(),
                        declarations.len(),
                    ),
                    expected
                );
                assert!(
                    !crate::config::z_internal_config_check(&config),
                    "the config consumed"
                );
                assert!(!crate::session::z_internal_session_check(&session));
                assert!(!z_internal_subscriber_check(&first));
                let dropped = drops.load(Ordering::SeqCst);
                if refused_kind == ZEXT_DECLARE_SUBSCRIBER {
                    assert_eq!(dropped, 2, "both subscribers' closures, once each");
                } else {
                    // An element of no kind holds a closure of no type the library knows.
                    assert_eq!(dropped, 1, "the subscriber's closure, once");
                    crate::pubsub::z_closure_sample_drop(z_closure_sample_move(
                        &mut second_closure,
                    ));
                }
            }
        }
    }

    /// An array refused for its sizes, or a null session, is answered before anything is taken
    /// beyond what the door says: sizes refused leave every closure to the program, a null
    /// session drops them, and a null array of a count is `Z_ERR_NULL`. Turned red by closures
    /// dropped through an array whose stride the library could not read.
    #[test]
    fn an_array_of_unreadable_sizes_is_left_to_the_program_and_a_null_session_drops_it() {
        let key = z_loaned_keyexpr_t::borrowed("demo/od".as_ptr(), "demo/od".len());
        let drops = AtomicUsize::new(0);
        // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
        unsafe {
            let mut closure = counted_closure(&drops);
            let mut sub: z_owned_subscriber_t = core::mem::zeroed();
            let mut declarations = [subscriber(
                ZEXT_DECLARE_SUBSCRIBER,
                &key,
                z_closure_sample_move(&mut closure),
                &mut sub,
            )];
            declarations[0].struct_size = 1;
            let mut session: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                open_with(
                    &mut session,
                    core::ptr::null_mut(),
                    declarations.as_mut_ptr(),
                    1
                ),
                Z_EINVAL
            );
            assert_eq!(drops.load(Ordering::SeqCst), 0, "left to the program");
            assert_eq!(
                open_with(
                    &mut session,
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    1
                ),
                Z_ERR_NULL
            );

            declarations[0].struct_size = core::mem::size_of::<zext_declaration_t>();
            assert_eq!(
                open_with(
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    declarations.as_mut_ptr(),
                    1
                ),
                Z_ERR_NULL
            );
            assert_eq!(
                drops.load(Ordering::SeqCst),
                1,
                "dropped once by the refusal"
            );
            assert!(!z_internal_subscriber_check(&sub));
            assert_eq!(
                close_with(core::ptr::null_mut(), declarations.as_mut_ptr(), 1),
                Z_ERR_NULL
            );
        }
    }

    /// An element is read by the rule every struct a program sizes is: a member past this build's is
    /// refused rather than left undone. The CONTROL is an element of no key, refused for that.
    /// Turned red by an array judged at its stride alone, or a reserved byte taken.
    #[test]
    fn an_element_is_judged_by_its_size_and_its_reserved_bytes() {
        let none = subscriber(
            ZEXT_DECLARE_SUBSCRIBER,
            core::ptr::null(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        );
        crate::sized_in::the_size_rule_holds::<zext_declaration_t>(&none, Z_ERR_NULL, |at| {
            let mut element = crate::sized_in::in_its_place(at);
            // SAFETY: one element of its `struct_size` bytes, as aligned as the struct.
            unsafe {
                elements(element.as_mut_ptr().cast(), 1).and_then(|elements| elements.judged())
            }
            .err()
            .unwrap_or(Z_OK)
        });
    }

    /// The options structs are read by their size: one short of the base is `Z_EINVAL` and one
    /// longer with a byte set past this build's is `ZEXT_ERR_UNSUPPORTED`, the open's config
    /// consumed and its session left null, nothing closed; the defaults write no further than the
    /// program's size. Turned red by a door that reads an options struct past its size, or keeps
    /// the config of a refused open.
    #[test]
    fn the_options_are_read_and_defaulted_no_further_than_their_size() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            OPEN_DEFAULTS,
            &zext_open_options_t::DEFAULT,
            |a, b| a.declarations == b.declarations && a.count == b.count,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_open_options_default(at) },
        );
        crate::sized_options::the_default_writes_no_further_than_its_size(
            CLOSE_DEFAULTS,
            &zext_close_options_t::DEFAULT,
            |a, b| {
                a.declarations == b.declarations
                    && a.count == b.count
                    && a.on_failure == b.on_failure
                    && a.pending == b.pending
                    && a.timeout_ms == b.timeout_ms
                    && a.reserved == b.reserved
            },
            // SAFETY: as above.
            |at| unsafe { zext_close_options_default(at) },
        );
        crate::sized_in::the_size_rule_holds::<zext_open_options_t>(
            &zext_open_options_t::DEFAULT,
            Z_ERR_NULL,
            |ext| {
                // SAFETY: no session and no config, and options of their `struct_size` bytes.
                unsafe {
                    zext_open(
                        core::ptr::null_mut(),
                        core::ptr::null_mut(),
                        core::ptr::null(),
                        ext,
                    )
                }
            },
        );
        crate::sized_in::the_size_rule_holds::<zext_close_options_t>(
            &zext_close_options_t::DEFAULT,
            Z_ERR_NULL,
            // SAFETY: as above.
            |ext| unsafe { zext_close(core::ptr::null_mut(), core::ptr::null(), ext) },
        );
        // A byte array, so the struct holds no padding a read past the base would meet.
        #[repr(C)]
        struct Longer {
            ext: zext_open_options_t,
            later: [u8; 8],
        }
        // SAFETY: every pointer is to a live value of this frame.
        unsafe {
            for (size, later, expected) in [
                (core::mem::size_of::<usize>(), 0, Z_EINVAL),
                (
                    core::mem::size_of::<Longer>(),
                    1,
                    crate::result::ZEXT_ERR_UNSUPPORTED,
                ),
            ] {
                let ext = Longer {
                    ext: zext_open_options_t {
                        struct_size: size,
                        ..zext_open_options_t::DEFAULT
                    },
                    later: [later; 8],
                };
                let mut config: z_owned_config_t = core::mem::zeroed();
                assert_eq!(crate::config::z_config_default(&mut config), Z_OK);
                let mut session: z_owned_session_t = core::mem::zeroed();
                assert_eq!(
                    zext_open(
                        &mut session,
                        crate::config::z_config_move(&mut config),
                        core::ptr::null(),
                        core::ptr::from_ref(&ext).cast(),
                    ),
                    expected
                );
                assert!(!crate::config::z_internal_config_check(&config));
                assert!(!crate::session::z_internal_session_check(&session));
                let close = zext_close_options_t {
                    struct_size: size,
                    ..zext_close_options_t::DEFAULT
                };
                if later == 0 {
                    assert_eq!(
                        zext_close(core::ptr::null_mut(), core::ptr::null(), &close),
                        Z_EINVAL
                    );
                }
            }
        }
    }
}
