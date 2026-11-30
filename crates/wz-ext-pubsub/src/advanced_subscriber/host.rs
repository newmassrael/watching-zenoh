// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An advanced subscriber hosted on an engine's port: what declares its entities, asks its gets,
//! runs its two periodic jobs and takes it down, written over [`SessionEngine`] and nothing else.
//!
//! The host is generic over what holds the engine, `E` ([`EngineHolder`]): the port's object by
//! count by default, or a holder of an engine's own type, which an ABI built with one engine names
//! so that every call is resolved when the build is made and no table of all the session's
//! operations is made for the subscriber; an engine placed in its session's own memory is held by
//! its own holder, not by an `Arc`.
//!
//! The ordering machine ([`super::state`]) and the plans ([`super::plans`]) decide; this module
//! does what they ask. It names no runtime: the subscription, the liveliness subscriptions and the
//! detection token are the port's declarations, a get is the port's `get_on_wire` with its one
//! callback, and a periodic job is the port's ticker. So the same host runs on the
//! cooperative engine, where a tick is as late as the program is slow to step the session, and on
//! the tokio engine, where it is a task.
//!
//! # How a get ends
//!
//! The port hands a get one callback and drops it once, when the get is over: once its last leg
//! ended and its issue returned, or within the call for a get that reached nobody or was refused.
//! So the callback holds the get's record ([`RecoveryGet`]: a count of the subscriber, what the
//! machine does when the get ends, and the get's fan), and what the machine does when a get ends
//! (close its source's row, flush what it buffered) runs in its drop, exactly once, with no count
//! of the get's holders. The record lies in a row of the session's pending gets that the
//! subscriber's host lends ([`GetRows`]), the get's own context for its life, so the subscriber
//! keeps no table of gets of its own; a host that lends no rows has each record in a box. The row
//! goes back once the get is over and its issue has returned, so the fan the engine was handed
//! for the issue stands for all of it.
//!
//! # How a subscriber is taken down
//!
//! Dropping the handle retracts the entities in the order the tokio runtime's does, and in the
//! middle of them cancels the gets in flight, so that nothing arriving afterwards reaches the
//! application's callback, which the application may free the moment the handle is dropped. A
//! cancelled get's callbacks are dropped by the engine, and a dropped callback is a leg's end for
//! any reason, so the host sets `closing` first: a get that ends because it was cancelled does not
//! flush into a callback that is going away.
//!
//! The application's callbacks run with the machine locked, and the application may drop the
//! handle inside one of them. That teardown waits for no get: its thread holds the machine, which
//! every get's call takes, and may be inside a get's own call, below on its stack. Each get lets go
//! of the subscriber as its call ends, and a call that takes the machine after the teardown reads
//! `closing` under the lock and reaches nothing. Made anywhere else, the teardown waits until
//! every get's callback is dropped.
//!
//! This is the widest form (history, which implies recovery), the one a C ABI's option struct
//! asks for. A build that wants less links the machine and the plans alone.

use alloc::sync::Arc;
use core::ffi::c_void;
use core::fmt::Write as _;
use core::mem::{ManuallyDrop, MaybeUninit};
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use wz_capi_port::cancellation::{CancellableFan, CancellationToken, TokenRef};
use wz_capi_port::os;
use wz_capi_port::{
    EngineHolder, EntityOrder, EntityRow, LivelinessSink, Refusal, ReplyCallback, SessionEngine,
    SubscriberSink, Tick, TickerId, Tickers, WireKey,
};
use wz_session_core::caps;
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::locality::Locality;
use wz_session_core::query_mode::{ConsolidationMode, QueryTarget};
use wz_session_core::query_options::QueryOptionsOf;
use wz_session_core::reply_sink::ReplyView;
use wz_session_core::sample::EntityGlobalId;
use wz_session_core::sample_kind::SampleKind;
use wz_session_core::sink::SampleRef;
use wz_session_core::text_out::FixedText;

use super::options::AdvancedSubscriberOptions;
use super::plans::{
    heartbeat_number, parse_heartbeat_source, recovery_query_timeout_ms, AdvPublisherSource,
    GetParameters, RecoveredView,
};
use super::state::{
    Delivery, Miss, MissHandlers, OnSample, RecoveryRequest, SampleMissListener, SourceTag, State,
};
use crate::prelude::*;
use crate::sync::{lock_or_panic, CalledGuard, Mutex};

use wz_capi_port::lodge::{ByFns, Lodging, NoPlace, Strong, WeakRef};

/// Why declaring an advanced subscriber on an engine failed.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostError {
    /// The engine is closed, or does not carry what the subscriber needs in this build (a
    /// liveliness plane, a requesting end, periodic jobs); the text says which. A refusal and not
    /// a degradation: the caller asked for it, and a subscriber that quietly lacks it is the
    /// failure nobody can see from outside.
    Refused(&'static str),
    /// The session has handed out every declaration id it can put on the wire, so the
    /// subscription was not declared.
    IdsExhausted,
    /// A history bound was zero, which upstream refuses at construction.
    HistoryBoundZero {
        /// Which knob: `"max_samples"` or `"max_age"`.
        knob: &'static str,
    },
    /// The engine refused a declaration the subscriber is made of, for this cause.
    Declined(Refusal),
    /// The heap had no room for what the subscriber's callbacks and jobs share, so nothing was
    /// declared.
    NoRoom,
}

impl HostError {
    /// The engine's refusal of `what`, one of the declarations a subscriber is made of: a spent
    /// id space and a plane this build does not hold keep the names they had, and any other
    /// cause is carried as the engine gave it. A [`Declarer`] answers its engine's refusals so.
    pub fn of(what: &'static str) -> impl FnOnce(Refusal) -> Self {
        move |refused| match refused {
            Refusal::NoEntityId => Self::IdsExhausted,
            Refusal::NotBuilt => Self::Refused(what),
            other => Self::Declined(other),
        }
    }
}

impl core::fmt::Display for HostError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Refused(what) => write!(f, "the engine refused an advanced subscriber: {what}"),
            Self::IdsExhausted => {
                f.write_str("the session has handed out every 32-bit declaration id")
            }
            Self::HistoryBoundZero { knob } => write!(f, "history {knob} must not be zero"),
            Self::NoRoom => f.write_str("the heap has no room for an advanced subscriber"),
            Self::Declined(refused) => {
                write!(f, "the engine refused an advanced subscriber: {refused}")
            }
        }
    }
}

impl core::error::Error for HostError {}

/// What every callback and job of one subscriber shares.
struct Shared<E: EngineHolder> {
    /// Held weakly: the engine holds the callbacks that hold this.
    engine: E::Handle,
    /// Where the gets in flight keep their records: rows of the session's pending gets its host
    /// lends, or boxes.
    rows: GetRows<E>,
    state: Mutex<State>,
    /// The cancellation of the gets in flight, and what teardown cancels through.
    token: CancellationToken,
    /// Set before the gets are cancelled, and never cleared: from then on nothing reaches the
    /// application's callback.
    closing: AtomicBool,
    /// The word of the thread that holds the machine for a call that may reach the application's
    /// callbacks ([`Shared::deliver`]), or [`NO_HOLDER`].
    holder: AtomicUsize,
    /// The key expression this subscriber subscribes to, kept inline.
    base_keyexpr: FixedKey,
    /// The destination of every get.
    dest: Locality,
    /// The timeout of every get, in milliseconds.
    timeout_ms: u32,
    /// The bounds of a detected late publisher's history get: its depth and its age.
    late: (Option<usize>, Option<core::time::Duration>),
    /// How long a source nobody hears from is kept, which the retention sweep reads each run.
    #[cfg(feature = "advanced-retention")]
    retention: core::time::Duration,
}

