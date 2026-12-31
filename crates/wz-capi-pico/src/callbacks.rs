// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The callbacks this ABI hands the cooperative engine, typed by the ABI
//! (`docs/design/one-call-path.md`, section 6.3): a subscriber's row holds the parts of the
//! program's C closure, and a delivery calls the sample's marshal as a function item, so the one
//! call through a pointer left is the program's own function, as in zenoh-pico
//! (`vendor/zenoh-pico/src/session/subscription.c` @ `sub_info->_callback(&sample, sub_info->_arg);`).
//! The tokio engine takes the port's set (`wz_capi_port::PortCallbacks`) instead.

use core::ffi::c_void;

use wz_capi_port::{CCall, CDrop, LetGo};
use wz_session_core::callbacks::{AbiCallbacks, MatchingCallback, SampleCallback, SampleStretch};
#[cfg(all(
    feature = "queryable",
    any(feature = "advanced", feature = "admin-space")
))]
use wz_session_core::query_sink::QueryRef;
use wz_session_core::sink::SampleRef;
#[cfg(any(feature = "query", feature = "advanced"))]
use {wz_capi_port::GetOutcome, wz_session_core::reply_sink::ReplyRef};
#[cfg(feature = "queryable")]
use {
    wz_capi_port::QueryRow, wz_session_core::callbacks::QueryableCallback,
    wz_session_core::query_sink::ShownQuery,
};
#[cfg(feature = "liveliness")]
use {
    wz_session_core::callbacks::LivelinessCallback,
    wz_session_core::declare::liveliness_sample::LivelinessSample,
};

/// The callback set of this ABI's sessions: the engine is instantiated with it alone.
pub(crate) enum PicoCallbacks {}

impl AbiCallbacks for PicoCallbacks {
    type Sample = PicoSample;
    #[cfg(feature = "liveliness")]
    type Liveliness = PicoLiveliness;
    // A build without liveliness keeps no liveliness subscriber's row.
    #[cfg(not(feature = "liveliness"))]
    type Liveliness = core::convert::Infallible;
    type Matching = PicoMatching;
    #[cfg(feature = "queryable")]
    type Queryable = PicoQueryable;
    // A build that answers no query keeps no queryable's row.
    #[cfg(not(feature = "queryable"))]
    type Queryable = core::convert::Infallible;
    // The advanced subscriber's gets are the engine's own beside the program's.
    #[cfg(any(feature = "query", feature = "advanced"))]
    type Reply = PicoReply;
    // A build that asks no query keeps no get's row.
    #[cfg(not(any(feature = "query", feature = "advanced")))]
    type Reply = core::convert::Infallible;
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    type DeclWatch = PicoWatch;
    // A build that watches no peer's declarations keeps no watch's row.
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    type DeclWatch = core::convert::Infallible;
}

/// The row of a get before its holders folded into it, read at 2075c50226 (the fold's base on main)
/// by `bx -- cargo check -p wz-capi-pico` on x86_64: 192 bytes, its legs 4, its key 16, with the
/// columns `liveliness-get` and `storage-profile` add: 172 bytes else. With `get-options`, whose
/// callback holds the program's `ended` and what it is told (`PicoReply::Told`): 208 bytes, 188
/// else. The library builds for no 32-bit target there, so none is read.
#[cfg(feature = "query")]
const BEFORE_FOLD: [wz_capi_coop::GetRowReading; 2] = [(64, 0b11, 172), (64, 0b10_0011, 188)];

#[cfg(feature = "query")]
const _: () = assert!(
    wz_capi_coop::get_row_fits::<PicoCallbacks>(cfg!(feature = "get-options"), &BEFORE_FOLD),
    "a get's one row takes more bytes than the records of the get it folds"
);

impl wz_capi_port::EngineCallbacks for PicoCallbacks {
    type Places = crate::session_places::PicoPlaces;
    /// A program's connectivity listeners, in their rows of the face plane.
    #[cfg(feature = "connectivity")]
    type FaceListeners = crate::connectivity::Listeners;
    // A build with no connectivity listener watches its faces through sinks alone.
    #[cfg(not(feature = "connectivity"))]
    type FaceListeners = ();

    #[cfg(wz_bodies_noted)]
    #[inline(always)]
    fn runs_callback_here() -> bool {
        crate::ext_interface::runs_body_here()
    }

    #[cfg(feature = "replay-cache")]
    fn run_after(after: wz_capi_port::AfterRun) {
        let mut after = Some(after);
        // A C function: nothing unwinds out of it into this frame.
        crate::ffi::InCallback::run(|| {
            if let Some(after) = after.take() {
                after.run();
            }
        });
    }
}

