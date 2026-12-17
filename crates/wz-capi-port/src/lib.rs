// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The port between a wz C ABI and the engine that runs its sessions.
//!
//! A C ABI describes what a C program asks of a session; an engine runs the session. Today the
//! one engine is `wz-capi-core` (one OS thread and one tokio runtime per session); the next is
//! the cooperative engine, which the application steps as zenoh-pico's single-threaded arm does
//! (`docs/capi-pico-on-coop-engine.md`). This crate is what both sides name: the vocabulary a
//! request and its answer are spelled in, independent of any engine, async runtime or thread.
//!
//! ## What lives here
//!
//! A type belongs here when an ABI and an engine both have to name it and nothing in it is a
//! particular engine's. What an ABI's handles carry ([`EntityRow`], [`MatchId`], [`FilterId`])
//! and the entity ids the wire names ([`SubId`], [`TokenId`]), the callbacks and callback factories an ABI hands an engine
//! ([`SubscriberSink`], [`MatchingSink`], [`LivelinessSink`]), the
//! form a key takes on the wire ([`WireKey`]), what a write filter counts ([`FilterPlane`]) and
//! what a filtered put did ([`FilteredPut`], [`FanoutError`]). They lived in `wz-capi-core`'s
//! face registry, which re-exports them, so the zenoh-c ABI keeps its paths. Why an engine refused
//! a declaration is a [`Refusal`], which no id stands for. The multicast groups
//! an ABI asks a session to join, and what it tells them, are [`group`]'s, read by either engine.
//!
//! The operations an engine implements are [`SessionApi`]: what a zenoh-pico client asks of a
//! session, which an ABI reaches through `Arc<dyn SessionApi>` and nothing else; and
//! [`SessionDrive`], the session as a C handle holds it (its close, and how it is driven).
//!
//! A queryable's callback is handed the row of the query it answers ([`QueryRow`]), so a query a
//! C program keeps past its callback answers by that row on its own route whatever engine carried
//! it.
//!
//! What stays with an engine is everything that names its sessions: the liveliness sample of the
//! tokio runtime, and the registry itself.
//!
//! ## Why a factory, not a callback
//!
//! An engine may hold several faces for one C session and replays every declaration onto each
//! face as it comes up, so a callback is needed once PER FACE: the ABI hands in something that
//! MINTS one, and the engine never learns what it closes over. The factory owns whatever the ABI
//! captured (its C closure), so the last factory released still runs the C `drop(context)`, which
//! is allowed to re-enter the session: an engine releases these outside its own locks.
//!
//! ## Where it builds
//!
//! `no_std` with `alloc`: an MCU image's pico ABI names the same port as the host's
//! (`docs/upstream-parity.md` step M5; the C ABI is one definition, a driver trait the host
//! runtime and the MCU slot host implement, and thin artefact crates binding the two). The lock,
//! the mutex and the condition variable the port's state is held under are the platform's
//! (`wz_platform`): the `std` feature, on by default, gives them to the process; without it the
//! lock is a critical section the image links, or in a host library built without `std` the
//! host's own lock (`os-sys`). The cancellation token waits on the platform's condition variable
//! in every build.

#![cfg_attr(not(feature = "std"), no_std)]
// Total functions in release code (docs/c-abi-architecture.md, P6): no panic is reachable from
// input. A module not yet converted is allowed by name with its row of the totality debt register
// (section 7 of that document), which scripts/lib/totality_debt_gate.py holds to these attributes.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented,
        clippy::arithmetic_side_effects
    )
)]

extern crate alloc;

#[cfg(feature = "shared-sinks")]
use alloc::boxed::Box;
use alloc::sync::Arc;
use core::mem::ManuallyDrop;
use core::ops::Deref;

use wz_session_core::decl_watch::DeclWatchId;
use wz_session_core::declare::liveliness_sample::LivelinessSample;
use wz_session_core::link_restriction::{EntityLinks, LinkRestriction};
use wz_session_core::sink::SampleRef;

// The places an ABI keeps in a session's region and the rows they ask the session's plan for.
mod abi_places;
pub mod cancellation;
pub mod decl_watch;
mod declare_request;
// A subscriber's machine held as a column of its row and walked under the engine's lock.
pub mod column;
mod deliveries;
mod drive;
mod engine;
// The faces of an engine that tells snapshots, as its watchers were last told them. Such an engine
// tells them from tasks of a host's runtime, so the record is a host's: it is made as a value
// under the host's lock, which may move, where an image's kernel lock is made where it stays
// (`wz_platform::os::mutex_in`) and an image's engine numbers its changes in its own plane.
#[cfg(all(feature = "face-record", any(feature = "std", feature = "os-sys")))]
pub mod face_record;
pub mod group;
// Memory a program lends through a door, and what hands it back.
pub mod lent;
// The calls of a host engine's queryable callbacks, found through a thread-local head.
#[cfg(feature = "std")]
pub mod answering;
// What an engine says of each link beside its row: which end opened it, whether the two ends
// have told each other their declarations.
mod link_facts;
pub mod lodge;
mod peers;
mod query;
mod refusal;
pub mod scout_ask;
// An in-memory network of groups over the program's transport, for the tests of both engines.
#[cfg(feature = "test-groups")]
pub mod test_groups;
pub use abi_places::{AbiPlaces, KindRows, NoPlaces, PlaceRow, PlacesPer, MOST_PLACE_ROWS};
pub use decl_watch::{DeclWatchMarshal, DeclWatchSink};
pub use declare_request::{
    non_wild_prefix, writer_kind, DeclareRefusal, DeclareRequest, DeclaredFiltered, EntityOrder,
    FilterOrder, FilteredRequest, HeldDeclaration, InterestRule, OrderCallback, OrderCallbacks,
    OrderKind, OwnDeclaration, OwnKeyStep, OwnPrefix,
};
pub use deliveries::DeferredLetGo;
pub use drive::{
    AttributeRefusal, BesideNext, BesideTurns, CalledFromReadTask, DriveHandle, DrivenOwner,
    DrivenRun, DrivenSession, DrivenTurn, ReadTaskStartRefused, ReadTaskStopRefused, SessionClosed,
    SessionDrive, StepRefused, TransmitHoldRefused,
};
#[cfg(feature = "entity-change")]
pub use engine::{ChangeRefusal, EntitySettings, SettingsChange};
pub use engine::{
    EngineHolder, FilterLinks, FilterWords, GetAsk, GetOf, IdentifiedLoan, KeyHolds, LoanOwner,
    RedeclareRefusal, Retraction, SessionApi, Tickers, TokenState,
};
pub use link_facts::{LinkFacts, LinkRole, SessionCounts, SessionLinkCounts};
pub use peers::{
    each_group_member, each_known_node, each_peer, KnownNode, PeerIdentity, PeerLists,
};
pub use query::{
    answer_as, CQueryCallback, CQueryMarshal, CReplyCallback, CReplyMarshal, GetOutcome, GetsOwner,
    MadeReply, PortReply, QblId, QueryRow, QueryableSink, RawQueryCallback, RawQueryFn,
    ReplyCallback, SessionWord, SharedQueryFn, ToldState, CALL_ROWS,
};
pub use refusal::Refusal;
pub use scout_ask::ScoutAsk;
// Whether a thread delivers for an engine is the session core's question; the port's engines and
// its doors name it here as they did before it moved.
pub use wz_session_core::callbacks::EngineDeliveries;
pub use wz_session_core::held_key::{HeldKey, KeyAsk, KeyNotHeld, SessionKeys};

/// The entity id a subscription is declared under on the wire, of upstream's width (`EntityId`,
/// `u32`): an engine that has handed out every one refuses the declaration
/// ([`crate::SessionApi::next_entity_id`]). What an ABI's object of the subscription keeps is its row
/// ([`EntityRow`]), the id being read off it ([`crate::SessionApi::entity_id_of`]).
pub type SubId = wz_session_core::wire_id::EntityId;

/// A C-level matching-listener id, keying what an engine holds for one C declaration. Every value
/// is a live id: a refused declaration answers a [`Refusal`], never a number.
pub type MatchId = u64;

/// A C-level WRITE FILTER id — zenoh-pico's `_z_write_filter_t`, which a publisher or querier
/// holds for its whole life. 32 bits, so an ABI's handle of the entity holds it beside the
/// entity's facts of its own in the block pico lays out for the entity on every target.
pub type FilterId = u32;

/// A subscriber's callback, as an ABI hands it to an engine. It is called through a shared borrow
/// ([`Self::call`]), from any thread and at any depth, a call from inside itself included:
/// zenoh-pico calls its subscriptions' callbacks with no lock of its session held, so a put a
/// callback makes on a key its own subscription matches calls it again from inside itself
/// (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_trigger_subscriptions_impl`), and
/// upstream zenoh's callback is an `Arc<dyn Fn(Sample) + Send + Sync>`. It is let go of once, when
/// the engine is done with it, after its last call has returned: its drop is the program's.
pub enum SubscriberSink {
    /// A closure given as plain functions over one context, with no heap: a C program's as its
    /// ABI hands it over ([`Self::c`]), or a Rust function's ([`Self::raw`]).
    Plain(PlainCallback<SampleMarshal>),
    /// A Rust program's closure, shared ([`Self::shared`]). A C library hands none, so a build
    /// without `shared-sinks` has no such form to call or drop.
    #[cfg(feature = "shared-sinks")]
    Shared(Arc<SharedSampleFn>),
    /// A side subscription of a subscriber whose callbacks share a machine: each sample is walked
    /// through the column of its route's row as its route's side ([`column::Entry::Side`]), by
    /// the route its engine's form has, and no callback is called.
    #[cfg(feature = "column-sides")]
    Column(ColumnRoute),
}

/// Where a side subscription's deliveries go ([`SubscriberSink::Column`]): the subscriber row whose
/// column walks them, and the side they are walked as.
#[cfg(feature = "column-sides")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnRoute {
    /// The subscriber row whose column walks the deliveries.
    pub row: EntityRow,
    /// What they are walked as.
    pub side: column::Side,
}

