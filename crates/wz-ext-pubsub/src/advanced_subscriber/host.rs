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
//! detection token are the port's declarations, a get is the port's one `get` with its one
//! callback, and a periodic job is the port's ticker. So the same host runs on the
//! cooperative engine, where a tick is as late as the program is slow to step the session, and on
//! the tokio engine, where it is a task.
//!
//! # How a get ends
//!
//! The subscriber keeps nothing of a get: the engine's row of it holds its one callback, which
//! names the subscriber (its lodging, of which the callback holds a count) and a tag of what the
//! machine does when the get ends (`Finish`: close its source's row, flush what it buffered). The
//! engine drops the callback once, when the get is over, which hands the tag back, and the finish
//! it names runs there, exactly once ([`ReplyCallback::of_owner`]).
//!
//! # How a subscriber is taken down
//!
//! Dropping the handle retracts the entities in the order the tokio runtime's does, and in the
//! middle of them ends the gets in flight, every one the engine holds of this subscriber
//! ([`SessionEngine::cancel_gets_of`]), so that nothing arriving afterwards reaches the
//! application's callback, which the application may free the moment the handle is dropped. A
//! cancelled get's callback is dropped by the engine, and a dropped callback is a get's end for
//! any reason, so the host sets `closing` first: a get that ends because it was cancelled does not
//! flush into a callback that is going away.
//!
//! The machine keeps no lock of its own: it is the column of the subscription's row
//! ([`SessionEngine::attach_column`]), every entry of it (a sample, a heartbeat, a late
//! publisher's token, a get's reply and end, a job's run) walked by the engine under the lock its
//! deliveries to the row are serialized by, and what a walk hands on is handed by the column with
//! no lock of the engine held, in the order the walks staged it. The application may drop the
//! handle inside one of its callbacks, a hand-out of the column: an engine waits there for no call
//! of a get, which may wait behind the hand-out, and a walk made after the teardown finds the
//! subscriber closing and reaches nothing. Made anywhere else, the teardown waits until no call of
//! a get runs.
//!
//! This is the widest form (history, which implies recovery), the one a C ABI's option struct
//! asks for. A build that wants less links the machine and the plans alone.

use alloc::sync::Arc;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::fmt::Write as _;
use core::mem::{ManuallyDrop, MaybeUninit};
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use wz_capi_port::column::{
    Ask, AskOn, Column, ColumnLife, ColumnOut, Entry, Handed, Job, Side, Staged,
};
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
use wz_session_core::sink::{SampleRef, SampleView as _};
use wz_session_core::text_out::FixedText;

use super::options::AdvancedSubscriberOptions;
use super::plans::{
    heartbeat_number, parse_heartbeat_source, recovery_query_timeout_ms, AdvPublisherSource,
    GetParameters, RecoveredView,
};
use super::state::{
    Delivery, Miss, MissHandlers, OnSample, PendingSpan, RecoveryRequest, SampleMissListener,
    SourceTag, State,
};
use crate::prelude::*;
use crate::sync::{lock_or_panic, Mutex};

use wz_capi_port::ext_listeners::{ExtListener, ExtRow};
use wz_capi_port::lodge::{ByFns, Lodging, NoPlace, Strong};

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
    /// The bytes the machine holds samples back in, which it names by their address
    /// ([`State::write_in`]): a record staged to be handed on is read here, where it lies, with no
    /// lock held ([`hand_machine`]).
    span: UnsafeCell<PendingSpan>,
    /// The machine, the column of the subscription's row: walked by the engine under its lock,
    /// one walk at a time ([`walk_machine`]), so it keeps no lock of its own.
    state: UnsafeCell<State>,
    /// The application's sample callback, called by the column's hand-outs, which the engine makes
    /// one at a time.
    on_sample: UnsafeCell<OnSample>,
    /// The miss listeners: told by the hand-outs, and declared and retracted by the program.
    misses: Mutex<MissHandlers>,
    /// How many of the records staged to be handed on were handed since the last walk, which lets
    /// them go ([`State::walk`]).
    handed: AtomicUsize,
    /// The subscription's row, whose column the machine is: its word, 0 until it is declared.
    row: AtomicU64,
    /// Set before the gets are cancelled, and never cleared: from then on nothing reaches the
    /// application's callback.
    closing: AtomicBool,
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
    /// What lets go of the count of this part the engine holds for the subscription's column,
    /// which the engine runs once it is done with the row: written by [`attach_machine`] with
    /// that count, before the engine is handed it, and run by no one before.
    column_life: UnsafeCell<ColumnLife>,
}