impl<E: EngineHolder> Shared<E> {
    /// A subscriber of `engine` on `base_keyexpr` with no get in flight, its gets' records kept in
    /// `rows`, made in `place`, where it stays: its token holds a lock made in its place ([`CancellationToken::init_in`]), and
    /// its machine is written by `state` in the place its lock holds it in
    /// ([`State::write_in`]), since the machine holds the bytes its samples are held back in.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self`, aligned for it and holds none; what is made there
    /// is not moved until it is dropped there.
    unsafe fn write_in(
        place: NonNull<Self>,
        engine: E::Handle,
        rows: GetRows<E>,
        state: impl FnOnce(&mut MaybeUninit<State>) -> &mut State,
        base_keyexpr: FixedKey,
        dest: Locality,
        timeout_ms: u32,
    ) {
        let at = place.as_ptr();
        // SAFETY: the caller's: each field is written once through a pointer to it, not null as
        // it is inside the place, the token made there.
        unsafe {
            addr_of_mut!((*at).engine).write(engine);
            addr_of_mut!((*at).rows).write(rows);
            Mutex::init_at(NonNull::new_unchecked(addr_of_mut!((*at).state)), state);
            CancellationToken::init_in(NonNull::new_unchecked(addr_of_mut!((*at).token)));
            addr_of_mut!((*at).closing).write(AtomicBool::new(false));
            addr_of_mut!((*at).holder).write(AtomicUsize::new(NO_HOLDER));
            addr_of_mut!((*at).base_keyexpr).write(base_keyexpr);
            addr_of_mut!((*at).dest).write(dest);
            addr_of_mut!((*at).timeout_ms).write(timeout_ms);
            addr_of_mut!((*at).late).write((None, None));
            #[cfg(feature = "advanced-retention")]
            addr_of_mut!((*at).retention).write(core::time::Duration::ZERO);
        }
    }

    /// The key expression this subscriber subscribes to.
    fn base(&self) -> &str {
        self.base_keyexpr.prefix()
    }

    fn is_closing(&self) -> bool {
        self.closing.load(Ordering::Acquire)
    }

    /// The engine's clock, or zero when the engine is gone (and then nothing is asked of it).
    fn now_ms(&self) -> u64 {
        E::upgrade(&self.engine).map_or(0, |engine| engine.now_ms())
    }

    fn lock(&self) -> CalledGuard<'_, State> {
        lock_or_panic(&self.state, super::state::STATE_POISONED)
    }

    /// The machine, locked for a call that may reach the application's callbacks, with this
    /// thread marked as its holder until it is let go of; none once the subscriber is closing.
    /// The closing is read under the lock: a teardown made inside a delivery waits for no call
    /// that waits for the lock behind it ([`GetCancel`]), and such a call reaches nothing once it
    /// has the lock.
    fn deliver(&self) -> Option<Delivering<'_>> {
        let state = self.lock();
        if self.is_closing() {
            return None;
        }
        self.holder.store(os::current_word(), Ordering::Relaxed);
        Some(Delivering {
            state,
            holder: &self.holder,
        })
    }

    /// Whether this thread holds the machine for a call that may reach the application's
    /// callbacks: a teardown made here is made from inside one of them.
    fn delivers_here(&self) -> bool {
        // Only the lock's holder writes the word, and only its own, so the word read here is this
        // thread's only while this thread holds the lock.
        self.holder.load(Ordering::Relaxed) == os::current_word()
    }
}

/// No thread holds the machine for a delivery: no thread's word is 0 ([`os::current_word`]).
const NO_HOLDER: usize = 0;

/// The machine held for a call that may reach the application's callbacks, with this thread
/// marked as its holder until it is let go of ([`Shared::deliver`]).
struct Delivering<'a> {
    state: CalledGuard<'a, State>,
    holder: &'a AtomicUsize,
}

impl Drop for Delivering<'_> {
    fn drop(&mut self) {
        // This body runs before the fields are dropped, so the mark goes before the lock does.
        self.holder.store(NO_HOLDER, Ordering::Relaxed);
    }
}

impl core::ops::Deref for Delivering<'_> {
    type Target = State;

    fn deref(&self) -> &State {
        &self.state
    }
}

impl core::ops::DerefMut for Delivering<'_> {
    fn deref_mut(&mut self) -> &mut State {
        &mut self.state
    }
}

/// What the machine does when a get is over: a source's get names the source's row, which its
/// end closes with no search and no copy of the source's name.
enum Finish {
    /// The startup get, or a late publisher's whose source is not identified.
    History,
    /// A sequenced source's recovery or late-publisher get.
    Sequenced(SourceTag),
    /// A timestamped late publisher's get.
    Timestamped(SourceTag),
}

impl Finish {
    fn run(self, state: &mut State) {
        match self {
            Self::History => state.finish_history(),
            Self::Sequenced(tag) => state.finish_recovery(tag),
            Self::Timestamped(tag) => state.finish_timestamped_recovery(tag),
        }
    }
}

/// One get of an advanced subscriber in flight, as the row it lies in keeps it: the subscriber,
/// what the machine does when the get is over, and the get's fan. Made by the issuer of the get,
/// laid out in a row its host lends ([`GetRows`]), held by the get's one callback, and dropped where
/// it lies as the row goes back. See the module doc.
pub struct RecoveryGet {
    /// The subscriber the get is of, as its callback reaches it: its lodging, which the callback
    /// holds a count of.
    owner: *const c_void,
    /// What ends the get; taken by its end.
    finish: Option<Finish>,
    /// The get's legs as one thing to cancel, and its registration on the subscriber's token:
    /// dropped with the record, after its finish has run, so a teardown waits for it.
    fan: CancellableFan,
    /// The row the record lies in, which goes back with it.
    row: *mut c_void,
    /// Set by the first of the get's end and its issue's return to come: the second gives the row
    /// back, so the fan the engine was handed stands for the whole issue.
    one_done: AtomicBool,
}

// SAFETY: `owner` and `row` are written by the issuer before it hands out the get's callback, and
// `finish` is taken by the get's end, which has the record to itself; in between the record is read
// through shared borrows only, and the fan is `Sync`. The subscriber `owner` names is `Sync`.
unsafe impl Send for RecoveryGet {}
// SAFETY: as `Send`.
unsafe impl Sync for RecoveryGet {}

/// A row a host laid an advanced subscriber's get out in ([`GetRows`]): where the record lies in
/// it, and the row, which goes back whole.
pub struct TakenRow {
    /// The record, where the row keeps it.
    pub record: NonNull<RecoveryGet>,
    /// The row, as its host gives it back.
    pub row: NonNull<c_void>,
}

/// Where an advanced subscriber's gets keep their records while they are in flight: a row of the
/// session's pending gets its host lends ([`Self::lent`]), so asking a get takes no memory, or a
/// box of its own from the heap ([`Self::boxed`]). The engine's table of pending gets holds as many
/// gets as the session holds pending, so a row the host has none of is a get the session would
/// refuse anyway.
pub struct GetRows<E: EngineHolder> {
    take: TakeRow<E>,
    give_back: GiveBackRow,
    context: *const c_void,
}

/// How a host lays an advanced subscriber's get out in a row ([`GetRows::lent`]). With no row
/// free the record is dropped where the take holds it: it carries no finish yet, so nothing of the
/// get is lost, and no record goes back to the issuer by value.
pub type TakeRow<E> =
    unsafe fn(context: *const c_void, engine: &E, record: RecoveryGet) -> Option<TakenRow>;

/// How a host gives back the row of an advanced subscriber's get ([`GetRows::lent`]).
pub type GiveBackRow = unsafe fn(context: *const c_void, row: NonNull<c_void>);

// SAFETY: `Self::lent`'s caller states that `take` and `give_back` may run on any thread with the
// context; the boxed form's context is null and its calls reach the heap alone.
unsafe impl<E: EngineHolder> Send for GetRows<E> {}
// SAFETY: as `Send`.
unsafe impl<E: EngineHolder> Sync for GetRows<E> {}

impl<E: EngineHolder> GetRows<E> {
    /// Each get's record in a box of its own, from the heap: what a host that lends no rows of its
    /// own hands its subscribers. A heap that refuses the box ends the get before it starts, as a
    /// session with no row left would.
    pub fn boxed() -> Self {
        Self {
            take: take_boxed::<E>,
            give_back: give_back_boxed,
            context: core::ptr::null(),
        }
    }

    /// Rows `take` lays a record out in and `give_back` gives back, each handed `context`.
    ///
    /// # Safety
    /// `take(context, engine, record)` writes `record` whole in a row nothing else holds and
    /// answers where, or drops `record` when no row is free; the row stands, unmoved, until
    /// `give_back(context, row)` runs for it, once, which drops the record where it lies and
    /// frees the row. Either may run on any thread, the engine's among them with no lock of its
    /// own held, and takes no lock the engine holds then. `context` stands while any subscriber
    /// these rows are handed to does.
    pub unsafe fn lent(take: TakeRow<E>, give_back: GiveBackRow, context: *const c_void) -> Self {
        Self {
            take,
            give_back,
            context,
        }
    }

    /// Lay `record` out in a row; `None`, the record dropped, when no row is free.
    fn take(&self, engine: &E, record: RecoveryGet) -> Option<TakenRow> {
        // SAFETY: `Self::lent`'s contract, or the boxed form's own.
        unsafe { (self.take)(self.context, engine, record) }
    }