/// A subscriber's callback as the engine's row holds it. A C program's closure is the one form of
/// a build without `advanced`; the advanced subscriber's host makes a Rust function's and a side
/// subscription walked through its subscriber's column beside it
/// (`wz_capi_port::MadeSample`). Each form is matched where it lies, with no load of a marshal.
pub(crate) enum PicoSample {
    /// A C program's closure.
    C(CParts),
    /// A Rust function over a context, the advanced subscriber's own.
    #[cfg(feature = "advanced")]
    Raw(RawSample),
    /// A side subscription, walked by the engine through its subscriber's column: no callback is
    /// called.
    #[cfg(feature = "advanced")]
    Column(wz_capi_port::ColumnRoute),
}

impl PicoSample {
    /// A C program's closure: `call(sample, context)` through the sample's marshal for each
    /// sample while `call` is given, `drop(context)` once when the engine lets it go, and `then`
    /// after that drop.
    ///
    /// # Safety
    /// `call` is a C sample callback erased by its first argument's pointee alone, and may be
    /// called with `context` from any thread, at once from several and from inside itself, until
    /// `drop` is called; `drop`, when given, may be called with `context` once, on any thread,
    /// after the last call has returned, and `then` after it.
    pub(crate) unsafe fn c(
        call: Option<CCall>,
        context: *mut c_void,
        drop: Option<CDrop>,
        then: Option<LetGo>,
    ) -> Self {
        Self::C(CParts {
            call,
            context,
            drop,
            then,
        })
    }
}

impl SampleCallback for PicoSample {
    #[inline]
    fn hand(&self, sample: &SampleRef<'_>, shows_timestamp: bool) {
        match self {
            Self::C(closure) => {
                if let Some(call) = closure.call {
                    // SAFETY: `Self::c`'s contract: the closure's own C function with its own
                    // context, which may be called from here, now.
                    unsafe {
                        crate::pubsub::marshal_sample(
                            call,
                            closure.context,
                            sample,
                            shows_timestamp,
                        )
                    }
                }
            }
            #[cfg(feature = "advanced")]
            Self::Raw(raw) => raw.hand(sample, shows_timestamp),
            #[cfg(feature = "advanced")]
            Self::Column(_) => {}
        }
    }

    // A C closure's stretch is marshalled once and its thread marked once (`marshal_samples`).
    #[inline]
    fn hand_each<'s>(
        &self,
        sample: &mut SampleRef<'s>,
        shows_timestamp: bool,
        mut next: impl SampleStretch<'s>,
    ) {
        match self {
            Self::C(closure) => match closure.call {
                // SAFETY: `Self::c`'s contract, as in `Self::hand`.
                Some(call) => unsafe {
                    crate::pubsub::marshal_samples(
                        call,
                        closure.context,
                        sample,
                        shows_timestamp,
                        next,
                    )
                },
                None => while next.next_apart(sample) && next.more() {},
            },
            #[cfg(feature = "advanced")]
            Self::Raw(raw) => {
                while next.next_apart(sample) {
                    raw.hand(sample, shows_timestamp);
                    if !next.more() {
                        break;
                    }
                }
            }
            #[cfg(feature = "advanced")]
            Self::Column(_) => while next.next_apart(sample) && next.more() {},
        }
    }
}

// The port's `column_route` answers none for a set with no column form; `advanced` turns the
// port's `column-sides` on (through `wz-ext-pubsub/engine-host`), so the form and the method
// are built together.
impl wz_capi_port::PortSample for PicoSample {
    #[cfg(feature = "advanced")]
    fn column_route(&self) -> Option<wz_capi_port::ColumnRoute> {
        match self {
            Self::Column(route) => Some(*route),
            _ => None,
        }
    }
}