/// A Rust program's subscriber callback, as [`SubscriberSink::Shared`] shares it: upstream zenoh's
/// `Callback<Sample>` shape.
#[cfg(feature = "shared-sinks")]
pub type SharedSampleFn = dyn Fn(&SampleRef<'_>) + Send + Sync;

/// A C program's callback function as a port holds it, its first argument erased to a pointer:
/// the ABI's marshal calls it with the ABI's own loaned argument, which an `extern "C"` function
/// receives as it receives any other pointer to a sized type.
pub type CCall =
    unsafe extern "C" fn(argument: *const core::ffi::c_void, context: *mut core::ffi::c_void);

/// A C program's drop of its closure's context.
pub type CDrop = unsafe extern "C" fn(context: *mut core::ffi::c_void);

/// How a plain subscriber callback is called ([`PlainCallback`]): with the function it holds, its
/// context, the session's own sample ([`SampleRef`]), whose parts it reads as fields, and whether
/// the callback is shown its timestamp. The sample is lent as it lies to every subscriber, so a
/// marshal told to hide the timestamp leaves it out of what it hands the program; nothing copies
/// the sample to hide it.
pub type SampleMarshal = unsafe fn(
    call: CCall,
    context: *mut core::ffi::c_void,
    sample: &SampleRef<'_>,
    shows_timestamp: bool,
);

/// A subscriber callback given as a Rust function over its context ([`SubscriberSink::raw`]).
type RawSampleFn = unsafe fn(context: *mut core::ffi::c_void, sample: &SampleRef<'_>);

/// What a row lets go of after the C drop of the closure it holds has run: a function and the one
/// pointer it is called with, for a hold an ABI keeps with the closure (the count of the session a
/// background subscriber's close waits on), with no heap.
#[derive(Clone, Copy)]
pub struct LetGo {
    run: unsafe fn(at: *mut core::ffi::c_void),
    at: *mut core::ffi::c_void,
}

impl LetGo {
    /// `run(at)`, called once, after the C drop of the closure it is held with.
    ///
    /// # Safety
    /// `run` may be called with `at` once, on any thread.
    pub unsafe fn new(
        run: unsafe fn(at: *mut core::ffi::c_void),
        at: *mut core::ffi::c_void,
    ) -> Self {
        Self { run, at }
    }
}

/// The parts of a closure given as plain functions, held in an engine's row with no heap: for each
/// delivery `marshal` is called with `call` and `context` (one indirect call, and none through a
/// view), and once, after the last call, the closure is let go of: `drop` with `context`, then
/// what was held with it. A closure given no function is held with a marshal that calls none, so no
/// delivery tests whether it was given one.
pub struct PlainCallback<M> {
    marshal: M,
    /// The function `marshal` calls, as it was erased: a C program's, or a Rust function's.
    call: CCall,
    context: *mut core::ffi::c_void,
    drop: Option<CDrop>,
    then: Option<LetGo>,
}

impl<M> PlainCallback<M> {
    /// `marshal` over `call` when one is given, else `silent`, which calls nothing.
    fn new(
        marshal: M,
        silent: M,
        call: Option<CCall>,
        context: *mut core::ffi::c_void,
        drop: Option<CDrop>,
        then: Option<LetGo>,
    ) -> Self {
        let (marshal, call) = match call {
            Some(call) => (marshal, call),
            None => (silent, no_call as CCall),
        };
        Self {
            marshal,
            call,
            context,
            drop,
            then,
        }
    }

    /// Let go of the closure: its drop with its context, then what was held with it.
    ///
    /// # Safety
    /// As the constructor's that took the parts: called once, after the closure's last call.
    unsafe fn let_go(&self) {
        // SAFETY: the caller's.
        unsafe { let_go_c(self.context, self.drop, self.then) };
    }
}

// The parts let themselves go, rather than each sink that holds them, so a sink drops them with
// no test of which of its forms it is, and a sink whose one form they are needs no drop of its own.
impl<M> Drop for PlainCallback<M> {
    fn drop(&mut self) {
        // SAFETY: the constructor's contract: the parts are held by one sink, which drops them
        // once, after its last call, since a call borrows the sink and the sink is dropped only
        // once no borrow is left.
        unsafe { self.let_go() };
    }
}

/// The one letting go of a plain closure's parts, whatever it is called with: its C drop with its
/// context, then what was held with it. Apart from [`PlainCallback`]'s marshal type, so every sink
/// lets go through one body, an ABI's own callback set's among them.
///
/// # Safety
/// As the constructor's that took the parts: called once, after the closure's last call.
#[inline(never)]
pub unsafe fn let_go_c(context: *mut core::ffi::c_void, drop: Option<CDrop>, then: Option<LetGo>) {
    if let Some(drop) = drop {
        // SAFETY: the caller's: the drop's one call, after the last call of the closure.
        unsafe { drop(context) };
    }
    if let Some(then) = then {
        // SAFETY: the caller's: `LetGo::new`'s one call, after the C drop.
        unsafe { (then.run)(then.at) };
    }
}

/// The function a plain closure given none holds: never called, as its marshal calls nothing.
extern "C" fn no_call(_argument: *const core::ffi::c_void, _context: *mut core::ffi::c_void) {}

/// The marshal of a subscriber closure given no function: it calls nothing.
fn no_sample_call(
    _call: CCall,
    _context: *mut core::ffi::c_void,
    _sample: &SampleRef<'_>,
    _shows_timestamp: bool,
) {
}

/// The marshal of a subscriber callback given as a Rust function ([`SubscriberSink::raw`]).
///
/// # Safety
/// `call` is a `RawSampleFn` `SubscriberSink::raw` erased, and that constructor's contract
/// holds for this call.
unsafe fn raw_sample_call(
    call: CCall,
    context: *mut core::ffi::c_void,
    sample: &SampleRef<'_>,
    shows_timestamp: bool,
) {
    // SAFETY: the caller's: `call` was erased from this type, and is called only as it.
    let call = unsafe { core::mem::transmute::<CCall, RawSampleFn>(call) };
    shown(sample, shows_timestamp, |sample| {
        // SAFETY: the caller's: `SubscriberSink::raw`'s contract.
        unsafe { call(context, sample) }
    });
}

/// Hand `sample` to a Rust callback, which reads the sample itself: as it lies when the callback
/// sees its timestamp or it carries none, else a sample of its own with no timestamp and every
/// other part lent as it lies. A C program's marshal is told to hide it instead
/// ([`SampleMarshal`]) and copies nothing.
fn shown(sample: &SampleRef<'_>, shows_timestamp: bool, call: impl FnOnce(&SampleRef<'_>)) {
    if shows_timestamp || sample.timestamp.is_none() {
        call(sample)
    } else {
        call(&sample.without_timestamp())
    }
}

// SAFETY: a plain callback is made only by `SubscriberSink::raw` or `SubscriberSink::c`, whose
// caller promises that its function may be called with its context from any thread, at once from
// several and from inside itself, and its drops once on any thread; the shared one is
// `Send + Sync` itself.
unsafe impl Send for SubscriberSink {}
// SAFETY: as `Send`.
unsafe impl Sync for SubscriberSink {}

impl SubscriberSink {
    /// A closure given as a Rust function: `call` with `context` for each sample, and `drop` with
    /// `context` once, when the engine lets it go.
    ///
    /// # Safety
    /// `call` may be called with `context` from any thread, at once from several and from inside
    /// itself, until `drop` is called; `drop`, when given, may be called with `context` once, on
    /// any thread, after the last call has returned.
    pub unsafe fn raw(
        call: unsafe fn(context: *mut core::ffi::c_void, sample: &SampleRef<'_>),
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    ) -> Self {
        // SAFETY: two function pointers of one size; `raw_sample_call` alone calls it, as the
        // type it is erased from here.
        let call = unsafe { core::mem::transmute::<RawSampleFn, CCall>(call) };
        Self::Plain(PlainCallback::<SampleMarshal> {
            marshal: raw_sample_call,
            call,
            context,
            drop: None,
            then: drop.map(|run| LetGo { run, at: context }),
        })
    }

    /// A C program's closure as its ABI holds it: `marshal(call, context, sample)` for each
    /// sample while `call` is given, `drop(context)` once when the engine lets it go, and
    /// `then` after that drop.
    ///
    /// # Safety
    /// `marshal` may be called with `call` and `context` from any thread, at once from several
    /// and from inside itself, until `drop` is called; `drop`, when given, may be called with
    /// `context` once, on any thread, after the last call has returned, and `then` after it.
    pub unsafe fn c(
        marshal: SampleMarshal,
        call: Option<CCall>,
        context: *mut core::ffi::c_void,
        drop: Option<CDrop>,
        then: Option<LetGo>,
    ) -> Self {
        Self::Plain(PlainCallback::<SampleMarshal>::new(
            marshal,
            no_sample_call,
            call,
            context,
            drop,
            then,
        ))
    }

    /// A Rust program's closure, shared.
    #[cfg(feature = "shared-sinks")]
    pub fn shared(call: impl Fn(&SampleRef<'_>) + Send + Sync + 'static) -> Self {
        Self::Shared(Arc::new(call))
    }

    /// Hand `sample` to the callback as it is: the record already shows the timestamp the
    /// callback is to see, one that hides it carrying none ([`SampleRef::without_timestamp`]).
    pub fn call(&self, sample: &SampleRef<'_>) {
        self.call_ref(sample, true);
    }

    /// Hand the session's own `sample` to the callback as it lies, for an engine that holds its
    /// sample so, its timestamp shown only when `shows_timestamp` (`entity-timestamp-opt-in`): a
    /// plain one reads its parts with no call through a view, and leaves out a timestamp it is not
    /// to show.
    #[inline]
    pub fn call_ref(&self, sample: &SampleRef<'_>, shows_timestamp: bool) {
        match self {
            // SAFETY: the constructor's contract: the call may be made from here, now.
            Self::Plain(plain) => unsafe {
                (plain.marshal)(plain.call, plain.context, sample, shows_timestamp)
            },
            #[cfg(feature = "shared-sinks")]
            Self::Shared(call) => shown(sample, shows_timestamp, |sample| call(sample)),
            #[cfg(feature = "column-sides")]
            Self::Column(_) => {}
        }
    }

    /// A side subscription walked through the column of `row` as `side`.
    #[cfg(feature = "column-sides")]
    pub fn column(row: EntityRow, side: column::Side) -> Self {
        Self::Column(ColumnRoute { row, side })
    }

    /// The route of a side subscription, none for a callback.
    #[cfg(feature = "column-sides")]
    pub fn column_route(&self) -> Option<ColumnRoute> {
        match self {
            Self::Column(route) => Some(*route),
            _ => None,
        }
    }
}

impl wz_session_core::callbacks::SampleCallback for SubscriberSink {
    #[inline]
    fn hand(&self, sample: &SampleRef<'_>, shows_timestamp: bool) {
        self.call_ref(sample, shows_timestamp);
    }
}

/// What an engine asks of a subscriber callback past handing it a sample: the route of a side
/// subscription, which the engine walks through its subscriber's column instead of calling it.
pub trait PortSample: wz_session_core::callbacks::SampleCallback {
    /// The route of a side subscription, none for a callback: a set with no column form of its
    /// own answers none for each of its callbacks.
    #[cfg(feature = "column-sides")]
    fn column_route(&self) -> Option<ColumnRoute> {
        None
    }
}

impl PortSample for SubscriberSink {
    #[cfg(feature = "column-sides")]
    fn column_route(&self) -> Option<ColumnRoute> {
        SubscriberSink::column_route(self)
    }
}

/// The subscriber callbacks a plane over an engine makes itself, rather than take from a program:
/// a Rust function over a context, and a side subscription walked through a subscriber's column.
/// What the advanced subscriber's host asks of its engine's set, and no engine.
pub trait MadeSample: PortSample + Sized {
    /// A closure given as a Rust function, as [`SubscriberSink::raw`] makes it.
    ///
    /// # Safety
    /// [`SubscriberSink::raw`]'s.
    unsafe fn raw(
        call: unsafe fn(context: *mut core::ffi::c_void, sample: &SampleRef<'_>),
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    ) -> Self;

    /// A side subscription walked through the column of `row` as `side`.
    #[cfg(feature = "column-sides")]
    fn column(row: EntityRow, side: column::Side) -> Self;
}

impl MadeSample for SubscriberSink {
    unsafe fn raw(
        call: unsafe fn(context: *mut core::ffi::c_void, sample: &SampleRef<'_>),
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    ) -> Self {
        // SAFETY: the caller's, which is this constructor's.
        unsafe { SubscriberSink::raw(call, context, drop) }
    }

    #[cfg(feature = "column-sides")]
    fn column(row: EntityRow, side: column::Side) -> Self {
        SubscriberSink::column(row, side)
    }
}

/// What an engine asks of a liveliness subscriber's callback past handing it a change: the row of
/// a side subscription, whose changes the engine walks through that subscriber's column instead of
/// calling it.
pub trait PortLiveliness: wz_session_core::callbacks::LivelinessCallback {
    /// The subscriber row whose column walks this side subscription's changes, none for a
    /// callback: a set with no column form of its own answers none for each of its callbacks.
    #[cfg(feature = "column-sides")]
    fn column_route(&self) -> Option<EntityRow> {
        None
    }

    /// Hand `sample` to the callback as the change of a token that reached the engine through leg
    /// `leg`, a name the engine gives each face it tells the subscription through: a callback
    /// that tells its legs apart pairs a token's `Delete` with its `Put` within the leg, so two
    /// faces' tokens under one id stay two. Any other callback is handed it as [`Self::hand`]
    /// hands it.
    ///
    /// [`Self::hand`]: wz_session_core::callbacks::LivelinessCallback::hand
    fn hand_through(&self, leg: u64, sample: LivelinessSample<'_>) {
        let _ = leg;
        self.hand(sample);
    }
}

impl PortLiveliness for LivelinessSink {
    #[cfg(feature = "column-sides")]
    fn column_route(&self) -> Option<EntityRow> {
        LivelinessSink::column_route(self)
    }

    fn hand_through(&self, leg: u64, sample: LivelinessSample<'_>) {
        self.call_through(leg, sample);
    }
}

// A set whose build keeps no liveliness subscriber names no callback of the kind.
impl PortLiveliness for core::convert::Infallible {}

/// The liveliness callback a plane over an engine makes itself, rather than take from a program: a
/// side subscription walked through a subscriber's column. What the advanced subscriber's host asks
/// of its engine's set, as [`MadeSample`].
pub trait MadeLiveliness: PortLiveliness + Sized {
    /// A side subscription walked through the column of `row`.
    #[cfg(feature = "column-sides")]
    fn column(row: EntityRow) -> Self;
}

impl MadeLiveliness for LivelinessSink {
    #[cfg(feature = "column-sides")]
    fn column(row: EntityRow) -> Self {
        LivelinessSink::column(row)
    }
}

/// What an ABI states to an engine of this port: each callback what the engine asks of it, and
/// the places the ABI keeps of its own in each session's region.
pub trait EngineCallbacks:
    wz_session_core::callbacks::AbiCallbacks<
        Sample: PortSample,
        Liveliness: PortLiveliness,
        Reply: PortReply,
    > + Send
    + Sync
{
    /// The tables of the ABI's own the session's region holds, laid out after the session's own
    /// rows and reached through the session alone ([`AbiPlaces`]).
    type Places: AbiPlaces;
}

/// The port's callback set: the sinks every ABI over the port shares, the form of the tokio engine
/// and of the Rust ABIs. An ABI whose engine takes a set of its own names that set instead.
pub enum PortCallbacks {}

impl wz_session_core::callbacks::AbiCallbacks for PortCallbacks {
    type Sample = SubscriberSink;
    type Liveliness = LivelinessSink;
    type Matching = MatchingSink;
    type Queryable = QueryableSink;
    type Reply = ReplyCallback;
    type DeclWatch = DeclWatchSink;
}

// Every object of an ABI over the port's set is held where the ABI holds it, none in a session's
// region.
impl EngineCallbacks for PortCallbacks {
    type Places = NoPlaces;
}

/// An engine held as an object, over the port's callback set: what every ABI that holds its engine
/// behind a pointer names.
pub type PortEngine = dyn SessionApi<Callbacks = PortCallbacks>;

/// The entity id a liveliness token is declared under on the wire, of the width [`SubId`] has for
/// the same reason; what an ABI's object of the token keeps is its row ([`EntityRow`]).
pub type TokenId = wz_session_core::wire_id::EntityId;

/// The id of one periodic job an engine runs ([`Tickers::start_ticker`]).
pub type TickerId = u64;

/// What a periodic job does each time it is due, and whether it goes on: `false` ends it.
///
/// It runs outside the engine's locks, so it may call back into the session (publish, declare).
/// The engine holds it while the job stands and lets it go once, when the job has ended (stopped,
/// answered `false`, or its session gone) and no run of it is under way: one an engine runs where
/// its table holds it moves it out for the run and back after, and one that runs in a task of its
/// own shares it ([`Self::into_shared`]).
pub enum Tick {
    /// A job given as a plain function over one context, with no heap ([`Self::raw`]).
    Raw(RawTick),
    /// A job of an owner's about one of its parts, named by a word, with no heap
    /// ([`Self::of_owner_word`]).
    Owned(OwnedTick),
    /// A Rust program's closure, shared ([`Self::shared`]), only with `shared-sinks`, as a
    /// subscriber's: a C library over the cooperative engine hands its jobs as plain functions
    /// alone, so its table's run and drop of a job carry no shared arm.
    #[cfg(feature = "shared-sinks")]
    Shared(Arc<SharedTickFn>),
}

/// A Rust program's periodic job, as an engine that runs it in a task of its own shares it
/// ([`Tick::into_shared`]).
pub type SharedTickFn = dyn Fn() -> bool + Send + Sync;

// A job's run as the session core's holder of a periodic job asks for it.
impl wz_session_core::callbacks::PeriodicJob for Tick {
    fn call(&self) -> bool {
        Tick::call(self)
    }
}

/// The parts of a job of an owner's about one of its parts ([`Tick::Owned`]).
#[derive(Clone, Copy)]
pub struct OwnedTick {
    call: unsafe fn(owner: *mut core::ffi::c_void, word: u64) -> bool,
    owner: *mut core::ffi::c_void,
    word: u64,
}

/// The parts of a job given as a plain function ([`Tick::Raw`]).
#[derive(Clone, Copy)]
pub struct RawTick {
    call: unsafe fn(context: *mut core::ffi::c_void) -> bool,
    context: *mut core::ffi::c_void,
    drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    /// Whether the context is the job's owner ([`Tick::of_owner`]).
    owned: bool,
}

// SAFETY: a raw job is made only by `Tick::raw`, whose caller promises that its function may be
// called with its context from any thread and its drop once on any thread; the shared one is
// `Send + Sync` itself.
unsafe impl Send for Tick {}
// SAFETY: as `Send`.
unsafe impl Sync for Tick {}

impl Tick {
    /// A job given as a Rust function: `call` with `context` each time it is due, and `drop` with
    /// `context` once, when the engine lets the job go.
    ///
    /// # Safety
    /// `call` may be called with `context` from any thread, one call at a time, until `drop` is
    /// called; `drop`, when given, may be called with `context` once, on any thread, after the
    /// last call has returned.
    pub unsafe fn raw(
        call: unsafe fn(context: *mut core::ffi::c_void) -> bool,
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    ) -> Self {
        Self::Raw(RawTick {
            call,
            context,
            drop,
            owned: false,
        })
    }

    /// A job of `owner`'s: `call` with `owner` each time it is due, and nothing as it is let go
    /// of. An engine that holds a column at `owner` ([`crate::SessionApi::attach_column`])
    /// holds the column's place for the job until it lets the job go.
    ///
    /// # Safety
    /// `call` may be called with `owner` from any thread, one call at a time, while the job
    /// stands.
    pub unsafe fn of_owner(
        call: unsafe fn(owner: *mut core::ffi::c_void) -> bool,
        owner: *mut core::ffi::c_void,
    ) -> Self {
        Self::Raw(RawTick {
            call,
            context: owner,
            drop: None,
            owned: true,
        })
    }

    /// A job of `owner`'s about the part of it `word` names: `call` with `owner` and `word` each
    /// time it is due, and nothing as it is let go of. An engine that holds a column at `owner`
    /// holds the column's place for the job until it lets the job go, as for [`Self::of_owner`].
    ///
    /// # Safety
    /// As [`Self::of_owner`]'s.
    pub unsafe fn of_owner_word(
        call: unsafe fn(owner: *mut core::ffi::c_void, word: u64) -> bool,
        owner: *mut core::ffi::c_void,
        word: u64,
    ) -> Self {
        Self::Owned(OwnedTick { call, owner, word })
    }

    /// The owner a job was made for ([`Self::of_owner`], [`Self::of_owner_word`]); none for any
    /// other job.
    pub fn owner(&self) -> Option<*const core::ffi::c_void> {
        match self {
            Self::Raw(raw) if raw.owned => Some(raw.context.cast_const()),
            Self::Owned(owned) => Some(owned.owner.cast_const()),
            _ => None,
        }
    }

    /// A Rust program's closure, shared.
    #[cfg(feature = "shared-sinks")]
    pub fn shared(call: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self::Shared(Arc::new(call))
    }

    /// Run the job once: whether it goes on.
    pub fn call(&self) -> bool {
        match self {
            // SAFETY: `Self::raw`'s contract: the call may be made from here, now, and the engine
            // makes one at a time.
            Self::Raw(raw) => unsafe { (raw.call)(raw.context) },
            // SAFETY: `Self::of_owner_word`'s contract, as the raw form's.
            Self::Owned(owned) => unsafe { (owned.call)(owned.owner, owned.word) },
            #[cfg(feature = "shared-sinks")]
            Self::Shared(call) => call(),
        }
    }

    /// The job as a shared closure, for an engine that runs it in a task of its own: a raw job is
    /// let go of with the last count of the closure.
    pub fn into_shared(self) -> Arc<SharedTickFn> {
        #[cfg(feature = "shared-sinks")]
        if let Self::Shared(call) = &self {
            return Arc::clone(call);
        }
        Arc::new(move || self.call())
    }
}

impl Drop for Tick {
    fn drop(&mut self) {
        if let Self::Raw(RawTick {
            context,
            drop: Some(drop),
            ..
        }) = *self
        {
            // SAFETY: `Self::raw`'s contract: this is its one drop, after its last call.
            unsafe { drop(context) };
        }
    }
}

/// A periodic job running on an engine, ended when this is dropped.
///
/// It holds the engine, so the engine lives as long as the job can be asked to stop; a job whose
/// owner is gone does not outlive it. It names the engine by its periodic jobs alone
/// ([`Tickers`]), so a build that reaches its engine as its own type makes no table of every
/// operation of the session for it. `H` is what holds the engine: the port's object by count by
/// default, or a holder of an engine's own type, which a holder generic over its engine keeps,
/// since an engine it names only as `?Sized` cannot be turned into the object, and an engine
/// placed in its session's memory is held by no `Arc`.
pub struct Ticker<H: Deref<Target: Tickers> = Arc<dyn Tickers>> {
    /// `None` once [`Self::detach`] let the job go on without this handle.
    engine: Option<H>,
    id: TickerId,
}

impl Ticker {
    /// Start `tick` on `engine` every `period_ms` ([`Tickers::start_ticker`]), refused as the
    /// engine refuses it. The handle keeps `engine`.
    pub fn start(engine: Arc<dyn Tickers>, period_ms: u64, tick: Tick) -> Result<Self, Refusal> {
        Self::start_on(engine, period_ms, tick)
    }
}

impl<H: Deref<Target: Tickers>> Ticker<H> {
    /// [`Ticker::start`] on an engine held by `H`.
    pub fn start_on(engine: H, period_ms: u64, tick: Tick) -> Result<Self, Refusal> {
        let id = engine.start_ticker(period_ms, tick)?;
        Ok(Self {
            engine: Some(engine),
            id,
        })
    }

    /// Let the job run on without this handle: it ends when it answers `false` (a job that holds
    /// what it works on weakly does, once that is gone) or with the engine.
    pub fn detach(mut self) {
        self.engine = None;
    }
}

impl<H: Deref<Target: Tickers>> Drop for Ticker<H> {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.take() {
            engine.stop_ticker(self.id);
        }
    }
}

/// A liveliness subscriber's callback, as an ABI hands it to an engine: each token a peer declares
/// on the key is a `Put`, each it retracts a `Delete`. Called through a shared borrow, from any
/// thread and at any depth, and let go of once, after its last call, as [`SubscriberSink`] is.
pub enum LivelinessSink {
    /// A closure given as plain functions over one context, with no heap, as a subscriber's
    /// ([`SubscriberSink::Plain`]).
    Plain(ManuallyDrop<PlainCallback<LivelinessMarshal>>),
    /// A Rust program's closure, shared ([`Self::shared`]), or minted for each leg
    /// ([`Self::per_leg`]). A C library hands none, so a build without `shared-sinks` has no such
    /// form, as a subscriber's sink has none ([`SubscriberSink::Shared`]).
    #[cfg(feature = "shared-sinks")]
    Shared(ManuallyDrop<Arc<dyn SharedLiveliness>>),
    /// A side subscription of a subscriber whose callbacks share a machine: each change is walked
    /// through the column of the row as a token (`column::Entry::Token`), by the route its
    /// engine's form has, and no callback is called.
    #[cfg(feature = "column-sides")]
    Column(EntityRow),
}

/// A Rust program's liveliness callback, as [`LivelinessSink::shared`] takes it and as
/// [`LivelinessSink::per_leg`] mints one for each leg.
#[cfg(feature = "shared-sinks")]
pub type SharedLivelinessFn = dyn for<'a> Fn(LivelinessSample<'a>) + Send + Sync;

/// A Rust program's liveliness callback, as [`LivelinessSink::Shared`] shares it: called for
/// each change, and, for one made per leg, minted again for each leg an engine tells the
/// subscription through.
#[cfg(feature = "shared-sinks")]
pub trait SharedLiveliness: Send + Sync {
    /// Hand `sample` to the callback.
    fn call(&self, sample: LivelinessSample<'_>);

    /// The callback of one more leg: one for a callback made per leg ([`LivelinessSink::per_leg`]),
    /// none for one called the same way through every leg.
    fn mint_leg(&self) -> Option<Box<SharedLivelinessFn>>;

    /// Hand `sample` to the callback of the leg the engine names `leg`
    /// ([`LivelinessSink::call_through`]): the one callback where every leg is called the same way.
    fn call_through(&self, leg: u64, sample: LivelinessSample<'_>) {
        let _ = leg;
        self.call(sample);
    }
}

/// A callback called the same way through every leg ([`LivelinessSink::shared`]).
#[cfg(feature = "shared-sinks")]
struct EveryLeg<F>(F);

#[cfg(feature = "shared-sinks")]
impl<F: for<'a> Fn(LivelinessSample<'a>) + Send + Sync> SharedLiveliness for EveryLeg<F> {
    fn call(&self, sample: LivelinessSample<'_>) {
        (self.0)(sample);
    }

    fn mint_leg(&self) -> Option<Box<SharedLivelinessFn>> {
        None
    }
}

/// A callback minted for each leg ([`LivelinessSink::per_leg`]), with the leg minted when it was
/// made, through which a call made through no leg of its own is told.
#[cfg(feature = "shared-sinks")]
struct PerLeg<M> {
    mint: M,
    first: Box<SharedLivelinessFn>,
    /// The legs an engine named (`call_through`), each minted the first time it was named and
    /// kept with the subscription: an engine names a leg by a face's place, which a face that
    /// comes later takes again once every token of the one before was told gone through it.
    named: wz_platform::sync::Lock<alloc::vec::Vec<(u64, Arc<SharedLivelinessFn>)>>,
}

#[cfg(feature = "shared-sinks")]
impl<M: Fn() -> Box<SharedLivelinessFn> + Send + Sync> SharedLiveliness for PerLeg<M> {
    fn call(&self, sample: LivelinessSample<'_>) {
        (self.first)(sample);
    }

    fn mint_leg(&self) -> Option<Box<SharedLivelinessFn>> {
        Some((self.mint)())
    }

    fn call_through(&self, leg: u64, sample: LivelinessSample<'_>) {
        // Called with the lock let go of, so a callback that reaches the subscription again
        // finds it free.
        let minted = self.named.with(|named| {
            if let Some((_, minted)) = named.iter().find(|(named, _)| *named == leg) {
                return Arc::clone(minted);
            }
            let minted: Arc<SharedLivelinessFn> = Arc::from((self.mint)());
            named.push((leg, Arc::clone(&minted)));
            minted
        });
        minted(sample);
    }
}

/// Which tokens a liveliness subscription has been told of, by key: a key is alive while any
/// source holds a token on it, and the subscription hears of the key when its first source comes
/// and of its going when its last is retracted. A source is a leg an engine tells the subscription
/// through (a face, or the session itself) and the id its token has there: a token id is numbered
/// by the session that declares it, so two legs may name two tokens alike. Upstream's routing
/// tables keep a key this way between a node's faces and its session; a preset whose contract is
/// a key's keeps it here, for an engine that tells its session of each face's tokens directly
/// ([`LivelinessSink::per_key`]).
#[cfg(feature = "shared-sinks")]
pub struct KeyPresence {
    table: wz_platform::sync::Lock<PresenceTable>,
}

#[cfg(feature = "shared-sinks")]
struct PresenceTable {
    next_leg: u64,
    alive: alloc::collections::BTreeMap<
        alloc::string::String,
        alloc::collections::BTreeSet<(u64, u64)>,
    >,
}

#[cfg(feature = "shared-sinks")]
impl KeyPresence {
    /// A presence no leg has told anything yet, shared by the legs it mints.
    pub fn shared() -> Arc<Self> {
        Arc::new(Self {
            table: wz_platform::sync::Lock::new(PresenceTable {
                next_leg: 0,
                alive: alloc::collections::BTreeMap::new(),
            }),
        })
    }

    /// One more leg of the subscription, a source apart from every other leg's.
    pub fn leg(self: &Arc<Self>) -> KeyPresenceLeg {
        let leg = self.table.with(|table| {
            let leg = table.next_leg;
            // A subscription mints a leg for each face it is told through, which no process
            // lives long enough to number past a u64.
            table.next_leg = leg.wrapping_add(1);
            leg
        });
        KeyPresenceLeg {
            presence: Arc::clone(self),
            leg,
        }
    }
}

/// One leg's view of the [`KeyPresence`] its subscription shares.
#[cfg(feature = "shared-sinks")]
pub struct KeyPresenceLeg {
    presence: Arc<KeyPresence>,
    leg: u64,
}

#[cfg(feature = "shared-sinks")]
impl KeyPresenceLeg {
    /// Whether `change`, told through this leg, is told to the subscription: a `Put` that is the
    /// key's first source, a `Delete` that leaves the key with none.
    pub fn tells(&self, change: &LivelinessSample<'_>) -> bool {
        use wz_session_core::declare::liveliness_sample::LivelinessSampleKind;
        match change.kind {
            LivelinessSampleKind::Put => self.arrives(change.keyexpr, change.token_id),
            LivelinessSampleKind::Delete => self.leaves(change.keyexpr, change.token_id),
        }
    }

    /// Token `id` is alive on `key` at this leg: whether it is the first source of the key.
    fn arrives(&self, key: &str, id: u64) -> bool {
        self.presence.table.with(|table| {
            let sources = table.alive.entry(key.into()).or_default();
            let first = sources.is_empty();
            sources.insert((self.leg, id));
            first
        })
    }

    /// Token `id` is retracted on `key` at this leg: whether no source of the key is left. A
    /// retraction of a token no leg told of (one a peer names by its key) is told when nothing
    /// else keeps the key alive.
    fn leaves(&self, key: &str, id: u64) -> bool {
        self.presence.table.with(|table| {
            let Some(sources) = table.alive.get_mut(key) else {
                return true;
            };
            sources.remove(&(self.leg, id));
            if sources.is_empty() {
                table.alive.remove(key);
                true
            } else {
                false
            }
        })
    }
}

#[cfg(feature = "shared-sinks")]
impl Drop for KeyPresenceLeg {
    /// A leg that goes holds no token alive any longer.
    fn drop(&mut self) {
        let leg = self.leg;
        self.presence.table.with(|table| {
            table.alive.retain(|_, sources| {
                sources.retain(|(source, _)| *source != leg);
                !sources.is_empty()
            });
        });
    }
}

/// How a plain liveliness callback is called ([`PlainCallback`]), as a subscriber's
/// ([`SampleMarshal`]).
pub type LivelinessMarshal =
    unsafe fn(call: CCall, context: *mut core::ffi::c_void, sample: LivelinessSample<'_>);

/// A liveliness callback given as a Rust function over its context ([`LivelinessSink::raw`]).
type RawLivelinessFn = unsafe fn(context: *mut core::ffi::c_void, sample: LivelinessSample<'_>);

/// The marshal of a liveliness closure given no function: it calls nothing.
fn no_liveliness_call(
    _call: CCall,
    _context: *mut core::ffi::c_void,
    _sample: LivelinessSample<'_>,
) {
}

/// The marshal of a liveliness callback given as a Rust function ([`LivelinessSink::raw`]).
///
/// # Safety
/// `call` is a `RawLivelinessFn` `LivelinessSink::raw` erased, and that constructor's
/// contract holds for this call.
unsafe fn raw_liveliness_call(
    call: CCall,
    context: *mut core::ffi::c_void,
    sample: LivelinessSample<'_>,
) {
    // SAFETY: the caller's: `call` was erased from this type, and is called only as it.
    let call = unsafe { core::mem::transmute::<CCall, RawLivelinessFn>(call) };
    // SAFETY: the caller's: `LivelinessSink::raw`'s contract.
    unsafe { call(context, sample) }
}

// SAFETY: as `SubscriberSink`'s: a plain callback is made only by `LivelinessSink::raw` or
// `LivelinessSink::c`, whose caller promises what the marker traits ask of it.
unsafe impl Send for LivelinessSink {}
// SAFETY: as `Send`.
unsafe impl Sync for LivelinessSink {}

impl LivelinessSink {
    /// A closure given as a Rust function: `call` with `context` for each change, and `drop`
    /// with `context` once, when the engine lets it go.
    ///
    /// # Safety
    /// As [`SubscriberSink::raw`]'s.
    pub unsafe fn raw(
        call: unsafe fn(context: *mut core::ffi::c_void, sample: LivelinessSample<'_>),
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    ) -> Self {
        // SAFETY: two function pointers of one size; `raw_liveliness_call` alone calls it, as the
        // type it is erased from here.
        let call = unsafe { core::mem::transmute::<RawLivelinessFn, CCall>(call) };
        Self::Plain(ManuallyDrop::new(PlainCallback::<LivelinessMarshal> {
            marshal: raw_liveliness_call,
            call,
            context,
            drop: None,
            then: drop.map(|run| LetGo { run, at: context }),
        }))
    }

    /// A C program's closure as its ABI holds it, as a subscriber's ([`SubscriberSink::c`]).
    ///
    /// # Safety
    /// As [`SubscriberSink::c`]'s.
    pub unsafe fn c(
        marshal: LivelinessMarshal,
        call: Option<CCall>,
        context: *mut core::ffi::c_void,
        drop: Option<CDrop>,
        then: Option<LetGo>,
    ) -> Self {
        Self::Plain(ManuallyDrop::new(PlainCallback::<LivelinessMarshal>::new(
            marshal,
            no_liveliness_call,
            call,
            context,
            drop,
            then,
        )))
    }

    /// A Rust program's closure, shared.
    #[cfg(feature = "shared-sinks")]
    pub fn shared(call: impl for<'a> Fn(LivelinessSample<'a>) + Send + Sync + 'static) -> Self {
        Self::Shared(ManuallyDrop::new(Arc::new(EveryLeg(call))))
    }

    /// A Rust program's closure minted by `mint` for each leg an engine tells the subscription
    /// through: a face it holds toward a peer, or the session itself. A subscription told of one
    /// key by several legs tells them apart by their callbacks, as upstream's routing tables tell
    /// a session of a key once however many faces hold it; a leg's callback is let go of when the
    /// leg goes. One leg is minted here, which a call made through no leg of its own is told
    /// through ([`Self::call`]).
    #[cfg(feature = "shared-sinks")]
    pub fn per_leg(mint: impl Fn() -> Box<SharedLivelinessFn> + Send + Sync + 'static) -> Self {
        let first = mint();
        Self::Shared(ManuallyDrop::new(Arc::new(PerLeg {
            mint,
            first,
            named: wz_platform::sync::Lock::new(alloc::vec::Vec::new()),
        })))
    }

    /// A Rust program's closure told of a key, not of each token on it: the key's `Put` when its
    /// first token comes through any leg, and its `Delete` when the last of them is retracted
    /// ([`KeyPresence`]). The engine tells each token through the leg of the face that holds it
    /// ([`Self::call_through`]), so two faces' tokens under one id are two sources.
    #[cfg(feature = "shared-sinks")]
    pub fn per_key(call: impl for<'a> Fn(LivelinessSample<'a>) + Send + Sync + 'static) -> Self {
        let call = Arc::new(call);
        let presence = KeyPresence::shared();
        Self::per_leg(move || -> Box<SharedLivelinessFn> {
            let (call, leg) = (Arc::clone(&call), presence.leg());
            Box::new(move |change: LivelinessSample<'_>| {
                if leg.tells(&change) {
                    (*call)(change);
                }
            })
        })
    }

    /// The callback of one more leg of the subscription, for an engine that tells it through
    /// several: one for a callback minted per leg ([`Self::per_leg`]), none for one that is
    /// called the same way through every leg ([`Self::call`]).
    #[cfg(feature = "shared-sinks")]
    pub fn mint_leg(&self) -> Option<Box<SharedLivelinessFn>> {
        match self {
            Self::Plain(_) => None,
            #[cfg(feature = "column-sides")]
            Self::Column(_) => None,
            Self::Shared(shared) => shared.mint_leg(),
        }
    }

    /// Hand `sample` to the callback of the leg `leg` names, minted the first time it is named,
    /// for a callback made per leg (`Self::per_leg`): an engine that tells the subscription a
    /// token of each face through a leg of that face's keeps two faces' tokens under one id apart.
    /// Any other callback is called as [`Self::call`] calls it.
    pub fn call_through(&self, leg: u64, sample: LivelinessSample<'_>) {
        #[cfg(feature = "shared-sinks")]
        if let Self::Shared(shared) = self {
            shared.call_through(leg, sample);
            return;
        }
        let _ = leg;
        self.call(sample);
    }

    /// Hand `sample` to the callback: one minted per leg is told through the leg it was made with.
    pub fn call(&self, sample: LivelinessSample<'_>) {
        match self {
            // SAFETY: the constructor's contract: the call may be made from here, now.
            Self::Plain(plain) => unsafe { (plain.marshal)(plain.call, plain.context, sample) },
            #[cfg(feature = "shared-sinks")]
            Self::Shared(shared) => shared.call(sample),
            // As a subscriber's side row's ([`SubscriberSink::Column`]).
            #[cfg(feature = "column-sides")]
            Self::Column(_) => {}
        }
    }

    /// A side subscription walked through the column of `row`.
    #[cfg(feature = "column-sides")]
    pub fn column(row: EntityRow) -> Self {
        Self::Column(row)
    }

    /// The subscriber row whose column walks this side subscription's changes, none for a
    /// callback.
    #[cfg(feature = "column-sides")]
    pub fn column_route(&self) -> Option<EntityRow> {
        match self {
            Self::Column(row) => Some(*row),
            _ => None,
        }
    }
}

impl wz_session_core::callbacks::LivelinessCallback for LivelinessSink {
    #[inline]
    fn hand(&self, sample: LivelinessSample<'_>) {
        self.call(sample);
    }
}

impl Drop for LivelinessSink {
    // Out of line, every form's parts let go of here and nowhere else: the sink is held in the
    // rows of several tables, and the drop of each wrote the forms' drops out in line.
    #[inline(never)]
    fn drop(&mut self) {
        match self {
            // SAFETY: the parts are held in no other place and dropped here alone, once, as the
            // sink is; nothing reads them after.
            Self::Plain(plain) => unsafe { ManuallyDrop::drop(plain) },
            // SAFETY: as the plain form's.
            #[cfg(feature = "shared-sinks")]
            Self::Shared(shared) => unsafe { ManuallyDrop::drop(shared) },
            // A row of the column, which holds nothing to let go of here.
            #[cfg(feature = "column-sides")]
            Self::Column(_) => {}
        }
    }
}

/// Delivers ONE aggregated matching verdict to C.
///
/// Unlike [`SubscriberSink`] this is NOT a per-face factory, and the difference is the whole
/// design of the matching plane: a C program holds one matching listener and must be told about
/// the SESSION's verdict, not about each face's. A per-face pass-through would report the
/// opposite of the truth whenever one face matches and another does not.
///
/// Called through a shared borrow, from any thread and from inside itself, as a subscriber's
/// callback is ([`SubscriberSink`]), and let go of once, after its last call: its drop is the
/// program's.
pub enum MatchingSink {
    /// A closure given as plain functions over one context, with no heap: a C program's as its
    /// ABI hands it over ([`Self::c`]), or a Rust function's ([`Self::raw`]), as a subscriber's
    /// ([`SubscriberSink::Plain`]).
    Plain(PlainCallback<MatchingMarshal>),
    /// A Rust program's closure, shared ([`Self::shared`]), only with `shared-sinks`, as a
    /// subscriber's ([`SubscriberSink`]).
    #[cfg(feature = "shared-sinks")]
    Shared(Arc<dyn Fn(bool) + Send + Sync>),
}

/// How a plain matching callback is called ([`PlainCallback`]), as a subscriber's
/// ([`SampleMarshal`]): with the function it holds, its context and the status.
pub type MatchingMarshal = unsafe fn(call: CCall, context: *mut core::ffi::c_void, matching: bool);

/// A matching callback given as a Rust function over its context ([`MatchingSink::raw`]).
type RawMatchingFn = unsafe fn(context: *mut core::ffi::c_void, matching: bool);

/// The marshal of a matching closure given no function: it calls nothing.
fn no_matching_call(_call: CCall, _context: *mut core::ffi::c_void, _matching: bool) {}

/// The marshal of a matching callback given as a Rust function ([`MatchingSink::raw`]).
///
/// # Safety
/// `call` is a `RawMatchingFn` `MatchingSink::raw` erased, and that constructor's contract holds
/// for this call.
unsafe fn raw_matching_call(call: CCall, context: *mut core::ffi::c_void, matching: bool) {
    // SAFETY: the caller's: `call` was erased from this type, and is called only as it.
    let call = unsafe { core::mem::transmute::<CCall, RawMatchingFn>(call) };
    // SAFETY: the caller's: `MatchingSink::raw`'s contract.
    unsafe { call(context, matching) }
}

// SAFETY: as `SubscriberSink`'s: a plain callback is made only by `MatchingSink::raw` or
// `MatchingSink::c`, whose caller promises what the marker traits ask of it; the shared one is
// `Send + Sync` itself.
unsafe impl Send for MatchingSink {}
// SAFETY: as `Send`.
unsafe impl Sync for MatchingSink {}

impl MatchingSink {
    /// A closure given as a Rust function: `call` with `context` for each status, and `drop` with
    /// `context` once, when the engine lets it go.
    ///
    /// # Safety
    /// As [`SubscriberSink::raw`]'s.
    pub unsafe fn raw(
        call: unsafe fn(context: *mut core::ffi::c_void, matching: bool),
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    ) -> Self {
        // SAFETY: two function pointers of one size; `raw_matching_call` alone calls it, as the
        // type it is erased from here.
        let call = unsafe { core::mem::transmute::<RawMatchingFn, CCall>(call) };
        Self::Plain(PlainCallback::<MatchingMarshal> {
            marshal: raw_matching_call,
            call,
            context,
            drop: None,
            then: drop.map(|run| LetGo { run, at: context }),
        })
    }

    /// A C program's closure as its ABI holds it: `marshal(call, context, matching)` for each
    /// status while `call` is given, `drop(context)` once when the engine lets it go, and `then`
    /// after that drop. The engine owns the closure's life: it lets it go once its last call has
    /// returned, and an undeclaration waits for that, as a subscriber's does.
    ///
    /// # Safety
    /// As [`SubscriberSink::c`]'s.
    pub unsafe fn c(
        marshal: MatchingMarshal,
        call: Option<CCall>,
        context: *mut core::ffi::c_void,
        drop: Option<CDrop>,
        then: Option<LetGo>,
    ) -> Self {
        Self::Plain(PlainCallback::<MatchingMarshal>::new(
            marshal,
            no_matching_call,
            call,
            context,
            drop,
            then,
        ))
    }

    /// A Rust program's closure, shared.
    #[cfg(feature = "shared-sinks")]
    pub fn shared(call: impl Fn(bool) + Send + Sync + 'static) -> Self {
        Self::Shared(Arc::new(call))
    }

    /// Hand `matching` to the callback.
    pub fn call(&self, matching: bool) {
        match self {
            // SAFETY: the constructor's contract: the call may be made from here, now.
            Self::Plain(plain) => unsafe { (plain.marshal)(plain.call, plain.context, matching) },
            #[cfg(feature = "shared-sinks")]
            Self::Shared(call) => call(matching),
        }
    }
}

impl wz_session_core::callbacks::MatchingCallback for MatchingSink {
    #[inline]
    fn tell(&self, matching: bool) {
        self.call(matching);
    }
}

/// Which declarations a write filter counts: pico's `_Z_WRITE_FILTER_SUBSCRIBER` for a
/// publisher, `_Z_WRITE_FILTER_QUERYABLE` for a querier (`vendor/zenoh-pico/src/net/filtering.c`
/// @ `ctx->target_type = expects_queryable ? _Z_WRITE_FILTER_QUERYABLE : _Z_WRITE_FILTER_SUBSCRIBER;`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterPlane {
    /// A publisher: does any peer subscribe to the key.
    Subscribers,
    /// A querier: does any peer answer on the key. `complete_required` is a target of
    /// `ALL_COMPLETE`, which counts only queryables declared complete.
    Queryables {
        /// See the variant.
        complete_required: bool,
    },
}

impl FilterPlane {
    /// Whether `self` and `other` count the same kind of declaration — subscribers, or
    /// queryables — whatever more either asks of a queryable. An Interest is held per kind and
    /// key, and a declaration of one kind reaches every filter and listener of that kind.
    pub fn same_kind(self, other: FilterPlane) -> bool {
        matches!(
            (self, other),
            (FilterPlane::Subscribers, FilterPlane::Subscribers)
                | (
                    FilterPlane::Queryables { .. },
                    FilterPlane::Queryables { .. }
                )
        )
    }
}

/// Why a fan-out publish could not be delivered to ANY face.
///
/// Named `FanoutError`, not `PublishError`: `wz_session_core::publish_options::PublishError` is
/// the per-session refusal, and two types with one name in one file is the shape a later reader
/// resolves wrongly.
///
/// R311y498 — a real type rather than `Result<_, ()>`, and not merely to satisfy
/// `clippy::result_unit_err`: a public function whose error carries no information leaves every
/// ABI mapping "something went wrong" onto its own generic code with no way to do better. The
/// variant is face-INDEPENDENT by construction — a per-face failure is skipped rather than
/// surfaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FanoutError {
    /// The payload or keyexpr exceeded the bounded codec's capacity, so no face could have
    /// carried it.
    ExceedsCapacity,
    /// The publish stated something the engine does not honour ([`StatementNotHonoured`] names
    /// which): nothing was sent, to a link or to a subscriber of the session.
    NotHonoured(StatementNotHonoured),
    /// The publish may be dropped, another sender held the conduit (or the session) it would
    /// have been sent on, and the session's queue profile drops it at once and reports it
    /// (`HeldDrop::DropAtOnce`, the pico profile): a congestion drop its caller is told of, as
    /// zenoh-pico's put fails. Nothing was sent on that face. Under zenoh's profile a congestion
    /// drop is the publish's success, and this is never answered.
    HeldConduit,
    /// The publish may not be dropped, a face's link took nothing of it within its deadline
    /// (`wait_before_close`, or the `tx-no-progress-deadline` window), and the session's
    /// `tx-expiry-keeps-session` policy kept the session: the publish was dropped on that face
    /// and its caller is told, as the policy states. The face is up, so this is not the skip of
    /// a face that is down: a publish answered as sent there would never reach its peer. Under
    /// upstream's behaviour the expiry closes the session and this is never answered. A publish
    /// addressed to a set of nodes whose wait for every face's room is spent is answered so under
    /// either: it was sent to no face, and the session is kept.
    Expired,
    /// The publish may not be dropped, a face's link had no room for it, and its sender may not
    /// wait for room: the session's reader, a callback's put on it among them, as the room its
    /// links lack is made by the reads of peers that may be waiting for this reader's own. The
    /// publish was not sent on that face and its caller is told; the session is kept, and no
    /// expiry is judged for a wait that was never made.
    NoRoom,
    /// The publish stated an admission retry, and on a link it is a chain of fragments longer
    /// than that link's queue holds. A send that may not wait never begins such a chain, so the
    /// retry could only reach that link by waiting for room, which is the wait the retry was
    /// stated to replace: the link is refused the publish by this name. Nothing was sent on that
    /// face, and the retry ends with the pass; a face offered the publish earlier in the pass may
    /// have taken it.
    RetriedChain,
    /// The publish stated an admission retry, and no link had room for it on any of its passes: it
    /// left on no link, no group and no subscriber of the session took it, and the session is
    /// kept. One that any of them took is answered as sent, whatever the others did.
    #[cfg(feature = "admission-retry")]
    RetrySpent,
    /// The engine was built without the Push, so it writes no publish at all: the answer an
    /// engine gives that leaves the publishes of [`crate::SessionApi`] to their provided
    /// answers, in a build where another crate asked the port for them. Nothing was sent, to a
    /// link or to a subscriber of the session.
    NoPush,
    /// A group the publish was for lost its link: its socket refused a send for good (the send
    /// of this publish or one before it), or its session ended on such a loss and the group is
    /// not joined again. Nothing of the publish left on that group, and nothing will until it
    /// is joined again, so a caller told it sent is told what is not so. Where another face or
    /// group took the publish it is answered as sent, as a held conduit's drop is.
    LinkLost,
}

impl From<StatementNotHonoured> for FanoutError {
    fn from(statement: StatementNotHonoured) -> Self {
        Self::NotHonoured(statement)
    }
}

impl From<LinksNotHonoured> for FanoutError {
    fn from(refusal: LinksNotHonoured) -> Self {
        Self::NotHonoured(refusal.into())
    }
}

/// A statement of a publish or a query that an engine cannot honour, by name: each is a policy of
/// the session model, off by default, that only some engines carry out. Taking the call as if
/// nothing were stated would make it something the caller did not ask for (a limited entity
/// unrestricted, a retry that never retries, a partial delivery of an all-or-none publish, a query
/// addressed to one node asked of every node), so the engine refuses it and sends or asks
/// nothing. A statement equal to the default (no set of links, no retry, not all-or-none, no
/// target) is no statement and is never refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementNotHonoured {
    /// A set of links (policy `entity-link-restriction`).
    Links,
    /// A retry for a publish that found no room (policy `publisher-admission-retry`).
    AdmissionRetry,
    /// The all-or-none form of a publish (policy `multi-route-atomic-tx`).
    AtomicTx,
    /// The one node a query (policy `targeted-query`), a publish or a publisher (policy
    /// `targeted-publication`) is addressed to.
    TargetPeer,
    /// The set of nodes a publish is addressed to, all of them or none (policy
    /// `targeted-publication`).
    #[cfg(feature = "publish-targets")]
    TargetNodes,
    /// A publish addressed to a set of nodes, one of which no link it may use reached when it was
    /// decided, or the session itself where the publish's destination or the session's policy
    /// leaves its own subscribers out: sent to none of them, links and own subscribers alike,
    /// rather than to some. Or one addressed to a list sent to the nodes of it that are reached
    /// (`TargetNodes::reached`), none of which was. Not a statement the engine lacks but the one
    /// call it could not carry out now.
    #[cfg(feature = "publish-targets")]
    NodesUnreached,
    /// A report of what became of each send of a query or a publish, link by link: an engine that
    /// cannot tell one link's send from another's would leave it empty, which reads as a call that
    /// reached no link.
    LinkReport,
    /// A publisher gated on each link by its history (`link-history-gate`): an engine that
    /// gates none would send a new link its live puts before the history that link owes.
    #[cfg(feature = "link-history-gate")]
    LinkHistory,
}