    /// Give back `row`, the record in it dropped there.
    ///
    /// # Safety
    /// `row` was taken from these rows, and is given back once, with nothing left reading it.
    unsafe fn give_back(&self, row: NonNull<c_void>) {
        // SAFETY: the caller's, and `Self::lent`'s.
        unsafe { (self.give_back)(self.context, row) }
    }
}

/// [`GetRows::boxed`]'s row: a block of the heap of a record's layout, the record written there.
fn take_boxed<E: EngineHolder>(
    _context: *const c_void,
    _engine: &E,
    record: RecoveryGet,
) -> Option<TakenRow> {
    let layout = core::alloc::Layout::new::<RecoveryGet>();
    // SAFETY: a record has bytes: its fan's.
    let at = NonNull::new(unsafe { alloc::alloc::alloc(layout) }.cast::<RecoveryGet>())?;
    // SAFETY: the block is fresh, of a record's layout from the global allocator, valid for writes
    // of one.
    unsafe { at.as_ptr().write(record) };
    Some(TakenRow {
        record: at,
        row: at.cast::<c_void>(),
    })
}

/// [`GetRows::boxed`]'s give-back: the record dropped and its block freed, as a box of it is.
///
/// # Safety
/// `row` is a block [`take_boxed`] wrote a record in, given back once.
unsafe fn give_back_boxed(_context: *const c_void, row: NonNull<c_void>) {
    // SAFETY: the caller's: the block was allocated with a record's layout from the global
    // allocator, as a box of one is, and holds one.
    drop(unsafe { alloc::boxed::Box::from_raw(row.as_ptr().cast::<RecoveryGet>()) });
}

/// The subscriber a get's record names.
///
/// # Safety
/// `record` is a record whose get holds the subscriber, by its callback or its issuer.
unsafe fn owner_of<'a, E: EngineHolder>(record: NonNull<RecoveryGet>) -> &'a Shared<E> {
    // SAFETY: the caller's: `owner` was written before the get's callback was made, and the
    // subscriber stands while the get does.
    unsafe { Strong::<Shared<E>, ByFns>::value_of((*record.as_ptr()).owner) }
}

/// The get's one callback over its record, holding the get and a count of the subscriber until
/// the engine lets it go ([`end_get`]).
///
/// # Safety
/// `record` lies in a row taken for a get of `owner`, and its callback is made once.
unsafe fn get_callback<E: EngineHolder>(
    owner: &Strong<Shared<E>, ByFns>,
    record: NonNull<RecoveryGet>,
) -> ReplyCallback {
    // The count of the subscriber the callback holds, let go of by `end_get`.
    let _ = Strong::into_raw(owner.clone());
    // SAFETY: the context is the record, which stands until its row goes back, after `end_get`
    // ran; a call reads the subscriber through a shared borrow, which it admits from any thread.
    unsafe {
        ReplyCallback::raw(
            on_reply::<E>,
            record.as_ptr().cast::<c_void>(),
            Some(end_get::<E>),
        )
    }
}

/// Run the get's finish, once, unless the subscriber is closing ([`finish_get`]).
///
/// # Safety
/// The caller ends the get `record` holds, which nothing reads the finish of after.
unsafe fn finish_record<E: EngineHolder>(record: NonNull<RecoveryGet>) {
    // SAFETY: the caller's: the end has the finish to itself; the subscriber stands for it.
    unsafe {
        if let Some(finish) = (*record.as_ptr()).finish.take() {
            finish_get(owner_of::<E>(record), finish);
        }
    }
}

/// Give back the row `record` lies in, the record dropped there with its fan.
///
/// # Safety
/// The get `record` holds is over and its issue has returned, and the row is given back once,
/// here; the subscriber stands for the call.
unsafe fn give_back_row<E: EngineHolder>(record: NonNull<RecoveryGet>) {
    // SAFETY: the caller's: the row and the subscriber's rows are read before the row goes.
    unsafe {
        let row = NonNull::new_unchecked((*record.as_ptr()).row);
        owner_of::<E>(record).rows.give_back(row);
    }
}

/// Whether the other of the get's end and its issue's return has come already: called once by
/// each, and the one it answers `true` gives the row back.
///
/// # Safety
/// `record` stands: its row was not given back.
unsafe fn other_done(record: NonNull<RecoveryGet>) -> bool {
    // SAFETY: the caller's.
    unsafe { (*record.as_ptr()).one_done.swap(true, Ordering::AcqRel) }
}

/// A reply of any leg of a get: fed to the machine as a recovered sample.
///
/// # Safety
/// `context` is a record whose get the callback holds ([`get_callback`]).
unsafe fn on_reply<E: EngineHolder>(context: *mut c_void, reply: &dyn ReplyView) {
    // SAFETY: the caller's: the callback holds the get, which holds the subscriber.
    let shared = unsafe { owner_of::<E>(NonNull::new_unchecked(context.cast::<RecoveryGet>())) };
    if shared.is_closing() {
        return;
    }
    // `_anyke` opts out of the responder's reply-keyexpr guard, and this is the local half upstream
    // pairs it with.
    if !wz_session_core::keyexpr_match::keyexpr_intersects(shared.base(), reply.keyexpr()) {
        return;
    }
    // Recovered, not live: the get that produced this reply is the one in flight, so a gap here
    // must not fan another.
    if let Some(view) = RecoveredView::of(reply) {
        let now = shared.now_ms();
        if let Some(mut state) = shared.deliver() {
            let _ = state.handle_recovered(&view, now);
        }
    }
}

/// The get's end, its callback let go of: its finish runs, its row goes back unless its issue is
/// still under way (which gives it back as it returns), and then the subscriber is let go of.
///
/// # Safety
/// `context` is a record whose get the callback holds ([`get_callback`]), let go of once, here.
unsafe fn end_get<E: EngineHolder>(context: *mut c_void) {
    // SAFETY: the caller's. The subscriber is read before the row may go, and the callback's
    // count of it is let go of last, so it stands while the get ends.
    unsafe {
        let record = NonNull::new_unchecked(context.cast::<RecoveryGet>());
        let owner = (*record.as_ptr()).owner;
        finish_record::<E>(record);
        if other_done(record) {
            give_back_row::<E>(record);
        }
        drop(Strong::<Shared<E>, ByFns>::from_raw(owner.cast_mut()));
    }
}

/// A subscription callback of the subscriber's own, in the engine's raw form over a count of the
/// subscriber, which the engine lets go of with the callback: no memory is taken for it.
fn own_sink<E: EngineHolder>(
    shared: &Strong<Shared<E>, ByFns>,
    call: unsafe fn(context: *mut c_void, sample: &SampleRef<'_>),
) -> SubscriberSink {
    let context = Strong::into_raw(shared.clone());
    // SAFETY: the context is a count of the subscriber, let go of once by `let_go` after the last
    // call; a call reads the subscriber through a shared borrow, which it admits from any thread.
    unsafe { SubscriberSink::raw(call, context, Some(let_go::<E>)) }
}

/// The subscriber a callback's context holds a count of, as the count it is, left held.
///
/// # Safety
/// `context` is a count of a subscriber ([`own_sink`]) not yet let go of.
unsafe fn held<E: EngineHolder>(context: *mut c_void) -> ManuallyDrop<Strong<Shared<E>, ByFns>> {
    // SAFETY: the caller's; the count is not let go of here, as the value is never dropped.
    ManuallyDrop::new(unsafe { Strong::from_raw(context) })
}

/// Let go of the count of the subscriber a callback held.
///
/// # Safety
/// As [`held`]'s, called once, after the callback's last call.
unsafe fn let_go<E: EngineHolder>(context: *mut c_void) {
    // SAFETY: the caller's.
    drop(ManuallyDrop::into_inner(unsafe { held::<E>(context) }));
}

/// The live subscription's callback: a sample in order goes to the application, and a gap asks
/// for recovery.
///
/// # Safety
/// As [`held`]'s.
unsafe fn on_live<E: EngineHolder>(context: *mut c_void, view: &SampleRef<'_>) {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(context) };
    if shared.is_closing() {
        return;
    }
    let now = shared.now_ms();
    let request = shared
        .deliver()
        .and_then(|mut state| state.handle_live(view, now));
    // Issued OUTSIDE the state lock: the get re-enters the engine, and a loopback answer re-enters
    // the state.
    if let Some(request) = request {
        issue_recovery_query(&shared, request);
    }
}

/// The heartbeat subscription's callback: a publisher's last sequence number, which asks for what
/// the subscriber has not seen of it.
///
/// # Safety
/// As [`held`]'s.
unsafe fn on_heartbeat<E: EngineHolder>(context: *mut c_void, view: &SampleRef<'_>) {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(context) };
    if shared.is_closing() || view.kind != SampleKind::Put {
        return;
    }
    // Sequenced only: a heartbeat's payload IS a sequence number.
    let Some(AdvPublisherSource::Sequenced { zid, eid }) = parse_heartbeat_source(view.keyexpr)
    else {
        return;
    };
    let Some(last_sn) = heartbeat_number(view.payload) else {
        return;
    };
    let now = shared.now_ms();
    let request = shared.lock().handle_heartbeat(&zid, eid, last_sn, now);
    if let Some(request) = request {
        issue_recovery_query(&shared, request);
    }
}

/// The late-publisher liveliness subscription's callback, in the engine's raw form over a count of
/// the subscriber ([`own_sink`]'s, let go of by [`let_go`]).
///
/// # Safety
/// As [`held`]'s.
unsafe fn on_late_publisher<E: EngineHolder>(context: *mut c_void, sample: LivelinessSample<'_>) {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(context) };
    if shared.is_closing() {
        return;
    }
    let (depth, age) = shared.late;
    on_late_publisher_detected(&shared, sample.kind, sample.keyexpr, depth, age);
}

/// A sample-miss listener's retraction, over a weak count of the subscriber: a subscriber already
/// gone has nothing to retract.
///
/// # Safety
/// `context` is a weak count of a subscriber ([`WeakRef::into_raw`]) not yet let go of.
unsafe fn unregister_miss<E: EngineHolder>(context: *mut c_void, id: usize) {
    // SAFETY: the caller's; the count is not let go of here.
    let weak = ManuallyDrop::new(unsafe { WeakRef::<Shared<E>, ByFns>::from_raw(context) });
    if let Some(shared) = weak.upgrade() {
        shared.lock().miss_handlers().unregister(id);
    }
}

/// Let go of a sample-miss listener's weak count of its subscriber.
///
/// # Safety
/// As [`unregister_miss`]'s, called once, last.
unsafe fn let_go_weak<E: EngineHolder>(context: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { WeakRef::<Shared<E>, ByFns>::from_raw(context) });
}