#[cfg(feature = "advanced")]
impl wz_capi_port::MadeSample for PicoSample {
    unsafe fn raw(
        call: unsafe fn(context: *mut c_void, sample: &SampleRef<'_>),
        context: *mut c_void,
        drop: Option<unsafe fn(context: *mut c_void)>,
    ) -> Self {
        Self::Raw(RawSample {
            call,
            context,
            drop,
        })
    }

    fn column(row: wz_capi_port::EntityRow, side: wz_capi_port::column::Side) -> Self {
        Self::Column(wz_capi_port::ColumnRoute { row, side })
    }
}

/// The parts of a C program's closure, held in the engine's row with no heap: each kind's C form,
/// which calls them through its own marshal.
pub(crate) struct CParts {
    /// The C function, erased by the pointee of its first argument; `None` for a closure given
    /// none, which is handed nothing.
    call: Option<CCall>,
    context: *mut c_void,
    drop: Option<CDrop>,
    then: Option<LetGo>,
}

impl Drop for CParts {
    fn drop(&mut self) {
        // SAFETY: the contract of the constructor that made the parts (`PicoSample::c`,
        // `PicoLiveliness::c`, `PicoMatching::c`, `PicoQueryable::c`): the row drops its callback
        // once, after its last call, since a call borrows the row and the row is dropped only once
        // no borrow is left.
        unsafe { wz_capi_port::let_go_c(self.context, self.drop, self.then) };
    }
}

/// A Rust function over a context, as the advanced subscriber's host makes it.
#[cfg(feature = "advanced")]
pub(crate) struct RawSample {
    call: unsafe fn(context: *mut c_void, sample: &SampleRef<'_>),
    context: *mut c_void,
    drop: Option<unsafe fn(context: *mut c_void)>,
}

#[cfg(feature = "advanced")]
impl RawSample {
    /// Hand `sample` to the function, which reads the sample itself: as it lies when it is shown
    /// the timestamp or the sample carries none, else a sample of its own with no timestamp and
    /// every other part lent as it lies.
    #[inline(always)]
    fn hand(&self, sample: &SampleRef<'_>, shows_timestamp: bool) {
        if shows_timestamp || sample.timestamp.is_none() {
            // SAFETY: `MadeSample::raw`'s contract, which is `SubscriberSink::raw`'s: the
            // function may be called with its context from here, now.
            unsafe { (self.call)(self.context, sample) }
        } else {
            // SAFETY: as above.
            unsafe { (self.call)(self.context, &sample.without_timestamp()) }
        }
    }
}

#[cfg(feature = "advanced")]
impl Drop for RawSample {
    fn drop(&mut self) {
        if let Some(drop) = self.drop {
            // SAFETY: `MadeSample::raw`'s contract: the drop's one call, after the last call.
            unsafe { drop(self.context) };
        }
    }
}

// SAFETY: a sample callback is made only by `PicoSample::c` or `MadeSample::raw`, whose caller
// promises that its function may be called with its context from any thread, at once from several
// and from inside itself, and its drops once on any thread; a side subscription holds no pointer.
unsafe impl Send for PicoSample {}
// SAFETY: as `Send`.
unsafe impl Sync for PicoSample {}

/// A matching listener's callback as the engine's row holds it: a C program's closure, the one form
/// this ABI hands, called through the matching marshal as a function item.
pub(crate) struct PicoMatching(CParts);

impl PicoMatching {
    /// A C program's matching closure: `call(status, context)` through the matching marshal for
    /// each status while `call` is given, `drop(context)` once when the engine lets it go, and
    /// `then` after that drop.
    ///
    /// # Safety
    /// `call` is a C matching callback erased by its first argument's pointee alone, and may be
    /// called with `context` from any thread and from inside itself until `drop` is called;
    /// `drop`, when given, may be called with `context` once, on any thread, after the last call
    /// has returned, and `then` after it.
    pub(crate) unsafe fn c(
        call: Option<CCall>,
        context: *mut c_void,
        drop: Option<CDrop>,
        then: Option<LetGo>,
    ) -> Self {
        Self(CParts {
            call,
            context,
            drop,
            then,
        })
    }
}

impl MatchingCallback for PicoMatching {
    #[inline]
    fn tell(&self, matching: bool) {
        if let Some(call) = self.0.call {
            // SAFETY: `Self::c`'s contract: the closure's own C function with its own context,
            // which may be called from here, now.
            unsafe { crate::matching::marshal_matching(call, self.0.context, matching) }
        }
    }
}

// SAFETY: as `PicoSample`'s: a matching closure is made only by `PicoMatching::c`, whose caller
// promises what the marker traits ask of it.
unsafe impl Send for PicoMatching {}
// SAFETY: as `Send`.
unsafe impl Sync for PicoMatching {}

/// A declaration listener's callback as the engine's row holds it: a C program's closure, the one
/// form this ABI hands, and the entity code of the kind it listens to, which the record it is
/// handed names; called through the listener's marshal as a function item.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
pub(crate) struct PicoWatch {
    call: Option<CCall>,
    context: *mut c_void,
    drop: Option<CDrop>,
    entity: crate::entity_kind::zext_entity_kind_t,
}

#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
impl PicoWatch {
    /// A C program's declaration closure of a listener of `entity`: `call(event, context)`
    /// through the listener's marshal for each event while `call` is given, and `drop(context)`
    /// once when the engine lets it go.
    ///
    /// # Safety
    /// `call` is a C declaration callback erased by its first argument's pointee alone, and may be
    /// called with `context` from any thread the session hands its callbacks out on, one call at a
    /// time, until `drop` is called; `drop`, when given, may be called with `context` once, on any
    /// thread, after the last call has returned.
    pub(crate) unsafe fn c(
        call: Option<CCall>,
        context: *mut c_void,
        drop: Option<CDrop>,
        entity: crate::entity_kind::zext_entity_kind_t,
    ) -> Self {
        Self {
            call,
            context,
            drop,
            entity,
        }
    }
}

// The closure is the program's alone, with nothing of the library's to let go of after its drop,
// so the row keeps no `then` and the entity code takes no word of its own.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
impl Drop for PicoWatch {
    fn drop(&mut self) {
        // SAFETY: `Self::c`'s contract: the row drops its callback once, after its last call.
        unsafe { wz_capi_port::let_go_c(self.context, self.drop, None) };
    }
}

#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
impl wz_session_core::callbacks::DeclWatchCallback for PicoWatch {
    #[inline]
    fn hand(&self, event: wz_session_core::decl_watch::DeclWatchEvent<'_>) {
        if let Some(call) = self.call {
            // SAFETY: `Self::c`'s contract: the closure's own C function with its own context,
            // which may be called from here, now.
            unsafe { crate::decl_watch::marshal_event(call, self.context, self.entity, &event) }
        }
    }
}

// SAFETY: as `PicoSample`'s: a declaration closure is made only by `PicoWatch::c`, whose caller
// promises what the marker traits ask of it.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
unsafe impl Send for PicoWatch {}
// SAFETY: as `Send`.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
unsafe impl Sync for PicoWatch {}

/// A queryable's callback as the engine's row holds it: a C program's closure, held with its
/// session for a query the callback keeps; with `advanced`, the publisher cache's own function over
/// its place; with `admin-space`, the admin space's Rust closure. Each form is matched where it
/// lies, with no load of a marshal.
#[cfg(feature = "queryable")]
pub(crate) enum PicoQueryable {
    /// A C program's closure.
    C(CQuery),
    /// A Rust function over a context: an advanced publisher's cache answering out of its place.
    #[cfg(feature = "advanced")]
    Raw(RawQuery),
    /// A Rust closure the library answers with itself: the admin space's.
    #[cfg(feature = "admin-space")]
    Shared(alloc::sync::Arc<wz_capi_port::SharedQueryFn>),
}

/// A C program's queryable closure: its parts, let go of first, and the session a query its
/// callback keeps is kept on, plain words with nothing to let go of.
#[cfg(feature = "queryable")]
pub(crate) struct CQuery {
    parts: CParts,
    session: crate::session::EngineHandle,
}

/// A queryable's Rust function over a context, as the advanced publisher's cache makes it.
#[cfg(feature = "advanced")]
pub(crate) struct RawQuery {
    call: wz_capi_port::RawQueryFn,
    context: *mut c_void,
    drop: Option<unsafe fn(context: *mut c_void)>,
}

#[cfg(feature = "advanced")]
impl Drop for RawQuery {
    fn drop(&mut self) {
        if let Some(drop) = self.drop {
            // SAFETY: `PicoQueryable::raw`'s contract: the drop's one call, after the last call.
            unsafe { drop(self.context) };
        }
    }
}

#[cfg(feature = "queryable")]
impl PicoQueryable {
    /// A C program's queryable closure: `call(query, context)` through the query marshal for each
    /// query while `call` is given, `drop(context)` once when the engine lets it go, and `then`
    /// after that drop; `session` is the session a query the callback keeps is kept on.
    ///
    /// # Safety
    /// `call` is a C query callback erased by its first argument's pointee alone, and may be
    /// called with `context` from any thread, at once from several and from inside itself, until
    /// `drop` is called; `drop`, when given, may be called with `context` once, on any thread,
    /// after the last call has returned, and `then` after it.
    pub(crate) unsafe fn c(
        call: Option<CCall>,
        context: *mut c_void,
        drop: Option<CDrop>,
        then: Option<LetGo>,
        session: crate::session::EngineHandle,
    ) -> Self {
        Self::C(CQuery {
            parts: CParts {
                call,
                context,
                drop,
                then,
            },
            session,
        })
    }