impl<E: EngineHolder> Shared<E> {
    /// A subscriber of `engine` on `base_keyexpr` with no get in flight, made in `place`, where it
    /// stays: its machine is written by `state` in its place, over the span beside it, which it
    /// holds samples back in ([`State::write_in`]), and hands its samples to `on_sample` and its
    /// holes to `misses` through its column's hand-outs.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self`, aligned for it and holds none; what is made there
    /// is not moved until it is dropped there.
    #[allow(clippy::too_many_arguments)]
    unsafe fn write_in(
        place: NonNull<Self>,
        engine: E::Handle,
        state: impl FnOnce(&mut MaybeUninit<State>, NonNull<PendingSpan>) -> &mut State,
        on_sample: OnSample,
        misses: MissHandlers,
        base_keyexpr: FixedKey,
        dest: Locality,
        timeout_ms: u32,
    ) {
        let at = place.as_ptr();
        // SAFETY: the caller's: each field is written once through a pointer to it, not null as
        // it is inside the place; the span is written by the machine's maker, which zeroes it.
        unsafe {
            addr_of_mut!((*at).engine).write(engine);
            let span = NonNull::new_unchecked(UnsafeCell::raw_get(addr_of_mut!((*at).span)));
            let machine = &mut *addr_of_mut!((*at).state).cast::<MaybeUninit<State>>();
            state(machine, span);
            addr_of_mut!((*at).on_sample).write(UnsafeCell::new(on_sample));
            Mutex::init_at(NonNull::new_unchecked(addr_of_mut!((*at).misses)), |cell| {
                cell.write(misses)
            });
            addr_of_mut!((*at).handed).write(AtomicUsize::new(0));
            addr_of_mut!((*at).row).write(AtomicU64::new(0));
            addr_of_mut!((*at).closing).write(AtomicBool::new(false));
            addr_of_mut!((*at).base_keyexpr).write(base_keyexpr);
            addr_of_mut!((*at).dest).write(dest);
            addr_of_mut!((*at).timeout_ms).write(timeout_ms);
            addr_of_mut!((*at).late).write((None, None));
            #[cfg(feature = "advanced-retention")]
            addr_of_mut!((*at).retention).write(core::time::Duration::ZERO);
            // Names no count until the column takes one (`attach_machine`).
            addr_of_mut!((*at).column_life).write(UnsafeCell::new(ColumnLife::new(
                let_go::<E>,
                core::ptr::null_mut(),
            )));
        }
    }

    /// The key expression this subscriber subscribes to.
    fn base(&self) -> &str {
        self.base_keyexpr.prefix()
    }

    fn is_closing(&self) -> bool {
        self.closing.load(Ordering::Acquire)
    }

    /// The subscription's row, once it is declared.
    fn row(&self) -> Option<EntityRow> {
        match self.row.load(Ordering::Acquire) {
            0 => None,
            bits => Some(EntityRow::from_bits(bits)),
        }
    }

    /// Walk the machine with `entry` through the engine, as the column of the subscription's row:
    /// what the walk hands on is handed with no lock of the engine held. Nothing once the
    /// subscriber is closing, or before its row stands.
    fn walk(&self, entry: Entry<'_>) {
        if self.is_closing() {
            return;
        }
        if let (Some(engine), Some(row)) = (E::upgrade(&self.engine), self.row()) {
            engine.walk_column(row, entry);
        }
    }

    /// The span the machine holds samples back in, by its address.
    fn span(&self) -> NonNull<[u8]> {
        // SAFETY: the span lies in the subscriber, never null.
        PendingSpan::at(unsafe { NonNull::new_unchecked(self.span.get()) })
    }

    /// Hand `sample` to the application's callback, unless the subscriber is closing.
    ///
    /// # Safety
    /// From a hand-out of the machine's column, which the engine makes one at a time.
    unsafe fn hand_sample(&self, sample: Delivery<'_>) {
        if self.is_closing() {
            return;
        }
        // SAFETY: the caller's: no other hand-out reaches the callback meanwhile.
        unsafe { (*self.on_sample.get()).call(sample) };
    }
}

// SAFETY: the machine and the sample callback are reached by the engine's walks and hand-outs, each
// made by one thread at a time as the engine's column contract has them; every other field is
// `Send` and `Sync`.
unsafe impl<E: EngineHolder> Sync for Shared<E> {}

/// What the machine does when a get is over: a source's get names the source's row, which its
/// end closes with no search and no copy of the source's name. Carried by the get's row as its
/// tag ([`Self::tag`]), which its end hands back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Finish {
    /// The startup get, or a late publisher's whose source is not identified.
    History,
    /// A sequenced source's recovery or late-publisher get.
    Sequenced(SourceTag),
    /// A timestamped late publisher's get.
    Timestamped(SourceTag),
}

/// The bits of a get's tag its finish's kind takes, below its source's tag.
const FINISH_KIND_BITS: u32 = 2;

const _: () = assert!(
    SourceTag::WORD_BITS + FINISH_KIND_BITS <= u64::BITS,
    "a finish's kind and its source's tag fit one tag"
);

impl Finish {
    fn run(self, state: &mut State) {
        match self {
            Self::History => state.finish_history(),
            Self::Sequenced(tag) => state.finish_recovery(tag),
            Self::Timestamped(tag) => state.finish_timestamped_recovery(tag),
        }
    }