/// What a subscriber declared on its engine, as the rows of the engine's tables it took and the
/// one count of the engine it retracts them on: the subscription, the two jobs, the teardown of the
/// gets in flight, the late-publisher subscription, the heartbeat subscription and the detection
/// token, retracted in that order, the tokio runtime's, when this is dropped. Filled as each part
/// stands, so a declaration refused part way retracts exactly what stood.
struct Rows<E: EngineHolder> {
    engine: E,
    subscriber: Option<EntityRow>,
    periodic: Option<TickerId>,
    #[cfg(feature = "advanced-retention")]
    retention: Option<TickerId>,
    cancel: Option<GetCancel<E>>,
    late_publishers: Option<EntityRow>,
    heartbeat: Option<EntityRow>,
    detection_token: Option<EntityRow>,
}

impl<E: EngineHolder> Rows<E> {
    /// No row yet, on `engine`.
    fn on(engine: &E) -> Self {
        Self {
            engine: E::clone(engine),
            subscriber: None,
            periodic: None,
            #[cfg(feature = "advanced-retention")]
            retention: None,
            cancel: None,
            late_publishers: None,
            heartbeat: None,
            detection_token: None,
        }
    }

    /// Let every row stand with nothing left to retract it: the jobs run on until their weak counts
    /// stop upgrading, and the gets in flight run to their Final.
    fn let_stand(&mut self) {
        self.subscriber = None;
        self.periodic = None;
        #[cfg(feature = "advanced-retention")]
        {
            self.retention = None;
        }
        if let Some(cancel) = self.cancel.as_mut() {
            cancel.armed = false;
        }
        self.late_publishers = None;
        self.heartbeat = None;
        self.detection_token = None;
    }
}

impl<E: EngineHolder> Drop for Rows<E> {
    fn drop(&mut self) {
        let engine = &self.engine;
        if let Some(row) = self.subscriber.take() {
            engine.undeclare_entity(row);
        }
        if let Some(job) = self.periodic.take() {
            engine.stop_ticker(job);
        }
        #[cfg(feature = "advanced-retention")]
        if let Some(job) = self.retention.take() {
            engine.stop_ticker(job);
        }
        drop(self.cancel.take());
        if let Some(row) = self.late_publishers.take() {
            engine.undeclare_entity(row);
        }
        if let Some(row) = self.heartbeat.take() {
            engine.undeclare_entity(row);
        }
        if let Some(row) = self.detection_token.take() {
            engine.undeclare_entity(row);
        }
    }
}

/// The teardown of the gets in flight. Armed until the subscriber goes to the background, which
/// leaves them running to their Final.
struct GetCancel<E: EngineHolder> {
    shared: Strong<Shared<E>, ByFns>,
    armed: bool,
}

impl<E: EngineHolder> Drop for GetCancel<E> {
    fn drop(&mut self) {
        if self.armed {
            self.shared.closing.store(true, Ordering::Release);
            // Made inside one of the subscriber's deliveries, the teardown holds the machine,
            // which every get's call takes, and may be inside a get's own call: it waits for none
            // of them, as an engine's undeclare does not from inside a delivery. Each get lets go
            // of the subscriber as its call ends, and one that takes the machine after this finds
            // it closing.
            if self.shared.delivers_here() {
                self.shared.token.cancel_without_waiting();
            } else {
                self.shared.token.cancel();
            }
        }
    }
}

/// The place of what an advanced subscriber's callbacks and jobs share, which a host that keeps
/// its objects in places of its own lends [`EngineSubscriber::declare_in`]: sized for it, and
/// holding nothing until a declaration lodges the part there.
#[repr(transparent)]
pub struct SubscriberCore<E: EngineHolder>(MaybeUninit<Lodging<Shared<E>, ByFns>>);

impl<E: EngineHolder> SubscriberCore<E> {
    /// A place holding no subscriber's part.
    pub const fn vacant() -> Self {
        Self(Lodging::vacant())
    }
}

/// A [`SubscriberCore`] its host lends one declaration, and how the host takes it back; and where
/// the subscriber's gets keep their records, boxes unless the host lends rows of its own
/// ([`Self::with_get_rows`]).
pub struct LentCore<E: EngineHolder> {
    core: NonNull<SubscriberCore<E>>,
    counted: CoreCounted,
    rows: GetRows<E>,
}

/// Who counts a [`SubscriberCore`]'s part.
#[derive(Clone, Copy)]
enum CoreCounted {
    /// The lodging itself, and `give_back(context)` gives its place back after its last count.
    Own {
        give_back: unsafe fn(*mut c_void),
        context: *mut c_void,
    },
    /// The host that lent the place, by `counts` over `counted`
    /// (`wz_capi_port::lodge::Strong::lodge_counted_in`): its count of the place is the part's
    /// one count.
    Lender {
        counts: &'static wz_capi_port::lodge::CountFns,
        counted: *mut c_void,
    },
}

impl<E: EngineHolder> LentCore<E> {
    /// `core`, given back by `give_back(context)`.
    ///
    /// # Safety
    /// `core` is valid for writes, holds no subscriber's part, and stands until
    /// `give_back(context)` runs, which a declaration made with it does once. That may be on any
    /// thread that lets go of the part last, the engine's among them as it lets a callback go with
    /// no lock of its own held, so `give_back` takes no lock the engine holds then.
    pub unsafe fn new(
        core: NonNull<SubscriberCore<E>>,
        give_back: unsafe fn(*mut c_void),
        context: *mut c_void,
    ) -> Self {
        Self {
            core,
            counted: CoreCounted::Own { give_back, context },
            rows: GetRows::boxed(),
        }
    }

    /// `core`, whose part the host that lent it counts by `counts` over `counted`: each count of
    /// the part is the host's count of the place, each keep its keep, so the part is counted once
    /// (`wz_capi_port::lodge::Strong::lodge_counted_in`). Nothing is counted until the part is
    /// lodged, so a declaration refused before that gives nothing back.
    ///
    /// # Safety
    /// `core` is valid for writes, holds no subscriber's part, and stands, with `counted`, until
    /// the host has seen the part gone and the last keep let go of; `counts` may be called with
    /// `counted` from any thread, the engine's among them as it lets a callback go with no lock of
    /// its own held, so none takes a lock the engine holds then.
    pub unsafe fn counted_by(
        core: NonNull<SubscriberCore<E>>,
        counts: &'static wz_capi_port::lodge::CountFns,
        counted: *mut c_void,
    ) -> Self {
        Self {
            core,
            counted: CoreCounted::Lender { counts, counted },
            rows: GetRows::boxed(),
        }
    }