    /// A Rust function: `call` with `context` for each query, and `drop` with `context` once,
    /// when the engine lets it go.
    ///
    /// # Safety
    /// `call` may be called with `context` from any thread, at once from several and from inside
    /// itself, until `drop` is called; `drop`, when given, may be called with `context` once, on
    /// any thread, after the last call has returned.
    #[cfg(feature = "advanced")]
    pub(crate) unsafe fn raw(
        call: wz_capi_port::RawQueryFn,
        context: *mut c_void,
        drop: Option<unsafe fn(context: *mut c_void)>,
    ) -> Self {
        Self::Raw(RawQuery {
            call,
            context,
            drop,
        })
    }

    /// A Rust closure, shared.
    #[cfg(feature = "admin-space")]
    pub(crate) fn shared(
        call: impl Fn(&QueryRef<'_>, QueryRow, wz_capi_port::QblId) + Send + Sync + 'static,
    ) -> Self {
        Self::Shared(alloc::sync::Arc::new(call))
    }
}

// zenoh-pico names entity id 0 as the responder of every reply (`crate::query`,
// `name_the_responder`), so a C program's closure is not handed the id the session hands; the
// library's own closure is, as the port's shared callback is (`SharedQueryFn`).
#[cfg(feature = "queryable")]
impl QueryableCallback for PicoQueryable {
    #[inline]
    fn ask(
        &self,
        query: &impl ShownQuery,
        row: QueryRow,
        queryable: wz_session_core::wire_id::EntityId,
    ) {
        // Only the library's own closure reads the id, and a build without it has none.
        #[cfg(not(feature = "admin-space"))]
        let _ = queryable;
        match self {
            Self::C(closure) => {
                if let Some(call) = closure.parts.call {
                    // SAFETY: `Self::c`'s contract: the closure's own C function with its own
                    // context, which may be called from here, now.
                    unsafe {
                        crate::query::marshal_query(
                            call,
                            closure.parts.context,
                            query,
                            row,
                            &closure.session,
                        )
                    }
                }
            }
            #[cfg(any(feature = "advanced", feature = "admin-space"))]
            _ => self.ask_library(query, row, queryable),
        }
    }
}

#[cfg(all(
    feature = "queryable",
    any(feature = "advanced", feature = "admin-space")
))]
impl PicoQueryable {
    /// Hand `query` to a callback of the library's own, which reads the query's record: none for a
    /// C program's closure, which reads its marshal.
    // Out of line: the record lies in this frame, and the frame a C program's callback runs over
    // holds none.
    #[inline(never)]
    fn ask_library(
        &self,
        query: &impl ShownQuery,
        row: QueryRow,
        queryable: wz_session_core::wire_id::EntityId,
    ) {
        #[cfg(not(feature = "admin-space"))]
        let _ = queryable;
        let query: &QueryRef<'_> = &query.shown();
        match self {
            Self::C(_) => {}
            // SAFETY: `Self::raw`'s contract: the call may be made from here, now.
            #[cfg(feature = "advanced")]
            Self::Raw(raw) => unsafe { (raw.call)(raw.context, query, row) },
            #[cfg(feature = "admin-space")]
            Self::Shared(call) => call(query, row, queryable),
        }
    }
}