impl StatementNotHonoured {
    /// The answer of an engine that honours none of a publish's statements: the first one
    /// `opts` makes is refused, and a publish that states none passes. Where the session core is
    /// built without the statements (`publish-statements`), no publish states one and every one
    /// passes, with nothing read.
    pub fn of_publish(opts: &wz_session_core::publish_options::PublishOptions) -> Result<(), Self> {
        use wz_session_core::publish_options::PublishStatement;
        match opts.statement() {
            None if opts.states_link_report() => Err(Self::LinkReport),
            None => Ok(()),
            Some(PublishStatement::Links) => Err(Self::Links),
            Some(PublishStatement::AdmissionRetry) => Err(Self::AdmissionRetry),
            Some(PublishStatement::AtomicTx) => Err(Self::AtomicTx),
            Some(PublishStatement::TargetPeer) => Err(Self::TargetPeer),
            #[cfg(feature = "publish-targets")]
            Some(PublishStatement::TargetNodes) => Err(Self::TargetNodes),
        }
    }

    /// The answer of an engine that sends a publish addressed to one node on that node's link
    /// alone and tells its caller nothing of a link apart: a fallback to the node's groups where
    /// no link reaches it is refused as the address it widens ([`Self::TargetPeer`]), as a query's
    /// is where no group is joined, and a report of the sends by its own name; a publish that
    /// states neither passes. A build of the session core without those statements holds neither,
    /// and every publish passes.
    pub fn of_fallback_or_report(
        opts: &wz_session_core::publish_options::PublishOptions,
    ) -> Result<(), Self> {
        if opts.node_fallback() != wz_session_core::peer_target::NodeFallback::Nothing {
            Err(Self::TargetPeer)
        } else if opts.states_link_report() {
            Err(Self::LinkReport)
        } else {
            Ok(())
        }
    }

    /// The answer of an engine that does not address a publish to a set of nodes: a set `opts`
    /// names is refused, and a publish that names none passes. A build without
    /// `publish-targets` holds no set (the session core's feature of that name is turned on
    /// through this one), so every publish passes, with nothing read.
    #[inline(always)]
    pub fn of_nodes(opts: &wz_session_core::publish_options::PublishOptions) -> Result<(), Self> {
        #[cfg(feature = "publish-targets")]
        if opts.target_nodes().is_some() {
            return Err(Self::TargetNodes);
        }
        #[cfg(not(feature = "publish-targets"))]
        let _ = opts;
        Ok(())
    }

    /// The answer of an engine that honours none of a query's statements: the first one `query`
    /// makes is refused, and a query that states none passes.
    pub fn of_query(query: &wz_session_core::query_parts::QueryAsk<'_>) -> Result<(), Self> {
        if query.links.is_restricted() {
            Err(Self::Links)
        } else if query.target_peer.is_some() {
            Err(Self::TargetPeer)
        } else if query.states_link_report() {
            Err(Self::LinkReport)
        } else {
            Ok(())
        }
    }
}

impl From<LinksNotHonoured> for StatementNotHonoured {
    fn from(_: LinksNotHonoured) -> Self {
        Self::Links
    }
}

impl core::fmt::Display for StatementNotHonoured {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Links => {
                "this engine does not limit a call to some of its links \
                 (policy entity-link-restriction)"
            }
            Self::AdmissionRetry => {
                "this engine does not retry a publish that found no room \
                 (policy publisher-admission-retry)"
            }
            Self::AtomicTx => {
                "this engine does not deliver a publish to all of its links or none \
                 (policy multi-route-atomic-tx)"
            }
            Self::TargetPeer => {
                "this engine does not address a query, a publish or a publisher to one node \
                 (policy targeted-query or targeted-publication)"
            }
            #[cfg(feature = "publish-targets")]
            Self::TargetNodes => {
                "this engine does not address a publish to a set of nodes \
                 (policy targeted-publication)"
            }
            #[cfg(feature = "publish-targets")]
            Self::NodesUnreached => {
                "a node the publish is addressed to is reached by none of its links, \
                 so it was sent to none"
            }
            Self::LinkReport => {
                "this engine does not report a query's or a publish's sends link by link"
            }
            #[cfg(feature = "link-history-gate")]
            Self::LinkHistory => {
                "this engine does not gate a publisher on each link by its history"
            }
        })
    }
}

impl core::error::Error for StatementNotHonoured {}

/// An engine's refusal of a set of links it cannot honour (policy `entity-link-restriction`).
///
/// An engine that does not number its links (one data plane, or one link per session) cannot
/// limit an entity or a call to some of them. Taking the call on every link would make a limited
/// entity unrestricted without saying so, so the engine refuses it by this name and declares,
/// sends and asks nothing. No set ([`LinkRestriction::Any`]) is never refused: it is the call
/// every engine makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinksNotHonoured;

impl LinksNotHonoured {
    /// The answer of an engine that limits nothing to some links: no set passes, and a set is
    /// refused.
    pub const fn unless_unrestricted(links: LinkRestriction) -> Result<(), Self> {
        if links.is_restricted() {
            Err(Self)
        } else {
            Ok(())
        }
    }

    /// The answer of an engine that reads no rule of a set (`entity-link-rules`): a statement of
    /// none passes, and one of a rule is refused, whatever its set.
    pub const fn unless_unruled(links: EntityLinks) -> Result<(), Self> {
        if links.states_rule() {
            Err(Self)
        } else {
            Ok(())
        }
    }