    /// The subscriber's gets keep their records in `rows`.
    pub fn with_get_rows(self, rows: GetRows<E>) -> Self {
        Self { rows, ..self }
    }
}

/// What a subscriber hands its samples and its holes to, both kept as long as it stands and let
/// go of together: refused, a declaration drops the two at once, and its shared part is made
/// with the two.
pub struct Callbacks {
    /// What each sample is delivered to, in order.
    pub on_sample: OnSample,
    /// The miss listeners registered from the start.
    pub misses: MissHandlers,
}

/// A live advanced subscriber on an engine's port, named by the engine's type `E` (the port's
/// object unless the holder names its engine's own).
pub struct EngineSubscriber<E: EngineHolder = Arc<dyn SessionEngine>> {
    // Retracted before the shared part is let go of, as the field order drops them.
    rows: Rows<E>,
    shared: Strong<Shared<E>, ByFns>,
    id: EntityGlobalId,
}

/// Which of the four entities an advanced subscriber is made of a declaration is: what decides how a
/// host names the entity's key on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityRole {
    /// The subscription on the subscriber's own key.
    Subscriber,
    /// The heartbeat subscription on the publishers' `@adv` key derived from the subscriber's.
    Heartbeat,
    /// The late-publisher liveliness subscription on the publishers' `@adv` key, which asks for
    /// the tokens already alive.
    LatePublishers,
    /// The detection token.
    Token,
}

impl EntityRole {
    /// The plane an engine that refuses this entity as not built lacks, as a refusal names it.
    pub fn plane(self) -> &'static str {
        match self {
            Self::Subscriber | Self::Heartbeat => "the engine has no subscribers",
            Self::LatePublishers | Self::Token => "the engine has no liveliness plane",
        }
    }
}

/// How a host declares the four entities an advanced subscriber is made of on its engine, by one
/// entry with the entity's role and order as data, as the engine declares every kind by one entry
/// ([`SessionEngine::declare_entity_on_wire`]): the subscription on the subscriber's key, the
/// late-publisher liveliness subscription and the heartbeat subscription on the publishers' `@adv`
/// key, and the detection token. An ABI declares them by its own plain declarations, so each entity
/// names its key on the wire as that ABI's plain entry point does and the session's record of the
/// entity holds what names it while the entity stands, in the background too. The provided method
/// declares each entity on its literal key ([`Literal`]).
pub trait Declarer<E: EngineHolder> {
    /// The entity `order` asks for, in `role`, on `keyexpr`, its callback carried in `order`.
    fn entity(
        &self,
        engine: &E,
        keyexpr: &str,
        role: EntityRole,
        order: EntityOrder,
    ) -> Result<EntityRow, HostError> {
        literal_entity(engine, keyexpr, role, order)
    }
}

/// Every entity of an advanced subscriber declared on its literal key, retracted by its id: what
/// a host with no plain declarations of its own declares them by.
pub struct Literal;

impl<E: EngineHolder> Declarer<E> for Literal {}

/// The entity `order` asks for, in `role`, on `keyexpr`'s literal key, retracted by its id.
fn literal_entity<E: EngineHolder>(
    engine: &E,
    keyexpr: &str,
    role: EntityRole,
    order: EntityOrder,
) -> Result<EntityRow, HostError> {
    engine
        .declare_entity_on_wire(keyexpr, WireKey::literal(), None, order)
        .map(|declared| declared.id)
        .map_err(HostError::of(role.plane()))
}

impl<E: EngineHolder> EngineSubscriber<E> {
    /// Declare an advanced subscriber on `keyexpr` over `engine`, delivering to `on_sample`.
    ///
    /// What `options` asks for is declared and refused if the engine cannot carry it: a
    /// subscription always; a heartbeat subscription and a periodic job when recovery asks for
    /// them; the startup get and the late-publisher subscription when history asks for them; the
    /// detection token when detection does. The order is the tokio runtime's.
    pub fn declare(
        engine: &E,
        keyexpr: impl AsRef<str>,
        options: AdvancedSubscriberOptions,
        on_sample: impl FnMut(Delivery<'_>) + Send + 'static,
    ) -> Result<Self, HostError> {
        Self::declare_with(
            engine,
            keyexpr,
            options,
            Callbacks {
                on_sample: OnSample::boxed(Box::new(on_sample)),
                misses: MissHandlers::default(),
            },
        )
    }

    /// [`Self::declare`] with one miss listener registered from the start, which never leaves.
    pub fn declare_with_miss_listener(
        engine: &E,
        keyexpr: impl AsRef<str>,
        options: AdvancedSubscriberOptions,
        on_sample: impl FnMut(Delivery<'_>) + Send + 'static,
        on_miss: impl FnMut(Miss) + Send + 'static,
    ) -> Result<Self, HostError> {
        let mut misses = MissHandlers::default();
        misses.register(Box::new(on_miss));
        Self::declare_with(
            engine,
            keyexpr,
            options,
            Callbacks {
                on_sample: OnSample::boxed(Box::new(on_sample)),
                misses,
            },
        )
    }

    /// [`Self::declare`] delivering to `callbacks`' sample callback and reporting holes to the
    /// listeners it holds from the start, in whichever form each was made: a host whose callbacks
    /// are lent ([`OnSample::lent`], [`MissHandlers::lent`]) declares with no memory taken for
    /// them. Each entity is declared on its literal key ([`Literal`]); the options' `forms` are
    /// the tokio runtime's subscriber's and are not read here.
    pub fn declare_with(
        engine: &E,
        keyexpr: impl AsRef<str>,
        options: AdvancedSubscriberOptions,
        callbacks: Callbacks,
    ) -> Result<Self, HostError> {
        let base_keyexpr = admitted(engine, keyexpr.as_ref(), &options)?;
        let make = |place: NonNull<Shared<E>>| {
            // SAFETY: the place is the box's, valid for one `Shared`, holding none, never moved.
            unsafe {
                write_shared_part(
                    place,
                    engine,
                    GetRows::boxed(),
                    base_keyexpr,
                    &options,
                    callbacks,
                )
            }
        };
        // SAFETY: `make` makes the whole shared part in the place it is handed. Refused, `make` is
        // dropped uncalled, and the callbacks with it.
        let shared =
            unsafe { Strong::try_boxed_own_in(make) }.map_err(|NoPlace| HostError::NoRoom)?;
        let mut place = MaybeUninit::uninit();
        Self::declare_over(&mut place, engine, shared, &options, &Literal)?;
        // SAFETY: `declare_over` answered `Ok`, which it does with every field written.
        Ok(unsafe { place.assume_init() })
    }

    /// [`Self::declare_with`] with the subscriber made in `place` and what its callbacks and jobs
    /// share lodged in `core`, both places its host lends: a host that keeps its objects in places
    /// of its own declares with no memory taken for it and moves no subscriber into its place.
    /// Refused, `place` is left unwritten.
    ///
    /// The options are read where the caller holds them, and the entities are declared by
    /// `declarer`, which nothing keeps past the call: the session's record of each entity holds
    /// what names it.
    ///
    /// The core is given back once ([`LentCore::new`]): at once when the declaration is refused
    /// before the part is made, and otherwise with the last of what holds the part.
    pub fn declare_in<'p, D: Declarer<E>>(
        place: &'p mut MaybeUninit<Self>,
        engine: &E,
        keyexpr: impl AsRef<str>,
        options: &AdvancedSubscriberOptions,
        declarer: &D,
        callbacks: Callbacks,
        core: LentCore<E>,
    ) -> Result<&'p mut Self, HostError> {
        let base_keyexpr = match admitted(engine, keyexpr.as_ref(), options) {
            Ok(base_keyexpr) => base_keyexpr,
            Err(refused) => {
                drop(callbacks);
                // Nothing was lodged: a place its lodging would have counted goes back now, once
                // (`LentCore::new`), and one its host counts was never counted.
                if let CoreCounted::Own { give_back, context } = core.counted {
                    // SAFETY: `LentCore::new`'s.
                    unsafe { give_back(context) };
                }
                return Err(refused);
            }
        };
        let rows = core.rows;
        let make = |place: NonNull<Shared<E>>| {
            // SAFETY: the place is the lent core's, valid for one `Shared`, holding none, never
            // moved while it is counted.
            unsafe { write_shared_part(place, engine, rows, base_keyexpr, options, callbacks) }
        };
        let lodging = core.core.cast::<MaybeUninit<Lodging<Shared<E>, ByFns>>>();
        // SAFETY: `LentCore::new`'s or `LentCore::counted_by`'s; a `SubscriberCore` is the place
        // of its lodging (`repr(transparent)`); `make` makes the whole shared part in the place it
        // is handed.
        let shared = unsafe {
            match core.counted {
                CoreCounted::Own { give_back, context } => {
                    Strong::lodge_own_in(lodging, make, give_back, context)
                }
                CoreCounted::Lender { counts, counted } => {
                    Strong::lodge_counted_in(lodging, make, counts, counted)
                }
            }
        };
        Self::declare_over(place, engine, shared, options, declarer)
    }