// SAFETY: a queryable's callback is made only by `PicoQueryable::c` or `PicoQueryable::raw`, whose
// caller promises what the marker traits ask of it, or by `PicoQueryable::shared` of a closure
// that is `Send + Sync` itself; the session it keeps is plain words.
#[cfg(feature = "queryable")]
unsafe impl Send for PicoQueryable {}
// SAFETY: as `Send`.
#[cfg(feature = "queryable")]
unsafe impl Sync for PicoQueryable {}

/// A liveliness subscriber's callback as the engine's row holds it: a C program's closure, or, with
/// `advanced`, the late-publisher side subscription the advanced subscriber's host walks through
/// its subscriber's column (`wz_capi_port::MadeLiveliness`).
#[cfg(feature = "liveliness")]
pub(crate) enum PicoLiveliness {
    /// A C program's sample closure, handed each change as a sample of its kind.
    C(CParts),
    /// A side subscription, walked by the engine through the column of its subscriber row: no
    /// callback is called.
    #[cfg(feature = "advanced")]
    Column(wz_capi_port::EntityRow),
}

#[cfg(feature = "liveliness")]
impl PicoLiveliness {
    /// A C program's sample closure, as [`PicoSample::c`] holds one: each change marshalled into a
    /// sample of its kind.
    ///
    /// # Safety
    /// [`PicoSample::c`]'s.
    pub(crate) unsafe fn c(
        call: Option<CCall>,
        context: *mut c_void,
        drop: Option<CDrop>,
        then: Option<LetGo>,
    ) -> Self {
        Self::C(CParts {
            call,
            context,
            drop,
            then,
        })
    }
}

#[cfg(feature = "liveliness")]
impl LivelinessCallback for PicoLiveliness {
    #[inline]
    fn hand(&self, sample: LivelinessSample<'_>) {
        match self {
            Self::C(closure) => {
                if let Some(call) = closure.call {
                    // SAFETY: `Self::c`'s contract: the closure's own C function with its own
                    // context, which may be called from here, now.
                    unsafe { crate::pubsub::marshal_liveliness(call, closure.context, sample) }
                }
            }
            #[cfg(feature = "advanced")]
            Self::Column(_) => {}
        }
    }
}