    /// The statement `links` makes, as this build carries it to an engine
    /// ([`EntityLinks::stated`]): refused where the session core's rows keep no set, as every
    /// engine of such a build refuses one, before an engine is called.
    pub const fn carried(links: LinkRestriction) -> Result<EntityLinks, Self> {
        match EntityLinks::stated(links) {
            Some(stated) => Ok(stated),
            None => Err(Self),
        }
    }
}

impl core::fmt::Display for LinksNotHonoured {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(
            "this engine does not limit an entity or a call to some of its links \
             (policy entity-link-restriction)",
        )
    }
}

impl core::error::Error for LinksNotHonoured {}

/// What a `zp_batch_*` call asks of every batch window of a session
/// ([`crate::SessionApi::batch_all`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchStep {
    /// Open a window (zenoh-pico `zp_batch_start`).
    Start,
    /// Write what the open windows hold and keep them open (zenoh-pico `zp_batch_flush`).
    Flush,
    /// Close the windows, writing what they hold (zenoh-pico `zp_batch_stop`).
    Stop,
}

/// What a write of a declared entity brings of its own ([`crate::SessionApi::publish_filtered`]).
#[derive(Clone, Copy)]
pub enum FilteredWrite<'a> {
    /// Options of its own: the write goes the general way, sent and judged by them.
    Options(&'a wz_session_core::publish_options::PublishOptions<'a>),
    /// Nothing of its own: the write goes the plain way its filter's row keeps
    /// ([`crate::SessionApi::keep_write_filter_plain`]), and rides as [`BareWrite`] says.
    Bare(BareWrite),
}

/// How a declared entity's write that brings nothing of its own rides on a full link: the
/// reliability and the congestion control the entity was declared with, which its caller keeps
/// with the entity and reads with no lock. They are what an engine judges, before it takes
/// anything, whether the write may be dropped, so a write that may be dropped is never held behind
/// a send that waits for room, as zenoh-pico's write is handed its publisher's congestion control
/// and tries its transmit lock by it (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`). The way
/// the filter's row keeps is the one these were stated from, at the entity's declare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BareWrite {
    /// Whether the write rides the reliable channel.
    pub reliable: bool,
    /// What the write does on a link with no room.
    pub congestion: wz_session_core::qos::CongestionControl,
}

impl BareWrite {
    /// How a write sent from `params` rides: a way with no QoS of its own rides with the default
    /// QoS, as its send reads it.
    pub fn of_plain(params: &wz_session_core::publish_options::PlainPutParams) -> Self {
        Self {
            reliable: params.reliable,
            congestion: params
                .qos
                .unwrap_or(wz_session_core::sample::QosLevel::DEFAULT)
                .congestion(),
        }
    }
}

/// What a put through a write filter did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilteredPut {
    /// The write filter said nothing matches: nothing was sent, and the put is answered as a
    /// success, as pico's is.
    Suppressed,
    /// The put was sent, with the answer a plain declared put gives.
    Sent(Result<usize, FanoutError>),
    /// The put is not plain on this node (a local subscriber wants it, or a face stamps what it
    /// sends): nothing was sent, and the caller takes the general publish.
    NotPlain,
}

/// How a C declaration's key goes on the WIRE, as distinct from the literal it matches on
/// locally.
///
/// The two differ whenever a declaring ABI names a key through one of its own keyexpr
/// declarations: the entity still matches the resolved literal, but the peer is told
/// `(mapping_id, suffix)`. `mapping_id == 0` is the literal itself, which is what zenoh-c's
/// session sends and the default here; the pico ABI announces through the declarations
/// zenoh-pico makes for its entities (`_z_declared_keyexpr_declare` and its non-wild-prefix
/// twin, `vendor/zenoh-pico/src/session/keyexpr.c`).
///
/// An engine records it with each declaration, because a face that joins later replays the
/// declaration and must announce it the same way. The id stays valid there: keyexpr
/// declarations are session-global and an engine replays them onto a new face FIRST.
///
/// ## What keeps the id declared
///
/// An entry that names `mapping_id` on the wire needs that declaration to outlive it. The engine
/// that records the entry holds the declaration in its own count of the declaration's holders,
/// under its lock, from the record to the entry's removal, as it holds the one the entry's
/// retraction names: the key carries no hold of its own, so a declaration has one count, the
/// engine's, as zenoh-pico's resource has one `_refcount`. For a BACKGROUND entity, which has no
/// handle and lives as long as the session, the entry is the only holder, which is exactly the
/// lifetime zenoh-pico gives the declaration, stored with the subscription in the session's
/// table.
///
/// An ABI whose declarations are retracted by an object of its own rather than by that count has
/// the key keep the object alive (`WireKey::keeping`, in a build with `key-anchors`), and the
/// entry holding the key holds it. Entries are always released OUTSIDE an engine's locks, so what
/// they keep may re-enter the session as it drops (a keyexpr retraction does).
#[derive(Default)]
pub struct WireKey {
    /// The keyexpr declaration the wire names, `0` for none.
    pub mapping_id: wz_session_core::wire_id::ExprId,
    /// What follows the declared prefix ([`Self::names_in`]).
    suffix: KeyPart<Suffix>,
    #[cfg(feature = "key-anchors")]
    keeps: ManuallyDrop<Keeps>,
    /// The declaration of the key of the entity this key announces, when the declaring ABI made
    /// one besides the one the wire names, id `0` for none: the record of the entity holds it too
    /// ([`Self::with_own`], [`Self::handing_own`]). Named with the row its holder holds it at, so
    /// an engine reads it there rather than search the declarations for the id.
    own: wz_session_core::session_tables::KeyexprRef,
    /// Whether the caller hands the record the hold it took of `own` ([`Self::handing_own`]).
    own_handed: bool,
    /// The row of the session's tables the declaration `mapping_id` was found at, by the holder
    /// that made the key ([`Self::at_row`]): an engine reads the declaration there while the row
    /// still holds the id, and searches for the id otherwise.
    row: Option<wz_session_core::session_tables::KeyexprHandle>,
}

/// The rest of a key past its declared prefix: none, a copy of its own (`WireKey::aliased`, with
/// `owned-key-rests`), text that lies in what the key keeps (`WireKey::aliased_in`, with
/// `key-anchors`), or the end of the key the wire key is handed with
/// ([`WireKey::aliased_tail`]), which every engine call takes beside it. Without the two
/// capabilities a rest is a length, and a key has nothing to let go of.
#[derive(Default)]
enum Suffix {
    #[default]
    None,
    #[cfg(feature = "owned-key-rests")]
    Owned(alloc::string::String),
    #[cfg(feature = "key-anchors")]
    Lent {
        at: core::ptr::NonNull<u8>,
        len: usize,
    },
    /// The last bytes of the key, by count.
    Tail(usize),
}

impl Suffix {
    /// The text the key has of its own or is lent; `None` for none and for a tail, which is read
    /// against the key.
    fn held(&self) -> Option<&str> {
        match self {
            Self::None | Self::Tail(_) => None,
            #[cfg(feature = "owned-key-rests")]
            Self::Owned(rest) => Some(rest),
            // SAFETY: lent text lies, unchanged, in what the key keeps (`WireKey::aliased_in`),
            // and was a `str` there.
            #[cfg(feature = "key-anchors")]
            Self::Lent { at, len } => Some(unsafe {
                core::str::from_utf8_unchecked(core::slice::from_raw_parts(at.as_ptr(), *len))
            }),
        }
    }
}

impl core::fmt::Debug for Suffix {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Tail(len) => f.debug_tuple("Tail").field(len).finish(),
            _ => core::fmt::Debug::fmt(&self.held(), f),
        }
    }
}

// SAFETY: lent text is read only, through shared borrows, and lies in what the key keeps, which
// is `Send + Sync`.
#[cfg(feature = "key-anchors")]
unsafe impl Send for Suffix {}
// SAFETY: as `Send`.
#[cfg(feature = "key-anchors")]
unsafe impl Sync for Suffix {}

/// What a key keeps alive for as long as a declaration made on it stays recorded.
#[cfg(feature = "key-anchors")]
#[derive(Default)]
enum Keeps {
    /// Nothing.
    #[default]
    Nothing,
    /// An object of the ABI's that retracts the declaration when the last holder lets it go, in a
    /// box of its own or lodged in a place of the ABI's.
    Anchor { _held: lodge::Kept },
}

impl core::fmt::Debug for WireKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut key = f.debug_struct("WireKey");
        key.field("mapping_id", &self.mapping_id)
            .field("suffix", self.rest());
        #[cfg(feature = "key-anchors")]
        key.field("keeps", &!matches!(*self.keeps, Keeps::Nothing));
        key.field("own", &self.own)
            .field("own_handed", &self.own_handed)
            .field("row", &self.row)
            .finish()
    }
}

/// Why a session took no more hold of a declaration ([`KeyHolds::retain_keyexpr`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldRefused {
    /// The declaration's count holds as many holders as it can.
    Full,
    /// The declaration is no longer held (its row went) or the session is closed: there is
    /// nothing to hold.
    Gone,
}

/// One hold on a keyexpr declaration of a session, counted by the engine's own count of the
/// declaration's holders ([`KeyHolds::retain_keyexpr`], [`KeyHolds::release_keyexpr`]).
///
/// It is the declaration's id, and the row of the session's tables the hold was taken in, by
/// which it is given back: a declaration retracted whatever held it leaves its id to a later one
/// once the ids wrap, and the row, whose generation moved on, names no declaration but its own.
/// It names no session and lets nothing go when it is dropped, so the object of the ABI's that
/// keeps it names its session beside it and gives it back to that session ([`Self::release`]); it
/// is neither copied nor cloned, so each hold is given back once, and one dropped unused is warned
/// of where it is made. What a session records holds its declarations in the same count itself,
/// and takes no `KeyHold` ([`WireKey`]).
///
/// An engine whose tables keep the row in place names its address too ([`Self::placed_at`]): a
/// copy then takes its hold, and a holder that is not the last gives its own back, at the row
/// itself, with no lock of the session.
#[must_use = "a hold is given back to its session (`KeyHold::release`), or its declaration stays"]
#[derive(Debug, PartialEq, Eq)]
pub struct KeyHold {
    mapping_id: wz_session_core::wire_id::ExprId,
    /// The row the hold was taken in; `None` for a copy its session took no hold for.
    row: Option<wz_session_core::session_tables::KeyexprHandle>,
    /// The address of the row's count of holders
    /// ([`KeyexprCount`](wz_session_core::session_tables::KeyexprCount)), `0` where the engine
    /// named none or the hold holds nothing.
    head: usize,
}

impl KeyHold {
    /// The hold on `mapping_id` an engine took in `row` of its tables
    /// ([`crate::SessionApi::acquire_keyexpr`]), kept by this from here on.
    pub fn taken(
        mapping_id: wz_session_core::wire_id::ExprId,
        row: wz_session_core::session_tables::KeyexprHandle,
    ) -> Self {
        Self {
            mapping_id,
            row: Some(row),
            head: 0,
        }
    }

    /// This hold, naming `head`, the head of the row it was taken in, as where its row lies: a
    /// copy takes its hold and a holder that is not the last gives its own back there, with no
    /// lock of the session.
    ///
    /// # Safety
    /// `head` is the count of the head of the row this hold was taken in
    /// ([`KeyexprHead::count`](wz_session_core::session_tables::KeyexprHead::count)), and stays
    /// at its address while the row stands and the session's tables do: the engine's table keeps its rows in place (a
    /// region, what it was lent, or the growable policy's chunks,
    /// [`Chunked`](wz_session_core::slot_map::Chunked)).
    pub unsafe fn placed_at(
        mut self,
        head: &wz_session_core::session_tables::KeyexprCount,
    ) -> Self {
        if self.row.is_some() {
            self.head = head as *const wz_session_core::session_tables::KeyexprCount as usize;
        }
        self
    }

    /// The address of the row's count ([`Self::placed_at`]), `0` for none: what a lent key names
    /// its declaration by.
    pub fn row_address(&self) -> usize {
        self.head
    }

    /// The row's count, reached with no lock of the session ([`Self::placed_at`]); `None` when
    /// the engine named none.
    ///
    /// # Safety
    /// The session this hold was taken of stands (the caller holds it), so its tables, and the
    /// row this hold counts, are where they were.
    pub unsafe fn head<'a>(&self) -> Option<&'a wz_session_core::session_tables::KeyexprCount> {
        if self.head == 0 {
            return None;
        }
        // SAFETY: a non-zero address is the head `placed_at` was given, which stays where it is
        // while the row stands, and the row stands while this hold counts it in tables the caller
        // keeps standing.
        Some(unsafe { &*(self.head as *const wz_session_core::session_tables::KeyexprCount) })
    }

    /// The declaration held.
    pub fn mapping_id(&self) -> wz_session_core::wire_id::ExprId {
        self.mapping_id
    }

    /// The hold as an object of an ABI keeps it in words of its own: the row it was taken in and
    /// the address of the row's count ([`Self::row_address`]), still a hold, which nothing gives
    /// back while it is apart; [`Self::from_parts`] makes it a hold again. The id is not kept: it
    /// is read again at the row's address.
    pub fn into_parts(
        self,
    ) -> (
        Option<wz_session_core::session_tables::KeyexprHandle>,
        usize,
    ) {
        let Self {
            mapping_id: _,
            row,
            head,
        } = self;
        (row, head)
    }

    /// The hold [`Self::into_parts`] kept apart, a hold again: its id read at the row's count
    /// ([`KeyexprFacts`](wz_session_core::session_tables::KeyexprFacts)), `0` for a hold that
    /// names no count, which holds nothing.
    ///
    /// # Safety
    /// `row` and `head` are what `into_parts` gave for a hold that has not been made one again
    /// since, of a session that stands for the call, so a count it names lies where it was.
    pub unsafe fn from_parts(
        row: Option<wz_session_core::session_tables::KeyexprHandle>,
        head: usize,
    ) -> Self {
        let mut hold = Self {
            mapping_id: 0,
            row,
            head,
        };
        // SAFETY: the caller's: a count named is a row's, standing for the call.
        if let Some(count) = unsafe { hold.head() } {
            // SAFETY: every count lies first in its row's facts.
            hold.mapping_id = unsafe { count.facts() }.id();
        }
        hold
    }

    /// The row the hold was taken in, `None` when it holds nothing.
    pub fn row(&self) -> Option<wz_session_core::session_tables::KeyexprHandle> {
        self.row
    }

    /// One more hold on the same declaration, taken of `session`, the session this one is on.
    /// `None`, taking nothing, when the declaration's count holds as many holders as it can
    /// ([`HoldRefused::Full`]): a copy that held nothing would name a declaration the last
    /// counted holder's going retracts. A copy of a declaration no longer held, or of one on a
    /// closed session ([`HoldRefused::Gone`]), holds nothing, so that giving it back lets go of
    /// no hold another holder took.
    ///
    /// Taken at the row when the hold names where it lies ([`Self::placed_at`]), with no lock of
    /// the session; `session` stands for the call, which is what keeps the row where it is.
    pub fn share<H: KeyHolds + ?Sized>(&self, session: &H) -> Option<Self> {
        let taken = self.row.map(|row| {
            // SAFETY: `session` is the session this hold was taken of, standing for the call.
            match unsafe { self.head() } {
                Some(head) => {
                    let taken = Self::retained_at(head, row);
                    if taken.is_ok() {
                        session.counted_at_row(1);
                    }
                    (row, taken)
                }
                None => (row, session.retain_keyexpr(row)),
            }
        });
        let row = match taken {
            Some((row, Ok(()))) => Some(row),
            Some((_, Err(HoldRefused::Full))) => return None,
            Some((_, Err(HoldRefused::Gone))) | None => None,
        };
        Some(Self {
            mapping_id: self.mapping_id,
            row,
            head: if row.is_some() { self.head } else { 0 },
        })
    }

    /// One more hold of the declaration in `row` taken at the row `head` heads, as the engine's
    /// count answers it.
    fn retained_at(
        head: &wz_session_core::session_tables::KeyexprCount,
        row: wz_session_core::session_tables::KeyexprHandle,
    ) -> Result<(), HoldRefused> {
        head.retain(row).map_err(Self::refused_at_row)
    }

    /// What a refusal at the row's address is to the holder.
    fn refused_at_row(refused: wz_session_core::session_tables::RowHoldRefused) -> HoldRefused {
        match refused {
            wz_session_core::session_tables::RowHoldRefused::Full => HoldRefused::Full,
            wz_session_core::session_tables::RowHoldRefused::Released => HoldRefused::Gone,
        }
    }

    /// A copy of a hold whose session is gone, which holds nothing.
    pub fn unheld(&self) -> Self {
        Self {
            mapping_id: self.mapping_id,
            row: None,
            head: 0,
        }
    }

    /// Give the hold back to `session`, the session it was taken of; the last one retracts the
    /// declaration. A hold that names where its row lies and is not the last is given back there,
    /// with no lock of the session; the last goes back to the session, whose table removes the row.
    pub fn release<H: KeyHolds + ?Sized>(self, session: &H) {
        let Some(row) = self.row else {
            return;
        };
        // SAFETY: `session` is the session this hold was taken of, standing for the call.
        if unsafe { self.head() }.is_some_and(|head| head.release_shared(row)) {
            session.counted_at_row(-1);
            return;
        }
        session.release_keyexpr(row);
    }

    /// Let go of a hold whose session is gone: the count it was one of went with the session, so
    /// there is nothing to give it back to.
    pub fn outlived_its_session(self) {
        let Self {
            mapping_id: _,
            row: _,
            head: _,
        } = self;
    }

    /// Let go of a hold `session`'s record of an entity took over: the key the entity was declared
    /// with handed it ([`WireKey::handing_own`]) and the declaration answered `Ok`, so the record
    /// gives it back with its row, and this holder gives it back to no one. A session that tallies
    /// the holds it handed out is told this one left its holders
    /// ([`KeyHolds::counted_at_row`]).
    pub fn handed_over<H: KeyHolds + ?Sized>(self, session: &H) {
        let Self {
            mapping_id: _,
            row: _,
            head: _,
        } = self;
        session.counted_at_row(-1);
    }
}

/// An entity's key as its engine keeps it, as its declaration answers it ([`Declared::key`]): the text, where
/// the engine's record of the entity holds it, and the declaration the record holds that the key
/// begins with ([`OwnKey`]), `None` when it holds none. What an ABI lends a program asking for the
/// entity's key, so the key it reads and the declaration it names are the session's, not a copy.
///
/// The text is named by its start and length because it is lent past the engine's lock: the
/// record keeps it at one address until the entity is retracted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyView {
    /// The first byte of the key's text.
    pub start: *const u8,
    /// The length of the key's text, in bytes.
    pub len: usize,
    /// The declaration the record holds that the key begins with.
    pub own: Option<OwnKey>,
}

// SAFETY: the text a view names is read only, through shared borrows, and lies in the engine's
// record of the entity, which is `Send + Sync` and keeps it at one address while the entity
// stands; the declaration is named by its row and the address of its count, which is atomic.
unsafe impl Send for KeyView {}
// SAFETY: as `Send`.
unsafe impl Sync for KeyView {}

impl KeyView {
    /// No key: what a declaration answers when the engine's record of the entity is gone before
    /// the declaration returns (a liveliness subscriber its own history's callback undeclared), so
    /// there is nothing to lend. A door binds no loan to it.
    pub const ABSENT: Self = Self {
        start: core::ptr::null(),
        len: 0,
        own: None,
    };

    /// Whether this is [`Self::ABSENT`]: no record keeps the key.
    pub fn is_absent(&self) -> bool {
        self.start.is_null()
    }

    /// `key`, named whole: no declaration of it is held.
    pub fn literal(key: &str) -> Self {
        Self {
            start: key.as_ptr(),
            len: key.len(),
            own: None,
        }
    }

    /// `key`, with the declaration of `declared`, id `mapping`, in `row`, whose count of
    /// holders is `count`, when `key` begins with `declared`; with none otherwise, as a key the
    /// declaration does not begin cannot be named by it.
    ///
    /// # Safety
    /// As [`KeyHold::placed_at`]: `count` is the count of the head of `row`, and stays at its
    /// address while the row stands and the session's tables do; and the engine's record of the
    /// entity holds the declaration until the entity is retracted.
    // Inlined into an engine's reader of the row, which has read every argument off it.
    #[inline]
    pub unsafe fn holding(
        key: &str,
        row: wz_session_core::session_tables::KeyexprHandle,
        declared: &str,
        mapping: wz_session_core::wire_id::ExprId,
        count: &wz_session_core::session_tables::KeyexprCount,
    ) -> Self {
        let own = key
            .as_bytes()
            .starts_with(declared.as_bytes())
            .then_some(OwnKey {
                row,
                mapping,
                prefix_len: declared.len(),
                count: count as *const wz_session_core::session_tables::KeyexprCount as usize,
            });
        Self {
            start: key.as_ptr(),
            len: key.len(),
            own,
        }
    }
}

/// Bytes an engine's record of an entity keeps, read where they lie: named by their start and
/// length because they are lent past the engine's lock, the record keeping them at one address
/// while the entity stands (a publisher's schema, [`crate::SessionApi::filter_schema`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BytesView {
    /// The first byte.
    pub start: *const u8,
    /// How many bytes there are.
    pub len: usize,
}

// SAFETY: as `KeyView`'s: the bytes are read only, through shared borrows, where the engine's
// record of the entity keeps them while it stands.
unsafe impl Send for BytesView {}
// SAFETY: as `Send`.
unsafe impl Sync for BytesView {}

impl BytesView {
    /// `bytes`, where they lie.
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            start: bytes.as_ptr(),
            len: bytes.len(),
        }
    }

    /// The bytes.
    ///
    /// # Safety
    /// The record the view was read off still keeps them, as it does while its entity stands, for
    /// as long as `'a`.
    pub unsafe fn bytes<'a>(self) -> &'a [u8] {
        // SAFETY: the caller's: `start` reads `len` bytes of a standing record, a slice's
        // start, which is not null and is aligned for bytes.
        unsafe { core::slice::from_raw_parts(self.start, self.len) }
    }
}

/// What a declaration of the port answers: what the entity is retracted by (its row,
/// [`EntityRow`], for every kind of the session's tables of declarations), and its key as the
/// engine's record of the entity keeps it ([`KeyView`]), valid until the entity is retracted. The
/// door keeps both from here on, so it asks the engine for neither again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Declared<Id> {
    /// What the entity is retracted by.
    pub id: Id,
    /// The entity's key, where the engine's record of it keeps it.
    pub key: KeyView,
}

// What a declaration answers crosses the port as plain data: reading it runs no drop at the door, and
// a refusal is one byte (`docs/c-abi-architecture.md`, P10), its statement packed into the same
// byte as the other causes.
const _: () = {
    assert!(!core::mem::needs_drop::<Declared<EntityRow>>());
    assert!(!core::mem::needs_drop::<Refusal>());
    assert!(core::mem::size_of::<Refusal>() == 1);
};