    /// Declare what `options` asks for over `shared`, the subscriber's shared part, made, and
    /// write the subscriber in `place` once nothing is left to refuse, so a refusal leaves it
    /// unwritten. The options are read where the caller holds them, as nothing declared keeps them;
    /// the entities are declared by `declarer`, in zenoh-pico's order ([`Self::declare_entities`]).
    fn declare_over<'p, D: Declarer<E>>(
        place: &'p mut MaybeUninit<Self>,
        engine: &E,
        shared: Strong<Shared<E>, ByFns>,
        options: &AdvancedSubscriberOptions,
        declarer: &D,
    ) -> Result<&'p mut Self, HostError> {
        // What stands is written into the rows as it stands: a refusal retracts it here, as the
        // rows go, and nowhere else.
        let mut rows = Rows::on(engine);
        let id = Self::declare_entities(&mut rows, engine, &shared, options, declarer)?;
        rows.cancel = Some(GetCancel {
            shared: shared.clone(),
            armed: true,
        });
        let at = place.as_mut_ptr();
        // SAFETY: each field is written once through a pointer to it, inside the place, after the
        // last step that can refuse.
        unsafe {
            addr_of_mut!((*at).rows).write(rows);
            addr_of_mut!((*at).shared).write(shared);
            addr_of_mut!((*at).id).write(id);
        }
        // Every field is named here, so a field added to the subscriber and not written above fails
        // to compile rather than leaving its place unwritten.
        let _every_field_written = |subscriber: &Self| {
            let Self {
                rows: _,
                shared: _,
                id: _,
            } = subscriber;
        };
        // SAFETY: every field was written above.
        Ok(unsafe { place.assume_init_mut() })
    }

    /// The entities and jobs `options` asks for over `shared`, declared by `declarer` in
    /// zenoh-pico's order, each written into `rows` as it stands: one sequence over the options,
    /// whose refusal leaves in `rows` exactly what stood, for its caller's one refusal path to
    /// retract, as zenoh-pico's declaration has one place its failures go to. Answers the
    /// subscriber's identity, its subscription's.
    fn declare_entities<D: Declarer<E>>(
        rows: &mut Rows<E>,
        engine: &E,
        shared: &Strong<Shared<E>, ByFns>,
        options: &AdvancedSubscriberOptions,
        declarer: &D,
    ) -> Result<EntityGlobalId, HostError> {
        let zid = engine.session_zid();
        let recovery = options.recovery;
        let history = options.history;
        let base = shared.base();

        // The live subscription.
        let subscriber = declarer.entity(
            engine,
            base,
            EntityRole::Subscriber,
            EntityOrder::Subscriber {
                allowed_origin: options.allowed_origin,
                sink: own_sink(shared, on_live::<E>),
            },
        )?;
        rows.subscriber = Some(subscriber);
        // A subscription its session's close retracted at once names the null id, as
        // zenoh-pico's `z_subscriber_id` answers for a closed session. The id is the one its
        // declaration carries, of the width an identity holds.
        let id =
            EntityGlobalId::of_session(zid, engine.entity_id_of(subscriber).unwrap_or_default());

        // The retention sweep and the periodic re-ask: jobs the engine runs, over one body
        // (`start_job`). The sweep is a build's that lets go of the sources that went away
        // (`advanced-retention`).
        #[cfg(feature = "advanced-retention")]
        if let Some(recovery) = recovery {
            rows.retention = Some(start_job(
                engine,
                shared,
                recovery.retention_period(),
                sweep_job::<E>,
            )?);
        }
        if let Some(period) = recovery.and_then(|c| c.periodic_queries()) {
            rows.periodic = Some(start_job(engine, shared, period, periodic_job::<E>)?);
        }

        // The startup get, after the live subscription, so a live sample that arrives during it
        // is held until the history is in.
        if let Some(history) = history {
            ask(
                shared,
                GetOn::History,
                &GetParameters::history(history.sample_depth, history.max_age),
                Finish::History,
            );
        }

        // The late-publisher subscription, declared to replay the tokens already alive: the
        // startup get is a snapshot, and a publisher whose cache filled after it is met here.
        if history.is_some_and(|h| h.detect_late_publishers) {
            let key = detection_key(base);
            let keyexpr = key
                .finish()
                .map_err(|_| HostError::Declined(Refusal::KeyTooLong))?;
            // SAFETY: the context is a count of the subscriber, let go of once by `let_go` after
            // the last call; a call reads the subscriber through a shared borrow, which it admits
            // from any thread.
            let sink = unsafe {
                LivelinessSink::raw(
                    on_late_publisher::<E>,
                    Strong::into_raw(shared.clone()),
                    Some(let_go::<E>),
                )
            };
            rows.late_publishers = Some(declarer.entity(
                engine,
                keyexpr,
                EntityRole::LatePublishers,
                EntityOrder::LivelinessSubscriber {
                    history: true,
                    sink,
                },
            )?);
        }

        // The heartbeat subscription, in the place pico declares it, and degraded rather than
        // failing when its derived key is one the outbound gate refuses.
        if recovery.is_some_and(|c| c.heartbeat()) {
            let key = detection_key(base);
            let keyexpr = key
                .finish()
                .map_err(|_| HostError::Declined(Refusal::KeyTooLong))?;
            if crate::advanced_ke::adv_ke_is_outbound_safe(keyexpr) {
                rows.heartbeat = Some(declarer.entity(
                    engine,
                    keyexpr,
                    EntityRole::Heartbeat,
                    EntityOrder::Subscriber {
                        allowed_origin: options.allowed_origin,
                        sink: own_sink(shared, on_heartbeat::<E>),
                    },
                )?);
            } else {
                wz_session_core::diag_warn!(
                    "advanced subscriber on '{base}': heartbeat recovery was REQUESTED \
                     but its derived keyexpr '{keyexpr}' is refused by the outbound pico-safety \
                     gate, so the channel is DEGRADED; the live subscription is unaffected"
                );
            }
        }

        // The detection token, last: a subscriber advertises itself once it can receive.
        rows.detection_token = declare_detection_token(engine, base, options, declarer, id)?;
        Ok(id)
    }

    /// This subscriber's global identity: the session's zid and the id its subscription carries.
    pub fn id(&self) -> EntityGlobalId {
        self.id
    }

    /// The engine the subscriber was declared on, which it holds while it stands.
    pub fn engine(&self) -> &E {
        &self.rows.engine
    }

    /// The key expression this subscriber subscribes to.
    pub fn keyexpr(&self) -> &str {
        self.shared.base()
    }

    /// Whether the heartbeat channel is actually live: a request that the derived key made
    /// impossible degrades, and this is the outcome.
    pub fn heartbeat_channel_is_live(&self) -> bool {
        self.rows.heartbeat.is_some()
    }

    /// Declare a sample-miss listener. Any number may be declared and each is retracted on its
    /// own, by dropping the handle or [`SampleMissListener::undeclare`].
    pub fn sample_miss_listener(
        &self,
        callback: impl FnMut(Miss) + Send + 'static,
    ) -> SampleMissListener {
        let id = self
            .shared
            .lock()
            .miss_handlers()
            .register(Box::new(callback));
        let weak = WeakRef::into_raw(Strong::downgrade(&self.shared));
        // SAFETY: the context is a weak count of the subscriber, let go of once by `let_go_weak`;
        // a retraction upgrades it, which it admits from any thread.
        unsafe { SampleMissListener::lent(id, weak, unregister_miss::<E>, let_go_weak::<E>) }
    }

    /// Undeclare this subscriber. Consuming and infallible: everything it holds retracts on drop.
    pub fn undeclare(self) {
        drop(self);
    }

    /// Run this subscriber in the background until the engine is dropped, with no handle left to
    /// retract it. The entities stay declared, the gets in flight run to their Final, and the
    /// jobs run on until their weak references stop upgrading. What names an entity is held by
    /// the session's record of it, which nothing retracts.
    pub fn background(mut self) {
        self.rows.let_stand();
    }
}