#[cfg(feature = "liveliness")]
impl wz_capi_port::PortLiveliness for PicoLiveliness {
    #[cfg(feature = "advanced")]
    fn column_route(&self) -> Option<wz_capi_port::EntityRow> {
        match self {
            Self::Column(row) => Some(*row),
            Self::C(_) => None,
        }
    }
}

#[cfg(feature = "advanced")]
impl wz_capi_port::MadeLiveliness for PicoLiveliness {
    fn column(row: wz_capi_port::EntityRow) -> Self {
        Self::Column(row)
    }
}

// SAFETY: as `PicoSample`'s: a C closure is made only by `PicoLiveliness::c`, whose caller promises
// what the marker traits ask of it; a side subscription holds no pointer.
#[cfg(feature = "liveliness")]
unsafe impl Send for PicoLiveliness {}
// SAFETY: as `Send`.
#[cfg(feature = "liveliness")]
unsafe impl Sync for PicoLiveliness {}

/// A get's callback as the engine's row holds it: a C program's closure, the get's own; with
/// `get-options`, that closure told its get's end; or, with `advanced`, the advanced subscriber's
/// get of its part (`wz_capi_port::MadeReply`). The row is the whole of the get: no form keeps
/// anything in a place of the session's. Each form is matched where it lies, with no load of a
/// marshal.
#[cfg(any(feature = "query", feature = "advanced"))]
pub(crate) enum PicoReply {
    /// A C program's closure, the get's own.
    #[cfg(feature = "query")]
    C(CReply),
    /// A C program's closure told its get's end: the closure, holding its own drop again, the
    /// program's `ended`, told once as the callback is let go of and before that drop
    /// (`PicoReply`'s drop), and what the engine made of the get so far. Its fields lie in the
    /// variant, so the state's byte sits beside the tag and the row is no wider than the port's.
    #[cfg(all(feature = "query", feature = "get-options"))]
    Told {
        reply: CReply,
        ended: crate::get_end::zext_get_end_fn,
        state: wz_capi_port::ToldState,
    },
    /// A get of an owner, which the advanced subscriber's host asks for its part, and what the
    /// engine made of it so far, beside the tag as the told form's is.
    #[cfg(feature = "advanced")]
    Owned {
        owned: OwnedReply,
        state: wz_capi_port::ToldState,
    },
}

/// A C program's reply closure.
#[cfg(feature = "query")]
pub(crate) struct CReply {
    parts: CParts,
}

/// A get of an owner the engine finds its gets by: its functions, the context they are called
/// with and the tag its end hands back. Its query names the owner.
#[cfg(feature = "advanced")]
pub(crate) struct OwnedReply {
    call: unsafe fn(context: *mut c_void, reply: &ReplyRef<'_>),
    context: *mut c_void,
    tag: u64,
    end: wz_capi_port::OwnerEnd,
}

#[cfg(any(feature = "query", feature = "advanced"))]
impl PicoReply {
    /// A C program's reply closure: `call(reply, context)` through the reply marshal for each
    /// reply while `call` is given, `drop(context)` once at the get's end, and `then` after that
    /// drop. It is the get's own, so a get asked with it needs no place to hold its closure.
    ///
    /// # Safety
    /// `call` is a C reply callback erased by its first argument's pointee alone, and may be
    /// called with `context` from any thread, at once from several and from inside itself, until
    /// `drop` is called; `drop`, when given, may be called with `context` once, on any thread,
    /// after the last call has returned, and `then` after it.
    #[cfg(feature = "query")]
    pub(crate) unsafe fn c(
        call: Option<CCall>,
        context: *mut c_void,
        drop: Option<CDrop>,
        then: Option<LetGo>,
    ) -> Self {
        Self::C(CReply {
            parts: CParts {
                call,
                context,
                drop,
                then,
            },
        })
    }

    /// This C program's closure told its get's end through `door`: the door hands it `ended` and
    /// the closure's drop it took off the closure, and tells nothing itself. Any other form is
    /// handed back as it is, and the door tells its end after the call.
    #[cfg(all(feature = "query", feature = "get-options"))]
    pub(crate) fn told(self, door: &crate::get_end::DoorTold) -> Self {
        // The callback's drop tells a told end, so the closure is moved out of it by hand.
        let this = core::mem::ManuallyDrop::new(self);
        let Self::C(closure) = &*this else {
            return core::mem::ManuallyDrop::into_inner(this);
        };
        // SAFETY: `this` is never dropped, so the closure read out of it has this one owner.
        let mut reply = unsafe { core::ptr::read(closure) };
        let (ended, drop) = door.hand_end();
        debug_assert!(
            reply.parts.drop.is_none(),
            "the door took the closure's drop before the closure was adopted"
        );
        reply.parts.drop = drop;
        Self::Told {
            reply,
            ended,
            state: wz_capi_port::ToldState::new(),
        }
    }