impl Declared<wz_session_core::wire_id::EntityId> {
    /// The declaration of an engine that names its entities by their ids, as the port answers it:
    /// its row is its id ([`EntityRow::by_id`]).
    pub fn by_id(self) -> Declared<EntityRow> {
        Declared {
            id: EntityRow::by_id(self.id),
            key: self.key,
        }
    }
}

/// Which entity of a session's a declaration made, as the engine that made it finds its record
/// again: what the ABI's object of the entity keeps from the declaration on, and hands back to
/// retract it (principle P10 of `docs/c-abi-architecture.md`). Its bits are the engine's alone.
/// The cooperative engine's are the row's word in its tables (`DeclaredRow::to_bits`): its table
/// and its handle, generation and all, so a row given back and taken by another entity is not
/// named by the first one's, and a row of one table names nothing in another. An engine that keeps
/// no rows names an entity by the id the wire names it by ([`Self::by_id`]). The id is read off
/// the engine where the wire or an ABI's identity of the entity names it
/// ([`crate::SessionApi::entity_id_of`]), not kept beside the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntityRow(u64);

impl EntityRow {
    /// The row an engine's word names, as the engine wrote it.
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    /// The engine's word.
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// The row of the entity `id` names, on an engine that names its entities by their ids.
    pub fn by_id(id: wz_session_core::wire_id::EntityId) -> Self {
        Self(u64::from(id))
    }

    /// The id of an engine that names its entities by their ids ([`Self::by_id`]); `None` for a
    /// word no id makes.
    pub fn as_id(self) -> Option<wz_session_core::wire_id::EntityId> {
        wz_session_core::wire_id::EntityId::try_from(self.0).ok()
    }

    /// The row of the matching listener `id` names, `id` the word the engine names its listener
    /// by (its id, or its row's handle widened): the word under the tag of a listener, which no
    /// entity's row and no watch's sets ([`Self::as_id`], [`Self::of_decl_watch`]), on either
    /// engine, so its undeclaration tells them apart. A word's own two top bits are not kept; an
    /// engine numbers its listeners from one up, or by a handle's 32 bits, and never reaches them.
    pub const fn of_matching(id: MatchId) -> Self {
        Self(MATCHING_ROW | (id & !ROW_TAG))
    }

    /// The id of a matching listener's row ([`Self::of_matching`]); `None` for any other word.
    pub const fn as_matching(self) -> Option<MatchId> {
        self.tagged(MATCHING_ROW)
    }

    /// The row of the declaration watch `id` names: the id under the word's tag of a watch, which
    /// no entity's row and no matching listener's sets, on either engine, so the one
    /// undeclaration of every entity retracts it ([`crate::SessionApi::undeclare_entity`]). An id's
    /// own two top bits are not kept; an engine numbers its watches from one up and never reaches
    /// them.
    pub const fn of_decl_watch(id: DeclWatchId) -> Self {
        Self(DECL_WATCH_ROW | (id & !ROW_TAG))
    }

    /// The id of a declaration watch's row ([`Self::of_decl_watch`]); `None` for any other word.
    pub const fn as_decl_watch(self) -> Option<DeclWatchId> {
        self.tagged(DECL_WATCH_ROW)
    }

    /// The id under the word's tag when the tag is `tag`.
    const fn tagged(self, tag: u64) -> Option<u64> {
        if self.0 & ROW_TAG == tag {
            Some(self.0 & !ROW_TAG)
        } else {
            None
        }
    }
}

/// The two top bits of a row's word, which tell a row an engine names by an id apart from an
/// entity's: none set for an entity's row, whose word no id and no cooperative row reaches
/// (`DeclaredRow::to_bits` keeps a table's code, a byte, above the handle's 32 bits).
const ROW_TAG: u64 = 0b11 << 62;
/// The tag of a matching listener's row ([`EntityRow::of_matching`]).
const MATCHING_ROW: u64 = 0b10 << 62;
/// The tag of a declaration watch's row ([`EntityRow::of_decl_watch`]).
const DECL_WATCH_ROW: u64 = 0b01 << 62;

/// The declaration an engine's record of an entity holds for the entity's key ([`KeyView`]): the
/// declaration of the entity's own key, or else the one its key is named by, either of which the
/// key begins with. What a lent key names on the wire, and what a copy of it takes its own hold
/// of, read with no lock of the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnKey {
    /// The row the declaration lies in.
    pub row: wz_session_core::session_tables::KeyexprHandle,
    /// The id the wire names the declaration by.
    pub mapping: wz_session_core::wire_id::ExprId,
    /// How many bytes of the key the declaration covers.
    pub prefix_len: usize,
    /// The address of the row's count of holders.
    count: usize,
}

impl OwnKey {
    /// The address of the row's count of holders
    /// ([`KeyexprCount`](wz_session_core::session_tables::KeyexprCount)): what a lent key names
    /// its declaration by.
    pub fn row_address(&self) -> usize {
        self.count
    }

    /// The record's hold of the declaration, as a holder names it: a share of it
    /// ([`KeyHold::share`]) takes one more at the row. It is the record's hold, given back by the
    /// record alone, so a holder that names it gives it back to no one
    /// ([`KeyHold::outlived_its_session`]).
    pub fn named_hold(&self) -> KeyHold {
        KeyHold {
            mapping_id: self.mapping,
            row: Some(self.row),
            head: self.count,
        }
    }
}

/// What a key kept alive besides its name on the wire, taken out of the key that kept it
/// ([`WireKey::into_anchor`]): an object of the ABI's that retracts a declaration when its last
/// holder lets it go, or nothing. Dropping it lets the object go, which may reach the session, so
/// an engine drops it, with the row that keeps it, where it holds no lock of the session.
///
/// Only an ABI that retracts a declaration by an object of its own makes one (`key-anchors`: the
/// advanced subscriber's host, which the pico ABI's advanced plane and the zenoh-c ABI run, and the
/// Rust API); in a build without it no key keeps anything, and an anchor, which every row of an
/// entity holds, is of no size.
#[derive(Default)]
pub struct KeyAnchor {
    #[cfg(feature = "key-anchors")]
    _keeps: Keeps,
}

/// The rest of a key as the key holds it: for the key's own drop to let go of, in a build where
/// a key owns rests ([`WireKey`]'s `Drop`), and as it is in one where it has nothing to let go of.
#[cfg(feature = "owned-key-rests")]
type KeyPart<T> = ManuallyDrop<T>;
#[cfg(not(feature = "owned-key-rests"))]
type KeyPart<T> = T;

// Out of line, the rest and what the key keeps let go of here alone: a key is made and dropped
// by every declaration, write and get, and each wrote out the drop of both. A build that owns no
// rest (and so keeps nothing: `key-anchors` owns rests) has nothing to let go of, and no drop.
#[cfg(feature = "owned-key-rests")]
impl Drop for WireKey {
    #[inline(never)]
    fn drop(&mut self) {
        // SAFETY: the rest and what the key keeps are held in no other place and dropped here
        // alone, once, as the key is; nothing reads them after.
        unsafe {
            ManuallyDrop::drop(&mut self.suffix);
            #[cfg(feature = "key-anchors")]
            ManuallyDrop::drop(&mut self.keeps);
        }
    }
}

/// A key as one link names it: the ABI's own, lent, or one the link's own form made, which holds
/// nothing of the session's.
pub enum LinkKey<'w> {
    /// The key as the ABI made it.
    Lent(&'w WireKey),
    /// The key as the link's form names it.
    Made(WireKey),
}

impl core::ops::Deref for LinkKey<'_> {
    type Target = WireKey;

    fn deref(&self) -> &WireKey {
        match *self {
            Self::Lent(wire) => wire,
            Self::Made(ref wire) => wire,
        }
    }
}

impl WireKey {
    /// The literal itself — no declaration.
    pub fn literal() -> Self {
        Self::default()
    }

    /// What follows the declared prefix, however the build holds it ([`KeyPart`]).
    #[inline(always)]
    fn rest(&self) -> &Suffix {
        &self.suffix
    }

    /// Declaration `mapping_id` followed by `suffix`, a copy the key owns: the form of an ABI
    /// whose rest lies in no key the engine is handed beside it (the Rust API's publication), so
    /// only with `owned-key-rests`.
    #[cfg(feature = "owned-key-rests")]
    pub fn aliased(
        mapping_id: wz_session_core::wire_id::ExprId,
        suffix: Option<alloc::string::String>,
    ) -> Self {
        Self {
            mapping_id,
            suffix: ManuallyDrop::new(suffix.map_or(Suffix::None, Suffix::Owned)),
            #[cfg(feature = "key-anchors")]
            keeps: ManuallyDrop::new(Keeps::Nothing),
            own: wz_session_core::session_tables::KeyexprRef::by_id(0),
            own_handed: false,
            row: None,
        }
    }

    /// Declaration `mapping_id` followed by `rest` (none when it is empty), which lies in what
    /// `kept` keeps: the key copies nothing of it, and keeps `kept` for as long as a declaration
    /// made on it stays recorded.
    ///
    /// # Safety
    /// `rest` lies in the value `kept` counts and stays there, unchanged, while any count of it
    /// is held.
    #[cfg(feature = "key-anchors")]
    pub unsafe fn aliased_in(
        mapping_id: wz_session_core::wire_id::ExprId,
        rest: &str,
        kept: lodge::Kept,
    ) -> Self {
        let suffix = match core::ptr::NonNull::new(rest.as_ptr().cast_mut()) {
            Some(at) if !rest.is_empty() => Suffix::Lent {
                at,
                len: rest.len(),
            },
            _ => Suffix::None,
        };
        Self {
            mapping_id,
            suffix: ManuallyDrop::new(suffix),
            keeps: ManuallyDrop::new(Keeps::Anchor { _held: kept }),
            own: wz_session_core::session_tables::KeyexprRef::by_id(0),
            own_handed: false,
            row: None,
        }
    }

    /// Declaration `mapping_id`, which names the whole key: nothing follows it on the wire.
    pub fn aliased_whole(mapping_id: wz_session_core::wire_id::ExprId) -> Self {
        Self::aliased_tail(mapping_id, 0)
    }

    /// Declaration `mapping_id` followed by the last `rest_len` bytes of the key the wire key is
    /// handed with (none when it is `0`): the key holds no text, and every engine call that takes
    /// it takes that key beside it ([`Self::names_in`]).
    pub fn aliased_tail(mapping_id: wz_session_core::wire_id::ExprId, rest_len: usize) -> Self {
        let suffix = if rest_len == 0 {
            Suffix::None
        } else {
            Suffix::Tail(rest_len)
        };
        Self {
            mapping_id,
            #[cfg(feature = "owned-key-rests")]
            suffix: ManuallyDrop::new(suffix),
            #[cfg(not(feature = "owned-key-rests"))]
            suffix,
            #[cfg(feature = "key-anchors")]
            keeps: ManuallyDrop::new(Keeps::Nothing),
            own: wz_session_core::session_tables::KeyexprRef::by_id(0),
            own_handed: false,
            row: None,
        }
    }

    /// How the key goes on the wire, read against `keyexpr`, the key it was made for: the
    /// declaration's id and what follows it (`None` when it covers the whole key), or `0` and the
    /// whole of `keyexpr`. A tail that `keyexpr` cannot give (longer than it, or cutting a
    /// character) was made for another key, so the key is named whole, which every peer reads.
    // Out of line: each write of a key on the wire inlined the cut of its tail.
    #[inline(never)]
    pub fn names_in<'a>(
        &'a self,
        keyexpr: &'a str,
    ) -> (wz_session_core::wire_id::ExprId, Option<&'a str>) {
        if self.mapping_id == 0 {
            return (0, Some(keyexpr));
        }
        match *self.rest() {
            Suffix::Tail(len) => match keyexpr
                .len()
                .checked_sub(len)
                .and_then(|at| keyexpr.get(at..))
            {
                Some(rest) => (self.mapping_id, Some(rest)),
                None => (0, Some(keyexpr)),
            },
            ref held => (self.mapping_id, held.held()),
        }
    }

    /// A lent rest copied into the key, before what it lies in is let go of. A tail lies in no
    /// keep, so it stays as it is.
    #[cfg(feature = "key-anchors")]
    fn own_suffix(&mut self) {
        if let Suffix::Lent { .. } = *self.suffix {
            *self.suffix = self
                .suffix
                .held()
                .map_or(Suffix::None, |rest| Suffix::Owned(rest.into()));
        }
    }

    /// This key, holding `anchor` alive for as long as a declaration made on it stays recorded.
    #[cfg(feature = "key-anchors")]
    pub fn keeping(mut self, anchor: lodge::Kept) -> Self {
        self.own_suffix();
        *self.keeps = Keeps::Anchor { _held: anchor };
        self
    }

    /// This key, naming besides what goes on the wire `mapping_id`, the declaration of the key of
    /// the entity it announces, which the entity's record holds for as long as it stands, as
    /// zenoh-pico's subscription keeps its own declared key: the key takes no hold of it itself,
    /// and the record takes one of its own. `own` names it with the row its holder holds it at,
    /// or by its id alone where none knows one.
    pub fn with_own(mut self, own: wz_session_core::session_tables::KeyexprRef) -> Self {
        self.own_in_place(own, false);
        self
    }

    /// This key, naming as the declaration of the key of the entity it announces the one `hold`
    /// holds, and handing the entity's record that hold: an engine whose declaration of the entity
    /// answers `Ok` counts it as the record's own, taking none of its own, and the caller lets go
    /// of it unreturned ([`KeyHold::handed_over`]); a refusal leaves it with the caller, who gives
    /// it back. A hold that holds nothing names the declaration and hands nothing.
    pub fn handing_own(self, hold: &KeyHold) -> Self {
        self.handing_own_at(wz_session_core::session_tables::KeyexprRef {
            id: hold.mapping_id,
            row: hold.row,
        })
    }

    /// This key, naming `own` as the declaration of the key of the entity it announces and
    /// handing the entity's record the hold its declarer took of it at its row, as
    /// [`Self::handing_own`] hands a [`KeyHold`]'s: what an engine that declares the key and the
    /// entity under one take of its session names, holding no `KeyHold` between the two. A
    /// declaration named at no row hands nothing.
    pub fn handing_own_at(mut self, own: wz_session_core::session_tables::KeyexprRef) -> Self {
        self.own_in_place(own, true);
        self
    }

    /// Name `own` as the declaration of the key of the entity this key announces, in the key's
    /// place: handing the entity's record the hold its declarer took where `handed`, as
    /// [`Self::handing_own_at`] does, or else naming it as [`Self::with_own`] does. A key in a
    /// row's order is named where it lies, not moved out and back.
    pub fn own_in_place(&mut self, own: wz_session_core::session_tables::KeyexprRef, handed: bool) {
        self.own = own;
        self.own_handed = handed && own.row.is_some();
    }

    /// This key, naming its declaration at `row`, the row of the session's tables the holder of
    /// the declaration took its hold in ([`KeyHold::row`]); `None` for a holder that knows none.
    pub fn at_row(mut self, row: Option<wz_session_core::session_tables::KeyexprHandle>) -> Self {
        self.row = row;
        self
    }

    /// The declaration the wire names, with the row the holder found it at ([`Self::at_row`]).
    pub fn declared(&self) -> wz_session_core::session_tables::KeyexprRef {
        wz_session_core::session_tables::KeyexprRef {
            id: self.mapping_id,
            row: self.row,
        }
    }

    /// The id of the declaration of the key of the entity this key announces
    /// ([`Self::with_own`]), `0` for none.
    pub fn own_declaration(&self) -> wz_session_core::wire_id::ExprId {
        self.own.id
    }

    /// The declaration of the key of the entity this key announces, with the row its holder
    /// holds it at ([`Self::with_own`]): what an engine reads it by.
    pub fn own_declared(&self) -> wz_session_core::session_tables::KeyexprRef {
        self.own
    }

    /// Whether the caller hands the entity's record the hold it took of the declaration of the
    /// entity's own key ([`Self::handing_own`]).
    pub fn hands_own(&self) -> bool {
        self.own_handed
    }

    /// What the key kept alive, the key let go of: the one place an anchor leaves a key, so the
    /// row that records an entity keeps it, and lets it go with the row.
    pub fn into_anchor(self) -> KeyAnchor {
        #[cfg(feature = "key-anchors")]
        {
            let mut key = self;
            KeyAnchor {
                _keeps: core::mem::take(&mut *key.keeps),
            }
        }
        #[cfg(not(feature = "key-anchors"))]
        {
            KeyAnchor::default()
        }
    }

    /// Whether the key goes on the wire as its literal, naming no declaration.
    pub fn is_literal(&self) -> bool {
        self.mapping_id == 0
    }
}

/// `wire` as one link names its key, by what the link's key-wire form answered for it
/// (`SessionLinkActions::key_wire_on_link`): `None` for the declared form, which keeps `wire` as
/// the ABI made it; the literal; or an id of the dictionary every node of the deployment shares,
/// with the rest of the key, which no declaration precedes and which therefore keeps nothing.
///
/// The rest is the end of the key the link was asked about, so the key made names it by its
/// length and is read against that key ([`WireKey::names_in`]): naming it copies nothing.
#[cfg(feature = "key-wire-forms")]
pub fn wire_on_link(link: wz_session_core::shared_key_ids::KeyWire<'_>) -> Option<WireKey> {
    use wz_session_core::shared_key_ids::KeyWire;
    match link {
        KeyWire::Declared => None,
        KeyWire::Literal => Some(WireKey::literal()),
        KeyWire::Shared { id, suffix } => {
            Some(WireKey::aliased_tail(id, suffix.map_or(0, str::len)))
        }
    }
}

/// `form`, an Interest that asks about `keyexpr`, as one link names that key, by what the link's
/// key-wire form answered for it ([`wire_on_link`]): `None` for the declared form, which keeps
/// `form` as the ABI made it; the whole key under id 0 for the literal; an id of the dictionary
/// every node of the deployment shares, with the rest of the key, otherwise. What the Interest
/// asks (`aggregate`) is the ABI's either way.
///
/// An Interest names its key as a put, a query and a declaration on the same link do, so a peer
/// that reads keys only whole or by the dictionary reads the Interest too: a declaration of this
/// session's own, which such a peer never resolves, is not named under any form but `declared`.
#[cfg(feature = "key-wire-forms")]
pub fn interest_on_link(
    link: wz_session_core::shared_key_ids::KeyWire<'_>,
    keyexpr: &str,
    form: &wz_session_core::declare_form::InterestForm,
) -> Option<wz_session_core::declare_form::InterestForm> {
    wire_on_link(link).map(|wire| {
        let (mapping_id, suffix) = wire.names_in(keyexpr);
        wz_session_core::declare_form::InterestForm {
            mapping_id,
            suffix: suffix.map(alloc::string::String::from),
            aggregate: form.aggregate,
        }
    })
}

/// How an Interest names its key on a link of each key-wire form (`key-wire-forms`).
#[cfg(all(test, feature = "key-wire-forms"))]
mod link_form_tests {
    use super::*;
    use alloc::string::String;
    use wz_session_core::declare_form::InterestForm;
    use wz_session_core::shared_key_ids::KeyWire;

    const KEY: &str = "lab/rig/alpha";

    /// How the ABI asks: by the session's own declaration 7 and the rest after it, aggregated.
    fn by_declaration() -> InterestForm {
        InterestForm {
            mapping_id: 7,
            suffix: Some(String::from("/alpha")),
            aggregate: true,
        }
    }

    #[test]
    fn an_interest_on_a_literal_link_names_its_key_whole() {
        assert_eq!(
            interest_on_link(KeyWire::Literal, KEY, &by_declaration()),
            Some(InterestForm {
                mapping_id: 0,
                suffix: Some(String::from(KEY)),
                aggregate: true,
            })
        );
    }

    #[test]
    fn an_interest_on_a_shared_link_names_the_dictionary_id_and_the_rest() {
        assert_eq!(
            interest_on_link(
                KeyWire::Shared {
                    id: 40,
                    suffix: Some("/alpha"),
                },
                KEY,
                &by_declaration(),
            ),
            Some(InterestForm {
                mapping_id: 40,
                suffix: Some(String::from("/alpha")),
                aggregate: true,
            })
        );
        assert_eq!(
            interest_on_link(
                KeyWire::Shared {
                    id: 41,
                    suffix: None,
                },
                KEY,
                &by_declaration(),
            ),
            Some(InterestForm {
                mapping_id: 41,
                suffix: None,
                aggregate: true,
            })
        );
    }

    /// A key on a link of the shared form names the dictionary's id and the rest of the key, read
    /// where the key lies rather than copied into the wire key.
    ///
    /// # Control
    ///
    /// A wire key that copies the rest (`WireKey::aliased` over `String::from`) reds the pointer
    /// assertion; one whose length is not the rest's reds the first.
    #[test]
    fn a_key_on_a_shared_link_names_the_end_of_the_key_where_it_lies() {
        let rest = KEY.get("lab/rig".len()..).expect("the rest of the key");
        let wire = wire_on_link(KeyWire::Shared {
            id: 40,
            suffix: Some(rest),
        })
        .expect("the shared form names the key its own way");
        assert_eq!(wire.names_in(KEY), (40, Some("/alpha")));
        assert_eq!(
            wire.names_in(KEY).1.map(str::as_ptr),
            Some(rest.as_ptr()),
            "the rest is read where the key lies"
        );
        let whole = wire_on_link(KeyWire::Shared {
            id: 41,
            suffix: None,
        })
        .expect("the shared form names the key its own way");
        assert_eq!(whole.names_in(KEY), (41, None));
        assert!(wire_on_link(KeyWire::Declared).is_none());
    }

    #[test]
    fn an_interest_on_a_declared_link_is_left_as_the_abi_made_it() {
        assert_eq!(
            interest_on_link(KeyWire::Declared, KEY, &by_declaration()),
            None
        );
    }
}