/// The checks a declaration makes before anything is made for it: the history bounds, as
/// upstream's builder checks them, a session still open, and a key a session stores, which it
/// answers kept inline.
fn admitted<E: EngineHolder>(
    engine: &E,
    keyexpr: &str,
    options: &AdvancedSubscriberOptions,
) -> Result<FixedKey, HostError> {
    if let Some(history) = options.history.as_ref() {
        if history.sample_depth == Some(0) {
            return Err(HostError::HistoryBoundZero {
                knob: "max_samples",
            });
        }
        if history.max_age == Some(core::time::Duration::ZERO) {
            return Err(HostError::HistoryBoundZero { knob: "max_age" });
        }
    }
    if engine.is_closed() {
        return Err(HostError::Refused("the session is closed"));
    }
    fixed_key(keyexpr).ok_or(HostError::Refused(
        "the key expression is longer than a session stores",
    ))
}

/// What a subscriber of `engine` on `base_keyexpr` shares among its callbacks and jobs, with the
/// machine `options` asks for delivering to `on_sample` and `misses` and its gets' records kept in
/// `rows`, made in `place`.
///
/// # Safety
/// As [`Shared::write_in`].
unsafe fn write_shared_part<E: EngineHolder>(
    place: NonNull<Shared<E>>,
    engine: &E,
    rows: GetRows<E>,
    base_keyexpr: FixedKey,
    options: &AdvancedSubscriberOptions,
    callbacks: Callbacks,
) {
    let history = options.history;
    // SAFETY: the caller's, which is `write_in`'s; the part is whole before its bounds are set.
    unsafe {
        Shared::write_in(
            place,
            E::downgrade(engine),
            rows,
            |cell| {
                State::write_in(
                    cell,
                    callbacks.on_sample,
                    callbacks.misses,
                    options.recovery.is_some(),
                    usize::from(history.is_some()),
                    history
                        .as_ref()
                        .and_then(|h| h.sample_depth)
                        .unwrap_or(usize::MAX),
                )
            },
            base_keyexpr,
            options.get_locality,
            recovery_query_timeout_ms(options.query_timeout),
        );
        (*place.as_ptr()).late = history
            .map(|h| (h.sample_depth, h.max_age))
            .unwrap_or((None, None));
        #[cfg(feature = "advanced-retention")]
        if let Some(recovery) = options.recovery.as_ref() {
            (*place.as_ptr()).retention = recovery.retention_period();
        }
    }
}

/// Declare the `@adv/sub` detection token by `declarer` when the caller asked for it, else
/// `None`.
fn declare_detection_token<E: EngineHolder, D: Declarer<E>>(
    engine: &E,
    keyexpr: &str,
    options: &AdvancedSubscriberOptions,
    declarer: &D,
    id: EntityGlobalId,
) -> Result<Option<EntityRow>, HostError> {
    let Some(detection) = options.subscriber_detection.as_ref() else {
        return Ok(None);
    };
    // Named with the subscriber's OWN identity, the pair its `id()` reports, written where this
    // call keeps it.
    let mut key = FixedKey::new();
    crate::advanced_ke::write_entity_adv_ke(
        &mut key,
        keyexpr,
        crate::advanced_ke::KE_ADV_SUB,
        id.zid(),
        Some(id.eid()),
        detection.metadata.as_deref(),
    );
    let ke = key
        .finish()
        .map_err(|_| HostError::Declined(Refusal::KeyTooLong))?;
    declarer
        .entity(engine, ke, EntityRole::Token, EntityOrder::Token)
        .map(Some)
}

/// The options every get of this subscriber carries: it reads each reply's timestamp (it is the
/// runtime's own query, not an entity of the application), goes where the subscriber was told to,
/// is bounded by the timeout so a get nobody answers ends, asks every queryable and not the best
/// match, and takes every sample of a range and not the latest of each key.
// Out of line, so the five gets of a subscriber share one body of the builder's stores and do not
// each carry a copy of the chain, whose every step moves the whole options.
#[inline(never)]
fn get_options<'a, E: EngineHolder>(
    shared: &Shared<E>,
    parameters: &'a GetParameters,
) -> QueryOptionsOf<'a> {
    // `_anyke`: a cached sample comes back on its own key, which a get on the `@adv` namespace
    // does not intersect; the responder accepts it only with the flag.
    QueryOptionsOf::get()
        .with_expose_timestamp(true)
        .with_allowed_destination(shared.dest)
        .with_timeout_ms(shared.timeout_ms)
        .with_parameters_lent_anyke(parameters.as_bytes(), true)
        .with_target(QueryTarget::All)
        .with_consolidation(ConsolidationMode::None)
}

/// Issue one get on `keyexpr` with `opts`, feeding each reply to the machine and running `finish`
/// when the get is over. MUST be called with the state lock released.
///
/// The get's record is laid out in a row its host lends ([`GetRows`]); with no row free the session
/// holds as many gets pending as it can, and the get is over before it starts, as one no leg was
/// issued for. The row goes back once the get is over and this issue has returned, whichever
/// comes last, so the fan the engine is handed stands for the whole call.
fn issue_get<E: EngineHolder>(
    shared: &Strong<Shared<E>, ByFns>,
    keyexpr: &str,
    opts: &QueryOptionsOf<'_>,
    finish: Finish,
) {
    let Some(engine) = E::upgrade(&shared.engine) else {
        return;
    };
    // The finish is written once the record lies in its row, so a session with no row left drops
    // a record that ends nothing and the get is ended here.
    let record = RecoveryGet {
        owner: Strong::as_raw(shared),
        finish: None,
        fan: CancellableFan::new(),
        row: core::ptr::null_mut(),
        one_done: AtomicBool::new(false),
    };
    let Some(taken) = shared.rows.take(&engine, record) else {
        finish_get(shared, finish);
        return;
    };
    let record = taken.record;
    // SAFETY: the row was taken just above for this get, and nothing else reaches it yet.
    unsafe {
        (*record.as_ptr()).row = taken.row.as_ptr();
        (*record.as_ptr()).finish = Some(finish);
    }
    // SAFETY: the record stands until its row goes back, which this issue's own return or end
    // gates, below.
    let fan = unsafe { &(*record.as_ptr()).fan };
    // Registered before the first leg is issued, as upstream orders it, so a teardown that starts
    // now stops the issuing. A refusal is a teardown already under way, which marks the subscriber
    // closing first, so the end below runs no finish.
    // SAFETY: the token lies in the subscriber, which every get holds, so it stands until the last
    // fan is dropped; the fan lies in its row, where it is dropped, and no engine has it yet.
    if !unsafe { fan.register(TokenRef::placed(&shared.token)) } {
        // SAFETY: no callback of the get was made, so its issuer ends it, once, and gives its row
        // back; it holds the subscriber.
        unsafe {
            finish_record::<E>(record);
            give_back_row::<E>(record);
        }
        return;
    }
    // The engine drops the callback once, when the get is over, which ends it, within the call for
    // a get that reached nobody; the row stands until this call has returned as well.
    // SAFETY: the record lies in a row taken for a get of `shared`, and its callback is made once.
    let callback = unsafe { get_callback(shared, record) };
    let _ = engine.get_on_wire(keyexpr, &WireKey::literal(), opts, Some(fan), callback);
    // SAFETY: the row goes back only once both the get's end and this return have come, so the
    // record stands here; the issuer holds the subscriber.
    unsafe {
        if other_done(record) {
            give_back_row::<E>(record);
        }
    }
}

/// A get's finish, run on the machine unless the subscriber is closing: at the end of a get the
/// engine ended, and at once for one that was not asked. The closing is read before the lock as
/// well as under it ([`Shared::deliver`]): a teardown made inside a delivery holds the lock on its
/// own thread and ends there the gets whose callbacks no call holds, which must not take it again.
fn finish_get<E: EngineHolder>(shared: &Shared<E>, finish: Finish) {
    if shared.is_closing() {
        return;
    }
    if let Some(mut state) = shared.deliver() {
        finish.run(&mut state);
    }
}

/// A key written where its holder keeps it (a subscriber's own, or one get's): as long as the
/// longest key a session stores, so a key past it is one no session would send.
type FixedKey = FixedText<{ caps::MAX_KEYEXPR_BYTES }>;

/// `text` as a key kept inline, or `None` when it is longer than a session stores.
fn fixed_key(text: &str) -> Option<FixedKey> {
    let mut key = FixedKey::new();
    key.write_str(text).is_ok().then_some(key)
}

/// The key of the startup get, `<base>/@adv/**`.
fn history_key(base: &str) -> FixedKey {
    let mut key = FixedKey::new();
    crate::advanced_ke::write_history_get_ke(&mut key, base);
    key
}