    /// What the engine made of a get told its end so far; `None` for one told no end.
    fn told_state(&self) -> Option<&wz_capi_port::ToldState> {
        match self {
            #[cfg(feature = "query")]
            Self::C(_) => None,
            #[cfg(all(feature = "query", feature = "get-options"))]
            Self::Told { state, .. } => Some(state),
            #[cfg(feature = "advanced")]
            Self::Owned { state, .. } => Some(state),
        }
    }
}

#[cfg(any(feature = "query", feature = "advanced"))]
impl wz_session_core::callbacks::GetCallback for PicoReply {
    /// A C program's marshal is told to hide the timestamp ([`crate::get::marshal_reply`]) and
    /// copies nothing; an owner's function reads the reply itself, so it is handed one with no
    /// timestamp where it is not shown one, as a `RawSample` is.
    #[inline]
    fn hand(&self, reply: &ReplyRef<'_>, shows_timestamp: bool) {
        match self {
            #[cfg(feature = "query")]
            Self::C(closure) => {
                if let Some(call) = closure.parts.call {
                    // SAFETY: `Self::c`'s contract: the closure's own C function with its own
                    // context, which may be called from here, now.
                    unsafe {
                        crate::get::marshal_reply(
                            call,
                            closure.parts.context,
                            reply,
                            shows_timestamp,
                        )
                    }
                }
            }
            #[cfg(all(feature = "query", feature = "get-options"))]
            Self::Told { reply: told, .. } => {
                if let Some(call) = told.parts.call {
                    // SAFETY: `Self::c`'s contract, which the told form keeps.
                    unsafe {
                        crate::get::marshal_reply(call, told.parts.context, reply, shows_timestamp)
                    }
                }
            }
            // SAFETY: `MadeReply::of_owner`'s contract: the call may be made from here, now.
            #[cfg(feature = "advanced")]
            Self::Owned { owned, state } => unsafe {
                state.heard(reply);
                if shows_timestamp || reply.timestamp.is_none() {
                    (owned.call)(owned.context, reply)
                } else {
                    (owned.call)(owned.context, &reply.without_timestamp())
                }
            },
        }
    }
}

#[cfg(any(feature = "query", feature = "advanced"))]
impl wz_capi_port::PortReply for PicoReply {
    // Only an owner's get calls its functions with a place the engine keeps standing.
    #[cfg(feature = "advanced")]
    fn owned_context(&self) -> Option<*const c_void> {
        match self {
            Self::Owned { owned, .. } => Some(owned.context.cast_const()),
            #[cfg(feature = "query")]
            Self::C(_) => None,
            #[cfg(all(feature = "query", feature = "get-options"))]
            Self::Told { .. } => None,
        }
    }

    fn accept(&self) {
        if let Some(state) = self.told_state() {
            state.accept();
        }
    }

    fn refuse(&self) {
        if let Some(state) = self.told_state() {
            state.refuse();
        }
    }

    fn note_end(&self, end: GetOutcome) {
        if let Some(state) = self.told_state() {
            state.end(end);
        }
    }

    #[cfg(feature = "advanced")]
    fn tell_end(&self, left: wz_capi_port::LegsLeft<'_>) {
        match self {
            Self::Owned { owned, state } => {
                if let Some(end) = state.tell() {
                    // SAFETY: `MadeReply::of_owner`'s contract: this is its one end, with the tag it kept.
                    unsafe { (owned.end)(owned.context, owned.tag, end, left) };
                }
            }
            #[cfg(feature = "query")]
            Self::C(_) => {}
            #[cfg(all(feature = "query", feature = "get-options"))]
            Self::Told { .. } => {}
        }
    }
}

#[cfg(feature = "advanced")]
impl wz_capi_port::MadeReply for PicoReply {
    unsafe fn of_owner(
        call: unsafe fn(context: *mut c_void, reply: &ReplyRef<'_>),
        context: *mut c_void,
        tag: u64,
        end: wz_capi_port::OwnerEnd,
    ) -> Self {
        Self::Owned {
            owned: OwnedReply {
                call,
                context,
                tag,
                end,
            },
            state: wz_capi_port::ToldState::new(),
        }
    }
}

#[cfg(any(all(feature = "query", feature = "get-options"), feature = "advanced"))]
impl Drop for PicoReply {
    fn drop(&mut self) {
        match self {
            #[cfg(feature = "query")]
            Self::C(_) => {}
            #[cfg(all(feature = "query", feature = "get-options"))]
            Self::Told {
                reply,
                ended,
                state,
            } => {
                // SAFETY: the program's contract for `ended`, which its door read: called once with
                // the closure's context, here, as the callback is let go of after its last call, and
                // before the closure's drop, which its parts run as they are dropped after this.
                unsafe { ended(crate::get_end::end_code(state.told()), reply.parts.context) };
            }
            #[cfg(feature = "advanced")]
            Self::Owned { .. } => {
                wz_capi_port::PortReply::tell_end(self, wz_capi_port::LegsLeft::none());
            }
        }
    }
}

// SAFETY: a get's callback is made only by `PicoReply::c`, `PicoReply::told` of one, or
// `MadeReply::of_owner`, whose callers promise what the marker traits ask of it; `ended` is
// called as the closure's drop is, on any thread.
#[cfg(any(feature = "query", feature = "advanced"))]
unsafe impl Send for PicoReply {}
// SAFETY: as `Send`.
#[cfg(any(feature = "query", feature = "advanced"))]
unsafe impl Sync for PicoReply {}

// A build with `advanced` holds the advanced subscriber's forms beside the C closure's.
#[cfg(all(test, not(feature = "advanced")))]
mod tests {
    use super::PicoSample;