    /// The finish as the tag a get's row keeps and its end hands back: its kind in the low bits,
    /// its source's tag above them.
    fn tag(self) -> u64 {
        match self {
            Self::History => 0,
            Self::Sequenced(source) => 1 | (source.word() << FINISH_KIND_BITS),
            Self::Timestamped(source) => 2 | (source.word() << FINISH_KIND_BITS),
        }
    }

    /// The finish [`Self::tag`] made `tag` of.
    fn of_tag(tag: u64) -> Self {
        let source = || SourceTag::of_word(tag >> FINISH_KIND_BITS);
        match tag & ((1 << FINISH_KIND_BITS) - 1) {
            1 => Self::Sequenced(source()),
            2 => Self::Timestamped(source()),
            _ => Self::History,
        }
    }
}

/// A reply of any leg of a get: walked through the machine, which holds it back as a recovered
/// sample.
///
/// # Safety
/// `owner` is the subscriber's part, which the engine holds for the get its column owns
/// ([`issue_get`]).
unsafe fn on_reply<E: EngineHolder>(owner: *mut c_void, reply: &dyn ReplyView) {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(owner) };
    shared.walk(Entry::Reply { tag: 0, reply });
}

/// The get's end, its callback let go of with the tag its row kept: the finish the tag names is
/// walked through the machine. The engine lets its hold of the part go after this.
///
/// # Safety
/// As [`on_reply`]'s, called once, after the get's last call.
unsafe fn end_get<E: EngineHolder>(owner: *mut c_void, tag: u64) {
    // SAFETY: the caller's.
    unsafe { held::<E>(owner) }.walk(Entry::GetEnd { tag });
}

/// A subscription callback of the subscriber's own, in the engine's raw form over the subscriber's
/// part, which the engine's column holds while the row's callback stands: the subscription's own
/// row is the column's, and a side row is tied to it ([`SessionEngine::tie_to_column`]). No
/// memory is taken for it, and it holds nothing.
fn own_sink<E: EngineHolder>(
    shared: &Strong<Shared<E>, ByFns>,
    call: unsafe fn(context: *mut c_void, sample: &SampleRef<'_>),
) -> SubscriberSink {
    // SAFETY: the context is the part, which stands while the row's callback does (above); a
    // call reads it through a shared borrow, which it admits from any thread.
    unsafe { SubscriberSink::raw(call, Strong::as_raw(shared).cast_mut(), None) }
}

/// The subscriber a callback's context names, its part, as a count left held: one the caller
/// neither takes nor lets go of.
///
/// # Safety
/// `context` is the part of a subscriber that stands for the call ([`own_sink`], [`issue_get`],
/// [`start_job`]), or a count of one not yet let go of ([`attach_machine`]).
unsafe fn held<E: EngineHolder>(context: *mut c_void) -> ManuallyDrop<Strong<Shared<E>, ByFns>> {
    // SAFETY: the caller's; the count is not let go of here, as the value is never dropped.
    ManuallyDrop::new(unsafe { Strong::from_raw(context) })
}

/// Let go of a count of the subscriber: the one its column holds, by the column's let-go.
///
/// # Safety
/// `context` is a count of the subscriber given up by [`Strong::into_raw`], let go of once, here.
unsafe fn let_go<E: EngineHolder>(context: *mut c_void) {
    // SAFETY: the caller's.
    drop(ManuallyDrop::into_inner(unsafe { held::<E>(context) }));
}

/// The live subscription's callback where the engine does not walk the row's column itself as it
/// dispatches the sample: the sample walked through the machine. Before the column stands, the
/// sample reaches no machine and is let go, as one that came before the declaration.
///
/// # Safety
/// As [`held`]'s.
unsafe fn on_live<E: EngineHolder>(context: *mut c_void, view: &SampleRef<'_>) {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(context) };
    shared.walk(Entry::Sample(view));
}

/// The heartbeat subscription's callback: walked through the machine.
///
/// # Safety
/// As [`held`]'s.
unsafe fn on_heartbeat<E: EngineHolder>(context: *mut c_void, view: &SampleRef<'_>) {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(context) };
    shared.walk(Entry::Side(Side::Heartbeat, view));
}

/// The late-publisher liveliness subscription's callback, in the engine's raw form over the
/// subscriber's part, as [`own_sink`]'s: walked through the machine.
///
/// # Safety
/// As [`held`]'s.
unsafe fn on_late_publisher<E: EngineHolder>(context: *mut c_void, sample: LivelinessSample<'_>) {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(context) };
    shared.walk(Entry::Token(&sample));
}

/// A program's miss callback as a listener row holds it, called through its lock, as a row may be
/// called from several threads.
type MissFn = Mutex<Box<dyn FnMut(Miss) + Send>>;

/// The owner a subscription's listener rows are kept under: its row's word.
fn owner_of(row: EntityRow) -> usize {
    // The word as the platform's: a row names its table and its place in the low bits.
    row.bits() as usize
}

/// A listener row's call of a program's miss callback.
///
/// # Safety
/// `event` is a `Miss` that stands for the call; `context` is a [`MissFn`] the row holds.
unsafe extern "C" fn call_miss(event: *const c_void, context: *mut c_void) {
    // SAFETY: the caller's.
    let (miss, callback) = unsafe { (*event.cast::<Miss>(), &*context.cast::<MissFn>()) };
    (lock_or_panic(callback, super::state::STATE_POISONED))(miss);
}

/// A listener row's let-go of a program's miss callback.
///
/// # Safety
/// `context` is a [`MissFn`] boxed by [`EngineSubscriber::sample_miss_listener`], let go of once.
unsafe extern "C" fn drop_miss(context: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { Box::from_raw(context.cast::<MissFn>()) });
}