/// The shared form of a subscriber's and a matching listener's sinks (`shared-sinks`).
#[cfg(all(test, feature = "shared-sinks"))]
mod shared_sink_tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_session_core::reliability::Reliability;
    use wz_session_core::sample::SampleKind;

    /// A liveliness sink lets its closure go with it, once, whichever form holds it: the shared
    /// one and the one minted per leg let their closures go, and the plain one runs its drop
    /// once. Turned red by a drop that keeps a shared form's count (the closure never let go
    /// of), lets it go while the sink is held, or runs the plain drop twice or not at all.
    #[test]
    fn a_liveliness_sink_lets_its_closure_go_once_with_it() {
        let held = Arc::new(());
        let kept = Arc::clone(&held);
        let shared = LivelinessSink::shared(move |_sample: LivelinessSample<'_>| {
            let _ = &kept;
        });
        let kept = Arc::clone(&held);
        let per_leg = LivelinessSink::per_leg(move || -> Box<SharedLivelinessFn> {
            let _ = &kept;
            Box::new(|_sample: LivelinessSample<'_>| {})
        });
        assert_eq!(Arc::strong_count(&held), 3, "each closure holds its copy");
        drop(shared);
        assert_eq!(Arc::strong_count(&held), 2, "the shared closure let go");
        drop(per_leg);
        assert_eq!(Arc::strong_count(&held), 1, "the minting closure let go");

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe fn told(_context: *mut core::ffi::c_void, _sample: LivelinessSample<'_>) {}
        unsafe fn dropped(_context: *mut core::ffi::c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: `told` reads nothing of its context, and `dropped` only counts.
        let plain = unsafe { LivelinessSink::raw(told, core::ptr::null_mut(), Some(dropped)) };
        assert_eq!(DROPS.load(Ordering::SeqCst), 0, "held, not dropped");
        drop(plain);
        assert_eq!(DROPS.load(Ordering::SeqCst), 1, "the plain drop, once");
    }

    /// A Rust callback minted per leg is minted anew for each leg an engine asks for, and a call
    /// made through no leg of its own is told through the leg minted when the sink was made; one
    /// shared the same way through every leg mints none. Turned red by a `mint_leg` that hands
    /// back the first leg, or a `call` that mints a leg of its own.
    #[test]
    fn a_liveliness_sink_minted_per_leg_tells_its_legs_apart() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::declare::liveliness_sample::LivelinessSampleKind;
        static MINTED: AtomicUsize = AtomicUsize::new(0);
        static TOLD: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
        let sink = LivelinessSink::per_leg(|| -> Box<SharedLivelinessFn> {
            let leg = MINTED.fetch_add(1, Ordering::SeqCst);
            Box::new(move |_sample: LivelinessSample<'_>| {
                if let Some(told) = TOLD.get(leg) {
                    told.fetch_add(1, Ordering::SeqCst);
                }
            })
        });
        let sample = LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: "demo/legs",
            token_id: 1,
        };
        assert_eq!(
            MINTED.load(Ordering::SeqCst),
            1,
            "one leg minted with the sink"
        );
        sink.call(sample);
        let second = sink.mint_leg().expect("a callback minted per leg mints");
        second(sample);
        second(sample);
        assert_eq!(
            MINTED.load(Ordering::SeqCst),
            2,
            "one more for the leg asked for"
        );
        assert_eq!(
            TOLD.each_ref().map(|told| told.load(Ordering::SeqCst)),
            [1, 2],
            "each leg told what came through it"
        );
        assert!(
            LivelinessSink::shared(|_sample: LivelinessSample<'_>| {})
                .mint_leg()
                .is_none(),
            "a shared callback is one for every leg"
        );
    }

    /// A leg an engine names is minted the first time it is named and told again through the same
    /// callback after, each name its own; a callback shared the same way through every leg is
    /// called for each name. Turned red by a `call_through` that mints at every call (three legs
    /// minted past the first), that tells every name through one leg (`[3, 0]`), or that keeps
    /// the shared callback from a named call.
    #[test]
    fn a_named_leg_is_minted_once_and_told_what_came_through_it() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::declare::liveliness_sample::LivelinessSampleKind;
        static MINTED: AtomicUsize = AtomicUsize::new(0);
        static TOLD: [AtomicUsize; 3] = [
            AtomicUsize::new(0),
            AtomicUsize::new(0),
            AtomicUsize::new(0),
        ];
        let sink = LivelinessSink::per_leg(|| -> Box<SharedLivelinessFn> {
            let leg = MINTED.fetch_add(1, Ordering::SeqCst);
            Box::new(move |_sample: LivelinessSample<'_>| {
                if let Some(told) = TOLD.get(leg) {
                    told.fetch_add(1, Ordering::SeqCst);
                }
            })
        });
        let sample = LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: "demo/named",
            token_id: 1,
        };
        sink.call_through(7, sample);
        sink.call_through(9, sample);
        sink.call_through(7, sample);
        assert_eq!(
            MINTED.load(Ordering::SeqCst),
            3,
            "the sink's own leg and one for each name"
        );
        assert_eq!(
            TOLD.each_ref().map(|told| told.load(Ordering::SeqCst)),
            [0, 2, 1],
            "each name told through its own leg, the sink's own told nothing"
        );
        let shared_calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&shared_calls);
        let shared = LivelinessSink::shared(move |_sample: LivelinessSample<'_>| {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        shared.call_through(7, sample);
        shared.call_through(9, sample);
        assert_eq!(shared_calls.load(Ordering::SeqCst), 2);
    }

    fn presence_legs(n: usize) -> alloc::vec::Vec<KeyPresenceLeg> {
        let presence = KeyPresence::shared();
        (0..n).map(|_| presence.leg()).collect()
    }

    fn change(
        kind: wz_session_core::declare::liveliness_sample::LivelinessSampleKind,
        keyexpr: &str,
        token_id: u64,
    ) -> LivelinessSample<'_> {
        LivelinessSample {
            kind,
            keyexpr,
            token_id,
        }
    }

    fn put(keyexpr: &str, token_id: u64) -> LivelinessSample<'_> {
        change(
            wz_session_core::declare::liveliness_sample::LivelinessSampleKind::Put,
            keyexpr,
            token_id,
        )
    }

    fn delete(keyexpr: &str, token_id: u64) -> LivelinessSample<'_> {
        change(
            wz_session_core::declare::liveliness_sample::LivelinessSampleKind::Delete,
            keyexpr,
            token_id,
        )
    }

    /// Turned red by a presence that tells every token, or forgets a key while a token holds it.
    #[test]
    fn a_key_is_told_when_its_first_token_comes_and_its_last_goes() {
        let leg = presence_legs(1).remove(0);
        assert!(leg.tells(&put("a/b", 1)));
        assert!(!leg.tells(&put("a/b", 2)), "a second token on the key");
        assert!(!leg.tells(&delete("a/b", 1)), "one of two is retracted");
        assert!(leg.tells(&delete("a/b", 2)), "the last one");
        assert!(leg.tells(&put("a/b", 3)), "the key is alive again");
    }

    /// Turned red by a presence that keeps a source by its id alone.
    #[test]
    fn tokens_of_two_legs_under_one_id_keep_a_key_alive_together() {
        let mut all = presence_legs(2);
        let (first, second) = (all.remove(0), all.remove(0));
        assert!(first.tells(&put("k", 7)));
        assert!(!second.tells(&put("k", 7)));
        assert!(!first.tells(&delete("k", 7)));
        assert!(second.tells(&delete("k", 7)));
    }

    /// Turned red by a retraction of an unknown key that is dropped.
    #[test]
    fn a_retraction_of_a_key_nobody_told_of_is_told() {
        let leg = presence_legs(1).remove(0);
        assert!(leg.tells(&delete("sourced/key", 0)));
    }

    /// Turned red by a leg whose drop leaves its tokens behind.
    #[test]
    fn a_leg_that_goes_keeps_nothing_alive() {
        let mut all = presence_legs(2);
        let (first, second) = (all.remove(0), all.remove(0));
        assert!(first.tells(&put("k", 1)));
        assert!(!second.tells(&put("k", 1)));
        drop(first);
        assert!(
            second.tells(&delete("k", 1)),
            "the other leg's token was the last"
        );
    }

    /// A sink told of a key hears one `Put` for two legs' tokens under one id and one `Delete`
    /// when the last goes, whatever leg names them. Turned red by a sink that tells each token
    /// (`per_key` built on `shared`) or calls every name through one leg.
    #[test]
    fn a_sink_told_of_a_key_hears_its_first_token_and_its_last_retraction() {
        use wz_session_core::declare::liveliness_sample::LivelinessSampleKind;
        let told = Arc::new(wz_platform::sync::Lock::new(alloc::vec::Vec::new()));
        let heard = Arc::clone(&told);
        let sink = LivelinessSink::per_key(move |sample: LivelinessSample<'_>| {
            heard.with(|heard| heard.push((sample.kind, sample.token_id)));
        });
        sink.call_through(3, put("k", 0));
        sink.call_through(4, put("k", 0));
        sink.call_through(3, delete("k", 0));
        let after_first = told.with(|told| told.clone());
        sink.call_through(4, delete("k", 0));
        let after_last = told.with(|told| told.clone());
        assert_eq!(after_first, [(LivelinessSampleKind::Put, 0)]);
        assert_eq!(
            after_last,
            [
                (LivelinessSampleKind::Put, 0),
                (LivelinessSampleKind::Delete, 0)
            ]
        );
    }

    /// A Rust closure, which reads the sample itself, is handed the session's sample when it is to
    /// see the timestamp and one with none when it is not, and the session's sample keeps its
    /// own. Turned red by the shared arm of `call_ref` handing the sample on without `shown`.
    #[test]
    fn a_shared_sink_sees_the_timestamp_only_when_it_is_shown() {
        let seen = Arc::new(AtomicUsize::new(2));
        let into = Arc::clone(&seen);
        let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
            into.store(usize::from(sample.timestamp.is_some()), Ordering::SeqCst);
        });
        let mut sample = SampleRef::new("demo/stamp", b"p", SampleKind::Put, Reliability::Reliable);
        sample.timestamp = Some((7, &[1u8, 2][..]));
        for shows in [false, true] {
            seen.store(2, Ordering::SeqCst);
            sink.call_ref(&sample, shows);
            assert_eq!(
                seen.load(Ordering::SeqCst),
                usize::from(shows),
                "shown {shows}"
            );
        }
        assert!(
            sample.timestamp.is_some(),
            "the session's sample keeps its own"
        );
    }

    /// A shared closure is called with the view a sink is handed (`SubscriberSink::call`), and
    /// the sink holds it by its count alone: the sink's drop lets go of that one hold. Turned red
    /// by the shared arm of `call` not calling the closure, or a drop that keeps the hold or lets
    /// go of it twice.
    #[test]
    fn a_shared_sink_calls_its_closure_and_lets_go_of_its_hold() {
        let heard = Arc::new(AtomicUsize::new(0));
        let into = Arc::clone(&heard);
        let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
            into.fetch_add(sample.payload.len(), Ordering::SeqCst);
        });
        let sample = SampleRef::new(
            "demo/shared",
            b"abc",
            SampleKind::Put,
            Reliability::Reliable,
        );
        sink.call(&sample);
        assert_eq!(heard.load(Ordering::SeqCst), 3, "the payload's length");
        assert_eq!(Arc::strong_count(&heard), 2, "the closure's hold");
        drop(sink);
        assert_eq!(Arc::strong_count(&heard), 1, "let go with the sink");
    }

    /// A shared matching closure is told each verdict it is called with, and let go of with its
    /// sink. Turned red by the shared arm of `MatchingSink::call` not calling the closure or
    /// handing it another verdict, or a drop that keeps the hold.
    #[test]
    fn a_shared_matching_sink_is_told_each_verdict_and_let_go_with_its_sink() {
        let told = Arc::new(AtomicUsize::new(0));
        let into = Arc::clone(&told);
        let sink = MatchingSink::shared(move |matching| {
            into.store(usize::from(matching) + 1, Ordering::SeqCst);
        });
        sink.call(true);
        assert_eq!(told.load(Ordering::SeqCst), 2, "matching");
        sink.call(false);
        assert_eq!(told.load(Ordering::SeqCst), 1, "not matching");
        assert_eq!(Arc::strong_count(&told), 2, "the closure's hold");
        drop(sink);
        assert_eq!(Arc::strong_count(&told), 1, "let go with the sink");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Every test that makes a rest of its own, a kept one's included, is built with the rests.
    #[cfg(feature = "owned-key-rests")]
    use alloc::string::String;

    /// A matching listener's row names its id back and no entity's, and an entity's row names no
    /// listener, on an engine that names both by ids. Turned red by a listener's row read as an
    /// entity's id, an entity's as a listener's, or an id lost on the way.
    #[test]
    fn a_matching_listeners_row_and_an_entitys_name_each_other_apart() {
        let listener = EntityRow::of_matching(7);
        assert_eq!(listener.as_matching(), Some(7));
        assert_eq!(listener.as_id(), None, "no entity's id");
        let entity = EntityRow::by_id(7);
        assert_eq!(entity.as_id(), Some(7));
        assert_eq!(entity.as_matching(), None, "no listener's id");
        assert_ne!(listener, entity);
        assert_eq!(
            EntityRow::of_matching(u64::from(u32::MAX)).as_matching(),
            Some(u64::from(u32::MAX))
        );
    }

    /// A declaration watch's row names its id back, and neither a matching listener's nor an
    /// entity's, on either engine: an id-numbered entity's, and a cooperative row's of the last
    /// table. Turned red by a watch's row read as another kind's, another kind's read as a
    /// watch's, or an id lost on the way.
    #[test]
    fn a_declaration_watchs_row_names_no_other_kinds() {
        let watch = EntityRow::of_decl_watch(7);
        assert_eq!(watch.as_decl_watch(), Some(7));
        assert_eq!(watch.as_matching(), None, "no listener's id");
        assert_eq!(watch.as_id(), None, "no entity's id");
        let listener = EntityRow::of_matching(7);
        assert_eq!(listener.as_decl_watch(), None, "a listener's is no watch's");
        assert_ne!(watch, listener);
        assert_eq!(EntityRow::by_id(7).as_decl_watch(), None);
        let last_table = EntityRow::from_bits((5 << 32) | u64::from(u32::MAX));
        assert_eq!(last_table.as_decl_watch(), None, "a cooperative row's");
        assert_eq!(last_table.as_matching(), None);
        assert_eq!(
            EntityRow::of_decl_watch(u64::from(u32::MAX)).as_decl_watch(),
            Some(u64::from(u32::MAX))
        );
    }

    /// A C program's callback is handed the session's own sample as it lies by either door,
    /// [`SubscriberSink::call_ref`] and [`SubscriberSink::call`], which takes the record as it is,
    /// with every part the record holds. Turned red by a raw call that rebuilds a sample the engine
    /// already holds.
    #[test]
    fn a_raw_sink_is_handed_the_sessions_sample_as_it_lies() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::reliability::Reliability;
        use wz_session_core::sample::SampleKind;
        static HANDED: AtomicUsize = AtomicUsize::new(0);
        static READ: AtomicUsize = AtomicUsize::new(0);
        unsafe fn note(_context: *mut core::ffi::c_void, sample: &SampleRef<'_>) {
            HANDED.store(core::ptr::from_ref(sample) as usize, Ordering::SeqCst);
            let attachment = sample.attachment.map_or(0, <[u8]>::len);
            READ.store(
                sample.keyexpr.len() + sample.payload.len() + attachment,
                Ordering::SeqCst,
            );
        }
        // SAFETY: `note` reads only the sample it is handed, from any thread; nothing is dropped.
        let sink = unsafe { SubscriberSink::raw(note, core::ptr::null_mut(), None) };
        let mut sample = SampleRef::new("demo/ref", b"pay", SampleKind::Put, Reliability::Reliable);
        sample.attachment = Some(&b"att"[..]);
        let at = core::ptr::from_ref(&sample) as usize;

        sink.call_ref(&sample, true);
        assert_eq!(HANDED.load(Ordering::SeqCst), at, "the engine's own sample");
        assert_eq!(READ.load(Ordering::SeqCst), 14);

        HANDED.store(0, Ordering::SeqCst);
        READ.store(0, Ordering::SeqCst);
        sink.call(&sample);
        assert_eq!(
            HANDED.load(Ordering::SeqCst),
            at,
            "the record is handed as it is, no copy of it made"
        );
        assert_eq!(
            READ.load(Ordering::SeqCst),
            14,
            "with every part the record holds"
        );
    }

    /// A C program's closure as its ABI hands it over is called through the ABI's marshal with
    /// its C function and context, not at all with no function, and let go of once: its C drop
    /// with its context, then what was held with it. Turned red by a marshal handed another
    /// function or context, a call made with none, or a let-go run before the drop or twice.
    #[test]
    fn a_c_sink_calls_through_its_marshal_and_lets_go_after_its_drop() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::reliability::Reliability;
        use wz_session_core::sample::SampleKind;
        static CALLED: AtomicUsize = AtomicUsize::new(0);
        static MARSHALLED: AtomicUsize = AtomicUsize::new(0);
        // Each step writes its digit: the drop 1, the let-go 2, so the order reads 12.
        static ORDER: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn program(
            _argument: *const core::ffi::c_void,
            context: *mut core::ffi::c_void,
        ) {
            CALLED.store(context as usize, Ordering::SeqCst);
        }
        unsafe fn marshal(
            call: CCall,
            context: *mut core::ffi::c_void,
            sample: &SampleRef<'_>,
            _shows_timestamp: bool,
        ) {
            MARSHALLED.fetch_add(sample.keyexpr.len(), Ordering::SeqCst);
            // SAFETY: `program` reads nothing through its argument.
            unsafe { call(core::ptr::null(), context) };
        }
        unsafe extern "C" fn dropped(context: *mut core::ffi::c_void) {
            assert_eq!(context as usize, 0x5d, "the program's context");
            ORDER.store(ORDER.load(Ordering::SeqCst) * 10 + 1, Ordering::SeqCst);
        }
        unsafe fn let_go(at: *mut core::ffi::c_void) {
            assert_eq!(at as usize, 0x6e, "what the let-go was given");
            ORDER.store(ORDER.load(Ordering::SeqCst) * 10 + 2, Ordering::SeqCst);
        }
        let context = 0x5d_usize as *mut core::ffi::c_void;
        // SAFETY: every function here reads only what it is handed, from any thread.
        let sink = unsafe {
            SubscriberSink::c(
                marshal,
                Some(program),
                context,
                Some(dropped),
                Some(LetGo::new(let_go, 0x6e_usize as *mut core::ffi::c_void)),
            )
        };
        let sample = SampleRef::new("demo/c", b"", SampleKind::Put, Reliability::Reliable);
        sink.call_ref(&sample, true);
        assert_eq!(CALLED.load(Ordering::SeqCst), 0x5d, "the program's context");
        assert_eq!(MARSHALLED.load(Ordering::SeqCst), 6, "through the marshal");
        assert_eq!(ORDER.load(Ordering::SeqCst), 0, "nothing let go of yet");
        drop(sink);
        assert_eq!(
            ORDER.load(Ordering::SeqCst),
            12,
            "the drop, then the let-go"
        );

        // SAFETY: as above; with no function the marshal is never called.
        let silent = unsafe { SubscriberSink::c(marshal, None, context, None, None) };
        silent.call_ref(&sample, true);
        assert_eq!(
            MARSHALLED.load(Ordering::SeqCst),
            6,
            "no call with no function"
        );
    }

    /// A sink told to hide the timestamp hides it from every kind of callback, and shows the one it
    /// is told to show: a C program's marshal is handed the session's sample as it lies with the
    /// choice to apply, and a Rust function, which reads the sample itself, a sample with none (a
    /// Rust closure the same, `shared_sink_tests`). Turned red by a marshal handed a copy of the
    /// sample or another choice, or a Rust function handed a timestamp it is not to see or not
    /// handed one it is.
    #[test]
    fn a_sink_hides_the_timestamp_it_is_told_to() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::reliability::Reliability;
        use wz_session_core::sample::SampleKind;
        static HANDED: AtomicUsize = AtomicUsize::new(0);
        static SHOWN: AtomicUsize = AtomicUsize::new(2);
        unsafe fn marshal(
            _call: CCall,
            _context: *mut core::ffi::c_void,
            sample: &SampleRef<'_>,
            shows_timestamp: bool,
        ) {
            HANDED.store(core::ptr::from_ref(sample) as usize, Ordering::SeqCst);
            SHOWN.store(usize::from(shows_timestamp), Ordering::SeqCst);
        }
        unsafe extern "C" fn program(
            _argument: *const core::ffi::c_void,
            _context: *mut core::ffi::c_void,
        ) {
        }
        unsafe fn note(_context: *mut core::ffi::c_void, sample: &SampleRef<'_>) {
            SHOWN.store(usize::from(sample.timestamp.is_some()), Ordering::SeqCst);
        }
        let mut sample = SampleRef::new("demo/stamp", b"p", SampleKind::Put, Reliability::Reliable);
        sample.timestamp = Some((7, &[1u8, 2][..]));
        let at = core::ptr::from_ref(&sample) as usize;

        // SAFETY: `marshal` reads only the sample it is handed and calls nothing; nothing dropped.
        let c =
            unsafe { SubscriberSink::c(marshal, Some(program), core::ptr::null_mut(), None, None) };
        // SAFETY: `note` reads only the sample it is handed, from any thread; nothing is dropped.
        let raw = unsafe { SubscriberSink::raw(note, core::ptr::null_mut(), None) };
        for shows in [false, true] {
            c.call_ref(&sample, shows);
            assert_eq!(HANDED.load(Ordering::SeqCst), at, "the sample as it lies");
            assert_eq!(
                SHOWN.load(Ordering::SeqCst),
                usize::from(shows),
                "the C choice"
            );
            SHOWN.store(2, Ordering::SeqCst);
            raw.call_ref(&sample, shows);
            assert_eq!(
                SHOWN.load(Ordering::SeqCst),
                usize::from(shows),
                "a Rust function"
            );
        }
        assert!(
            sample.timestamp.is_some(),
            "the session's sample keeps its own"
        );
    }

    /// A plain sink takes no word of its own beside its parts: its one other form, a Rust
    /// closure (`shared-sinks`) or a side subscription's route (`column-sides`), fits around the
    /// functions a plain one holds, so a row keeps a C program's callback in the bytes of its
    /// parts. A build with both, an engine with a Rust API that hosts the advanced plane, has one
    /// null function to tell three forms apart by, and its subscribers' sinks take a tag word.
    /// Turned red by a form that adds a tag word to either sink where one other form is built.
    #[test]
    fn a_plain_sink_is_as_large_as_its_parts() {
        #[cfg(not(all(feature = "shared-sinks", feature = "column-sides")))]
        {
            assert_eq!(
                core::mem::size_of::<SubscriberSink>(),
                core::mem::size_of::<PlainCallback<SampleMarshal>>()
            );
            assert_eq!(
                core::mem::size_of::<LivelinessSink>(),
                core::mem::size_of::<PlainCallback<LivelinessMarshal>>()
            );
        }
        assert_eq!(
            core::mem::size_of::<MatchingSink>(),
            core::mem::size_of::<PlainCallback<MatchingMarshal>>()
        );
    }

    /// Without `shared-sinks` a subscriber's, a liveliness subscriber's and a matching listener's
    /// sinks have no shared form: each binding below names every form its sink has (a side
    /// subscription's route with `column-sides`), so the build that turns it red is one that keeps
    /// a shared form without the feature (it no longer compiles).
    #[cfg(not(feature = "shared-sinks"))]
    #[test]
    fn without_shared_sinks_a_sink_has_its_plain_form_alone() {
        unsafe fn note(_context: *mut core::ffi::c_void, _sample: &SampleRef<'_>) {}
        unsafe fn told(_context: *mut core::ffi::c_void, _matching: bool) {}
        unsafe fn heard(_context: *mut core::ffi::c_void, _sample: LivelinessSample<'_>) {}
        let context = 0x2a_usize as *mut core::ffi::c_void;
        // SAFETY: no function is called, and no sink is given a drop.
        let subscriber = unsafe { SubscriberSink::raw(note, context, None) };
        // SAFETY: as above.
        let tokens = unsafe { LivelinessSink::raw(heard, context, None) };
        // SAFETY: as above.
        let matching = unsafe { MatchingSink::raw(told, context, None) };
        #[cfg(not(feature = "column-sides"))]
        let SubscriberSink::Plain(plain) = &subscriber;
        #[cfg(feature = "column-sides")]
        let SubscriberSink::Plain(plain) = &subscriber
        else {
            panic!("a raw sink is plain")
        };
        assert_eq!(plain.context as usize, 0x2a, "the plain form's context");
        #[cfg(not(feature = "column-sides"))]
        let LivelinessSink::Plain(plain) = &tokens;
        #[cfg(feature = "column-sides")]
        let LivelinessSink::Plain(plain) = &tokens
        else {
            panic!("a raw sink is plain")
        };
        assert_eq!(plain.context as usize, 0x2a, "the plain form's context");
        let MatchingSink::Plain(plain) = &matching;
        assert_eq!(plain.context as usize, 0x2a, "the plain form's context");
    }

    /// A callback given as a Rust function is called with its own context, and its drop runs
    /// once, with that context, when the sink is let go of. Turned red by a raw function called
    /// through another marshal, or a drop run twice, with another context, or not at all.
    #[test]
    fn a_raw_sink_is_called_with_its_context_and_dropped_once() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::reliability::Reliability;
        use wz_session_core::sample::SampleKind;
        static CALLED: AtomicUsize = AtomicUsize::new(0);
        static DROPPED: AtomicUsize = AtomicUsize::new(0);
        unsafe fn note(context: *mut core::ffi::c_void, _sample: &SampleRef<'_>) {
            CALLED.store(context as usize, Ordering::SeqCst);
        }
        unsafe fn dropped(context: *mut core::ffi::c_void) {
            assert_eq!(context as usize, 0x7a, "the sink's context");
            DROPPED.fetch_add(1, Ordering::SeqCst);
        }
        let context = 0x7a_usize as *mut core::ffi::c_void;
        // SAFETY: both functions read only what they are handed, from any thread.
        let sink = unsafe { SubscriberSink::raw(note, context, Some(dropped)) };
        let sample = SampleRef::new("demo/raw", b"", SampleKind::Put, Reliability::Reliable);
        sink.call_ref(&sample, true);
        assert_eq!(
            CALLED.load(Ordering::SeqCst),
            0x7a,
            "called with its context"
        );
        assert_eq!(DROPPED.load(Ordering::SeqCst), 0, "not dropped while held");
        drop(sink);
        assert_eq!(DROPPED.load(Ordering::SeqCst), 1, "dropped once");
    }

    /// The port's callback set is its sink: a sample callback made as a Rust function is handed
    /// the sample and the choice of timestamp as the sink's own call is, and let go of once; one
    /// made as a side subscription routes to its row and side, which a callback does not. Turned
    /// red by the set's `hand` dropping the timestamp choice, or by a made form that is another.
    #[test]
    fn the_port_set_hands_and_makes_its_sinks_as_the_sink_does() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::callbacks::{AbiCallbacks, SampleCallback};
        use wz_session_core::reliability::Reliability;
        use wz_session_core::sample::SampleKind;
        static SHOWN: AtomicUsize = AtomicUsize::new(2);
        static CONTEXT: AtomicUsize = AtomicUsize::new(0);
        static DROPPED: AtomicUsize = AtomicUsize::new(0);
        unsafe fn note(context: *mut core::ffi::c_void, sample: &SampleRef<'_>) {
            CONTEXT.store(context as usize, Ordering::SeqCst);
            SHOWN.store(usize::from(sample.timestamp.is_some()), Ordering::SeqCst);
        }
        unsafe fn dropped(_context: *mut core::ffi::c_void) {
            DROPPED.fetch_add(1, Ordering::SeqCst);
        }
        type Sample = <PortCallbacks as AbiCallbacks>::Sample;
        let context = 0x5c_usize as *mut core::ffi::c_void;
        // SAFETY: both functions read only what they are handed, from any thread.
        let made = unsafe { <Sample as MadeSample>::raw(note, context, Some(dropped)) };
        let mut sample = SampleRef::new("demo/set", b"p", SampleKind::Put, Reliability::Reliable);
        sample.timestamp = Some((7, &[1u8, 2][..]));
        for shows in [false, true] {
            SHOWN.store(2, Ordering::SeqCst);
            made.hand(&sample, shows);
            assert_eq!(
                SHOWN.load(Ordering::SeqCst),
                usize::from(shows),
                "shown {shows}"
            );
        }
        assert_eq!(
            CONTEXT.load(Ordering::SeqCst),
            0x5c,
            "called with its context"
        );
        #[cfg(feature = "column-sides")]
        {
            assert_eq!(
                PortSample::column_route(&made),
                None,
                "a callback routes nowhere"
            );
            let row = EntityRow::from_bits(0x11);
            let side = <Sample as MadeSample>::column(row, column::Side::Heartbeat);
            assert_eq!(
                PortSample::column_route(&side),
                Some(ColumnRoute {
                    row,
                    side: column::Side::Heartbeat
                }),
                "a side subscription routes to its row and side"
            );
        }
        assert_eq!(DROPPED.load(Ordering::SeqCst), 0, "not dropped while held");
        drop(made);
        assert_eq!(DROPPED.load(Ordering::SeqCst), 1, "dropped once");
    }

    /// A liveliness closure is called as a subscriber's: a C one through its marshal, not at all
    /// with no function, and a Rust function with its own context; each let go of once. Turned red
    /// by a liveliness sink that calls a closure given no function, or drops one twice.
    #[test]
    fn a_plain_liveliness_sink_calls_as_its_constructor_said() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::declare::liveliness_sample::LivelinessSampleKind;
        static MARSHALLED: AtomicUsize = AtomicUsize::new(0);
        static RAW: AtomicUsize = AtomicUsize::new(0);
        static DROPPED: AtomicUsize = AtomicUsize::new(0);
        unsafe fn marshal(
            _call: CCall,
            _context: *mut core::ffi::c_void,
            sample: LivelinessSample<'_>,
        ) {
            MARSHALLED.fetch_add(sample.keyexpr.len(), Ordering::SeqCst);
        }
        unsafe extern "C" fn program(
            _argument: *const core::ffi::c_void,
            _context: *mut core::ffi::c_void,
        ) {
        }
        unsafe extern "C" fn dropped(_context: *mut core::ffi::c_void) {
            DROPPED.fetch_add(1, Ordering::SeqCst);
        }
        unsafe fn raw(context: *mut core::ffi::c_void, _sample: LivelinessSample<'_>) {
            RAW.store(context as usize, Ordering::SeqCst);
        }
        let sample = LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: "demo/live",
            token_id: 1,
        };
        let context = 0x4c_usize as *mut core::ffi::c_void;
        // SAFETY: every function here reads only what it is handed, from any thread.
        let called =
            unsafe { LivelinessSink::c(marshal, Some(program), context, Some(dropped), None) };
        called.call(sample);
        assert_eq!(MARSHALLED.load(Ordering::SeqCst), 9, "through the marshal");
        drop(called);
        assert_eq!(DROPPED.load(Ordering::SeqCst), 1, "its C drop, once");

        // SAFETY: as above; with no function the marshal is never called.
        let silent = unsafe { LivelinessSink::c(marshal, None, context, Some(dropped), None) };
        silent.call(sample);
        assert_eq!(
            MARSHALLED.load(Ordering::SeqCst),
            9,
            "no call with no function"
        );
        drop(silent);
        assert_eq!(DROPPED.load(Ordering::SeqCst), 2, "dropped even so");

        // SAFETY: `raw` reads only what it is handed, from any thread; nothing is dropped.
        let rust = unsafe { LivelinessSink::raw(raw, context, None) };
        rust.call(sample);
        assert_eq!(RAW.load(Ordering::SeqCst), 0x4c, "called with its context");
        drop(rust);
        assert_eq!(DROPPED.load(Ordering::SeqCst), 2, "no drop was given");
    }

    /// A declaration followed by an empty rest names the key as the declaration of the whole key
    /// does: the same id and no rest on the wire, the same declaration and row. Turned red by an
    /// empty tail that writes a rest of no bytes, which a peer reads as a key of its own.
    #[test]
    fn an_empty_tail_is_named_on_the_wire_as_the_whole_key() {
        let key = "demo/x";
        let tail = WireKey::aliased_tail(5, 0);
        let whole = WireKey::aliased_whole(5);
        assert_eq!(tail.names_in(key), whole.names_in(key));
        assert_eq!(
            whole.names_in(key),
            (5, None),
            "the declaration covers it all"
        );
        assert_eq!(tail.declared(), whole.declared());
        assert_eq!(
            WireKey::aliased_tail(5, 2).names_in(key),
            (5, Some("/x")),
            "CONTROL: a tail of bytes names them"
        );
    }

    /// A C matching closure is called through its marshal with its own function and context, not
    /// at all with no function, and let go of once: its C drop, then what was held with it, in
    /// that order. Turned red by a matching sink that calls past its marshal, calls a closure
    /// given no function, or lets its parts go twice or out of order.
    #[test]
    fn a_c_matching_sink_calls_through_its_marshal_and_lets_go_once() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        static MARSHALLED: AtomicUsize = AtomicUsize::new(0);
        static ORDER: AtomicUsize = AtomicUsize::new(0);
        static DROPPED_AT: AtomicUsize = AtomicUsize::new(0);
        static THEN_AT: AtomicUsize = AtomicUsize::new(0);
        unsafe fn marshal(call: CCall, context: *mut core::ffi::c_void, matching: bool) {
            assert_eq!(
                call as *const () as usize, program as *const () as usize,
                "the program's own function"
            );
            assert_eq!(context as usize, 0x6d, "its own context");
            MARSHALLED.fetch_add(1 + usize::from(matching), Ordering::SeqCst);
        }
        unsafe extern "C" fn program(
            _argument: *const core::ffi::c_void,
            _context: *mut core::ffi::c_void,
        ) {
        }
        unsafe extern "C" fn dropped(_context: *mut core::ffi::c_void) {
            DROPPED_AT.store(ORDER.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        }
        unsafe fn then(_at: *mut core::ffi::c_void) {
            THEN_AT.store(ORDER.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        }
        let context = 0x6d_usize as *mut core::ffi::c_void;
        // SAFETY: every function here reads only what it is handed, from any thread.
        let called = unsafe {
            MatchingSink::c(
                marshal,
                Some(program),
                context,
                Some(dropped),
                Some(LetGo::new(then, core::ptr::null_mut())),
            )
        };
        called.call(true);
        assert_eq!(MARSHALLED.load(Ordering::SeqCst), 2, "through the marshal");
        assert_eq!(
            DROPPED_AT.load(Ordering::SeqCst),
            0,
            "not let go while held"
        );
        drop(called);
        assert_eq!(
            (
                DROPPED_AT.load(Ordering::SeqCst),
                THEN_AT.load(Ordering::SeqCst)
            ),
            (1, 2),
            "its C drop, then what was held with it, once each"
        );
        // SAFETY: as above; with no function the marshal is never called.
        let silent = unsafe { MatchingSink::c(marshal, None, context, None, None) };
        silent.call(true);
        assert_eq!(
            MARSHALLED.load(Ordering::SeqCst),
            2,
            "no call with no function"
        );
    }

    #[test]
    fn an_engine_that_limits_nothing_refuses_a_set_and_passes_none() {
        assert_eq!(
            LinksNotHonoured::unless_unrestricted(LinkRestriction::Any),
            Ok(())
        );
        let one = LinkRestriction::only([1]).expect("one slot");
        assert_eq!(
            LinksNotHonoured::unless_unrestricted(one),
            Err(LinksNotHonoured)
        );
        assert_eq!(
            LinksNotHonoured::unless_unruled(EntityLinks::ANY),
            Ok(()),
            "a statement of no rule is its set's to judge"
        );
        // A set is carried whole, or refused where the build keeps none: never as every link.
        assert_eq!(
            LinksNotHonoured::carried(LinkRestriction::Any),
            Ok(EntityLinks::ANY)
        );
        match LinksNotHonoured::carried(one) {
            Ok(carried) => assert_eq!(carried.set(), one),
            Err(refused) => {
                assert_eq!(refused, LinksNotHonoured);
                assert_eq!(core::mem::size_of::<EntityLinks>(), 0);
            }
        }
        assert_eq!(
            FanoutError::from(LinksNotHonoured),
            FanoutError::NotHonoured(StatementNotHonoured::Links)
        );
    }

    /// An engine that reads no rule refuses a statement of one, over a set or over every link,
    /// as it refuses a set it cannot honour. Turned red by `LinksNotHonoured::unless_unruled`
    /// reading the set.
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn an_engine_that_reads_no_rule_refuses_one_whatever_its_set() {
        use wz_session_core::link_restriction::LinkRule;
        let rule = LinkRule::of_bits(LinkRule::PATH_AND_PEERS, false).expect("a rule");
        for set in [
            LinkRestriction::only([1]).expect("one slot"),
            LinkRestriction::Any,
        ] {
            assert_eq!(
                LinksNotHonoured::unless_unruled(EntityLinks::ruled(set, rule)),
                Err(LinksNotHonoured)
            );
        }
    }

    /// Each statement of a publish and of a query is refused by its own name, the defaults are
    /// no statement, and a statement is refused even when another one is not made.
    #[test]
    fn each_statement_is_refused_by_its_name_and_the_defaults_pass() {
        use wz_session_core::admission_retry::AdmissionRetry;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::query_parts::QueryAsk;

        let one = LinkRestriction::only([1]).expect("one slot");
        let retry = AdmissionRetry::new(2, 5_000).expect("a further pass");
        assert_eq!(
            StatementNotHonoured::of_publish(&PublishOptions::put()),
            Ok(())
        );
        assert_eq!(
            StatementNotHonoured::of_publish(&PublishOptions::put().with_links(one)),
            Err(StatementNotHonoured::Links)
        );
        assert_eq!(
            StatementNotHonoured::of_publish(&PublishOptions::put().with_admission_retry(retry)),
            Err(StatementNotHonoured::AdmissionRetry)
        );
        assert_eq!(
            StatementNotHonoured::of_publish(&PublishOptions::put().with_atomic_tx()),
            Err(StatementNotHonoured::AtomicTx)
        );
        let node = wz_session_core::session_zid::SessionZid::new(&[0xc7]).expect("a zid");
        assert_eq!(
            StatementNotHonoured::of_publish(&PublishOptions::put().with_target_peer(node)),
            Err(StatementNotHonoured::TargetPeer)
        );
        #[cfg(feature = "publish-targets")]
        {
            let ids = [[0xc7; 16]];
            let nodes = wz_session_core::peer_target::TargetNodes::new(&ids).expect("one node");
            let addressed = PublishOptions::put().with_target_nodes(nodes);
            assert_eq!(
                StatementNotHonoured::of_publish(&addressed),
                Err(StatementNotHonoured::TargetNodes)
            );
            assert_eq!(
                StatementNotHonoured::of_nodes(&addressed),
                Err(StatementNotHonoured::TargetNodes)
            );
        }
        assert_eq!(
            StatementNotHonoured::of_nodes(&PublishOptions::put().with_target_peer(node)),
            Ok(()),
            "one node is no set"
        );
        assert_eq!(StatementNotHonoured::of_query(&QueryAsk::PLAIN), Ok(()));
        assert_eq!(
            StatementNotHonoured::of_query(&QueryAsk {
                links: one,
                ..QueryAsk::PLAIN
            }),
            Err(StatementNotHonoured::Links)
        );
        assert_eq!(
            StatementNotHonoured::of_query(&QueryAsk {
                target_peer: Some(node),
                ..QueryAsk::PLAIN
            }),
            Err(StatementNotHonoured::TargetPeer)
        );
        assert_eq!(
            FanoutError::from(StatementNotHonoured::AtomicTx),
            FanoutError::NotHonoured(StatementNotHonoured::AtomicTx)
        );
    }

    /// A fallback of a publish's node to its groups and a report of its sends are refused by an
    /// engine that honours no statement, the fallback under the address it widens, and by one that
    /// addresses a node but sends to its link alone, the report by its own name; a publish
    /// addressed to one node with no fallback passes the second. Turned red by `of_publish`
    /// passing a publish whose only statement is its report, or by `of_fallback_or_report`
    /// passing a fallback.
    #[test]
    fn a_publishs_fallback_and_report_are_refused_by_an_engine_that_sends_neither() {
        use alloc::string::ToString;
        use wz_session_core::link_report::{LinkOutcome, LinkReport};
        use wz_session_core::link_restriction::LinkSlot;
        use wz_session_core::peer_target::NodeFallback;
        use wz_session_core::publish_options::PublishOptions;
        #[derive(Debug)]
        struct Nothing;
        impl LinkReport for Nothing {
            fn note(
                &self,
                _: Option<LinkSlot>,
                _: Option<&wz_session_core::session_zid::SessionZid>,
                _: LinkOutcome,
            ) -> Option<usize> {
                None
            }
            fn settle(&self, _: usize, _: LinkOutcome) {}
        }
        let report = Nothing;
        let node = wz_session_core::session_zid::SessionZid::new(&[0xc7]).expect("a zid");
        let addressed = PublishOptions::put().with_target_peer(node);
        let fallback = addressed.clone().with_node_fallback(NodeFallback::Groups);
        let reported = PublishOptions::put().with_link_report(&report);
        assert_eq!(
            StatementNotHonoured::of_fallback_or_report(&PublishOptions::put()),
            Ok(()),
            "CONTROL"
        );
        assert_eq!(
            StatementNotHonoured::of_fallback_or_report(&addressed),
            Ok(())
        );
        assert_eq!(
            StatementNotHonoured::of_fallback_or_report(&fallback),
            Err(StatementNotHonoured::TargetPeer)
        );
        assert_eq!(
            StatementNotHonoured::of_fallback_or_report(&reported),
            Err(StatementNotHonoured::LinkReport)
        );
        assert_eq!(
            StatementNotHonoured::of_publish(&fallback),
            Err(StatementNotHonoured::TargetPeer)
        );
        assert_eq!(
            StatementNotHonoured::of_publish(&reported),
            Err(StatementNotHonoured::LinkReport)
        );
        assert_ne!(
            StatementNotHonoured::LinkReport.to_string(),
            StatementNotHonoured::TargetPeer.to_string()
        );
    }

    /// A set of nodes the engine does not address and one it could not reach whole read apart:
    /// the first names the policy, the second the nodes it left unsent. Turned red by the two
    /// refusals sharing one text.
    #[cfg(feature = "publish-targets")]
    #[test]
    fn a_set_not_honoured_and_a_set_not_reached_read_apart() {
        let lacking = alloc::format!("{}", StatementNotHonoured::TargetNodes);
        let unreached = alloc::format!("{}", StatementNotHonoured::NodesUnreached);
        assert!(lacking.contains("targeted-publication"), "{lacking}");
        assert!(unreached.contains("sent to none"), "{unreached}");
        assert_ne!(lacking, unreached);
    }

    #[test]
    fn a_literal_key_names_no_declaration() {
        assert!(WireKey::literal().is_literal());
        assert!(!WireKey::aliased_whole(3).is_literal());
    }

    /// A key names the declaration of its entity's own key apart from what goes on the wire, and
    /// keeps it through `keeping`. Turned red by a `with_own` that writes the wire's id, or by a
    /// `keeping` that drops it.
    #[test]
    fn a_key_names_its_entitys_own_declaration_apart_from_the_wire() {
        use wz_session_core::session_tables::KeyexprRef;
        let row = wz_session_core::slot_map::Handle::from_bits(
            core::num::NonZeroU32::new(0x0004_0001).expect("not zero"),
        );
        assert_eq!(WireKey::literal().own_declaration(), 0);
        assert_eq!(WireKey::literal().own_declared(), KeyexprRef::default());
        let key = WireKey::literal().with_own(KeyexprRef { id: 5, row });
        assert!(key.is_literal(), "the wire still names no declaration");
        assert_eq!(key.own_declaration(), 5);
        assert_eq!(key.own_declared(), KeyexprRef { id: 5, row });
        #[cfg(feature = "key-anchors")]
        {
            let kept = key.keeping(crate::lodge::Kept::shared(Arc::new(())));
            assert_eq!(kept.own_declared(), KeyexprRef { id: 5, row });
        }
    }

    /// A key that hands its entity's record a hold names the hold's declaration at its row and
    /// says it hands it; one named by `with_own` hands nothing, and neither does a hold that holds
    /// nothing.
    ///
    /// # Control
    ///
    /// A `handing_own` that leaves `own_handed` unset reds the first `hands_own`; a `with_own`
    /// after it that keeps the mark reds the second; one that marks a hold of no row reds the last.
    #[test]
    fn a_key_hands_its_record_the_hold_it_names_and_only_a_hold_that_holds() {
        use wz_session_core::session_tables::KeyexprRef;
        let row = wz_session_core::slot_map::Handle::from_bits(
            core::num::NonZeroU32::new(0x0003_0002).expect("not zero"),
        )
        .expect("a row's bits");
        let hold = KeyHold::taken(5, row);
        let key = WireKey::literal().handing_own(&hold);
        assert!(key.hands_own(), "the hold is handed");
        assert_eq!(
            key.own_declared(),
            KeyexprRef {
                id: 5,
                row: Some(row)
            }
        );
        let named = key.with_own(KeyexprRef::by_id(5));
        assert!(
            !named.hands_own(),
            "a declaration named alone is not handed"
        );
        hold.outlived_its_session();
        let empty = KeyHold::taken(6, row).unheld();
        assert!(!WireKey::literal().handing_own(&empty).hands_own());
        assert_eq!(
            WireKey::literal().handing_own(&empty).own_declared(),
            KeyexprRef::by_id(6)
        );
    }

    /// A key named in its place states the declaration as `with_own` and `handing_own_at` do:
    /// handed only where asked and named at a row, and a later naming replaces the earlier.
    ///
    /// # Control
    ///
    /// An `own_in_place` that ignores `handed` reds the second `hands_own`; one that hands a
    /// declaration of no row reds the third; one that leaves `own` unwritten reds the first
    /// `own_declared`.
    #[test]
    fn a_key_named_in_place_hands_only_a_declaration_at_a_row_when_asked() {
        use wz_session_core::session_tables::KeyexprRef;
        let row = wz_session_core::slot_map::Handle::from_bits(
            core::num::NonZeroU32::new(0x0002_0003).expect("not zero"),
        )
        .expect("a row's bits");
        let at_row = KeyexprRef {
            id: 7,
            row: Some(row),
        };
        let mut key = WireKey::literal();
        key.own_in_place(at_row, true);
        assert_eq!(key.own_declared(), at_row);
        assert!(key.hands_own(), "asked, at a row: handed");
        key.own_in_place(at_row, false);
        assert!(!key.hands_own(), "not asked: named alone");
        key.own_in_place(KeyexprRef::by_id(8), true);
        assert!(!key.hands_own(), "no row: nothing to hand");
        assert_eq!(key.own_declared(), KeyexprRef::by_id(8));
        assert!(key.is_literal(), "the wire still names no declaration");
    }

    /// A key names its declaration with the row its holder gave, kept through `keeping` and
    /// `with_own`, and with none when no holder gave one. Turned red by a key that drops the row
    /// it was given, or by a `declared` that names another id than the wire's.
    #[test]
    fn a_key_names_its_declaration_with_the_row_its_holder_gave() {
        use wz_session_core::session_tables::KeyexprRef;
        let row = wz_session_core::slot_map::Handle::from_bits(
            core::num::NonZeroU32::new(0x0003_0002).expect("not zero"),
        );
        assert_eq!(WireKey::literal().declared(), KeyexprRef::default());
        assert_eq!(WireKey::aliased_whole(7).declared(), KeyexprRef::by_id(7));
        let key = WireKey::aliased_tail(7, 0)
            .at_row(row)
            .with_own(KeyexprRef::by_id(5));
        assert_eq!(key.declared(), KeyexprRef { id: 7, row });
        #[cfg(feature = "key-anchors")]
        {
            let kept = key.keeping(crate::lodge::Kept::shared(Arc::new(())));
            assert_eq!(kept.declared(), KeyexprRef { id: 7, row });
        }
    }

    /// A tail is read against the key the wire key is handed with: the end of it, of the length
    /// the key was made with, and the whole key under no declaration when the key cannot give it
    /// (shorter, or cut inside a character).
    ///
    /// # Control
    ///
    /// A `names_in` that reads the tail from the front of the key reds the first assertion; one
    /// that cuts a key it cannot give reds the "shorter" and "cut inside a character" ones.
    #[test]
    fn a_tail_is_the_end_of_the_key_it_is_handed_with() {
        let key = WireKey::aliased_tail(9, "/rest".len());
        assert_eq!(key.names_in("demo/data/rest"), (9, Some("/rest")));
        assert_eq!(key.names_in("abc"), (0, Some("abc")), "shorter");
        assert_eq!(
            key.names_in("a/\u{d55c}\u{ae00}"),
            (0, Some("a/\u{d55c}\u{ae00}")),
            "cut inside a character"
        );
        assert_eq!(WireKey::aliased_tail(9, 0).names_in("demo/data"), (9, None));
        assert_eq!(
            WireKey::literal().names_in("demo/data"),
            (0, Some("demo/data"))
        );
    }

    /// A rest that lies in what the key keeps is lent, not copied, to the key; keeping something
    /// else instead copies it first, so it never outlives what it lay in.
    ///
    /// # Control
    ///
    /// A key that copies the rest it is given reds the first assertion; a `keeping` that leaves
    /// the rest lent reds the last.
    #[cfg(feature = "key-anchors")]
    #[test]
    fn a_kept_rest_is_lent_to_the_key() {
        let text: Arc<String> = Arc::new(String::from("demo/data/rest"));
        let rest = text.get("demo/data".len()..).expect("the rest of the key");
        // SAFETY: `rest` lies in the string the keep counts, which nothing changes.
        let key = unsafe { WireKey::aliased_in(9, rest, crate::lodge::Kept::shared(text.clone())) };
        assert_eq!(
            key.names_in("demo/data/rest").1.map(str::as_ptr),
            Some(rest.as_ptr()),
            "lent"
        );
        assert_eq!(key.names_in("demo/data/rest"), (9, Some("/rest")));
        let other: Arc<dyn Send + Sync> = Arc::new(());
        let rekept = key.keeping(crate::lodge::Kept::shared(other));
        assert_eq!(rekept.names_in("demo/data/rest"), (9, Some("/rest")));
        assert_ne!(
            rekept.names_in("demo/data/rest").1.map(str::as_ptr),
            Some(rest.as_ptr()),
            "keeping something else copies the rest first"
        );
    }

    /// A kept anchor lives as long as the key, and as what the key kept once it is let go of,
    /// until that is dropped. Turned red by an `into_anchor` that leaves the anchor behind with
    /// the key.
    #[cfg(feature = "key-anchors")]
    #[test]
    fn a_kept_anchor_lives_until_what_the_key_kept_is_dropped() {
        let anchor: Arc<dyn Send + Sync> = Arc::new(());
        let key = WireKey::aliased(7, Some(String::from("rest")))
            .keeping(crate::lodge::Kept::shared(anchor.clone()));
        assert_eq!(Arc::strong_count(&anchor), 2);
        let kept = key.into_anchor();
        assert_eq!(Arc::strong_count(&anchor), 2, "what the key kept keeps it");
        drop(kept);
        assert_eq!(Arc::strong_count(&anchor), 1);
    }

    /// A key let go of lets go, once, of what it keeps and of the text its rest is lent from, and
    /// a key whose anchor was taken from it lets go of nothing more.
    ///
    /// # Control
    ///
    /// A drop of the key that leaves its keep behind reds the first count; one that lets the keep
    /// go twice, or a taken anchor go again, reds the counts after it.
    #[cfg(feature = "key-anchors")]
    #[test]
    fn a_kept_object_goes_once_with_its_key() {
        let anchor: Arc<dyn Send + Sync> = Arc::new(());
        let key = WireKey::aliased(7, Some(String::from("/rest")))
            .keeping(crate::lodge::Kept::shared(anchor.clone()));
        drop(key);
        assert_eq!(Arc::strong_count(&anchor), 1, "the key let its keep go");

        let text: Arc<String> = Arc::new(String::from("demo/data/rest"));
        let rest = text.get("demo/data".len()..).expect("the rest of the key");
        // SAFETY: `rest` lies in the string the keep counts, which nothing changes.
        let key = unsafe { WireKey::aliased_in(9, rest, crate::lodge::Kept::shared(text.clone())) };
        assert_eq!(Arc::strong_count(&text), 2);
        drop(key);
        assert_eq!(Arc::strong_count(&text), 1, "the text the rest lay in");

        let key = WireKey::aliased_whole(3).keeping(crate::lodge::Kept::shared(anchor.clone()));
        let kept = key.into_anchor();
        assert_eq!(
            Arc::strong_count(&anchor),
            2,
            "only what the key kept holds it"
        );
        drop(kept);
        assert_eq!(Arc::strong_count(&anchor), 1);
    }

    /// A key with a rest of its own lets the rest go in its own drop; a build that owns no rest
    /// has no drop (`a_key_holds_no_text_of_its_own_where_no_abi_makes_one`).
    ///
    /// # Control
    ///
    /// Taking the `Drop` of `WireKey` off a build with `owned-key-rests` reds the assertion.
    #[cfg(feature = "owned-key-rests")]
    #[test]
    fn an_owned_rest_goes_with_its_key() {
        assert!(core::mem::needs_drop::<WireKey>());
        let key = WireKey::aliased(7, Some(String::from("/rest")));
        assert_eq!(key.names_in("demo/x"), (7, Some("/rest")));
        drop(key);
    }

    /// A build in which no ABI keeps an anchor makes one of no size, so the row of every entity,
    /// which holds one, is no larger for it, and a key holds nothing but its name. Turned red by
    /// an anchor or a key that keeps an object's place in a build without `key-anchors`.
    #[cfg(not(feature = "key-anchors"))]
    #[test]
    fn an_anchor_is_of_no_size_where_no_abi_keeps_one() {
        assert_eq!(core::mem::size_of::<KeyAnchor>(), 0);
        let named = WireKey::aliased_tail(7, "/rest".len());
        assert_eq!(named.names_in("demo/rest"), (7, Some("/rest")));
        let anchor = named.into_anchor();
        assert_eq!(core::mem::size_of_val(&anchor), 0);
    }

    /// A build in which no ABI makes a rest of its own names a key by a declaration and a length
    /// alone: a key has nothing to let go of, so no row, call or put that holds one carries a drop
    /// of it, and its rest is read where the key it is handed with lies.
    ///
    /// # Control
    ///
    /// An owned rest built without `owned-key-rests` (the variant's `cfg` taken off) reds the
    /// first assertion; an `aliased_whole` that names a rest reds the second.
    #[cfg(not(feature = "owned-key-rests"))]
    #[test]
    fn a_key_holds_no_text_of_its_own_where_no_abi_makes_one() {
        assert!(
            !core::mem::needs_drop::<WireKey>(),
            "a key holds nothing to let go of"
        );
        assert_eq!(WireKey::aliased_whole(7).names_in("demo/rest"), (7, None));
        let key = "demo/rest";
        let named = WireKey::aliased_tail(7, "/rest".len());
        assert_eq!(
            named.names_in(key).1.map(str::as_ptr),
            key.get("demo".len()..).map(str::as_ptr),
            "the rest is read where the key lies"
        );
    }

    /// A rest of its own, which an ABI whose rest lies in no key handed beside it makes, is named
    /// whatever key the wire key is read against, and is the copy the key was given, moved in and
    /// not copied again; a key given no rest names the declaration whole, as `aliased_whole`
    /// does.
    ///
    /// # Control
    ///
    /// An `aliased` that copies the rest it is given reds the pointer assertion; one that drops
    /// it reds the first.
    #[cfg(feature = "owned-key-rests")]
    #[test]
    fn an_owned_rest_is_named_as_the_key_was_given_it() {
        let rest = String::from("/rest");
        let at = rest.as_ptr();
        let key = WireKey::aliased(7, Some(rest));
        assert_eq!(key.names_in("demo/other"), (7, Some("/rest")));
        assert_eq!(key.names_in("demo/other").1.map(str::as_ptr), Some(at));
        assert_eq!(
            WireKey::aliased(7, None).names_in("demo/x"),
            WireKey::aliased_whole(7).names_in("demo/x")
        );
    }

    /// A session's count of a declaration's holders as a test keeps it: each hold taken and each
    /// given back, by the bits of its row, in order, up to four of each; it refuses every hold
    /// asked once `refuses` is set.
    #[derive(Default)]
    struct CountedHolds {
        retained: Rows,
        released: Rows,
        /// 0 takes every hold; 1 refuses as full; 2 as gone.
        refuses: core::sync::atomic::AtomicU8,
    }

    /// Up to four rows, as the bits of their handles, in the order they were written.
    #[derive(Default)]
    struct Rows {
        rows: [core::sync::atomic::AtomicU32; 4],
        len: core::sync::atomic::AtomicUsize,
    }

    impl Rows {
        fn push(&self, row: wz_session_core::session_tables::KeyexprHandle) {
            let at = self.len.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
            self.rows[at].store(row.to_bits().get(), core::sync::atomic::Ordering::SeqCst);
        }

        fn read(&self) -> alloc::vec::Vec<u32> {
            let len = self.len.load(core::sync::atomic::Ordering::SeqCst);
            self.rows[..len]
                .iter()
                .map(|row| row.load(core::sync::atomic::Ordering::SeqCst))
                .collect()
        }
    }

    impl CountedHolds {
        fn refuse(&self, why: HoldRefused) {
            let code = match why {
                HoldRefused::Full => 1,
                HoldRefused::Gone => 2,
            };
            self.refuses
                .store(code, core::sync::atomic::Ordering::SeqCst);
        }
    }

    impl KeyHolds for CountedHolds {
        fn release_keyexpr(&self, row: wz_session_core::session_tables::KeyexprHandle) {
            self.released.push(row);
        }

        fn retain_keyexpr(
            &self,
            row: wz_session_core::session_tables::KeyexprHandle,
        ) -> Result<(), HoldRefused> {
            match self.refuses.load(core::sync::atomic::Ordering::SeqCst) {
                1 => Err(HoldRefused::Full),
                2 => Err(HoldRefused::Gone),
                _ => {
                    self.retained.push(row);
                    Ok(())
                }
            }
        }

        // The double counts holds and keeps no tables, so no row declares a key.
        fn declared_prefix(
            &self,
            _row: wz_session_core::session_tables::KeyexprHandle,
            _key: &str,
        ) -> Option<(wz_session_core::wire_id::ExprId, usize)> {
            None
        }
    }

    /// The row of slot 4 at generation 1, as the bits of its handle.
    const ROW_BITS: u32 = 0x0001_0004;

    /// The row of slot 4 at generation 1.
    fn row() -> wz_session_core::session_tables::KeyexprHandle {
        core::num::NonZeroU32::new(ROW_BITS)
            .and_then(wz_session_core::session_tables::KeyexprHandle::from_bits)
            .expect("an index half that is not zero")
    }

    /// A hold shared is one more hold of the session's count, and each hold is given back once,
    /// by its row, to the session it is handed. Turned red by `KeyHold::share` taking no hold of
    /// the session (`retained` empty), or by `KeyHold::release` giving none back.
    #[test]
    fn a_hold_is_shared_and_given_back_once_to_its_session() {
        let session = CountedHolds::default();
        let named = KeyHold::taken(4, row());
        let shared = named.share(&session).expect("a count with room");
        assert_eq!(session.retained.read(), [ROW_BITS]);
        assert_eq!(shared.mapping_id(), 4);
        assert_eq!(shared.row(), Some(row()));
        shared.release(&session);
        assert_eq!(session.released.read(), [ROW_BITS]);
        named.release(&session);
        assert_eq!(session.released.read(), [ROW_BITS, ROW_BITS]);
    }

    /// A share past a full count is refused, and a copy of a declaration no longer held, or of a
    /// hold whose session is gone, holds nothing and gives nothing back: a hold given back by such
    /// a copy would let go of one another holder took. Turned red by a `KeyHold::share` that makes
    /// a copy past a full count (`Some`), or a copy that keeps a row its session took no hold of
    /// (`released` not empty).
    #[test]
    fn a_share_past_a_full_count_is_refused_and_an_unheld_copy_gives_nothing_back() {
        let session = CountedHolds::default();
        let named = KeyHold::taken(4, row());
        session.refuse(HoldRefused::Full);
        assert_eq!(named.share(&session), None, "no copy past a full count");
        session.refuse(HoldRefused::Gone);
        let gone = named
            .share(&session)
            .expect("a copy of what is no longer held");
        assert_eq!(gone.mapping_id(), 4, "the copy names the declaration");
        assert_eq!(gone.row(), None);
        let outlived = named.unheld();
        assert_eq!(outlived.row(), None);
        gone.release(&session);
        outlived.release(&session);
        assert!(session.retained.read().is_empty());
        assert!(session.released.read().is_empty());
        named.release(&session);
        assert_eq!(session.released.read(), [ROW_BITS], "CONTROL: the held one");
    }

    /// The hold a record's declaration is named by is the record's: a share of it is one more of the
    /// session's count, by its row, given back once, and naming it gives nothing back. Turned red
    /// by a `named_hold` that names another declaration or row, or one whose letting go gives a
    /// hold back.
    #[test]
    fn a_records_declaration_is_shared_by_its_row_and_its_named_hold_gives_nothing_back() {
        let session = CountedHolds::default();
        let own = OwnKey {
            row: row(),
            mapping: 4,
            prefix_len: 5,
            count: 0,
        };
        let named = own.named_hold();
        assert_eq!(
            (named.mapping_id(), named.row(), named.row_address()),
            (4, Some(row()), own.row_address())
        );
        let shared = named.share(&session).expect("a count with room");
        named.outlived_its_session();
        assert_eq!(session.retained.read(), [ROW_BITS]);
        assert!(
            session.released.read().is_empty(),
            "naming it gave nothing back"
        );
        shared.release(&session);
        assert_eq!(session.released.read(), [ROW_BITS], "the share's, once");
        assert_eq!(
            KeyView::literal("demo/key").own,
            None,
            "CONTROL: a literal names none"
        );
    }

    /// An engine's periodic jobs as a test counts them: the ids it gave and the jobs it stopped.
    #[derive(Default)]
    struct CountedJobs {
        started: core::sync::atomic::AtomicU64,
        stopped: core::sync::atomic::AtomicU64,
        refuses: bool,
    }

    impl Tickers for CountedJobs {
        fn start_ticker(&self, _period_ms: u64, _tick: Tick) -> Result<TickerId, Refusal> {
            if self.refuses {
                return Err(Refusal::NotBuilt);
            }
            Ok(self
                .started
                .fetch_add(1, core::sync::atomic::Ordering::SeqCst))
        }

        fn stop_ticker(&self, _id: TickerId) {
            self.stopped
                .fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        }
    }

    /// A holder that names its engine by its own type keeps it as that type, and its handle stops
    /// the job on drop as the port's object's does; a detached one leaves it running.
    #[test]
    fn a_job_on_an_engine_of_its_own_type_stops_with_its_handle() {
        use core::sync::atomic::Ordering;
        let jobs = Arc::new(CountedJobs::default());
        // SAFETY: the job's function reads no context and lets nothing go.
        let job = || unsafe { Tick::raw(goes_on, core::ptr::null_mut(), None) };
        let held: Ticker<Arc<CountedJobs>> =
            Ticker::start_on(Arc::clone(&jobs), 5, job()).expect("started");
        assert_eq!(Arc::strong_count(&jobs), 2, "the handle keeps the engine");
        drop(held);
        assert_eq!(jobs.stopped.load(Ordering::SeqCst), 1);
        assert_eq!(Arc::strong_count(&jobs), 1);

        Ticker::start_on(Arc::clone(&jobs), 5, job())
            .expect("started")
            .detach();
        assert_eq!(jobs.started.load(Ordering::SeqCst), 2);
        assert_eq!(
            jobs.stopped.load(Ordering::SeqCst),
            1,
            "a detached job is not stopped"
        );

        let object: Arc<dyn Tickers> = jobs.clone();
        drop(Ticker::start(object, 5, job()).expect("started"));
        assert_eq!(jobs.stopped.load(Ordering::SeqCst), 2);

        let refusing = Arc::new(CountedJobs {
            refuses: true,
            ..CountedJobs::default()
        });
        assert!(matches!(
            Ticker::start_on(refusing, 5, job()),
            Err(Refusal::NotBuilt)
        ));
    }

    /// The runs a raw job counts, and its drops.
    #[derive(Default)]
    struct RawRuns {
        runs: core::sync::atomic::AtomicUsize,
        drops: core::sync::atomic::AtomicUsize,
    }

    /// A raw job's run that reads nothing and goes on.
    unsafe fn goes_on(_context: *mut core::ffi::c_void) -> bool {
        true
    }

    /// A raw job's run: counted, and it goes on for its first two.
    unsafe fn counted_run(context: *mut core::ffi::c_void) -> bool {
        // SAFETY: the context is a `RawRuns` the test keeps past the job.
        let runs = unsafe { &*context.cast_const().cast::<RawRuns>() };
        runs.runs.fetch_add(1, core::sync::atomic::Ordering::SeqCst) < 2
    }

    /// A raw job's drop: counted.
    unsafe fn counted_drop(context: *mut core::ffi::c_void) {
        // SAFETY: as `counted_run`'s.
        let runs = unsafe { &*context.cast_const().cast::<RawRuns>() };
        runs.drops
            .fetch_add(1, core::sync::atomic::Ordering::SeqCst);
    }

    /// A raw job runs its function with its context each time it is called and is let go of once,
    /// when the job is dropped; shared for a task of its own, it is let go of with the last count
    /// of the closure and not before. Turned red by a drop that runs on each call, or by
    /// `into_shared` letting the raw job go when it wraps it.
    #[test]
    fn a_raw_job_runs_its_function_and_is_let_go_of_once() {
        use core::sync::atomic::Ordering;
        let counted = RawRuns::default();
        let context = core::ptr::from_ref(&counted)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        // SAFETY: `counted` stands past the job, and the two functions read it shared.
        let tick = unsafe { Tick::raw(counted_run, context, Some(counted_drop)) };
        assert!(tick.call(), "the first run goes on");
        assert!(tick.call(), "the second run goes on");
        assert!(!tick.call(), "the third run ends the job");
        assert_eq!(counted.runs.load(Ordering::SeqCst), 3);
        assert_eq!(counted.drops.load(Ordering::SeqCst), 0, "no run lets it go");
        drop(tick);
        assert_eq!(counted.drops.load(Ordering::SeqCst), 1);

        let counted = RawRuns::default();
        let context = core::ptr::from_ref(&counted)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        // SAFETY: as above.
        let shared = unsafe { Tick::raw(counted_run, context, Some(counted_drop)) }.into_shared();
        let second = Arc::clone(&shared);
        assert!(shared(), "the shared closure runs the raw job");
        drop(shared);
        assert_eq!(
            counted.drops.load(Ordering::SeqCst),
            0,
            "a count of the closure still holds the job"
        );
        drop(second);
        assert_eq!(counted.drops.load(Ordering::SeqCst), 1);
        assert_eq!(counted.runs.load(Ordering::SeqCst), 1);
    }

    /// A word job's run: counts its runs into the context and goes on while the word is odd.
    unsafe fn word_run(owner: *mut core::ffi::c_void, word: u64) -> bool {
        // SAFETY: the owner is a `RawRuns` the test keeps past the job.
        let runs = unsafe { &*owner.cast_const().cast::<RawRuns>() };
        runs.runs.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        word % 2 == 1
    }

    /// A job of an owner's about one of its parts names its owner as an owned job does and runs
    /// with the word it was made with. Turned red by a word job read as no owner's (the engine
    /// would then hold no column for it) or run with another word.
    #[test]
    fn a_word_job_names_its_owner_and_runs_with_its_word() {
        use core::sync::atomic::Ordering;
        let counted = RawRuns::default();
        let owner = core::ptr::from_ref(&counted)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        for (word, goes_on) in [(3, true), (4, false)] {
            // SAFETY: `counted` stands past the job, which reads it shared.
            let tick = unsafe { Tick::of_owner_word(word_run, owner, word) };
            assert_eq!(tick.owner(), Some(owner.cast_const()));
            assert_eq!(tick.call(), goes_on, "word {word}");
        }
        assert_eq!(counted.runs.load(Ordering::SeqCst), 2);
        assert_eq!(
            counted.drops.load(Ordering::SeqCst),
            0,
            "nothing to let go of"
        );
    }
}