    /// A C closure's row holds no marshal: the C form is smaller than the port's sink, which
    /// keeps one beside the closure's parts. Turned red by a pico form that keeps a marshal.
    #[test]
    fn a_c_closures_row_is_smaller_than_the_ports_sink() {
        assert!(
            core::mem::size_of::<PicoSample>()
                < core::mem::size_of::<wz_capi_port::SubscriberSink>(),
            "the pico sample keeps no marshal"
        );
    }

    /// A matching listener's C closure is held with no marshal: smaller than the port's matching
    /// sink. Turned red by a pico form that keeps a marshal.
    #[test]
    fn a_c_matching_closures_row_is_smaller_than_the_ports_sink() {
        assert!(
            core::mem::size_of::<super::PicoMatching>()
                < core::mem::size_of::<wz_capi_port::MatchingSink>(),
            "the pico matching callback keeps no marshal"
        );
    }

    /// A declaration listener's C closure is held with its entity code and no marshal: smaller than
    /// the port's watch sink. Turned red by a pico form that keeps a marshal.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    #[test]
    fn a_c_watch_closures_row_is_smaller_than_the_ports_sink() {
        assert!(
            core::mem::size_of::<super::PicoWatch>()
                < core::mem::size_of::<wz_capi_port::DeclWatchSink>(),
            "the pico watch callback keeps no marshal"
        );
    }

    /// A queryable's C closure is held with its session and no marshal or session word: smaller
    /// than the port's queryable sink. Turned red by a pico form that keeps a marshal.
    #[cfg(all(feature = "queryable", not(feature = "admin-space")))]
    #[test]
    fn a_c_queryable_closures_row_is_smaller_than_the_ports_sink() {
        assert!(
            core::mem::size_of::<super::PicoQueryable>()
                < core::mem::size_of::<wz_capi_port::QueryableSink>(),
            "the pico queryable callback keeps no marshal"
        );
    }

    /// A liveliness subscriber's C closure is held as a subscriber's is, with no marshal: smaller
    /// than the port's liveliness sink. Turned red by a pico form that keeps a marshal.
    #[cfg(feature = "liveliness")]
    #[test]
    fn a_c_liveliness_closures_row_is_smaller_than_the_ports_sink() {
        assert!(
            core::mem::size_of::<super::PicoLiveliness>()
                < core::mem::size_of::<wz_capi_port::LivelinessSink>(),
            "the pico liveliness callback keeps no marshal"
        );
    }

    /// A get's C closure is held with no marshal: smaller than the port's get callback. Turned
    /// red by a pico form that keeps a marshal. A build that tells a get's end holds that end in
    /// the row instead of a place: read below.
    #[cfg(all(feature = "query", not(feature = "get-options")))]
    #[test]
    fn a_c_reply_closures_row_is_smaller_than_the_ports_callback() {
        assert!(
            core::mem::size_of::<super::PicoReply>()
                < core::mem::size_of::<wz_capi_port::ReplyCallback>(),
            "the pico get callback keeps no marshal"
        );
    }

    /// A told get's row is no wider than the port's get callback, which the session region's
    /// rows are laid out for. Turned red by a told form whose state byte is padded on its own.
    #[cfg(all(feature = "query", feature = "get-options"))]
    #[test]
    fn a_told_reply_fits_the_row_of_the_ports_callback() {
        assert!(
            core::mem::size_of::<super::PicoReply>()
                <= core::mem::size_of::<wz_capi_port::ReplyCallback>(),
            "the told end lies in the row the region lays out"
        );
    }
}