/// A sample-miss listener's retraction: its row of the engine's listener rows, named by its word,
/// retracted if the engine stands; a row its subscriber already took with it names nothing.
///
/// # Safety
/// `context` is a box of an engine's handle ([`EngineSubscriber::sample_miss_listener`]) not yet
/// let go of.
unsafe fn retract_miss<E: EngineHolder>(context: *mut c_void, word: usize) {
    // SAFETY: the caller's.
    let handle = unsafe { &*context.cast::<E::Handle>() };
    if let Some(engine) = E::upgrade(handle) {
        if let Some(rows) = engine.ext_listeners() {
            // A call of the row may be the one retracting it: its callback goes with that call.
            rows.retract_waiting(ExtRow::from_word(word), false);
        }
    }
}

/// Let go of a sample-miss listener's box of its engine's handle.
///
/// # Safety
/// As [`retract_miss`]'s, called once, last.
unsafe fn let_go_miss<E: EngineHolder>(context: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { Box::from_raw(context.cast::<E::Handle>()) });
}

/// What a subscriber declared on its engine, as the rows of the engine's tables it took and the
/// one count of the engine it retracts them on: the subscription, the two jobs, the end of the
/// gets in flight, the late-publisher subscription, the heartbeat subscription and the detection
/// token, retracted in that order, the tokio runtime's, when this is dropped. Filled as each part
/// stands, so a declaration refused part way retracts exactly what stood.
struct Rows<E: EngineHolder> {
    engine: E,
    subscriber: Option<EntityRow>,
    periodic: Option<TickerId>,
    #[cfg(feature = "advanced-retention")]
    retention: Option<TickerId>,
    /// The subscriber whose gets in flight the teardown ends, as the engine finds them by it.
    /// None once the subscriber goes to the background, which leaves them running to their
    /// Final.
    gets: Option<Strong<Shared<E>, ByFns>>,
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
            gets: None,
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
        self.gets = None;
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
            // The subscription's listeners go with it.
            if let Some(rows) = engine.ext_listeners() {
                rows.retract_owner_waiting(owner_of(row), false);
            }
        }
        if let Some(job) = self.periodic.take() {
            engine.stop_ticker(job);
        }
        #[cfg(feature = "advanced-retention")]
        if let Some(job) = self.retention.take() {
            engine.stop_ticker(job);
        }
        if let Some(shared) = self.gets.take() {
            shared.closing.store(true, Ordering::Release);
            // An engine waits for no call of the gets from inside one of its own deliveries or of
            // the column's own hand-outs, where such a call may wait behind this thread: each get
            // lets go of the subscriber as its call ends, and a walk made after this finds it
            // closing.
            engine.cancel_gets_of(Strong::as_raw(&shared), true);
        }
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