/// The key every publisher of `base` is detected on, `<base>/@adv/pub/**`, written where its
/// caller keeps it: one longer than a session stores reads as refused, as the engine refuses a key
/// no row of a session holds.
fn detection_key(base: &str) -> FixedKey {
    let mut key = FixedKey::new();
    crate::advanced_ke::write_publisher_detection_ke(&mut key, base);
    key
}

/// The key of a get of one source's cache, `<base>/@adv/*/<zid>/<eid>/**`.
fn recovery_key(base: &str, zid: &[u8], eid: u32) -> FixedKey {
    let mut key = FixedKey::new();
    crate::advanced_ke::write_recovery_get_ke(&mut key, base, zid, eid);
    key
}

/// Where a get of the subscriber is asked, as data: the key every get's one path writes or
/// lends ([`ask`]).
#[derive(Clone, Copy)]
enum GetOn<'a> {
    /// The startup get's `<base>/@adv/**`.
    History,
    /// One source's cache, `<base>/@adv/*/<zid>/<eid>/**`: a recovery get, or a sequenced late
    /// publisher's history get.
    Source(&'a [u8], u32),
    /// A late publisher's token's own key expression, the one its cache queryable is declared on.
    Token(&'a str),
}

/// Ask one get of the subscriber: on the key `on` names, with `parameters`, running `finish` when
/// it is over. The one path every get of the subscriber takes, the selector and the key as data. A
/// key too long to write is a get no session sends, and it is over before it starts. MUST be
/// called with the state lock released.
// Out of line: the recovery, the history and the late publishers' gets call this one body.
#[inline(never)]
fn ask<E: EngineHolder>(
    shared: &Strong<Shared<E>, ByFns>,
    on: GetOn<'_>,
    parameters: &GetParameters,
    finish: Finish,
) {
    // Written where this call keeps it, for the two keys the subscriber derives.
    let key;
    let keyexpr = match on {
        GetOn::History => {
            key = history_key(shared.base());
            key.finish()
        }
        GetOn::Source(zid, eid) => {
            key = recovery_key(shared.base(), zid, eid);
            key.finish()
        }
        GetOn::Token(keyexpr) => Ok(keyexpr),
    };
    match keyexpr {
        Ok(keyexpr) => issue_get(shared, keyexpr, &get_options(shared, parameters), finish),
        Err(_) => finish_get(shared, finish),
    }
}

/// Issue a `_sn` recovery get against the gapped source's `@adv` cache: the open range from the
/// next sequence number, or the bounded one a heartbeat asks for.
fn issue_recovery_query<E: EngineHolder>(
    shared: &Strong<Shared<E>, ByFns>,
    request: RecoveryRequest,
) {
    ask(
        shared,
        GetOn::Source(request.source.zid(), request.source.eid()),
        &GetParameters::recovery(request.from_sn, request.to_sn),
        Finish::Sequenced(request.tag),
    );
}

/// The late-publisher liveliness callback: on a `Put`, open a slot for the detected publisher and
/// issue its history get (outside the lock); on a `Delete`, only mark it gone.
fn on_late_publisher_detected<E: EngineHolder>(
    shared: &Strong<Shared<E>, ByFns>,
    kind: LivelinessSampleKind,
    token_keyexpr: &str,
    depth: Option<usize>,
    age: Option<core::time::Duration>,
) {
    if kind != LivelinessSampleKind::Put {
        // A departed publisher has nothing to recover, but its retention flag is how the sweep
        // learns it is not alive any more.
        #[cfg(feature = "advanced-retention")]
        if let Some(source) = parse_heartbeat_source(token_keyexpr) {
            if let Some((zid, eid)) = match source {
                AdvPublisherSource::Sequenced { zid, eid } => Some((zid, Some(eid))),
                AdvPublisherSource::Timestamped { zid } => Some((zid, None)),
                AdvPublisherSource::Unidentified => None,
            } {
                shared.lock().set_source_alive(&zid, eid, false);
            }
        }
        return;
    }
    let now = shared.now_ms();
    let parameters = GetParameters::history(depth, age);
    match parse_heartbeat_source(token_keyexpr) {
        Some(AdvPublisherSource::Sequenced { zid, eid }) => {
            let asked = {
                let mut state = shared.lock();
                let asked = state.handle_late_publisher(&zid, eid, now);
                mark_alive(&mut state, &zid, Some(eid));
                asked
            };
            if let Some(tag) = asked {
                ask(
                    shared,
                    GetOn::Source(&zid, eid),
                    &parameters,
                    Finish::Sequenced(tag),
                );
            }
        }
        Some(AdvPublisherSource::Timestamped { zid }) => {
            let asked = {
                let mut state = shared.lock();
                let asked = state.handle_late_timestamped_publisher(&zid, now);
                mark_alive(&mut state, &zid, None);
                asked
            };
            if let Some(tag) = asked {
                ask(
                    shared,
                    GetOn::Token(token_keyexpr),
                    &parameters,
                    Finish::Timestamped(tag),
                );
            }
        }
        Some(AdvPublisherSource::Unidentified) => {
            shared.lock().open_global_history_slot();
            // Counted globally, since there is no source to count it against.
            ask(
                shared,
                GetOn::Token(token_keyexpr),
                &parameters,
                Finish::History,
            );
        }
        None => {}
    }
}

/// Mark the publisher `(zid, eid)` alive, as its liveliness token says, for the sweep that spares
/// a live source. A build without the sweep (`advanced-retention`) reads no such word.
fn mark_alive(state: &mut State, zid: &[u8], eid: Option<u32>) {
    #[cfg(feature = "advanced-retention")]
    state.set_source_alive(zid, eid, true);
    #[cfg(not(feature = "advanced-retention"))]
    let _ = (state, zid, eid);
}

/// Start a job of the subscriber on its engine: every `period`, `run`, one static body of the
/// job's kind, over a weak count of the subscriber, which the engine lets go of with the job. The
/// job takes no memory, and its run moves nothing: the count is the job's context.
fn start_job<E: EngineHolder>(
    engine: &E,
    shared: &Strong<Shared<E>, ByFns>,
    period: core::time::Duration,
    run: unsafe fn(context: *mut c_void) -> bool,
) -> Result<TickerId, HostError> {
    let period_ms = u64::try_from(period.as_millis()).unwrap_or(u64::MAX);
    let context = WeakRef::into_raw(Strong::downgrade(shared));
    // SAFETY: the context is a weak count of the subscriber, let go of once by `let_go_weak`
    // after the job's last run; a run upgrades it, which it admits from any thread.
    let tick = unsafe { Tick::raw(run, context, Some(let_go_weak::<E>)) };
    engine
        .start_ticker(period_ms, tick)
        .map_err(HostError::of("the engine runs no periodic jobs"))
}

/// The subscriber a job's weak count names, while it stands and is not closing: a job that finds
/// none ends.
///
/// # Safety
/// `context` is a weak count of a subscriber ([`start_job`]) not yet let go of.
unsafe fn job_subscriber<E: EngineHolder>(
    context: *mut c_void,
) -> Option<Strong<Shared<E>, ByFns>> {
    // SAFETY: the caller's; the count is not let go of here.
    let weak = ManuallyDrop::new(unsafe { WeakRef::<Shared<E>, ByFns>::from_raw(context) });
    weak.upgrade().filter(|shared| !shared.is_closing())
}

/// The retention sweep's run: the sources nobody heard from for the retention period are let go
/// of.
///
/// # Safety
/// As [`job_subscriber`]'s.
#[cfg(feature = "advanced-retention")]
unsafe fn sweep_job<E: EngineHolder>(context: *mut c_void) -> bool {
    // SAFETY: the caller's.
    let Some(shared) = (unsafe { job_subscriber::<E>(context) }) else {
        return false;
    };
    let now = shared.now_ms();
    let period = shared.retention;
    shared.lock().reclaim_expired_sources(now, period);
    true
}

/// The periodic re-ask's run: [`run_periodic_tick`].
///
/// # Safety
/// As [`job_subscriber`]'s.
unsafe fn periodic_job<E: EngineHolder>(context: *mut c_void) -> bool {
    // SAFETY: the caller's.
    let Some(shared) = (unsafe { job_subscriber::<E>(context) }) else {
        return false;
    };
    run_periodic_tick(&shared);
    true
}

/// One periodic recovery tick: collect each source's `_sn=last+1..` request under the state lock,
/// then issue the gets with it released.
fn run_periodic_tick<E: EngineHolder>(shared: &Strong<Shared<E>, ByFns>) {
    let requests = shared.lock().periodic_requests();
    for request in requests {
        issue_recovery_query(shared, request);
    }
}

#[cfg(test)]
mod tests;