/// A [`SubscriberCore`] its host lends one declaration, and how the host takes it back.
pub struct LentCore<E: EngineHolder> {
    core: NonNull<SubscriberCore<E>>,
    counted: CoreCounted,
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
        }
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
        let subscriber = Self::declare(engine, keyexpr, options, on_sample)?;
        // Kept in the subscriber's row until the subscriber goes.
        subscriber.sample_miss_listener(on_miss).background();
        Ok(subscriber)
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
            unsafe { write_shared_part(place, engine, base_keyexpr, &options, callbacks) }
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
        let make = |place: NonNull<Shared<E>>| {
            // SAFETY: the place is the lent core's, valid for one `Shared`, holding none, never
            // moved while it is counted.
            unsafe { write_shared_part(place, engine, base_keyexpr, options, callbacks) }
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
        rows.gets = Some(shared.clone());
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
        // The machine is the column of the subscription's row: every entry of it is walked under
        // the engine's lock, and what it hands on is handed by the column with none held.
        shared.row.store(subscriber.bits(), Ordering::Release);
        attach_machine(engine, shared, subscriber)
            .map_err(HostError::of("the engine holds no subscriber's machine"))?;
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

        // The key every publisher of the subscriber is detected on, written once for the two
        // subscriptions on it.
        let key = crate::advanced_ke::publisher_detection_key(base);
        let detection = key.as_ref().map(crate::advanced_ke::AdvKey::prefix);

        // The late-publisher subscription, declared to replay the tokens already alive: the
        // startup get is a snapshot, and a publisher whose cache filled after it is met here.
        if history.is_some_and(|h| h.detect_late_publishers) {
            let keyexpr = detection.ok_or(HostError::Declined(Refusal::KeyTooLong))?;
            // SAFETY: the context is the part, which stands while the row's callback does: the row
            // is tied to the subscription's column below; a call reads it through a shared borrow,
            // which it admits from any thread.
            let sink = unsafe {
                LivelinessSink::raw(
                    on_late_publisher::<E>,
                    Strong::as_raw(shared).cast_mut(),
                    None,
                )
            };
            let row = declarer.entity(
                engine,
                keyexpr,
                EntityRole::LatePublishers,
                EntityOrder::LivelinessSubscriber {
                    history: true,
                    sink,
                },
            )?;
            rows.late_publishers = Some(row);
            engine
                .tie_to_column(row, subscriber)
                .map_err(HostError::of(
                    "the engine ties no side subscription to a column",
                ))?;
        }

        // The heartbeat subscription, in the place pico declares it, and degraded rather than
        // failing when its derived key is one the outbound gate refuses.
        if recovery.is_some_and(|c| c.heartbeat()) {
            let keyexpr = detection.ok_or(HostError::Declined(Refusal::KeyTooLong))?;
            if crate::advanced_ke::adv_ke_is_outbound_safe(keyexpr) {
                let row = declarer.entity(
                    engine,
                    keyexpr,
                    EntityRole::Heartbeat,
                    EntityOrder::Subscriber {
                        allowed_origin: options.allowed_origin,
                        sink: own_sink(shared, on_heartbeat::<E>),
                    },
                )?;
                rows.heartbeat = Some(row);
                engine
                    .tie_to_column(row, subscriber)
                    .map_err(HostError::of(
                        "the engine ties no side subscription to a column",
                    ))?;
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
    /// own, by dropping the handle or [`SampleMissListener::undeclare`]. The listener is a row of
    /// the engine's listener rows owned by the subscription's row
    /// ([`SessionEngine::ext_listeners`]), and its handle names the engine and that row alone, so a
    /// listener that outlives its subscriber reaches nothing and retracts nothing. An engine that
    /// keeps no listener rows, or whose rows are full, holds none: the callback is let go of here.
    pub fn sample_miss_listener(
        &self,
        callback: impl FnMut(Miss) + Send + 'static,
    ) -> SampleMissListener {
        let engine = self.engine();
        let declared = self.shared.row().and_then(|row| {
            let rows = engine.ext_listeners()?;
            let place: Box<MissFn> = Box::new(Mutex::new(Box::new(callback)));
            // SAFETY: the context is the boxed callback, which `call_miss` reads through its lock
            // from any thread, and `drop_miss` lets go of once, after the last call.
            let listener = unsafe {
                ExtListener::raw(
                    call_miss,
                    Box::into_raw(place).cast::<c_void>(),
                    Some(drop_miss),
                )
            };
            rows.insert(
                owner_of(row),
                listener,
                wz_session_core::caps::MAX_SAMPLE_MISS_LISTENERS,
            )
            .ok()
        });
        let handle = Box::into_raw(Box::new(E::downgrade(engine))).cast::<c_void>();
        // SAFETY: the context is a box of the engine's handle, which `retract_miss` upgrades from
        // any thread and `let_go_miss` lets go of once, last.
        unsafe {
            SampleMissListener::lent(
                declared.map_or(0, ExtRow::word),
                handle,
                retract_miss::<E>,
                let_go_miss::<E>,
            )
        }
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
/// machine `options` asks for delivering to `on_sample` and `misses`, made in `place`.
///
/// # Safety
/// As [`Shared::write_in`].
unsafe fn write_shared_part<E: EngineHolder>(
    place: NonNull<Shared<E>>,
    engine: &E,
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
            // The machine hands nothing on itself: its host's column hands its samples to the
            // application's callback and its holes to the listeners, both kept beside it.
            |cell, span| {
                State::write_in(
                    cell,
                    span,
                    OnSample::none(),
                    MissHandlers::default(),
                    options.recovery.is_some(),
                    usize::from(history.is_some()),
                    history
                        .as_ref()
                        .and_then(|h| h.sample_depth)
                        .unwrap_or(usize::MAX),
                )
            },
            callbacks.on_sample,
            callbacks.misses,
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
/// The get's callback names the subscriber's part, its owner, which the engine holds for the get
/// its column owns, and carries `finish` as its tag ([`Finish::tag`]): the engine keeps both in its row of the get and hands the tag back at the
/// get's end, within the call for a get it refused or that reached nobody, so the subscriber keeps
/// no record of the get and the teardown finds it by the subscriber
/// ([`SessionEngine::cancel_gets_of`]). A get asked once the subscriber is closing is not asked.
fn issue_get<E: EngineHolder>(
    shared: &Strong<Shared<E>, ByFns>,
    keyexpr: &str,
    opts: &QueryOptionsOf<'_>,
    finish: Finish,
) {
    let Some(engine) = E::upgrade(&shared.engine) else {
        return;
    };
    if shared.is_closing() {
        return;
    }
    let owner = Strong::as_raw(shared).cast_mut();
    // SAFETY: the owner is the part, which the engine holds for the get, its column owning it,
    // until the get's end has run; a call reads the part through a shared borrow, which it admits
    // from any thread, and takes no lock the engine holds as it calls.
    let callback =
        unsafe { ReplyCallback::of_owner(on_reply::<E>, owner, finish.tag(), end_get::<E>) };
    let _ = engine.get(
        wz_capi_port::GetAsk {
            keyexpr,
            wire: &WireKey::literal(),
            of: wz_capi_port::GetOf::Query(opts),
        },
        None,
        callback,
    );
}

/// A get's finish, walked through the machine unless the subscriber is closing: at once for a get
/// that was not asked, as the engine walks the end of one it asked.
fn finish_get<E: EngineHolder>(shared: &Shared<E>, finish: Finish) {
    shared.walk(Entry::GetEnd { tag: finish.tag() });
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

/// A late publisher's liveliness token, walked: on a `Put`, open a slot for the detected publisher
/// and stage its history get; on a `Delete`, only mark it gone. The token's key is read once, by
/// the one reader of the `@adv` key ([`parse_heartbeat_source`]), and a key it refuses asks
/// nothing; the get goes to the source's cache for a numbered publisher and to the token's own key
/// otherwise, which the machine keeps until the get is asked.
fn walk_late_publisher(state: &mut State, token: &LivelinessSample<'_>, now: u64) {
    let Some(source) = parse_heartbeat_source(token.keyexpr) else {
        return;
    };
    let (zid, eid) = match &source {
        AdvPublisherSource::Sequenced { zid, eid } => (Some(zid), Some(*eid)),
        AdvPublisherSource::Timestamped { zid } => (Some(zid), None),
        AdvPublisherSource::Unidentified => (None, None),
    };
    if token.kind != LivelinessSampleKind::Put {
        // A departed publisher has nothing to recover, but its retention flag is how the sweep
        // learns it is not alive any more.
        #[cfg(feature = "advanced-retention")]
        if let Some(zid) = zid {
            state.set_source_alive(zid, eid, false);
        }
        return;
    }
    let finish = match &source {
        AdvPublisherSource::Sequenced { zid, eid } => state
            .handle_late_publisher(zid, *eid, now)
            .map(Finish::Sequenced),
        AdvPublisherSource::Timestamped { zid } => state
            .handle_late_timestamped_publisher(zid, now)
            .map(Finish::Timestamped),
        AdvPublisherSource::Unidentified => {
            // Counted globally, since there is no source to count it against.
            state.open_global_history_slot();
            Some(Finish::History)
        }
    };
    if let Some(zid) = zid {
        mark_alive(state, zid, eid);
    }
    let Some(finish) = finish else {
        return;
    };
    let on = match &source {
        AdvPublisherSource::Sequenced { zid, eid } => {
            EntityGlobalId::new(zid, *eid).map(AskOn::Source)
        }
        _ => state.keep_key(token.keyexpr).map(AskOn::Key),
    };
    match on {
        Some(on) => state.stage_ask(Ask {
            tag: finish.tag(),
            on,
            range: None,
        }),
        // A get no key could be kept for is over before it starts.
        None => finish.run(state),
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

/// Stage the recovery get `request` asks for.
fn stage_recovery(state: &mut State, request: RecoveryRequest) {
    state.stage_ask(Ask {
        tag: Finish::Sequenced(request.tag).tag(),
        on: AskOn::Source(request.source),
        range: Some((request.from_sn, request.to_sn)),
    });
}

/// The heartbeat `view` carries, walked: a publisher's last sequence number, which asks for what
/// the subscriber has not seen of it.
fn walk_heartbeat(state: &mut State, view: &SampleRef<'_>, now: u64) {
    if view.kind != SampleKind::Put {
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
    if let Some(request) = state.handle_heartbeat(&zid, eid, last_sn, now) {
        stage_recovery(state, request);
    }
}

/// The column's walk: `entry` through the machine at the engine's time `now`, under the engine's
/// lock, what it hands on staged into `staged`. A subscriber that is closing walks nothing.
///
/// # Safety
/// `at` is the subscriber's part ([`Strong::as_raw`]), which stands while its row does; the walks
/// of the column are made one at a time.
// Out of line: every entry of the machine, on every engine, walks this one body.
#[inline(never)]
unsafe fn walk_machine<E: EngineHolder>(
    at: *mut c_void,
    entry: Entry<'_>,
    now: u64,
    staged: &mut dyn Staged,
) {
    // SAFETY: the caller's.
    let shared = unsafe { Strong::<Shared<E>, ByFns>::value_of(at) };
    if shared.is_closing() {
        return;
    }
    let handed = shared.handed.swap(0, Ordering::AcqRel);
    let entry_at = match &entry {
        Entry::Sample(sample) => core::ptr::from_ref::<SampleRef<'_>>(*sample).cast::<()>(),
        _ => core::ptr::null(),
    };
    // SAFETY: the caller's: this walk is the machine's one reach now.
    let state = unsafe { &mut *shared.state.get() };
    state.walk(staged, entry_at, handed, |state| match entry {
        Entry::Sample(sample) => {
            if let Some(request) = state.handle_live(sample, now) {
                stage_recovery(state, request);
            }
        }
        Entry::Side(Side::Heartbeat, view) => walk_heartbeat(state, view, now),
        Entry::Side(Side::LatePublishers, _) => {}
        Entry::Token(token) => walk_late_publisher(state, token, now),
        Entry::Reply { reply, .. } => {
            // `_anyke` opts out of the responder's reply-keyexpr guard, and this is the local half
            // upstream pairs it with. Recovered, not live: the get that produced this reply is the
            // one in flight, so a gap here must not fan another.
            if wz_session_core::keyexpr_match::keyexpr_intersects(shared.base(), reply.keyexpr()) {
                if let Some(view) = RecoveredView::of(reply) {
                    let _ = state.handle_recovered(&view, now);
                }
            }
        }
        Entry::GetEnd { tag } => Finish::of_tag(tag).run(state),
        Entry::Tick(Job::Periodic) => {
            for request in state.periodic_requests() {
                stage_recovery(state, request);
            }
        }
        #[cfg(feature = "advanced-retention")]
        Entry::Tick(Job::Retention) => {
            state.reclaim_expired_sources(now, shared.retention);
        }
        #[cfg(not(feature = "advanced-retention"))]
        Entry::Tick(Job::Retention) => {}
        Entry::Owed => state.restage(),
    });
}

/// Hand on `out`, one thing the machine staged: a held record to the application where it lies in
/// `span`, a hole to the listeners, a get to the engine. `true` for a record of the span the
/// hand-out read, which is let go of once it is handed.
///
/// # Safety
/// As [`hand_machine`]'s, `out` staged by a walk of this subscriber's column.
unsafe fn hand_out_one<E: EngineHolder>(
    shared: &Strong<Shared<E>, ByFns>,
    out: &ColumnOut,
) -> bool {
    match *out {
        ColumnOut::Held(at) => {
            // SAFETY: the caller's: the record was staged to be handed and is kept until it is.
            if let Some(view) =
                unsafe { crate::advanced_cache::ring::record_view(shared.span(), at) }
            {
                // SAFETY: the caller's: hand-outs are made one at a time.
                unsafe { shared.hand_sample(Delivery::Lent(&view)) };
            }
            true
        }
        ColumnOut::Miss { source, nb } => {
            if !shared.is_closing() {
                let miss = Miss::of(source, nb);
                // The listeners the subscriber was made with, in the form its host made them.
                lock_or_panic(&shared.misses, super::state::STATE_POISONED).fire(miss);
                // The listeners of the subscription's row ([`EngineSubscriber::sample_miss_listener`]).
                if let (Some(engine), Some(row)) = (E::upgrade(&shared.engine), shared.row()) {
                    if let Some(rows) = engine.ext_listeners() {
                        let event = core::ptr::from_ref(&miss).cast::<c_void>();
                        rows.each(owner_of(row), &mut |listener| {
                            // SAFETY: a row of this owner is a callback `sample_miss_listener`
                            // made, which reads the `Miss` it is handed for the call alone.
                            unsafe { (listener.function())(event, listener.context()) };
                        });
                    }
                }
            }
            false
        }
        ColumnOut::Ask(ask) => {
            let finish = Finish::of_tag(ask.tag);
            let parameters = match ask.range {
                Some((from_sn, to_sn)) => GetParameters::recovery(from_sn, to_sn),
                None => GetParameters::history(shared.late.0, shared.late.1),
            };
            match ask.on {
                AskOn::History => self::ask(shared, GetOn::History, &parameters, finish),
                AskOn::Source(source) => self::ask(
                    shared,
                    GetOn::Source(source.zid(), source.eid()),
                    &parameters,
                    finish,
                ),
                AskOn::Key(at) => {
                    // SAFETY: as the held record's: the key is kept until the get is asked.
                    match unsafe { crate::advanced_cache::ring::record_view(shared.span(), at) } {
                        Some(view) => {
                            self::ask(shared, GetOn::Token(view.keyexpr()), &parameters, finish);
                        }
                        None => finish_get(shared, finish),
                    }
                    return true;
                }
            }
            false
        }
    }
}

/// The column's hand: what a walk staged, handed on with no lock of the engine held, one hand-out
/// at a time as the engine makes them.
///
/// # Safety
/// As [`walk_machine`]'s; the hand-outs of the column are made one at a time.
unsafe fn hand_machine<E: EngineHolder>(at: *mut c_void, handed: Handed<'_>) {
    // SAFETY: the caller's: the part stands while its row does, and the count is not let go of.
    let shared = unsafe { held::<E>(at) };
    match handed {
        // SAFETY: the caller's.
        Handed::Entry(sample) => unsafe { shared.hand_sample(Delivery::Lent(sample)) },
        Handed::Out(out) => {
            // SAFETY: the caller's.
            if unsafe { hand_out_one(&shared, out) } {
                shared.handed.fetch_add(1, Ordering::AcqRel);
            }
        }
        // An engine with no round hands what its walk kept here, its walks and hand-outs of the
        // column made one at a time, so the machine is this hand-out's alone.
        Handed::Kept(_) => {
            // SAFETY: as above.
            while let Some(out) = unsafe { (*shared.state.get()).take_kept() } {
                // SAFETY: the caller's.
                if unsafe { hand_out_one(&shared, &out) } {
                    if let ColumnOut::Held(at)
                    | ColumnOut::Ask(Ask {
                        on: AskOn::Key(at), ..
                    }) = out
                    {
                        // SAFETY: as above.
                        unsafe { (*shared.state.get()).let_go_record(at) };
                    }
                }
            }
        }
    }
}

/// The column of `shared`'s subscription row: its walk and its hand over the subscriber's part,
/// named by its address.
fn column_of<E: EngineHolder>(shared: &Strong<Shared<E>, ByFns>) -> Column {
    // SAFETY: the part stands while the row does, which its own callback's count holds, and the
    // engine walks the column one walk at a time and hands it on one hand-out at a time.
    unsafe {
        Column::new(
            NonNull::new_unchecked(Strong::as_raw(shared).cast_mut()),
            walk_machine::<E>,
            hand_machine::<E>,
        )
    }
}

/// Hold the machine of `shared` as the column of its subscription's row `row`, the engine holding
/// a count of the part for it, which the let-go the part keeps lets go of once the engine is done
/// with the row ([`SessionEngine::attach_column`]). A refusal lets the count go here.
fn attach_machine<E: EngineHolder>(
    engine: &E,
    shared: &Strong<Shared<E>, ByFns>,
    row: EntityRow,
) -> Result<(), Refusal> {
    let counted = Strong::into_raw(shared.clone());
    let node = shared.column_life.get();
    // SAFETY: the life is written once, here, before the engine is handed it: the subscription
    // holds one column, attached once, and nothing holds the place before. Its let-go lets go of
    // the count taken above, once, on any thread.
    unsafe { node.write(ColumnLife::new(let_go::<E>, counted)) };
    // SAFETY: the let-go lies in the part, which the count it lets go of holds until it has run,
    // and is handed to this one attachment. The column's place is the part, which the same count
    // holds.
    let attached =
        unsafe { engine.attach_column(row, column_of(shared), NonNull::new_unchecked(node)) };
    if attached.is_err() {
        // SAFETY: the count taken above, which the engine refused and so keeps nothing of.
        unsafe { let_go::<E>(counted) };
    }
    attached
}

/// Start a job of the subscriber on its engine: every `period`, `run`, one static body of the
/// job's kind, over the subscriber's part, its owner, which the engine holds for the job its
/// column owns until it lets the job go. The job takes no memory and holds nothing.
fn start_job<E: EngineHolder>(
    engine: &E,
    shared: &Strong<Shared<E>, ByFns>,
    period: core::time::Duration,
    run: unsafe fn(owner: *mut c_void) -> bool,
) -> Result<TickerId, HostError> {
    let period_ms = u64::try_from(period.as_millis()).unwrap_or(u64::MAX);
    // SAFETY: the owner is the part, which the engine holds for the job (above); a run reads it
    // through a shared borrow, which it admits from any thread.
    let tick = unsafe { Tick::of_owner(run, Strong::as_raw(shared).cast_mut()) };
    engine
        .start_ticker(period_ms, tick)
        .map_err(HostError::of("the engine runs no periodic jobs"))
}

/// The retention sweep's run, walked through the machine: the sources nobody heard from for the
/// retention period are let go of. The job goes on until it is stopped.
///
/// # Safety
/// `owner` is the subscriber's part, which the engine holds for the job ([`start_job`]).
#[cfg(feature = "advanced-retention")]
unsafe fn sweep_job<E: EngineHolder>(owner: *mut c_void) -> bool {
    // SAFETY: the caller's.
    unsafe { held::<E>(owner) }.walk(Entry::Tick(Job::Retention));
    true
}

/// The periodic re-ask's run, walked through the machine: each source's `_sn=last+1..` get. The
/// job goes on until it is stopped.
///
/// # Safety
/// As [`sweep_job`]'s.
unsafe fn periodic_job<E: EngineHolder>(owner: *mut c_void) -> bool {
    // SAFETY: the caller's.
    unsafe { held::<E>(owner) }.walk(Entry::Tick(Job::Periodic));
    true
}

#[cfg(test)]
mod tests;
