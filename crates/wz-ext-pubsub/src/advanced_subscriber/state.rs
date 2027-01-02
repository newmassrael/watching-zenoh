// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The per-source ordering machine of an advanced subscriber, and the sample-miss listeners it
//! reports holes to.
//!
//! The machine takes a sample or an event and answers what goes on: the samples and holes it lets
//! go, which its host hands to the sample callback and the miss listeners, and the one thing its
//! host must do, a [`RecoveryRequest`] (or whether to issue a history get), so that the get is
//! issued with the machine let go of. An engine's host hands each sample with the state let go of,
//! so a call its program makes from inside the callback walks the state at once, as zenoh-pico's
//! single-thread build does; a host of its own lock hands them under it, as upstream does. It reads no
//! clock: every method that reaches a source's state takes the host's reading in milliseconds,
//! which is what a source's retention is measured in.

#[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
use alloc::collections::BTreeMap;
#[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
use alloc::sync::Weak;
use core::ffi::c_void;
#[cfg(feature = "advanced-recovery")]
use core::ptr::NonNull;
#[cfg(feature = "advanced-retention")]
use core::time::Duration;

#[cfg(all(
    feature = "advanced-recovery",
    any(
        test,
        feature = "callback-outlet",
        feature = "cache-heap",
        not(feature = "engine-host")
    )
))]
use wz_session_core::caps;
use wz_session_core::sample::{EntityGlobalId, Sample, TimestampZid};
use wz_session_core::sink::SampleRef;

#[cfg(feature = "advanced-history")]
use super::held::{name_of_notes, Seen};
#[cfg(feature = "advanced-recovery")]
use super::held::{Held, Kept, Order, Tree};
#[cfg(feature = "engine-host")]
use super::plans::AdvPublisherSource;
#[cfg(all(
    feature = "advanced-recovery",
    any(test, feature = "callback-outlet", not(feature = "engine-host"))
))]
use crate::advanced_cache::records::lent_table;
#[cfg(feature = "advanced-recovery")]
use crate::advanced_cache::records::{Record, SPAN_ALIGN};
#[cfg(feature = "advanced-recovery")]
use crate::advanced_cache::Overflow;
#[cfg(feature = "advanced-recovery")]
use crate::advanced_contract::AdvancedContract;
use crate::prelude::*;
use crate::sync::Mutex;
#[cfg(feature = "advanced-recovery")]
pub use wz_capi_port::column::{Job, JobOut};
#[cfg(feature = "engine-host")]
use wz_capi_port::{GetOutcome, ShortOf};
#[cfg(all(
    feature = "advanced-recovery",
    any(
        test,
        feature = "callback-outlet",
        feature = "cache-heap",
        not(feature = "engine-host")
    )
))]
use wz_heap::Block;
use wz_host_sync::CalledGuard;
#[cfg(feature = "engine-host")]
use wz_session_core::bounded::left_empty;
#[cfg(all(
    feature = "advanced-recovery",
    any(test, feature = "callback-outlet", not(feature = "engine-host"))
))]
use wz_session_core::cache_arena::CacheTable;
#[cfg(feature = "engine-host")]
use wz_session_core::diag::Doublings;
#[cfg(feature = "engine-host")]
use wz_session_core::held_place::LateAt;

#[cfg(feature = "engine-host")]
use super::host::SourceJob;

mod sources;

#[cfg(feature = "advanced-recovery")]
pub use sources::SourceTag;

#[cfg(feature = "engine-host")]
pub(crate) use sources::{place_of, rows_of, BLOCKS, OWN_ROWS};
use sources::{Room, Sources};

/// Whether a source's sequence number `later` comes after `earlier`: ahead of it by at most half
/// the ring of a `u32`, as zenoh orders a source's numbers (`zenoh-ext/src/utils.rs` @
/// `sub if sub <= SourceSn::MAX / 2 => cmp::Ordering::Greater,`) and zenoh-pico compares them
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `int64_t diff = _z_seqnumber_diff(*source_sn, next_sn);`): a source's count goes on past
/// `u32::MAX`, and a number 2^31 or more ahead reads as behind.
pub(crate) const fn sn_follows(earlier: u32, later: u32) -> bool {
    wz_session_core::sn::wire::precedes(u32::MAX as u64, earlier as u64, later as u64)
}

/// How many numbers of a source lie between `last` and `sn`, which comes after it
/// ([`sn_follows`]): the size of the hole between them, counted across `u32::MAX`.
fn sn_gap(last: u32, sn: u32) -> u32 {
    sn.wrapping_sub(last).wrapping_sub(1)
}

/// How many units of a stamp lie in a second ([`stamp_of`]).
const STAMPS_A_SECOND: u32 = 16;

/// The units two samples' stamps differ by at the least where one was put after the other by the
/// clock: two neighbouring stamps may be of one instant.
const APART: u32 = 2;

/// A sequenced sample's place in its source's order: its number, and in the high half, which no
/// number reaches, the sixteenth of a second it was put at by its publisher's clock, zero for a
/// sample with no timestamp. The clock is read on a ring of eight years.
pub(super) fn numbered_key(sn: u32, time: u64) -> u64 {
    (u64::from((time >> 28) as u32) << 32) | u64::from(sn)
}

/// The stamp of a sequenced source's key ([`numbered_key`]): `None` for a sample with no timestamp.
fn stamp_of(key: u64) -> Option<u32> {
    Some((key >> 32) as u32).filter(|stamp| *stamp != 0)
}

/// Whether the stamp `later` was read `units` or more after `earlier`, on their ring.
fn stamped_after(earlier: u32, later: u32, units: u32) -> bool {
    let apart = later.wrapping_sub(earlier);
    apart >= units && apart <= u32::MAX / 2
}

/// A detected gap in a sequenced source's stream: `nb` samples between the
/// last in-order delivery and the just-received `sn` were missed. Mirror of
/// `zenoh-ext/src/advanced_subscriber.rs` @ `pub struct Miss {`, field for
/// field and accessor for accessor.
///
/// R2814 — the source is ONE [`EntityGlobalId`], as upstream's is. It used to
/// be two public fields, `source_zid: Vec<u8>` and `source_eid: u32`: the same
/// information, split, so a caller that wanted to key on "which publisher"
/// had to rebuild the pair itself, and the zid cost an allocation per miss.
/// The fields are private because upstream's are; a `Miss` is something this
/// module reports, not something a caller constructs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Miss {
    source: EntityGlobalId,
    nb: u32,
}

impl Miss {
    /// The source whose samples were missed.
    pub fn source(&self) -> EntityGlobalId {
        self.source
    }

    /// How many samples were skipped (`sn - last_delivered - 1`).
    pub fn nb(&self) -> u32 {
        self.nb
    }

    /// A miss of `nb` samples of `source`. For a test of a host that reports misses
    /// to its own listeners; the machine builds its own.
    #[doc(hidden)]
    pub fn for_test(source: EntityGlobalId, nb: u32) -> Self {
        Self { source, nb }
    }
}

/// R2814 — THE MISS-LISTENER REGISTRY, upstream's
/// `zenoh-ext/src/advanced_subscriber.rs` @ `miss_handlers: HashMap<usize, Callback<Miss>>,`
/// with its `register_miss_callback` / `unregister_miss_callback` pair.
///
/// # Why a registry and not the one `on_miss` closure this module took before
///
/// Upstream declares a subscriber with NO miss callback at all; listeners are
/// declared afterwards, any number of them, each retractable on its own
/// (`sample_miss_listener()`). wz fixed exactly one closure at declare time, and
/// that one fact generated a defect in each C ABI that mirrors the upstream
/// call order: both kept a single slot that a listener "installs into", so a
/// second listener REPLACED the first, and dropping the first then cleared the
/// slot out from under the second. Nothing in either ABI was wrong locally —
/// the shape they were adapting to could not say "two listeners".
///
/// # Order
///
/// A `BTreeMap` keyed by registration id rather than upstream's `HashMap`, so
/// listeners fire in the order they were declared. Upstream promises no order;
/// registration order is one of the orders it permits, and a deterministic one
/// is what a test (or a C program) can reason about.
///
/// # The listener lent at declaration
///
/// A host that declares its subscriber with one listener from the start, in the raw form an
/// engine's own callbacks take ([`Self::lent`]), keeps it beside the map rather than in it, so
/// the declaration takes no memory for it. It is the first registered, so it fires first, which
/// is the order the map would give it.
///
/// # The map is reached through its own operations
///
/// The listeners registered after the declaration lie in a map made by the first
/// [`Self::register`] and reached through a table of its own operations: a host whose listeners
/// are its own, as the pico C ABI's are (one lent listener that fires its own set), never
/// registers one, so its build links no code of the map, and a miss is one call to that host's
/// set.
#[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
#[derive(Default)]
pub struct MissHandlers {
    next_id: usize,
    first: Option<FirstListener>,
    listeners: Option<Box<dyn Listeners>>,
}

/// What a registry does with the listeners registered after the declaration, in the order of
/// their ids.
#[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
trait Listeners: Send {
    /// Hold `handler` under `id`.
    fn hold(&mut self, id: usize, handler: Box<dyn FnMut(Miss) + Send>);
    /// Let go of the handler held under `id`, if one is.
    fn let_go(&mut self, id: usize);
    /// Report `miss` to every handler held.
    fn report(&mut self, miss: Miss);
}

#[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
impl Listeners for BTreeMap<usize, Box<dyn FnMut(Miss) + Send>> {
    fn hold(&mut self, id: usize, handler: Box<dyn FnMut(Miss) + Send>) {
        BTreeMap::insert(self, id, handler);
    }

    fn let_go(&mut self, id: usize) {
        BTreeMap::remove(self, &id);
    }

    fn report(&mut self, miss: Miss) {
        for handler in self.values_mut() {
            handler(miss);
        }
    }
}

#[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
impl MissHandlers {
    /// A registry holding one listener from the start, `call(context, miss)`, with
    /// `drop(context)` run once after its last call, when it is retracted or the registry is
    /// dropped.
    ///
    /// # Safety
    /// `call` may be made with `context` from any thread until `drop` runs, and `drop` with it
    /// once, after the last call, from any thread.
    pub unsafe fn lent(
        call: unsafe fn(*mut c_void, Miss),
        context: *mut c_void,
        drop: Option<unsafe fn(*mut c_void)>,
    ) -> Self {
        Self {
            next_id: 1,
            first: Some(FirstListener {
                id: 0,
                lent: Lent {
                    call,
                    context,
                    drop,
                },
            }),
            listeners: None,
        }
    }

    /// Hold `handler` and name it, so it can be retracted.
    pub fn register(&mut self, handler: Box<dyn FnMut(Miss) + Send>) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.listeners
            .get_or_insert_with(|| Box::new(BTreeMap::<usize, Box<dyn FnMut(Miss) + Send>>::new()))
            .hold(id, handler);
        id
    }

    /// Let go of the handler registered as `id`; one already gone is left alone.
    pub fn unregister(&mut self, id: usize) {
        if self.first.as_ref().is_some_and(|first| first.id == id) {
            self.first = None;
            return;
        }
        if let Some(listeners) = self.listeners.as_mut() {
            listeners.let_go(id);
        }
    }

    /// Report one miss to every registered listener. A miss with no listener
    /// is dropped, which is upstream's behaviour: the sample stream never
    /// depends on anyone listening for its holes.
    pub(crate) fn fire(&mut self, miss: Miss) {
        if let Some(FirstListener { lent, .. }) = self.first.as_ref() {
            // SAFETY: the maker of the listener lets it be called from any thread until its drop,
            // which runs only when this registry lets it go.
            unsafe { (lent.call)(lent.context, miss) };
        }
        if let Some(listeners) = self.listeners.as_mut() {
            listeners.report(miss);
        }
    }

    /// Whether the registry made its map of listeners, which only a registration does.
    #[cfg(test)]
    fn holds_a_map(&self) -> bool {
        self.listeners.is_some()
    }
}

// SAFETY: the boxed listeners are `Send`, and a lent one's maker lets it be called and let go
// of from any thread (`MissHandlers::lent`).
#[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
unsafe impl Send for MissHandlers {}

/// The listener a registry holds from the start ([`MissHandlers::lent`]), under the id it was
/// registered with.
#[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
struct FirstListener {
    id: usize,
    lent: Lent<unsafe fn(*mut c_void, Miss)>,
}

/// A callback in the raw form an engine's own callbacks take: a function, the context it reads,
/// and what lets the context go after the last call, run when this is dropped. It holds no memory
/// of its own.
struct Lent<F> {
    call: F,
    context: *mut c_void,
    drop: Option<unsafe fn(*mut c_void)>,
}

impl<F> Drop for Lent<F> {
    fn drop(&mut self) {
        if let Some(drop) = self.drop {
            // SAFETY: the maker's (`OnSample::lent`, `MissHandlers::lent`): run once, after the
            // last call.
            unsafe { drop(self.context) };
        }
    }
}

/// The sample callback of a machine: a function over a context, in the raw form an engine's own
/// callbacks take, with the context's drop run once after the last call. A host lends one, which
/// takes no memory ([`Self::lent`]), or hands the program's closure, boxed behind one
/// ([`Self::boxed`]). One form, so a sample is handed on by one call, and a host that lends its
/// callback links no code of a boxed one. An engine's host calls it from inside one of its own
/// calls when the program makes a walk there, as zenoh-pico does.
pub struct OnSample(Lent<unsafe fn(*mut c_void, Delivery<'_>)>);

/// A program's sample closure, as [`OnSample::boxed`] takes it: `Fn`, as it may be called from
/// inside one of its own calls.
type BoxedSample = Box<dyn Fn(Delivery<'_>) + Send>;

/// A program's sample closure that its host calls under its own lock alone, one call at a time
/// ([`State::new`]).
#[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
type BoxedSampleMut = Box<dyn FnMut(Delivery<'_>) + Send>;

impl OnSample {
    /// The program's closure.
    pub fn boxed(on_sample: BoxedSample) -> Self {
        // Boxed once more, so the context is one word.
        let context = Box::into_raw(Box::new(on_sample)).cast::<c_void>();
        // SAFETY: the context is the box made just above, read shared by `call_boxed`, from
        // inside one of its own calls too, and dropped once by `drop_boxed`; the closure is
        // `Send`.
        unsafe { Self::lent(call_boxed, context, Some(drop_boxed)) }
    }

    /// The program's closure, called by a host that holds the machine under its own lock, which
    /// makes no call inside another.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub(crate) fn boxed_mut(on_sample: BoxedSampleMut) -> Self {
        let context = Box::into_raw(Box::new(on_sample)).cast::<c_void>();
        // SAFETY: the context is the box made just above, read by `call_boxed_mut` through the
        // one caller the host's lock admits and dropped once by `drop_boxed_mut`; the closure is
        // `Send`.
        unsafe { Self::lent(call_boxed_mut, context, Some(drop_boxed_mut)) }
    }

    /// `call(context, sample)`, with `drop(context)` run once after the last call, when this
    /// is dropped.
    ///
    /// # Safety
    /// `call` may be made with `context` from any thread until `drop` runs, and from inside one
    /// of its own calls on that call's thread, and `drop` with it once, after the last call, from
    /// any thread.
    pub unsafe fn lent(
        call: unsafe fn(*mut c_void, Delivery<'_>),
        context: *mut c_void,
        drop: Option<unsafe fn(*mut c_void)>,
    ) -> Self {
        Self(Lent {
            call,
            context,
            drop,
        })
    }

    /// A callback that hands nothing on: what a machine its host walks holds, the host handing
    /// its samples on itself.
    #[cfg(all(feature = "engine-host", any(test, feature = "callback-outlet")))]
    pub(crate) fn none() -> Self {
        /// Hands nothing on.
        unsafe fn nothing(_context: *mut c_void, _sample: Delivery<'_>) {}
        // SAFETY: the call reads nothing, and there is nothing to drop.
        unsafe { Self::lent(nothing, core::ptr::null_mut(), None) }
    }

    /// Hand `sample` on: from any thread, and from inside a call of this on its thread.
    pub(crate) fn call(&self, sample: Delivery<'_>) {
        // SAFETY: the maker lets it be called from any thread until its drop, from inside one of
        // its own calls too (`Self::lent`).
        unsafe { (self.0.call)(self.0.context, sample) }
    }
}

/// Call the program's closure [`OnSample::boxed`] made `context` of.
///
/// # Safety
/// `context` is that box, not dropped yet.
unsafe fn call_boxed(context: *mut c_void, sample: Delivery<'_>) {
    // SAFETY: the caller's; the closure is `Fn`, read shared by every call under way.
    let on_sample = unsafe { &*context.cast::<BoxedSample>() };
    on_sample(sample);
}

/// Let go of the program's closure [`OnSample::boxed`] made `context` of.
///
/// # Safety
/// `context` is that box, dropped once, here, after its last call.
unsafe fn drop_boxed(context: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { Box::from_raw(context.cast::<BoxedSample>()) });
}

/// Call the program's closure [`OnSample::boxed_mut`] made `context` of.
///
/// # Safety
/// `context` is that box, not dropped yet, and no other call of it runs.
#[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
unsafe fn call_boxed_mut(context: *mut c_void, sample: Delivery<'_>) {
    // SAFETY: the caller's.
    let on_sample = unsafe { &mut *context.cast::<BoxedSampleMut>() };
    on_sample(sample);
}

/// Let go of the program's closure [`OnSample::boxed_mut`] made `context` of.
///
/// # Safety
/// `context` is that box, dropped once, here, after its last call.
#[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
unsafe fn drop_boxed_mut(context: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { Box::from_raw(context.cast::<BoxedSampleMut>()) });
}

// SAFETY: a boxed callback is `Send`, and a lent one's maker lets it be called and let go of from
// any thread (`OnSample::lent`).
unsafe impl Send for OnSample {}

/// The lock a subscriber's state is under. A host that holds the state behind it hands a miss
/// listener that lock itself ([`StateCell`]), so it is the one type every host makes.
pub type StateLock = Mutex<State>;

/// What a machine walked with no engine's column hands a job's start or stop to: its host, which
/// answers whether it took it ([`State::with_source_jobs`]).
#[cfg(all(
    feature = "advanced-recovery",
    any(test, feature = "callback-outlet", not(feature = "engine-host"))
))]
pub type OnJob = Option<Box<dyn FnMut(JobOut) -> bool + Send>>;

/// The state under `lock`, locked.
pub fn lock_state(lock: &StateLock) -> CalledGuard<'_, State> {
    lock.lock_called()
}

/// What a miss listener reaches its subscriber's state through: the state's own lock, or what
/// holds the lock with the rest of the subscriber.
pub trait StateCell: Send + Sync {
    /// The subscriber's state, under its lock.
    fn state_cell(&self) -> &StateLock;
}

impl StateCell for StateLock {
    fn state_cell(&self) -> &StateLock {
        self
    }
}

/// R2814 — a declared sample-miss listener: upstream's
/// `zenoh-ext/src/advanced_subscriber.rs` @ `pub struct SampleMissListener<Handler> {`.
///
/// Dropping it retracts the listener, as upstream's `Drop` does; [`Self::undeclare`]
/// says when explicitly, and [`Self::background`] keeps it registered for the
/// life of the subscriber (upstream's `.background()` builder form).
///
/// It holds the subscriber's state WEAKLY. A listener that outlives its
/// subscriber has nothing left to hear from, and must not keep the
/// subscriber's callbacks alive by existing; retracting it afterwards is then
/// a no-op rather than an error.
///
/// ⚠ Listeners run while the subscriber's state is locked, exactly as
/// upstream's run under its `zlock!` — so a listener must not declare or
/// undeclare a listener on the same subscriber from inside its own callback.
pub struct SampleMissListener {
    id: usize,
    statesref: StatesRef,
    undeclare_on_drop: bool,
}

/// What a listener reaches its subscriber's state through.
enum StatesRef {
    /// The state's lock, held weakly, of a machine that holds its listeners itself.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    Weak(Weak<dyn StateCell>),
    /// A host's own weak count of its subscriber ([`SampleMissListener::lent`]).
    Lent {
        context: *mut c_void,
        unregister: unsafe fn(context: *mut c_void, id: usize),
        let_go: unsafe fn(context: *mut c_void),
    },
}

// SAFETY: a `Weak` of a `Send + Sync` cell is both; a lent context is admitted from any thread by
// `SampleMissListener::lent`'s contract, and is only read through its two functions.
unsafe impl Send for SampleMissListener {}
// SAFETY: as `Send`; a shared listener calls nothing.
unsafe impl Sync for SampleMissListener {}

impl SampleMissListener {
    /// The listener registered as `id` in the state `statesref` names.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub fn new(id: usize, statesref: Weak<impl StateCell + 'static>) -> Self {
        Self {
            id,
            statesref: StatesRef::Weak(statesref),
            undeclare_on_drop: true,
        }
    }

    /// The listener registered as `id` in the state a host reaches through `context`, a weak
    /// count of its own: `unregister(context, id)` retracts the listener, if the subscriber still
    /// stands, and `let_go(context)` lets go of the count, once, last. Nothing is allocated for
    /// it.
    ///
    /// # Safety
    /// `context` stands until `let_go(context)` runs, and both functions may be called with it
    /// from any thread.
    pub unsafe fn lent(
        id: usize,
        context: *mut c_void,
        unregister: unsafe fn(context: *mut c_void, id: usize),
        let_go: unsafe fn(context: *mut c_void),
    ) -> Self {
        Self {
            id,
            statesref: StatesRef::Lent {
                context,
                unregister,
                let_go,
            },
            undeclare_on_drop: true,
        }
    }

    /// Retract this listener now. Upstream's `undeclare`; consuming, so a
    /// retracted listener cannot be retracted twice.
    pub fn undeclare(mut self) {
        self.undeclare_impl();
    }

    /// Keep this listener registered until the subscriber itself goes away,
    /// without holding a handle — upstream's `.background()`, which declares
    /// a listener nobody can retract.
    pub fn background(mut self) {
        self.undeclare_on_drop = false;
    }

    fn undeclare_impl(&mut self) {
        // Cleared first, as upstream does, so a panic in here cannot make the
        // `Drop` below try again.
        self.undeclare_on_drop = false;
        match &self.statesref {
            #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
            StatesRef::Weak(statesref) => {
                if let Some(cell) = statesref.upgrade() {
                    lock_state(cell.state_cell())
                        .miss_handlers
                        .unregister(self.id);
                }
            }
            // SAFETY: `Self::lent`'s: the context stands until it is let go of, in the drop.
            StatesRef::Lent {
                context,
                unregister,
                ..
            } => unsafe { (*unregister)(*context, self.id) },
        }
    }
}

impl Drop for SampleMissListener {
    fn drop(&mut self) {
        if self.undeclare_on_drop {
            self.undeclare_impl();
        }
        match self.statesref {
            StatesRef::Lent {
                context, let_go, ..
            } => {
                // SAFETY: `Self::lent`'s: the count is let go of once, here, after its last use.
                unsafe { let_go(context) };
            }
            #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
            StatesRef::Weak(_) => {}
        }
    }
}

impl core::fmt::Debug for SampleMissListener {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SampleMissListener")
            .field("id", &self.id)
            .field("undeclare_on_drop", &self.undeclare_on_drop)
            .finish()
    }
}

/// Per-source ordering state. Tracks the last in-order delivered sequence
/// number; the recovery build adds the in-flight recovery-GET count
/// (`asking.out`), and the samples a source holds back lie in the
/// subscriber's share as a tree its row holds the root of (`State::held`)
/// — the wz mirror of zenoh-ext `SourceState<u32>` (advanced_subscriber.rs:
/// 444-448).
/// R2621 — THE RETENTION BOOKKEEPING EVERY PER-SOURCE STATE CARRIES, and the
/// reason it is one type rather than two fields copied into three structs.
///
/// wz's source maps were never reclaimed: `sequenced` and `timestamped` grew one
/// entry per distinct source ever seen, for the life of the subscriber, where
/// upstream bounds them by a retention period
/// (`zenoh-ext/src/advanced_subscriber.rs` @ `async fn gc_task(statesref: Weak<Mutex<State>>, retention_period: Duration) {`).
/// That sweep needs exactly two things from a state — WHEN it was last touched,
/// and whether its publisher is still ALIVE — so they live together in the type
/// that exists because the sweep does.
///
/// ⚠ THE PAIR IS INDIVISIBLE AND THIS MODULE ALREADY SAID SO. Upstream's sweep
/// spares a live publisher rather than popping it
/// (`zenoh-ext/src/advanced_subscriber.rs` @ `} else if state.alive {`), so a
/// sweep shipped without `alive` reclaims LIVE sources and destroys their
/// `last_delivered`, turning the next sample from that publisher into a false
/// gap. And `alive` shipped without the sweep would be a write-only flag — "a
/// condition that can never be false reads as coverage while grading nothing". Neither half is shippable alone,
/// which is why they arrive in one type in one round.
///
/// A state is created through `entry(..).or_insert_with(..)` at the moment its
/// source is first seen, so creation IS the first access: it starts at the
/// reading the host gave the call that created it, and not alive.
///
/// ⚠ SCOPED TO THE RETENTION FEATURE (`advanced-retention`, which implies
/// recovery), and the limit is stated rather than hidden: the retention PERIOD is
/// configured through `RecoveryConfig`, because that is where upstream puts it,
/// and upstream spawns its `gc_task` from the recovery path. A build without the
/// feature (the zenoh-pico preset's, whose subscriber keeps each source until it
/// goes) has no flag and no sweep. Compiling the bookkeeping into a build that can
/// never sweep would be the dead surface this module refuses elsewhere.
#[cfg(feature = "advanced-retention")]
struct Retention {
    /// When this source was last touched, in the host's milliseconds. Upstream's
    /// `latest_access`, which its sweep compares against `now` and its heartbeat
    /// arm refreshes.
    latest_access_ms: u64,
    /// Whether a LIVENESS TOKEN says this publisher is live — upstream's own
    /// wording, "Alive as per liveliness subscriber". Set true by the token's
    /// Put arm and false by its Delete arm; read only by the sweep.
    ///
    /// ⚠ DEFAULTS FALSE, and that is upstream's default rather than a guess:
    /// `zenoh-ext/src/advanced_subscriber.rs` @ `alive: false,` in its
    /// `SourceState`'s `Default`. Defaulting TRUE was this round's first
    /// attempt and it is a silent no-op bug — nothing would ever clear the flag
    /// on a source that has no liveliness token, so the sweep would refresh
    /// every entry forever and reclaim nothing while appearing to run. False is
    /// also the right MEANING: the flag records a positive statement by a token,
    /// so its absence is "no token says so", not "assume live".
    alive: bool,
}

#[cfg(feature = "advanced-retention")]
impl Retention {
    /// A source seen for the first time at `now_ms`.
    fn new(now_ms: u64) -> Self {
        Self {
            latest_access_ms: now_ms,
            alive: false,
        }
    }

    /// Mark this source touched. Called wherever a state is reached for a
    /// sample, a beacon or a reply, so the sweep's age means "unheard from"
    /// rather than "declared long ago".
    fn touch(&mut self, now_ms: u64) {
        self.latest_access_ms = now_ms;
    }
}

/// One source's state, of either kind (its key's, [`SourceKey`]): upstream's `SourceState<T>`,
/// which its sequenced and its timestamped tables both hold
/// (`zenoh-ext/src/advanced_subscriber.rs` @ `timestamped_states: LruCache<ID, SourceState<Timestamp>>,`).
/// One shape serves both because a sample's place in its source's order is a number in either: a
/// sequence number, or an instant's time, every instant of one timestamped row carrying the row's
/// timestamp id, so the time alone orders them as uhlc's `(time, id)` does.
struct SourceState {
    /// R2621 — see [`Retention`].
    #[cfg(feature = "advanced-retention")]
    retention: Retention,
    /// The key of the last sample handed on, in the source's order, where `delivers`
    /// ([`Self::last_delivered`]): a sequenced source's, which [`sn_of`] and [`stamp_of`] read back,
    /// or a timestamped one's time. Until the first of a life that began (`began`): the number of the
    /// sample that began it, and the stamp of the last of the life before. A timestamped one's until its
    /// first: the time of the first live sample that waits, zero for none ([`Self::came_back`]).
    last: u64,
    /// The stamp of the earliest sample of the source's life, where the source was seen to start
    /// again: zero where it was not, or no stamp said so. A timestamped source's: the first block of the
    /// notes of what came while it waited ([`Self::noted`]).
    began: u32,
    /// Whether a sample of the source's life was handed on ([`Self::DELIVERS`]), and whether one was let
    /// go of that is to be asked for ([`Self::LET_GO`]).
    went: Marks,
    /// The gets of this source that are out (`out` is zenoh's `pending_queries`): a sequenced
    /// source's recovery and late-publisher gets, a timestamped one's history gets. A sample, a beacon
    /// or a period asks only when none is out, a late publisher's every token asks whatever is, and
    /// the held samples go on when none is left. One that is owed is counted among them, so what the
    /// source holds back waits for it as for one that is out.
    #[cfg(feature = "advanced-recovery")]
    asking: Asking,
    /// The samples this source holds back, in its order, as a tree of records of the subscriber's share.
    #[cfg(feature = "advanced-recovery")]
    held: Tree,
    /// What is so of the source of [`Self::JOB`] and the marks after it.
    #[cfg(feature = "advanced-recovery")]
    marks: Marks,
    /// The first number of the hole the last recovery get asked for, where it asked for it whole
    /// ([`Self::ASKED_WHOLE`]). A timestamped source's, which asks for none: the low half of the
    /// complement of [`Self::let_go_from`].
    #[cfg(feature = "advanced-recovery")]
    asked_from: u32,
    /// The number of the first sample handed on of this sequenced source's life, or of the least one
    /// an answer brought after it, told lost ([`Self::lose_before`]). Zero, which nothing comes
    /// before, where none is known. A timestamped source's: the high half of the complement of
    /// [`Self::let_go_from`], or of [`Self::first_heard`].
    #[cfg(feature = "advanced-history")]
    first: u32,
    /// The stamp of the last sample handed on of the life of this sequenced source before the one that
    /// began, from that one's first handed on: zero for none. A timestamped one's: the rows whose
    /// histories it waits beside ([`Self::beside`]), a bit for each ([`row_bit`]).
    #[cfg(feature = "advanced-history")]
    over_at: u32,
    /// The samples of this sequenced source lost while no miss listener stood, which the next one
    /// declared is told ([`State::next_untold`]). A timestamped one's: the samples a full hold-back
    /// let go of while the source waited, for as long as an answer may bring them back
    /// ([`Self::let_go`]).
    #[cfg(feature = "advanced-history")]
    untold: u32,
    /// The nodes the engine had come to reach as the source's last get was asked
    /// ([`State::note_asking`]): one that came since may answer what a node that went did not, and was
    /// told nothing of what was asked before.
    #[cfg(feature = "engine-host")]
    asked_at_nodes: u32,
    /// The [`part_mark`] of the moment the first live sample the source holds back began to wait at, or
    /// the last one at which the source went one number on or an answer brought one more it holds; zero
    /// where none did since it last held nothing.
    #[cfg(feature = "engine-host")]
    waits_from: u8,
    /// What is so of [`Self::LOST`] and the marks after it.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    links: Marks,
}

/// The gets of one kind that are out, a source's or every publisher's history: how many, what they
/// were asked for, until when, and what is still owed of it. One record for both, in the fields of an
/// owner each, so the transitions between them are written once. A get in flight holds a row of the
/// engine's table of gets, far fewer than `out` counts.
#[cfg(feature = "advanced-recovery")]
#[derive(Clone, Copy)]
struct Asking {
    /// The low bits of the host's millisecond the last get is over at, and one owed is given up at.
    #[cfg(feature = "engine-host")]
    over: u32,
    /// The low bits of the host's millisecond the gets are taken for silent at, where they are watched
    /// ([`Owes::ANSWER`]).
    #[cfg(feature = "engine-host")]
    silent: u32,
    /// The gets that are out, an owed one counted among them.
    out: u16,
    /// What the gets that are out were asked for, and how often.
    #[cfg(feature = "engine-host")]
    attempt: Attempt,
    /// What is asked again, and what it waits for ([`Self::owes`]), beside what is so of a source whose
    /// gets they are: [`SourceState::GONE`] and the marks after it, which take the bits [`Owes`] leaves.
    #[cfg(feature = "engine-host")]
    said: Marks,
}

#[cfg(feature = "advanced-recovery")]
impl Asking {
    const NEW: Self = Self {
        #[cfg(feature = "engine-host")]
        over: 0,
        #[cfg(feature = "engine-host")]
        silent: 0,
        out: 0,
        #[cfg(feature = "engine-host")]
        attempt: Attempt::NEW,
        #[cfg(feature = "engine-host")]
        said: Marks::NONE,
    };

    /// What a get that is asked again waits for, counted in `out` meanwhile.
    #[cfg(feature = "engine-host")]
    fn owes(&self) -> Owes {
        Owes(self.said.0 & Owes::BITS)
    }

    /// The gets are owed `owes` from here on.
    #[cfg(feature = "engine-host")]
    fn owe(&mut self, owes: Owes) {
        self.said.0 = self.said.0 & !Owes::BITS | owes.0;
    }

    /// What the gets were owed, which they are not from here on.
    #[cfg(feature = "engine-host")]
    fn takes_owed(&mut self) -> Owes {
        let owed = self.owes();
        self.owe(Owes::NOTHING);
        owed
    }

    /// A get of the gets counted ended as `end` says, `debt` of them being owed and not out: what the
    /// machine takes it as ([`Attempt::settled`]), the count left as the taking leaves it.
    #[cfg(feature = "engine-host")]
    #[inline(never)]
    fn settle(&mut self, debt: u16, end: GetOutcome, left: bool) -> Option<usize> {
        let out = self.out.saturating_sub(debt);
        let takes = self.attempt.settled(usize::from(out), end, left);
        self.out = debt + takes.map_or_else(|| out - 1, |counted| counted as u16);
        takes
    }

    /// The answer fell silent: asked once more, the gets given up for it ([`Attempt::fell_silent`])
    /// counted no longer. `debt` as in [`Self::settle`].
    #[cfg(feature = "engine-host")]
    fn silenced(&mut self, debt: u16) {
        if self
            .attempt
            .fell_silent(usize::from(self.out.saturating_sub(debt)))
        {
            self.out = debt;
        }
    }

    /// An answer said a word at `now_ms`: it is silent as long after as before it was asked last, and
    /// no later than its time is over.
    #[cfg(feature = "engine-host")]
    fn speak(&mut self, now_ms: u64, silence_ms: u32) {
        self.silent = silent_after(now_ms, silence_ms, self.attempt.before(), self.over);
    }
}

/// `count` gets as the record keeps them.
#[cfg(feature = "advanced-history")]
fn counted_out(count: usize) -> u16 {
    u16::try_from(count).unwrap_or(u16::MAX)
}

/// What the gets of one kind that are out were asked for, a source's or every publisher's history:
/// a need, asked for once more each time its answer falls silent where a datagram of it may be lost
/// ([`State::silent_every`], [`State::asks_silent`]). In one byte: the need's number, which each
/// get's tag keeps, so the end of a get of a need that is over is told apart from one of the next;
/// how often it was asked again; and whether any one answer ends it.
#[cfg(feature = "engine-host")]
#[derive(Clone, Copy)]
struct Attempt(u8);

#[cfg(feature = "engine-host")]
impl Attempt {
    const NEW: Self = Self(0);
    const NEED: u8 = (1 << NEED_BITS) - 1;
    const STEP: u8 = 1 << NEED_BITS;
    const ANY: u8 = 1 << 7;
    /// The most times counted: each doubles the silence waited for, which the first get's own time
    /// bounds.
    const STEPS: u8 = (Self::ANY - 1) >> NEED_BITS;

    fn need(self) -> u8 {
        self.0 & Self::NEED
    }

    fn step(self) -> u8 {
        (self.0 & !Self::ANY) >> NEED_BITS
    }

    /// The need as it was before it was asked again last: what an answer that speaks is waited on by, as
    /// a node that was heard since answers at the pace it was asked at (RFC 6298, section 5: a timer
    /// backed off collapses once an answer is heard).
    fn before(self) -> Self {
        if self.step() == 0 {
            return self;
        }
        Self(self.0 - Self::STEP)
    }

    /// Until when the need is not over, its answer having said a word at `now_ms` that brought nothing
    /// new: for a silence, or once it was asked again for a get's time, which the silences of a cache that
    /// gives its values further apart than `silence_ms` grow up to (RFC 6298, section 5.5). So a history
    /// whose end is lost each time is waited for longer than one get's time, and not for ever: the
    /// silence it is asked again after is as long as that in the end.
    ///
    /// Of one that waits for a hole (`waited`, [`SourceState::WAITED`]), which no word of it ends, for as
    /// long alone as it may be silent.
    fn speaks_until(self, now_ms: u64, (silence_ms, patience_ms): (u32, u32), waited: bool) -> u64 {
        let patience = u64::from(patience_ms);
        let wait = if waited || self.step() == 0 {
            patience.min(u64::from(silence_ms) << self.before().step())
        } else {
            patience
        };
        now_ms.saturating_add(wait)
    }

    /// Nothing of the need is out, or what is asked now is asked for more than the gets before it.
    fn rest(&mut self) {
        self.0 &= Self::NEED;
    }

    /// The need is over with gets of it out still, whose ends say nothing from here on.
    fn over(&mut self) {
        self.0 = self.0.wrapping_add(1) & Self::NEED;
    }

    /// The need is asked anew for what the gets out left of it, whose ends say nothing from here on,
    /// asked again as often as it was.
    fn left_by_the_others(&mut self) {
        let step = self.0 & !(Self::NEED | Self::ANY);
        self.over();
        self.0 |= step;
    }

    /// The need is about to be asked once more for what an answer left, which was heard: a silence after it
    /// is waited for as after the first (RFC 6298, section 5.7).
    fn left(&mut self) {
        self.rest();
        self.again();
    }

    /// The need is about to be asked once more.
    fn again(&mut self) {
        self.0 &= !Self::ANY;
        if self.step() < Self::STEPS {
            self.0 += Self::STEP;
        }
    }

    /// A get of the need went out: where it was asked again, each of its gets asked for all of it.
    fn asked(&mut self) {
        if self.step() != 0 {
            self.0 |= Self::ANY;
        }
    }

    /// The answer of the need fell silent with `out` of its gets counted: asked once more, and those
    /// asked for more than one need given up for it (`true`, none of them to be counted).
    fn fell_silent(&mut self, out: usize) -> bool {
        let given_up = out > 1 && self.step() == 0;
        if given_up {
            self.over();
        }
        self.again();
        given_up
    }

    /// [`Self::ended`], but where the end left something that another get out may not fill (`left`):
    /// the need is then asked anew, with the one get counted.
    fn settled(&mut self, out: usize, end: GetOutcome, left: bool) -> Option<usize> {
        if left {
            self.left_by_the_others();
            Some(1)
        } else {
            self.ended(out, end)
        }
    }

    /// A get of the need ended as `end` says with `out` of it counted, itself among them: how many
    /// are to be counted as the machine takes the end, `None` where the others out still answer for
    /// it. An answer that may have a hole ([`GetOutcome::HOLED`]) leaves the need to them, but where it
    /// is asked for again ([`State::takes_end`]).
    fn ended(&mut self, out: usize, end: GetOutcome) -> Option<usize> {
        if self.0 & Self::ANY == 0 {
            return Some(out);
        }
        if end == GetOutcome::Answered {
            self.over();
            return Some(1);
        }
        (out <= 1).then_some(out)
    }
}

/// The bits of an [`Attempt`] its need's number takes, which a get's tag has room for.
#[cfg(feature = "engine-host")]
pub(super) const NEED_BITS: u32 = 4;

/// The millisecond `by_ms`, or the one `bound` names by its low bits where that comes before.
#[cfg(feature = "engine-host")]
fn no_later(by_ms: u64, bound: u32) -> u64 {
    let past = (by_ms as u32).wrapping_sub(bound) as i32;
    by_ms.saturating_sub(u64::from(past.max(0) as u32))
}

/// The low bits of the millisecond `by_ms`, or `bound` where that comes after.
#[cfg(feature = "engine-host")]
fn no_sooner(by_ms: u64, bound: u32) -> u32 {
    if is_come(bound, by_ms) {
        by_ms as u32
    } else {
        bound
    }
}

/// The low bits of the millisecond an answer that `attempt` waits for is taken for silent at, one
/// that was asked at `now_ms` and is over at `bound`: `silence_ms` after, twice as long each time it is
/// asked again, so a node that answers late is not asked faster than it answers. One that said a word
/// at `now_ms` is waited on as long as before it was asked last ([`Attempt::before`]).
#[cfg(feature = "engine-host")]
fn silent_after(now_ms: u64, silence_ms: u32, attempt: Attempt, bound: u32) -> u32 {
    let wait = u64::from(silence_ms) << attempt.step();
    no_later(now_ms.saturating_add(wait), bound) as u32
}

/// What a get of a source that is owed waits for, in the bits of its byte the marks beside it leave
/// ([`Asking::said`]).
#[cfg(feature = "engine-host")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Owes(u8);

#[cfg(feature = "engine-host")]
impl Owes {
    /// None is owed.
    const NOTHING: Self = Self(0);
    /// A row in the engine's table of gets, which had none for it ([`State::owe_recovery`]).
    const ROOM: Self = Self(1 << 5);
    /// A node: the one asked went before it answered, or there was none ([`State::owe_to_node`]).
    const NODE: Self = Self(2 << 5);
    /// More of its answer: it is out, and asked once more if it falls silent
    /// ([`State::asks_silent`]).
    const ANSWER: Self = Self(3 << 5);
    /// The end of every publisher's history, which may bring its own ([`State::joins_every`]).
    #[cfg(feature = "advanced-history")]
    const EVERY: Self = Self(4 << 5);
    /// The bits it lies in.
    const BITS: u8 = 7 << 5;
}

/// What a walk knows of the engine's table of gets, which a recovery owed waits for.
#[cfg(feature = "engine-host")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RoomWord {
    /// Nothing, or that it has no row.
    None,
    /// A get left it.
    Came,
    /// None did by the deadline of the last get it refused, nor did a node one waits for, or none can.
    Over,
}

/// A recovery get a source was owed, taken up ([`State::next_owed`]).
#[cfg(feature = "engine-host")]
pub(super) enum Owed {
    /// Ask it now, over once so many milliseconds went by.
    Ask(RecoveryRequest, u32),
    /// It found no row in its time: what the source holds back goes on, its holes told.
    Over(SourceTag),
    /// It waits for a node past the so many the engine had come to reach, for so many milliseconds
    /// more: asked once one came ([`State::take_owed`]).
    Node(SourceTag, u32, u32),
    /// No node came in its time, or the source waits for none of it any more
    /// ([`State::get_over`]).
    Unanswered(SourceTag),
    /// Its answer fell silent so many milliseconds before its time: it is asked once more
    /// ([`State::asks_silent`]).
    Silent(SourceTag, u32),
}

/// What the gets of every publisher's history that fell silent leave to do
/// ([`State::silent_every`]).
#[cfg(feature = "engine-host")]
pub(super) enum EverySilent {
    /// To ask once more, counted already, and so is the asking.
    Ask,
    /// Nothing: their time is over too.
    Over,
}

/// What comes of a need whose get ended with an answer that may have a hole ([`State::asks_holed`]).
#[cfg(feature = "engine-host")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Holed {
    /// It is over.
    Over,
    /// It is asked for once more, for what the answer left.
    Ask,
    /// It stands as if its get were out: asked for once more as it falls silent.
    Stands,
}

/// A source's need asked for once more ([`State::asks_silent`]).
#[cfg(feature = "engine-host")]
pub(super) enum AskedMore {
    /// What follows the last sample handed on, or what comes before the least held of a source nothing
    /// was handed on of.
    Hole(RecoveryRequest),
    /// Nothing: the least held is the first its publisher put, so what is held goes on, and what it
    /// lacks is asked for as a hole.
    Nothing,
    /// Its history, nothing of which was handed on; the asking is counted beside the get.
    History(SourceKey),
}

/// Whether the millisecond `by` names by its low bits is come at `now`, no more than half their
/// ring away.
#[cfg(feature = "engine-host")]
fn is_come(by: u32, now_ms: u64) -> bool {
    (now_ms as u32).wrapping_sub(by) as i32 >= 0
}

/// The millisecond `by` names by its low bits, or `now_ms` where it is come.
#[cfg(feature = "engine-host")]
fn instant(by: u32, now_ms: u64) -> u64 {
    let left = by.wrapping_sub(now_ms as u32) as i32;
    now_ms.saturating_add(u64::from(left.max(0) as u32))
}

/// How many times a get's time a live sample waits at the most for older ones the gets of its source
/// are still to bring. A get is over that long after its last answer (an idle timeout), which bounds an
/// answer that stops and none that goes on for ever: this is the total one beside it. Ten is a
/// judgment: ten of the longest pauses an answer may make let a slow history end, and are not for ever. A
/// history of numbers is not cut by it, as each that comes begins the time anew (`State::admit`) and is
/// one less to come. No time tells how many more are older than it, so of a history ordered by time no
/// sample does, and only one asked for again after it brought some does ([`SourceState::waits_anew`]).
#[cfg(feature = "engine-host")]
const WAITS_GETS: u32 = 10;

/// The part a get's time `patience_ms` is told in, as the bits of a millisecond it takes: eight to
/// fifteen parts make one, so [`WAITS_GETS`] fit the ring of a byte.
#[cfg(feature = "engine-host")]
const fn part_bits(patience_ms: u32) -> u32 {
    (31 - (patience_ms | 1).leading_zeros()).saturating_sub(3)
}

/// How many names there are for a part, one after another and from the first again: what a byte has but
/// for the zero that names none.
#[cfg(feature = "engine-host")]
const PART_MARKS: u8 = u8::MAX;

/// The name of the part `now_ms` is in, of [`PART_MARKS`].
#[cfg(feature = "engine-host")]
fn part_mark(now_ms: u64, patience_ms: u32) -> u8 {
    1 + ((now_ms >> part_bits(patience_ms)) % u64::from(PART_MARKS)) as u8
}

/// How many parts a live sample waits at the most: [`WAITS_GETS`], and what the first and the last
/// part lack of whole ones.
#[cfg(feature = "engine-host")]
const fn waits_parts(patience_ms: u32) -> u8 {
    ((WAITS_GETS as u64 * patience_ms as u64) >> part_bits(patience_ms)) as u8 + 2
}

/// How many of its parts a live sample that waits from the one marked `from` waits yet at `now_ms`, zero
/// once it waited as long as it may.
#[cfg(feature = "engine-host")]
fn parts_left(from: u8, now_ms: u64, patience_ms: u32) -> u8 {
    let now = part_mark(now_ms, patience_ms);
    let waited = match now.checked_sub(from) {
        Some(waited) => waited,
        None => PART_MARKS - from + now,
    };
    waits_parts(patience_ms).saturating_sub(waited)
}

/// The low bits of the millisecond the part begins at that is so many past the one `now_ms` is in.
#[cfg(feature = "engine-host")]
fn after_parts(now_ms: u64, parts: u8, patience_ms: u32) -> u32 {
    let bits = part_bits(patience_ms);
    (((now_ms >> bits) as u32).wrapping_add(parts.into())) << bits
}

/// What is so and what is not of one holder, a bit for each, so a holder of many says all of them in
/// a byte of its place.
#[derive(Clone, Copy)]
struct Marks(u8);

impl Marks {
    const NONE: Self = Self(0);

    /// Whether any of `marks` is so.
    const fn has(self, marks: Self) -> bool {
        self.0 & marks.0 != 0
    }

    /// Each of `marks` is so from here on, or is not, as `so` says.
    fn set(&mut self, marks: Self, so: bool) {
        if so {
            self.0 |= marks.0;
        } else {
            self.0 &= !marks.0;
        }
    }

    /// Whether `mark` was so, which it is not from here on.
    #[cfg(feature = "advanced-recovery")]
    fn take(&mut self, mark: Self) -> bool {
        let was = self.has(mark);
        self.set(mark, false);
        was
    }
}

/// What came of the nodes that owe a history the end of their answers, by what may tell what is missing of
/// it: the last of these that is so of a source of theirs.
#[cfg(feature = "engine-host")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum CameOf {
    /// Nothing did, so nothing ever tells.
    Nothing,
    /// All there is of it, as the answers before said together ([`SourceState::is_whole`]).
    Whole,
    /// Of sources with numbers, which told already what was before the first of them.
    Told,
    /// Of sources with numbers, which may tell it.
    Numbers,
    /// Of one ordered by time, whose samples tell of nothing that is missing.
    Times,
    /// Of one ordered by time that is asked again for what went for the room alone: each of those that
    /// does not come is counted by itself.
    LetGo,
}

/// What a subscriber counts of the history it asked for last.
#[cfg(feature = "engine-host")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Counted {
    /// Nothing: every node asked so far gave all of its answer, or may still.
    Nothing,
    /// One, until the numbers of every source that came of the nodes that owe it told what is missing.
    UntilTold,
    /// One, for good: some of it nothing tells.
    ForGood,
    /// One, and it was taken back, the numbers having told.
    TakenBack,
}

#[cfg(feature = "engine-host")]
impl Counted {
    /// What is counted once a node's answer did not end, as what `came` of it says, and whether that is
    /// one more. The one rule of a history's debts: a node owes it from being asked until its own answer
    /// ends, and owes for good once it goes or its time is over. One history is one count however many
    /// nodes owe it, which nothing but the values of those nodes themselves takes back.
    const fn owed(self, came: CameOf) -> (Self, bool) {
        match (self, came) {
            (_, CameOf::LetGo | CameOf::Whole) => (self, false),
            (Self::TakenBack, CameOf::Told) => (self, false),
            (Self::Nothing | Self::TakenBack, CameOf::Told | CameOf::Numbers) => {
                (Self::UntilTold, true)
            }
            (Self::UntilTold | Self::ForGood, CameOf::Told | CameOf::Numbers) => (self, false),
            (Self::Nothing | Self::TakenBack, CameOf::Nothing | CameOf::Times) => {
                (Self::ForGood, true)
            }
            (Self::UntilTold | Self::ForGood, CameOf::Nothing | CameOf::Times) => {
                (Self::ForGood, false)
            }
        }
    }
}

impl SourceState {
    /// A sample of the source's life was handed on.
    const DELIVERS: Marks = Marks(1);
    /// A full hold-back let go of a sample of this sequenced source since its last recovery get was asked
    /// ([`State::recovery_after`]): its cache is asked for what follows the last sample handed on, whether
    /// the subscriber recovers holes or not, as nothing but the room was short.
    #[cfg(feature = "advanced-recovery")]
    const LET_GO: Marks = Marks(1 << 1);
    /// The get of what was let go of so is out or owed: it is no hole's, so it is asked again where its
    /// node was not reached though the subscriber recovers none, and what is held waits for it.
    #[cfg(feature = "advanced-recovery")]
    const FILLS: Marks = Marks(1 << 2);

    /// The get of this timestamped source is the one that brings what its notes are of
    /// ([`Self::note_came`]), as none came when it was asked: a mark of the numbered sources' otherwise.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const LONE_GET: Marks = Self::LET_GO;

    /// The end of this sequenced source's history was not heard, which its numbers are to tell of yet
    /// ([`State::count_unheard`]).
    #[cfg(feature = "engine-host")]
    const UNHEARD: Marks = Marks(1 << 3);
    /// A sample of this timestamped source an answer brought while it waits was let go of: what a later
    /// one brings says nothing of it ([`Self::reaches`]).
    #[cfg(feature = "advanced-history")]
    const LEFT_ANSWER: Marks = Marks(1 << 4);
    /// The node of this sequenced source gave all of its answer to every get of every publisher's
    /// history, though another node's is out still ([`State::node_answered`]): a mark of the timestamped
    /// sources' alone otherwise.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const HEARD_NUMBERED: Marks = Marks(1 << 4);
    /// As above, of a timestamped source: a mark of the numbered sources' alone otherwise.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const HEARD_TIMED: Marks = Self::FILLS;
    /// An answer brought a new sample of this sequenced source since it was last asked for again
    /// ([`State::asks_holed`]): a mark of the timestamped sources' alone otherwise.
    #[cfg(feature = "engine-host")]
    const BRINGS: Marks = Marks(1 << 5);
    /// What this sequenced source holds back waits for a hole known already, by `owed_by`, which no
    /// answer nor another get of it moves on ([`State::brought_new`], [`State::note_asking`]).
    #[cfg(feature = "engine-host")]
    const WAITED: Marks = Marks(1 << 6);
    /// Nothing more of this timestamped source goes on for the room while it waits ([`Self::passes`]): an
    /// answer came that nothing tells from one that comes again, or that its notes have no room for.
    #[cfg(feature = "advanced-history")]
    const KEEPS_ALL: Marks = Marks(1 << 5);
    /// An answer of this timestamped source came with no note of it, the one get there was at the time
    /// bringing nothing twice.
    #[cfg(feature = "advanced-history")]
    const UNNOTED: Marks = Marks(1 << 6);
    /// The cache of this source gave nothing for its history: none of it was there as the hold-back was
    /// full ([`unanswered`]), or the time of the get ran out. It waits for none and is asked for none of
    /// what a full hold-back let go of, until a numbered source's cache answers or its publisher comes
    /// anew.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const SILENT: Marks = Marks(1 << 7);
    /// Something every publisher's history was asked for was lost since the source's last sample an answer
    /// to it brought, and a sample of another source came after it ([`State::follows_loss`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const LOST: Marks = Marks(1);
    /// An answer to every publisher's history brought a sample of the source since a get of that was asked,
    /// or was over, last.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const SPEAKS: Marks = Marks(1 << 1);
    /// As [`Self::SPEAKS`], an answer to a get of the source's own.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const OWN_SPEAKS: Marks = Marks(1 << 5);
    /// The end of an answer that brought a sample of the source was heard with nothing lost after its last
    /// one: its history has none after those that came ([`State::history_told`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const ENDS: Marks = Marks(1 << 2);
    /// An answer said since the source was last asked for again that nothing is missing where each before
    /// it had lost something.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const MENDED: Marks = Marks(1 << 3);
    /// The sample of the source this step is of came after a loss.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const AFTER_LOSS: Marks = Marks(1 << 4);
    /// The source's own get was asked last for its history, and for no hole its numbers tell
    /// ([`Self::asks_hole`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const HISTORY: Marks = Marks(1 << 6);
    /// Nothing is before this sequenced source's first sample but what is counted, so its numbers tell all
    /// that comes short: it begins with the number a publisher's first sample has, or with one an answer
    /// brought with nothing lost before it, its cache gave all of its answer to a get of its own, or a
    /// history of it was counted. Where a live one is its first, nothing tells of what was before, however
    /// often that is asked for.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const TELLS: Marks = Marks(1 << 7);
    /// The last of the source's tokens was told gone, and neither a token nor a live sample of it came since:
    /// a sample that comes ahead of the token of a publisher that is back is the first word of it.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const GONE: Marks = Marks(1);
    /// An answer brought a sample of this timestamped source, older than the live ones that wait, since its
    /// history was asked for last ([`Self::waits_anew`]): one held already too, as a cache asked again begins
    /// with what it gave before.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const BRINGS_OLDER: Marks = Marks(1 << 4);
    /// A live sample of this sequenced source, or a beacon of its, came since its history was asked for
    /// first: what it gives was put before that one, so the numbers up to it tell all that is missing
    /// ([`State::count_owed`]). A mark of the timestamped sources' alone otherwise.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const TOLD_LIVE: Marks = Self::BRINGS_OLDER;
    /// Words of an answer that brought nothing new of this sequenced source had its get wait past the time
    /// it was asked for ([`State::note_asking`]). A mark of the timestamped sources' alone otherwise.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const PUT_OFF: Marks = Self::LATE;
    /// A get of the source's history that a sample of it asked ahead of its token
    /// ([`State::first_source`]) is out: the token that follows asks for the same.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const BY_SAMPLE: Marks = Marks(1 << 1);
    /// The time before which none of this timestamped source's samples was handed on is known
    /// ([`Self::first_heard`]): the words of [`Self::let_go_from`] hold it, which tell nothing meanwhile.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const FIRST_HEARD: Marks = Marks(1 << 2);
    /// Some of this timestamped source's notes are of what came late ([`Self::late_is_new`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const LATE: Marks = Marks(1 << 3);
    /// This sequenced source's periodic job was asked to start, where the machine runs one per
    /// source (`State::SOURCE_JOBS`): asked once, as zenoh-pico spawns it once, a refused start not
    /// asked again.
    #[cfg(feature = "advanced-recovery")]
    const JOB: Marks = Marks(1);
    /// The last recovery get of this sequenced source asked for a hole whole: one with no bound of its
    /// own, asked while a later sample was held, so all of the hole was put by then. Not once what is
    /// held went on ([`Self::unasked`]).
    #[cfg(feature = "advanced-recovery")]
    const ASKED_WHOLE: Marks = Marks(1 << 1);
    /// A get the source waits for brought a sample of it: its node began to answer
    /// ([`Self::begun`]).
    #[cfg(feature = "advanced-recovery")]
    const ANSWERS: Marks = Marks(1 << 2);
    /// What the source holds back waits for a second get, after which none is asked for it
    /// (`State::node_asked`, `State::source_asked`), as an engine's host alone asks.
    #[cfg(feature = "advanced-recovery")]
    const AGAIN: Marks = Marks(1 << 3);
    /// What the source holds back goes on once no get of its own is out, though gets of every
    /// publisher's history are ([`State::ended_beside_others`]).
    #[cfg(feature = "engine-host")]
    const GOES_ON: Marks = Marks(1 << 4);
    /// A get that asks the source's node again is out ([`State::count_node_again`]).
    #[cfg(feature = "engine-host")]
    const ASKS_NODE: Marks = Marks(1 << 5);
    /// A recovery get was asked for the source's first samples while they were held back
    /// ([`State::first_by`]).
    #[cfg(feature = "engine-host")]
    const ASKED_FIRST: Marks = Marks(1 << 6);
    /// The source came anew after a sample of it was handed on: its token was declared, or its node
    /// reached by a new link. Its publisher started again or a link did, which the samples that
    /// follow tell apart ([`Self::life_of`]).
    #[cfg(feature = "advanced-history")]
    const RENEWED: Marks = Marks(1 << 7);
    /// The marks of the source's second get, none of which outlives what it held back.
    #[cfg(feature = "engine-host")]
    const SECOND_GET: Marks = Marks(Self::ANSWERS.0 | Self::AGAIN.0 | Self::GOES_ON.0);
    /// As above, where no second get is asked.
    #[cfg(all(feature = "advanced-recovery", not(feature = "engine-host")))]
    const SECOND_GET: Marks = Self::ANSWERS;

    /// One cache alone answers for the node of this timestamped source, as its session read it at the first
    /// sample of the answer walked ([`State::note_alone`]): what it brings is all there is, in its order,
    /// and goes on as it comes ([`Self::runs`]). A mark of the numbered sources' alone otherwise.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const ALONE: Marks = Self::TELLS;

    /// What this timestamped source held back went on as its node gave all of its answer with nothing lost
    /// ([`State::node_answered`]): its history is whole, though nothing held tells it any more. Until
    /// another is asked, or a loss that may be of any node's. It tells of the history of every node alone
    /// ([`State::history_told`]), and not of a node that went, which is no such one: it was not heard to the
    /// end. A mark of the numbered sources' alone otherwise.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const WENT_WHOLE: Marks = Self::JOB;

    /// This timestamped source's history is asked for again, for the samples a full hold-back let go
    /// of ([`Self::asks_again`]): a mark of the numbered sources' alone otherwise.
    #[cfg(feature = "advanced-history")]
    const ASKED_REST: Marks = Self::ASKED_WHOLE;
    /// An answer brought back a sample a full hold-back let go of before, of this timestamped source: a
    /// mark of the numbered sources' gets otherwise.
    #[cfg(feature = "advanced-history")]
    const BROUGHT: Marks = Marks(1 << 6);

    /// Whether the source, its samples in the order `order`, waits for a get of every publisher's
    /// history that is out (`history_pending`): not once its own node gave all of its answer, as what
    /// another node is still to say is of that one's publishers.
    ///
    /// Or for one it waits beside ([`Self::beside`]).
    // Out of line: each step asks it in several places, which had both halves laid out at each.
    #[cfg(feature = "advanced-recovery")]
    #[inline(never)]
    fn behind(&self, order: Order, history_pending: bool) -> bool {
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        return history_pending && !self.went.has(Self::heard(order)) || self.beside(order);
        #[cfg(not(all(feature = "engine-host", feature = "advanced-history")))]
        {
            let _ = (self, order);
            history_pending
        }
    }

    /// Whether this source, its samples in the order `order`, waits for the history of another: a sample
    /// is ordered by who stamped it, so what a node keeps that another session stamped comes with that
    /// node's history, behind what comes live over its link ([`State::waits_beside`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn beside(&self, order: Order) -> bool {
        matches!(order, Order::Time) && self.over_at != 0 && !self.is_silent()
    }

    /// This timestamped source waits beside the history of the row `bit` names too. One that waited for
    /// none any more ([`Self::SILENT`]) does for that one, but where it is the same wait still.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    #[cold]
    fn waits_beside(&mut self, bit: u32) {
        if self.over_at == 0 && self.is_silent() && self.delivers() {
            self.went.set(Self::SILENT, false);
        }
        self.over_at |= bit;
    }

    /// The mark of a source whose samples are in the order `order` that says its node was heard.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn heard(order: Order) -> Marks {
        match order {
            Order::Sn => Self::HEARD_NUMBERED,
            Order::Time => Self::HEARD_TIMED,
        }
    }

    /// Whether its cache gives nothing for its history ([`Self::SILENT`]).
    #[cfg(feature = "advanced-recovery")]
    fn is_silent(&self) -> bool {
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        return self.went.has(Self::SILENT);
        #[cfg(not(all(feature = "engine-host", feature = "advanced-history")))]
        false
    }

    /// The source `source` waits for its history no more ([`Self::SILENT`]): how many of its samples are
    /// lost by it, a numbered one's told by its holes. The time of the first live one of a source ordered
    /// by time stays, for an answer that comes late after all ([`Self::came_late`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn waits_no_more(&mut self, source: &SourceKey) -> u64 {
        self.went.set(Self::SILENT, true);
        if matches!(source, SourceKey::Sequenced(_)) {
            self.went.set(Self::LET_GO, false);
            return 0;
        }
        if !self.delivers() && self.last != 0 {
            self.none_went_before(self.last);
            // What answers brought of it goes on now, and is no late one where it comes again.
            self.asking.said.set(Self::LATE, self.noted().is_some());
        } else if !self.knows_first() {
            (self.first, self.asked_from) = (0, 0);
        }
        u64::from(core::mem::take(&mut self.untold))
    }

    /// Whether the sample at `time` an answer brings of this timestamped source, which went on past it, is
    /// one it never handed on: older than the first that went on, or than the first live one its wait was
    /// given up for ([`Self::waits_no_more`]). Of a later one nothing tells whether it was handed on.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn came_late(&self, time: u64) -> bool {
        self.first_heard().is_some_and(|first| time < first)
    }

    /// Whether the late sample `of` names, by the name of who put it and its time, came late for the first
    /// time ([`Self::came_late`]), so that it is lost once however many answers bring it, to a get of the
    /// source's `own` or not. Noted from then on, as one asked later may bring it too,
    /// until the room is wanted ([`Self::gives_notes`]); one there is no room to note is new each time.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn late_is_new(&mut self, held: &mut Held, of: (u64, u64), own: bool) -> bool {
        if self.noted().is_none() {
            self.began = held.first_notes().map_or(0, core::num::NonZeroU32::get);
        }
        let Some(noted) = self.noted() else {
            return true;
        };
        self.asking.said.set(Self::LATE, true);
        let new = held.seen(noted, of, false, false) == Seen::New;
        let _ = held.note(noted, of, own, true, true);
        new
    }

    /// No get is out that an answer of this timestamped source is still to come by, and nothing it let go of
    /// is to be asked for: of its notes those of what came late stay ([`Self::late_is_new`]), a run for
    /// each part of a cache's answer.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn keeps_late(&mut self, held: &mut Held) {
        let (noted, first) = (self.noted(), self.first_heard().unwrap_or(0));
        if noted.is_some_and(|noted| held.keep_notes_before(noted, first)) {
            self.went.set(Self::KEEPS_ALL, false);
            self.went.set(Self::UNNOTED, false);
            self.went.set(Self::LEFT_ANSWER, false);
        } else {
            let _ = self.let_go_notes(held);
        }
    }

    /// The notes of what came late of this timestamped source, which waits for nothing, give their room to
    /// samples: the earliest of them stands for all from here on, so one that comes for the first time from
    /// there on is counted no more.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn gives_notes(&mut self, held: &mut Held) {
        let earliest = self.noted().map(|noted| held.earliest_noted(noted));
        if let (Some(earliest), Some(first)) = (earliest, self.first_heard()) {
            self.none_went_before(earliest.min(first));
        }
        let _ = self.let_go_notes(held);
    }

    /// Whether the words of [`Self::let_go_from`] hold what [`Self::first_heard`] reads instead.
    #[cfg(feature = "advanced-history")]
    fn knows_first(&self) -> bool {
        #[cfg(feature = "engine-host")]
        return self.asking.said.has(Self::FIRST_HEARD);
        #[cfg(not(feature = "engine-host"))]
        false
    }

    /// The time none of this timestamped source's samples was handed on before but what its notes tell of,
    /// where it is known.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn first_heard(&self) -> Option<u64> {
        (self.knows_first()).then(|| !((u64::from(self.first) << 32) | u64::from(self.asked_from)))
    }

    /// None of this timestamped source's samples before `time` was handed on ([`Self::first_heard`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn none_went_before(&mut self, time: u64) {
        self.lets_go_from(time);
        self.asking.said.set(Self::FIRST_HEARD, true);
    }

    /// The sample at `time` is the first of this timestamped source to go on, where none is known to be:
    /// not noted while the words tell what was let go of.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn hears_first(&mut self, time: u64) {
        if self.let_go_from().is_none() && !self.knows_first() {
            self.none_went_before(time);
        }
    }

    /// A token of the source came or went: what was said of its tokens before is over.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn tokens_begin_anew(&mut self) {
        self.asking.said.set(Self::GONE, false);
        self.asking.said.set(Self::BY_SAMPLE, false);
    }

    /// What a drain of the source `source` that found no more to hand on leaves of what a full
    /// hold-back let go of: how many samples are lost, and whether the rest are to be asked for
    /// ([`State::next_rest`]). None of a numbered source's, whose holes tell them, nor of one that
    /// waits still.
    #[cfg(feature = "advanced-history")]
    fn drained(&mut self, source: &SourceKey, held: &mut Held) -> (u64, bool) {
        if !matches!(source, SourceKey::Timestamped(_)) || self.asking.out != 0 {
            return (0, false);
        }
        // What went on for the room is known until the last answer is in, which may bring it again.
        if self.let_go_from().is_some() {
            return (0, true);
        }
        // What came late is noted still ([`Self::late_is_new`]).
        #[cfg(feature = "engine-host")]
        let late = self.asking.said.has(Self::LATE);
        #[cfg(not(feature = "engine-host"))]
        let late = false;
        let latest = if late {
            held.latest_noted(self.noted())
        } else {
            self.let_go_notes(held)
        };
        if let Some(latest) = latest {
            self.last = self
                .last_delivered()
                .map_or(latest, |last| last.max(latest));
            self.went.set(Self::DELIVERS, true);
        }
        self.marks.set(Self::ASKED_REST, false);
        self.marks.set(Self::BROUGHT, false);
        // What the wait noted beside that goes as the last get is over ([`Self::keeps_late`]).
        (u64::from(core::mem::take(&mut self.untold)), late)
    }

    /// The wait of this timestamped source is over but for the samples let go of: whether its history
    /// is asked for again, which it is until an answer brings none of them back. All before the first
    /// of them went on, so that one goes on as it comes, however little is held.
    #[cfg(feature = "advanced-history")]
    fn asks_again(&mut self, from: u64, held: Option<&mut Held>) -> bool {
        let again = !self.marks.has(Self::ASKED_REST) || self.marks.has(Self::BROUGHT);
        self.marks.set(Self::ASKED_REST, again);
        self.marks.set(Self::BROUGHT, false);
        (self.first, self.asked_from) = (0, 0);
        if again {
            // Past all that is noted, whose room the answers need, and each is to come again.
            let went = held.and_then(|held| {
                held.unanswered(&self.held);
                self.let_go_notes(held)
            });
            #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
            {
                self.links = Marks::NONE;
            }
            let went = went.unwrap_or(0);
            self.last = from.saturating_sub(1).max(went);
            self.went.set(Self::DELIVERS, true);
        }
        again
    }

    /// The time this timestamped source's history is asked for again from ([`Self::asks_again`]), as none
    /// before it goes on any more.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn asks_since(&self) -> Option<u64> {
        self.marks
            .has(Self::ASKED_REST)
            .then(|| self.last.saturating_add(1))
    }

    /// An answer brought the sample this source holds under `at`, `before` being what the answers said of
    /// one it took the place of ([`Held::answered`]).
    #[cfg(feature = "advanced-history")]
    fn answered(
        &mut self,
        held: &mut Held,
        at: (Order, u64),
        before: Option<crate::advanced_cache::records::Answered>,
    ) {
        #[cfg(feature = "engine-host")]
        let loose = self.links.has(Self::AFTER_LOSS);
        #[cfg(not(feature = "engine-host"))]
        let loose = false;
        let mended = held.answered(&self.held, at, loose, before);
        #[cfg(feature = "engine-host")]
        if mended {
            self.links.set(Self::MENDED, true);
        }
        #[cfg(not(feature = "engine-host"))]
        let _ = mended;
    }

    /// Let go of this timestamped source's notes: the latest time handed on beside them, if any was.
    #[cfg(feature = "advanced-history")]
    fn let_go_notes(&mut self, held: &mut Held) -> Option<u64> {
        let latest = held.let_go_notes(self.noted());
        self.began = 0;
        #[cfg(feature = "engine-host")]
        self.asking.said.set(Self::LATE, false);
        self.went.set(Self::KEEPS_ALL, false);
        self.went.set(Self::UNNOTED, false);
        self.went.set(Self::LEFT_ANSWER, false);
        latest
    }

    /// Note that the sample at `time` that `name` names came by an answer to a get of this timestamped
    /// source's `own` or another while it waits, for the answer that brings it again once it went on: one of
    /// the gets that are out beside each other (`repeats`), or one asked later.
    #[cfg(feature = "advanced-history")]
    fn note_came(&mut self, held: &mut Held, of: (u64, u64), (own, repeats): (bool, bool)) {
        let Some(noted) = self.noted() else {
            self.went.set(Self::KEEPS_ALL, true);
            return;
        };
        // Two publishers whose answers name neither may have the one name, and nothing told so yet.
        #[cfg(feature = "engine-host")]
        let several = !self.links.has(Self::ALONE);
        #[cfg(not(feature = "engine-host"))]
        let several = true;
        if repeats && several && of.0 as u32 == 0 && !held.notes(noted, of.0) {
            self.went.set(Self::KEEPS_ALL, true);
        }
        if !held.note(noted, of, own, repeats, self.went.has(Self::KEEPS_ALL)) {
            let lacks = if repeats {
                Self::KEEPS_ALL
            } else {
                Self::UNNOTED
            };
            self.went.set(lacks, true);
        }
        self.reaches(held, noted, of);
    }

    /// Whether what the answers bring of this timestamped source comes once, though another get was asked
    /// before ([`Self::LONE_GET`]): not while one of every publisher's history is out, nor after.
    #[cfg(feature = "advanced-history")]
    fn brings_once(&mut self, history_pending: bool) -> bool {
        #[cfg(feature = "engine-host")]
        {
            let lone = self.went.has(Self::LONE_GET) && !history_pending;
            self.went.set(Self::LONE_GET, lone);
            lone
        }
        #[cfg(not(feature = "engine-host"))]
        {
            let _ = history_pending;
            false
        }
    }

    /// An answer of this timestamped source reached the sample at `time` that `name` names, whose cache
    /// answers in the order of their times: where that is the first cache to answer, all that went for
    /// the room up to there came again or comes no more. A later one's says nothing of what the first
    /// one's publisher put since it answered.
    #[cfg(feature = "advanced-history")]
    fn reaches(&mut self, held: &Held, noted: core::num::NonZeroU32, (name, time): (u64, u64)) {
        let went = self.let_go_from().is_some_and(|from| from <= time);
        let kept = !self.went.has(Self::LEFT_ANSWER) && !self.went.has(Self::KEEPS_ALL);
        if went && kept && held.is_first_noted(noted, name) {
            self.lets_go_from(time.saturating_add(1));
        }
    }

    /// The first block of the notes of what answers brought of this timestamped source while it waited
    /// ([`Self::note_came`]), which an answer may bring again once it went on for the room
    /// ([`How::Pass`]).
    #[cfg(feature = "advanced-history")]
    fn noted(&self) -> Option<core::num::NonZeroU32> {
        core::num::NonZeroU32::new(self.began)
    }

    /// Whether the least sample this source holds back goes on for the room though it waits: of one
    /// ordered by time, whose publishers are each handed on in their order while all are out, a sample
    /// an answer brought, all before which its publisher's cache has answered, and older than what was
    /// let go of. Where one that came is not known when it comes again ([`Self::KEEPS_ALL`]) it waits.
    #[cfg(feature = "advanced-history")]
    fn passes(&self, source: &SourceKey, held: &Held, history_pending: bool) -> bool {
        matches!(source, SourceKey::Timestamped(_))
            && (self.behind(source.order(), history_pending) || self.asking.out != 0)
            && self.first_passes(held).is_some()
            && self.noted().is_some()
            && !self.went.has(Self::KEEPS_ALL)
    }

    /// Whether what this source holds back goes on as its answer brings it, though it waits: of one ordered
    /// by time, whose node has one cache to answer with ([`Self::ALONE`]) that was seen to give the oldest
    /// first. The merge of so many ordered runs hands on the least of their heads once each has one or is
    /// over (Knuth, The Art of Computer Programming, volume 3, section 5.4.1): of one run, each as it comes.
    /// How many runs there are is not told but by such a node, so the others wait for the end of all.
    /// `name` is what the notes call the sample that came.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn runs(&self, source: &SourceKey, held: &Held, history_pending: bool, name: u64) -> bool {
        self.links.has(Self::ALONE)
            && !self.beside(source.order())
            && self.passes(source, held, history_pending)
            && self.noted().is_some_and(|noted| held.ascends(noted, name))
    }

    /// The time of the least sample this timestamped source holds back, where that may go on before the
    /// source's wait is over ([`Self::passes`]).
    #[cfg(feature = "advanced-history")]
    fn first_passes(&self, held: &Held) -> Option<u64> {
        (held.first_answered(&self.held))
            .filter(|&time| self.let_go_from().is_none_or(|from| time < from))
    }

    /// Whether a history of the source began to come and what it holds back waited no second get: none is
    /// asked for one that came once nothing waited for it ([`Self::is_silent`]).
    #[cfg(feature = "advanced-recovery")]
    fn begun(&self) -> bool {
        self.marks.has(Self::ANSWERS) && !self.marks.has(Self::AGAIN) && !self.is_silent()
    }

    /// Whether some of what an answer brought of this timestamped source went on or was let go of: what is
    /// held says nothing of it.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn went_on(&self) -> bool {
        self.delivers() || self.lets_go()
    }

    /// Whether some of what came of this timestamped source was let go of: an answer that begins past it
    /// brings none of that again.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn lets_go(&self) -> bool {
        self.untold != 0 || self.went.has(Self::LEFT_ANSWER)
    }

    /// Whether the answers that came left nothing out of `source`, this one, where it is ordered by time:
    /// before no sample of it, and after the last none.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn is_whole(&self, source: &SourceKey, held: Option<&Held>) -> bool {
        self.came_to(source, held).0
    }

    /// Whether each answer lost something at one place of what this one, `source`, holds in the order of the
    /// times, or its end where none is under way: nothing later tells it.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    #[cold]
    fn lacks_some(&self, source: &SourceKey, held: Option<&Held>) -> bool {
        use crate::advanced_cache::records::Answered;
        let (SourceKey::Timestamped(_), Some(held)) = (source, held) else {
            return false;
        };
        let under_way = self.links.has(Self::SPEAKS) || self.links.has(Self::OWN_SPEAKS);
        match held.all_answered(&self.held, Order::Time).0 {
            Answered::Not => false,
            Answered::Loose => true,
            Answered::Linked => !self.delivers() && !under_way && !self.links.has(Self::ENDS),
        }
    }

    /// Whether `source`, this one, is whole ([`Self::is_whole`]), and the time of its sample an answer may go
    /// on from: of the last handed on, or else of the last up to which the answers left nothing out. Neither
    /// where its samples are not ordered by time.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    #[cold]
    #[inline(never)]
    fn came_to(&self, source: &SourceKey, held: Option<&Held>) -> (bool, Option<u64>) {
        let (SourceKey::Timestamped(_), Some(held)) = (source, held) else {
            return (false, None);
        };
        let (all, joined) = held.all_answered(&self.held, Order::Time);
        let whole = self.links.has(Self::ENDS)
            && !self.went_on()
            && all == crate::advanced_cache::records::Answered::Linked;
        (whole, self.last_delivered().or(joined))
    }

    /// No history is asked for.
    #[cfg(all(feature = "engine-host", not(feature = "advanced-history")))]
    fn is_whole(&self, _: &SourceKey, _: Option<&Held>) -> bool {
        false
    }

    /// What came of `source`, this one, whose node owes a history the end of its answer: its numbers, if
    /// it has any, are to tell what is missing of it from here on ([`State::numbers_tell`]).
    #[cfg(feature = "engine-host")]
    fn owes(&mut self, source: &SourceKey, held: Option<&Held>) -> CameOf {
        if self.is_whole(source, held) {
            return CameOf::Whole;
        }
        if !self.delivers() && self.held.len() == 0 {
            return CameOf::Nothing;
        }
        match source {
            SourceKey::Sequenced(_) => {
                self.went.set(Self::UNHEARD, true);
                if self.links.has(Self::TELLS) {
                    CameOf::Told
                } else {
                    CameOf::Numbers
                }
            }
            SourceKey::Timestamped(_) if self.marks.has(Self::ASKED_REST) => CameOf::LetGo,
            SourceKey::Timestamped(_) => CameOf::Times,
        }
    }

    /// Whether the node of this one, `source`, is asked once more for a get of every publisher's history
    /// that ran out of its time ([`State::node_to_ask_again`]), `own` being the session's node.
    #[cfg(feature = "engine-host")]
    fn is_asked_again(&self, source: &SourceKey, own: &[u8], held: Option<&Held>) -> bool {
        self.behind(source.order(), true)
            && self.begun()
            && !wz_session_core::peer_target::names_node(source.node(), own)
            && !self.is_whole(source, held)
    }

    /// Whether what the source holds back waits for older samples a get is still to bring, while every
    /// publisher's history is out (`history_pending`) or a get of its own: with none of it handed on,
    /// until an answer begins, which brings the oldest first, so from then on the least held goes on
    /// with nothing lost; with some of it handed on, while an answer brings what follows that, and from
    /// the word that the source came anew on ([`Self::RENEWED`]): what its publisher put meanwhile is in
    /// the history that word asks for, and what is live comes ahead of its answer.
    ///
    /// A source ordered by time waits for as long as any is out, and until what was let go of meanwhile
    /// is asked for: its publishers of one node share it, whose caches answer one after another, each
    /// from its own oldest on, and no number tells what one of them left behind. What the answers brought
    /// goes on meanwhile where the room is wanted ([`Self::passes`]).
    ///
    /// None waits whose cache gives nothing ([`Self::is_silent`]).
    #[cfg(feature = "advanced-recovery")]
    fn waits(&self, source: &SourceKey, history_pending: bool) -> bool {
        let out = (self.behind(source.order(), history_pending) || self.asking.out != 0)
            && !self.is_silent();
        #[cfg(feature = "advanced-history")]
        if matches!(source, SourceKey::Timestamped(_)) {
            return out || self.let_go_from().is_some();
        }
        #[cfg(not(feature = "advanced-history"))]
        let _ = source;
        out && (self.delivers() == self.begun() || self.delivers() && self.is_renewed())
    }

    /// The least time a full hold-back let go of a sample at of this timestamped source since its
    /// history was last asked for ([`Self::let_go`]): kept as its complement, in two words such a source
    /// has no other use for, so none is their zeroes.
    #[cfg(feature = "advanced-history")]
    fn let_go_from(&self) -> Option<u64> {
        let kept = (u64::from(self.first) << 32) | u64::from(self.asked_from);
        (kept != 0 && !self.knows_first()).then_some(!kept)
    }

    /// Count the sample at `time` of this timestamped source, which a full hold-back let go of while
    /// the source waited: no number of a later one tells it.
    #[cfg(feature = "advanced-history")]
    fn let_go(&mut self, time: u64) {
        if self.let_go_from().is_none_or(|from| time < from) {
            self.lets_go_from(time);
        }
        self.untold = self.untold.saturating_add(1);
    }

    /// Note that the live sample at `time` of this timestamped source waits: from the first on, each
    /// its node puts comes live too.
    #[cfg(feature = "advanced-history")]
    fn waits_live(&mut self, time: u64) {
        if !self.delivers() && (self.last == 0 || time < self.last) {
            self.last = time;
        }
    }

    /// What was let go of is no earlier than `time` ([`Self::let_go_from`]).
    #[cfg(feature = "advanced-history")]
    fn lets_go_from(&mut self, time: u64) {
        (self.first, self.asked_from) = ((!time >> 32) as u32, !time as u32);
        #[cfg(feature = "engine-host")]
        self.asking.said.set(Self::FIRST_HEARD, false);
    }

    /// An answer brought the sample at `time` of this timestamped source, which holds none of that
    /// time: one a full hold-back let go of before, where it was met already, as its notes may say it was
    /// (`known`) and as every one is past the last handed on or the first live one
    /// ([`Self::waits_live`]).
    #[cfg(feature = "advanced-history")]
    fn came_back(&mut self, time: u64, known: bool) {
        let met = known || self.delivers() || self.last != 0 && time >= self.last;
        if met && self.untold != 0 {
            self.untold -= 1;
            self.marks.set(Self::BROUGHT, true);
        }
    }

    /// Whether the sample at `time` of this timestamped source is the first of those it asked for
    /// again ([`Self::asks_again`]): nothing older is still to come.
    #[cfg(feature = "advanced-history")]
    fn is_first_of_rest(&self, time: u64) -> bool {
        self.marks.has(Self::ASKED_REST) && Some(time) == self.last.checked_add(1)
    }

    /// A source first seen at `now_ms`. The reading is the retention clock's, so a build
    /// without the sweep, which has none, ignores it.
    fn new(now_ms: u64) -> Self {
        #[cfg(not(feature = "advanced-retention"))]
        let _ = now_ms;
        Self {
            #[cfg(feature = "advanced-retention")]
            retention: Retention::new(now_ms),
            last: 0,
            began: 0,
            went: Marks::NONE,
            #[cfg(feature = "advanced-recovery")]
            asking: Asking::NEW,
            #[cfg(feature = "advanced-recovery")]
            held: Tree::default(),
            #[cfg(feature = "advanced-recovery")]
            marks: Marks::NONE,
            #[cfg(feature = "advanced-recovery")]
            asked_from: 0,
            #[cfg(feature = "advanced-history")]
            first: 0,
            #[cfg(feature = "advanced-history")]
            over_at: 0,
            #[cfg(feature = "advanced-history")]
            untold: 0,
            #[cfg(feature = "engine-host")]
            asked_at_nodes: 0,
            #[cfg(feature = "engine-host")]
            waits_from: 0,
            #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
            links: Marks::NONE,
        }
    }

    /// Whether a sample of the source's life was handed on.
    fn delivers(&self) -> bool {
        self.went.has(Self::DELIVERS)
    }

    /// The key of the last sample handed on (`None` before the first).
    fn last_delivered(&self) -> Option<u64> {
        self.delivers().then_some(self.last)
    }

    /// Note the sample at `key` of this sequenced source handed on.
    fn deliver(&mut self, key: u64) {
        /// A stamp this far past the start, two years, is compared with it no more: the ring of the
        /// stamps goes round, and no sample of the life before is still on its way.
        const PAST: u32 = 1 << 30;
        if stamp_of(key).is_some_and(|at| at.wrapping_sub(self.began) >= PAST) {
            self.began = 0;
        }
        #[cfg(feature = "advanced-history")]
        if !self.delivers() {
            self.first = sn_of(key);
            self.over_at = stamp_of(self.last).unwrap_or(0);
        }
        self.last = key;
        self.went.set(Self::DELIVERS, true);
    }

    /// The samples lost with the one numbered `sn` an answer brought after a later one of this
    /// sequenced source went on as its first, as the history's depth or a full hold-back let it: that
    /// one and those between, counted once. `None` of one handed on or counted already.
    #[cfg(feature = "advanced-history")]
    fn lose_before(&mut self, sn: u32) -> Option<u32> {
        if !self.delivers() || self.first == 0 || !sn_follows(sn, self.first) {
            return None;
        }
        let nb = self.first.wrapping_sub(sn);
        self.first = sn;
        Some(nb)
    }

    /// The sequence number a sequenced source delivered last.
    #[cfg(feature = "advanced-recovery")]
    fn last_sn(&self) -> Option<u32> {
        self.last_delivered().map(sn_of)
    }

    /// Whether the source came anew ([`Self::RENEWED`]).
    fn is_renewed(&self) -> bool {
        #[cfg(feature = "advanced-history")]
        {
            self.marks.has(Self::RENEWED)
        }
        #[cfg(not(feature = "advanced-history"))]
        {
            false
        }
    }

    /// The source's token was declared, or its node reached by a new link.
    #[cfg(feature = "advanced-history")]
    fn came_anew(&mut self) {
        #[cfg(feature = "engine-host")]
        {
            self.links.set(Self::HISTORY, true);
            self.tokens_begin_anew();
        }
        if self.delivers() {
            self.marks.set(Self::RENEWED, true);
            #[cfg(feature = "engine-host")]
            self.went.set(Self::SILENT, false);
        }
    }

    /// Whether this source is numbered, as `source` says, and what it holds back waits by an instant
    /// that stands ([`Self::WAITED`]).
    #[cfg(feature = "engine-host")]
    fn waited(&self, source: &SourceKey) -> bool {
        matches!(source, SourceKey::Sequenced(_))
            && self.went.has(Self::WAITED)
            && self.held.len() != 0
    }

    /// Whether the sample an answer brought again of this source under `key` has the hole it waits for wait
    /// no longer ([`Self::waited`]): not one handed on before the hole, as the answer is still to come to it.
    #[cfg(feature = "engine-host")]
    fn waited_past(&self, source: &SourceKey, key: u64) -> bool {
        self.waited(source) && (self.last_sn()).is_none_or(|last| sn_follows(last, sn_of(key)))
    }

    /// Whether the sample an answer brought of this sequenced source under `key` came past one it did
    /// not bring: the number before it was neither handed on nor is held, and is no older than what the
    /// source has of them.
    #[cfg(feature = "engine-host")]
    fn leaves_hole(&self, held: &Held, key: u64) -> bool {
        let before = sn_of(key).wrapping_sub(1);
        let first = match self.last_sn() {
            Some(last) => last == before || last == sn_of(key),
            None => held
                .first(&self.held, Order::Sn)
                .is_none_or(|(first, _)| sn_of(first) == sn_of(key)),
        };
        !first && !held.holds_key(&self.held, Order::Sn, u64::from(before))
    }

    /// The source waits for the end of every publisher's history no more ([`Owes::EVERY`]): an answer
    /// brings its own, or it is asked of the next node with every other's.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn waits_for_every_no_more(&mut self) {
        if self.asking.owes() == Owes::EVERY {
            self.asking.owe(Owes::NOTHING);
            let _ = self.one_less();
        }
    }

    /// A get of the source is over: whether none is out from here on.
    #[cfg(feature = "advanced-recovery")]
    fn one_less(&mut self) -> bool {
        self.asking.out = self.asking.out.saturating_sub(1);
        let none = self.asking.out == 0;
        #[cfg(feature = "engine-host")]
        if none {
            self.asking.attempt.rest();
            #[cfg(feature = "advanced-history")]
            self.asking.said.set(Self::BY_SAMPLE, false);
            if self.asking.owes() == Owes::ANSWER {
                self.asking.owe(Owes::NOTHING);
            }
        }
        none
    }

    /// Which life of its publisher the sample of this sequenced source at `key` is of. A publisher
    /// that starts again under its session's fixed id has the source's name and counts from zero, and
    /// both upstreams hand none of it on until its numbers pass the old ones
    /// (`zenoh-ext/src/advanced_subscriber.rs` @
    /// `if source_info.source_sn() > state.last_delivered.unwrap() {`; the cell
    /// `ze_declare_advanced_subscriber 0 scene-publisher-restarted`).
    ///
    /// A number that goes back is a late sample's too, so the clock tells the two apart: a sample at
    /// or behind the last that was put after it is of a new life. A live one says so where it was put
    /// a second after, as a publisher takes a number and then the time, and two threads' puts may
    /// take them in two orders; where the source came anew any time after does, a history's answer
    /// told so too. With no stamp to compare, a live number behind the last says so once the source
    /// came anew.
    fn life_of(&mut self, key: u64, live: bool) -> Life {
        let (sn, at) = (sn_of(key), stamp_of(key));
        let before_began =
            at.is_some_and(|at| self.began != 0 && stamped_after(at, self.began, APART));
        if !self.delivers() {
            // The life before is over by the number that began this one, or by its last stamp.
            if !before_began {
                return Life::Same;
            }
            let old = sn_follows(sn_of(self.last), sn)
                || !stamp_of(self.last)
                    .zip(at)
                    .is_some_and(|(last, at)| stamped_after(last, at, 1));
            if old {
                return Life::Before;
            }
            self.began = at.unwrap_or(self.began);
            return Life::Same;
        }
        if sn_follows(sn_of(self.last), sn) {
            return if before_began {
                Life::Before
            } else {
                Life::Same
            };
        }
        // A number the life that began counts too, of a sample put no later than the last of the one
        // before.
        #[cfg(feature = "advanced-history")]
        if before_began && !at.is_some_and(|at| stamped_after(self.over_at, at, 1)) {
            return Life::Before;
        }
        let over = match (stamp_of(self.last), at) {
            (Some(last), Some(at)) => {
                let units = if self.is_renewed() {
                    APART
                } else {
                    STAMPS_A_SECOND
                };
                (live || self.is_renewed()) && stamped_after(last, at, units)
            }
            _ => live && self.is_renewed() && sn != sn_of(self.last),
        };
        if over {
            Life::Over
        } else {
            Life::Same
        }
    }

    /// Count the source anew from the sample at `key`, the first met of its publisher's new life,
    /// which goes on as a source's first does. One with no stamp to tell its life by goes on as the
    /// next, so what comes of the numbers before it, which may have been handed on, does not.
    fn begin_again(&mut self, key: u64) {
        match (stamp_of(self.last), stamp_of(key)) {
            (Some(_), Some(at)) => {
                self.last = (self.last >> 32 << 32) | u64::from(sn_of(key));
                self.began = at;
                self.went.set(Self::DELIVERS, false);
            }
            _ => {
                self.last = u64::from(sn_of(key).wrapping_sub(1));
                self.began = 0;
                #[cfg(feature = "advanced-history")]
                {
                    self.first = 0;
                }
            }
        }
        #[cfg(feature = "advanced-history")]
        {
            self.marks.set(Self::RENEWED, false);
            #[cfg(feature = "engine-host")]
            self.went.set(Self::SILENT, false);
            #[cfg(feature = "engine-host")]
            self.links.set(Self::TELLS, false);
        }
        #[cfg(feature = "advanced-recovery")]
        {
            self.marks.set(Self::ASKED_WHOLE, false);
            self.went.set(Self::LET_GO, false);
            self.went.set(Self::FILLS, false);
        }
        #[cfg(feature = "engine-host")]
        {
            self.marks.set(Self::ASKED_FIRST, false);
            self.went.set(Self::WAITED, false);
        }
    }

    /// How many parts of a get's time ([`part_mark`]) the first live sample held back waits yet, zero
    /// once it waited as long as it may. `None` where none waits.
    #[cfg(feature = "engine-host")]
    fn waits_yet(&self, now_ms: u64, patience_ms: u32) -> Option<u8> {
        (self.waits_from != 0 && self.held.len() != 0)
            .then(|| parts_left(self.waits_from, now_ms, patience_ms))
    }

    /// The history of `source`, this one, is asked for at `now_ms`, or `again` for the same: where it is
    /// ordered by time and the answers before brought some of what lies before the live samples that wait,
    /// those wait as long as they may from here on, as a history some of which is lost each time comes in as
    /// many parts.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn waits_anew(&mut self, source: &SourceKey, now_ms: u64, patience_ms: u32, again: bool) {
        if matches!(source, SourceKey::Sequenced(_)) {
            if !again {
                self.asking.said.set(Self::TOLD_LIVE, false);
            }
            return;
        }
        let anew = self.asking.said.take(Self::BRINGS_OLDER) && self.waits_from != 0;
        if anew {
            self.waits_from = part_mark(now_ms, patience_ms);
        }
    }

    /// What the source `source` names holds back waited as long as it may ([`Self::waits_yet`]) and goes
    /// on: whether its history came short with nothing to tell so, as none of it came or as each answer
    /// lost something at one place of what `held` has, ordered by time. A numbered one waits for no get
    /// that is out, of its own or, with `every` out, of every publisher's, and goes on at the end of the
    /// one counted from here on ([`State::get_over`]), its numbers telling what is missing. One ordered
    /// by time has those ends to come, which alone tell it ([`Self::waits_no_more`]).
    #[cfg(feature = "engine-host")]
    fn waited_out(&mut self, source: &SourceKey, every: bool, held: Option<&Held>) -> bool {
        let short = !self.delivers() && !self.marks.has(Self::ANSWERS);
        #[cfg(feature = "advanced-history")]
        let short = short || self.lacks_some(source, held);
        #[cfg(not(feature = "advanced-history"))]
        let _ = (held, every);
        self.waits_from = 0;
        if matches!(source, SourceKey::Timestamped(_)) {
            return short;
        }
        #[cfg(feature = "advanced-history")]
        {
            if every {
                self.went.set(Self::HEARD_NUMBERED, true);
            }
            let _ = self.waits_no_more(source);
        }
        self.asking.owe(Owes::NOTHING);
        self.asking.attempt.over();
        self.asking.out = 1;
        self.marks.set(Self::GOES_ON, true);
        short
    }

    /// Whether a get of this source, which `source` names, asks for a hole its numbers tell and not for its
    /// history, though what is live went on before that came.
    #[cfg(feature = "engine-host")]
    fn asks_hole(&self, source: &SourceKey) -> bool {
        matches!(source, SourceKey::Sequenced(_))
            && self.delivers()
            && !self.links.has(Self::HISTORY)
    }

    /// Note a recovery get of this source, `open` or up to a number, as asked: the first number it
    /// asks for, `None` before anything of the source was delivered.
    #[cfg(feature = "advanced-recovery")]
    fn asks(&mut self, open: bool) -> Option<u32> {
        let from = self.last_sn().map(|sn| sn.wrapping_add(1));
        let waits = self.held.len() != 0 || self.went.has(Self::FILLS);
        let whole = open && waits && from.is_some();
        self.marks.set(Self::ASKED_WHOLE, whole);
        // One that is asked again is so for what the first was.
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        if from.is_none() || self.asking.attempt.step() == 0 {
            self.links.set(Self::HISTORY, from.is_none());
        }
        self.asked_from = from.unwrap_or(0);
        from
    }

    /// Whether a hole lies between the last number delivered and `sn` that is not given up: a get
    /// of the source is out, or none that ended asked for the hole from its first number on. One that
    /// did and brought some of it moved that number, and the rest is asked for again, as its answer
    /// may have been cut short on the way; one that brought none of it says that it is gone.
    #[cfg(feature = "advanced-recovery")]
    fn unasked(&self, sn: u32) -> bool {
        let next = self.last_sn().map(|last| last.wrapping_add(1));
        next.is_some_and(|next| {
            sn_follows(next, sn)
                && (self.asking.out != 0
                    || !self.marks.has(Self::ASKED_WHOLE)
                    || self.asked_from != next)
        })
    }

    /// Whether the source's first samples wait for a get of its own, which asks from no number and so
    /// for all that one more would. Not while a history get is out, which they wait for as they do in
    /// both upstreams.
    #[cfg(feature = "advanced-recovery")]
    fn first_waits(&self, history_pending: bool) -> bool {
        !history_pending && !self.delivers() && self.held.len() != 0 && self.asking.out != 0
    }
}

/// Which life of its publisher a sample is of ([`SourceState::life_of`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Life {
    /// The one its source counts.
    Same,
    /// The one before it: a sample that came late, whose number is of another count.
    Before,
    /// A new one: the one its source counts is over ([`SourceState::begin_again`]).
    Over,
}

/// The sequence number a sequenced source's key holds ([`numbered_key`]).
fn sn_of(key: u64) -> u32 {
    key as u32
}

/// The name a source is ordered under, which is also its kind: the subscriber keeps both kinds in
/// one table ([`State::sources`]), a row of each kind keyed by its own name.
#[derive(Clone, PartialEq)]
pub(super) enum SourceKey {
    /// A publisher that numbers its samples, by the `(zid, eid)` its samples' `source_info`
    /// names.
    Sequenced(EntityGlobalId),
    /// R2522 — a publisher that orders by its clock, by its TIMESTAMP's id and not by a
    /// `source_info` zid: its samples carry none, and upstream keys on `*timestamp.get_id()`, so
    /// two publishers sharing a zid share a state exactly as they do upstream.
    Timestamped(TimestampZid),
}

impl SourceKey {
    /// The entity a numbered source's name holds, none for a timestamped one.
    #[cfg(feature = "engine-host")]
    pub(super) fn eid(&self) -> Option<u32> {
        match self {
            Self::Sequenced(source) => Some(source.eid()),
            Self::Timestamped(_) => None,
        }
    }

    /// The node the source's name holds.
    #[cfg(feature = "engine-host")]
    pub(super) fn node(&self) -> &[u8] {
        match self {
            Self::Sequenced(source) => source.zid(),
            Self::Timestamped(id) => id.as_slice(),
        }
    }

    /// The order the source's samples are held back in. A build without history holds no
    /// timestamped sample back, so its timestamped rows' trees stay empty and are read in none.
    #[cfg(feature = "advanced-recovery")]
    fn order(&self) -> Order {
        match self {
            Self::Sequenced(_) => Order::Sn,
            #[cfg(feature = "advanced-history")]
            Self::Timestamped(_) => Order::Time,
            #[cfg(not(feature = "advanced-history"))]
            Self::Timestamped(_) => Order::Sn,
        }
    }

    /// The name the samples of the publisher an `@adv` key names are ordered under; `None` for a
    /// key no zid was read from.
    #[cfg(feature = "engine-host")]
    pub(super) fn of_publisher(source: &AdvPublisherSource) -> Option<Self> {
        match source {
            AdvPublisherSource::Sequenced { zid, eid } => zid.entity(*eid).map(Self::Sequenced),
            AdvPublisherSource::Timestamped { zid } => Some(Self::Timestamped(zid.clone())),
            AdvPublisherSource::Unidentified => None,
        }
    }
}

/// A source's row as a sample, a beacon or a token meets it ([`Outlet::meet`]): its tag, whether it
/// was made by the meeting, and its state.
#[cfg(feature = "advanced-recovery")]
struct Met<'a> {
    tag: SourceTag,
    made: bool,
    value: &'a mut SourceState,
}

// Nothing of a source is dropped with its row, so a table outlives the memory its blocks lie in.
const _: () = assert!(!core::mem::needs_drop::<(SourceKey, SourceState)>());

/// Tell the log of a sample that went on unordered, its source with no row
/// ([`Sources::count_unordered`]).
// Out of line: only a table with no row left comes here.
#[cold]
#[inline(never)]
fn tell_unordered(sources: &mut Sources<SourceKey, SourceState>) {
    if let Some(samples) = sources.count_unordered() {
        wz_session_core::diag_warn!(
            "advanced subscriber: {} sample(s) of publishers past the ones it orders delivered as \
             they came, with no recovery, miss or duplicate told: raise MAX_ADVANCED_SOURCES, or \
             ADVANCED_SUBSCRIBER_PENDING_BYTES where the samples held back leave no room",
            samples
        );
    }
}

/// Tell the log that `gets` histories of the subscriber on `key` ran out of their time
/// ([`State::out_of_time`]).
// Out of line: only a node that does not answer in time comes here.
#[cfg(feature = "engine-host")]
#[cold]
#[inline(never)]
fn tell_out_of_time(gets: u32, key: &str) {
    wz_session_core::diag_warn!(
        "advanced subscriber on {}: {} history get(s) ran out of time before every node asked was done \
         answering: values put before the subscriber was declared may be missing: raise its query \
         timeout",
        key,
        gets
    );
}

/// `n` rounded up to [`SPAN_ALIGN`]; `None` past the address space.
#[cfg(feature = "advanced-recovery")]
const fn span_aligned(n: usize) -> Option<usize> {
    match n.checked_add(SPAN_ALIGN - 1) {
        Some(n) => Some(n & !(SPAN_ALIGN - 1)),
        None => None,
    }
}

/// The bytes of the span a subscriber holds samples back in when neither its host nor its session
/// lends it memory: `ADVANCED_SUBSCRIBER_PENDING_BYTES`.
#[cfg(all(
    feature = "advanced-recovery",
    any(
        test,
        feature = "callback-outlet",
        feature = "cache-heap",
        not(feature = "engine-host")
    )
))]
const INLINE_SPAN_BYTES: usize = match span_aligned(caps::ADVANCED_SUBSCRIBER_PENDING_BYTES) {
    Some(bytes) => bytes,
    None => panic!("the build's hold-back span fits the address space"),
};

/// The bytes the samples a subscriber's sources hold back lie in when neither its host nor its
/// session lends it memory, as records of one share (`advanced_subscriber::held`) sized at build
/// (`ADVANCED_SUBSCRIBER_PENDING_BYTES`), made once with the subscriber, so holding a sample takes
/// no memory.
#[cfg(all(
    feature = "advanced-recovery",
    any(
        test,
        feature = "callback-outlet",
        feature = "cache-heap",
        not(feature = "engine-host")
    )
))]
#[repr(C, align(8))]
pub(crate) struct PendingSpan([u8; INLINE_SPAN_BYTES]);

#[cfg(all(
    feature = "advanced-recovery",
    any(
        test,
        feature = "callback-outlet",
        feature = "cache-heap",
        not(feature = "engine-host")
    )
))]
const _: () = assert!(
    core::mem::align_of::<PendingSpan>() == SPAN_ALIGN,
    "the build's hold-back span lies on a span's alignment"
);

#[cfg(all(
    feature = "advanced-recovery",
    any(
        test,
        feature = "callback-outlet",
        feature = "cache-heap",
        not(feature = "engine-host")
    )
))]
impl PendingSpan {
    /// The span at `at`, as its address: what a share is laid over.
    pub(crate) fn at(at: NonNull<Self>) -> NonNull<[u8]> {
        NonNull::slice_from_raw_parts(at.cast::<u8>(), INLINE_SPAN_BYTES)
    }
}

#[cfg(all(
    feature = "engine-host",
    feature = "advanced-recovery",
    any(test, feature = "cache-heap")
))]
impl core::fmt::Debug for PendingSpan {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("PendingSpan")
    }
}

#[cfg(all(
    feature = "advanced-recovery",
    any(test, feature = "callback-outlet", not(feature = "engine-host"))
))]
/// The share a state made for itself holds samples back in, and the span they lie in
/// (`State::delivering_to`): kept in one box, so the share stays where its hold-back names it.
struct OwnHold {
    share: Option<CacheTable>,
    span: PendingSpan,
}

/// Where a state written in its place holds samples back: the host's share, `None` for a
/// subscriber with none, and what its sources do with a sample it has no room for.
#[cfg(feature = "engine-host")]
pub(crate) struct HoldIn {
    pub(crate) held: Option<Held>,
    pub(crate) overflow: Overflow,
}

/// The memory a subscriber holds samples back in, and what it does with a sample it has no room
/// for: a span its host lends it, sized for that subscriber, or the bytes the place its host keeps
/// the subscriber in ends in (`ADVANCED_SUBSCRIBER_PENDING_BYTES`), or,
/// for a host that lends neither, a span of that size its part keeps.
///
/// Under [`Overflow::EvictOldest`] a sample it has no room for gives up the oldest wait: the hole
/// the source that holds the most waits on is told as a [`Miss`], what follows it goes on, and so
/// until there is room.
/// Under [`Overflow::RefuseNew`] it is not held and not handed on, and what is held stays: a sequenced
/// source's sample is then a hole its recovery asks for again. A timestamped source, under either while
/// its history is out, hands on the oldest of what the answers brought, and lets go of its own newest but
/// the last where only live samples are held.
///
/// What a timestamped source lets go of is asked for again once its wait is over, and counted lost where
/// no answer brings it ([`State::next_rest`]).
#[cfg(feature = "engine-host")]
#[derive(Debug)]
pub struct HoldBack {
    pub(crate) from: HoldFrom,
    pub(crate) overflow: Overflow,
}

/// Where a subscriber's hold-back memory comes from ([`HoldBack`]).
#[cfg(feature = "engine-host")]
#[derive(Debug)]
pub(crate) enum HoldFrom {
    /// Bytes its host lent, shared whole, and where the host keeps how far they are committed.
    Lent(NonNull<[u8]>, LateAt),
    /// A span of the heap its part keeps, shared whole.
    #[cfg(any(test, feature = "cache-heap"))]
    Heap(Block<PendingSpan>),
}

#[cfg(feature = "engine-host")]
impl HoldBack {
    /// The bytes of the place its host keeps the subscriber in ([`HoldBackPlace::span`]), which gives up
    /// the wait once it has no room: a subscriber lent too few for a block holds nothing back. How far
    /// they are committed is kept where `late` says as the subscriber goes, for the place's next one.
    ///
    /// # Safety
    /// `span` lies on [`HOLD_BACK_ALIGN`], is valid for reads and writes as far as `late` says it is
    /// committed, and nothing but the subscriber it is handed to reaches either until that
    /// subscriber's core is given back (`LentCore::new`).
    ///
    /// [`HoldBackPlace::span`]: wz_session_core::held_place::HoldBackPlace::span
    pub unsafe fn in_place(span: NonNull<[u8]>, late: LateAt) -> Self {
        Self {
            from: HoldFrom::Lent(span, late),
            overflow: Overflow::EvictOldest,
        }
    }

    /// A span its part keeps, taken here, which gives up the wait once it has no room; `None`
    /// where the heap has none for the span.
    #[cfg(any(test, feature = "cache-heap"))]
    pub(crate) fn heap() -> Option<Self> {
        // SAFETY: any bytes are a span.
        let span = unsafe { Block::<PendingSpan>::try_zeroed() }?;
        // An arena's holder promises nothing of what it held, so a test's span is no zeroes.
        #[cfg(test)]
        let span = {
            let mut span = span;
            span.0.fill(0xA5);
            span
        };
        Some(Self {
            from: HoldFrom::Heap(span),
            overflow: Overflow::EvictOldest,
        })
    }

    /// The span a host lends a subscriber, which does what `overflow` says once it has no
    /// room: `None` for one whose first byte is off [`HOLD_BACK_ALIGN`], or shorter than one
    /// record of no sample takes (`hold_back_bytes(1, 0)`).
    ///
    /// # Safety
    /// `span` is valid for reads and writes, and nothing but the subscriber it is handed to reaches
    /// it until that subscriber's core is given back (`LentCore::new`).
    pub unsafe fn lent(span: NonNull<[u8]>, overflow: Overflow) -> Option<Self> {
        let least = hold_back_bytes(1, 0)?;
        ((span.cast::<u8>().as_ptr() as usize).is_multiple_of(SPAN_ALIGN) && span.len() >= least)
            .then_some(Self {
                from: HoldFrom::Lent(span, LateAt::NONE),
                overflow,
            })
    }
}

/// What the first byte of a span a host lends a subscriber lies on ([`HoldBack::lent`]).
#[cfg(feature = "engine-host")]
pub const HOLD_BACK_ALIGN: usize = SPAN_ALIGN;

/// The bytes of a span a host lends a subscriber ([`HoldBack::lent`]) that holds
/// `samples` samples (one at least) whose key, payload, encoding schema and attachment take
/// `sample_bytes` together; `None` past the address space.
#[cfg(feature = "engine-host")]
pub fn hold_back_bytes(samples: usize, sample_bytes: usize) -> Option<usize> {
    use crate::advanced_cache::records::{span_bytes, LINK_PEER_BYTES};
    let sample_bytes = sample_bytes.checked_add(LINK_PEER_BYTES)?;
    span_aligned(span_bytes(0, samples.max(1), sample_bytes)?)
}

/// The job outlet of a machine its engine's host walks as a column of its subscriber's row: the
/// host's function that starts or stops a source's periodic job, over its place. A job is the
/// engine's ticker and calls nothing the program runs, so it is started from inside a step.
#[cfg(feature = "engine-host")]
#[derive(Clone, Copy)]
pub(crate) struct HostOut {
    at: *const (),
    job: unsafe fn(*const (), JobOut) -> bool,
    places: unsafe fn(*const (), usize, NonNull<SourceJob>),
}

#[cfg(feature = "engine-host")]
impl HostOut {
    /// The outlet of the host at `at`: `job` starts or stops a source's job and answers whether
    /// it took it, and `places` is told where the jobs of a block of rows past the first ones lie,
    /// each running none, before a job of the block is started.
    ///
    /// # Safety
    /// Both may be called with `at` from any step of the machine while the host's part stands,
    /// the state borrowed by that step.
    pub(crate) const unsafe fn new(
        at: *const (),
        job: unsafe fn(*const (), JobOut) -> bool,
        places: unsafe fn(*const (), usize, NonNull<SourceJob>),
    ) -> Self {
        Self { at, job, places }
    }

    /// Tell the host the jobs of the rows of `block` lie at `jobs`.
    fn place_jobs(self, block: usize, jobs: NonNull<SourceJob>) {
        // SAFETY: `Self::new`'s.
        unsafe { (self.places)(self.at, block, jobs) }
    }

    /// Start or stop a source's job: whether the host took it.
    fn job(self, job: JobOut) -> bool {
        // SAFETY: `Self::new`'s.
        unsafe { (self.job)(self.at, job) }
    }
}

/// What a step of the machine reaches beside a source's row: the hold-back its samples are held
/// back in and the outlets of its jobs. Nothing here calls the program: what a step hands on is
/// handed by its host once the step let go of the state ([`Run`]).
#[cfg(feature = "advanced-recovery")]
struct Outlet<'a> {
    /// The state it reaches into, which no other step does meanwhile.
    _of: core::marker::PhantomData<&'a mut State>,
    held: Option<Held>,
    /// What the hold-back does with a sample it has no room for.
    overflow: Overflow,
    /// The host's job outlet, where an engine's host walks the machine.
    #[cfg(feature = "engine-host")]
    host: Option<HostOut>,
    /// Whether a source's periodic job may start at this moment: the machine runs one per sequenced
    /// source (`State::SOURCE_JOBS`), and under zenoh-pico's contract no history get is out, as
    /// zenoh-pico starts none while one is; zenoh starts it the history get out or not.
    source_jobs: bool,
    /// The host's taker of a job's start or stop where no engine's host walks the machine
    /// ([`State::with_source_jobs`]).
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    on_job: &'a mut OnJob,
}

/// What [`Outlet::hold_back`] did with a sample.
#[cfg(feature = "advanced-recovery")]
enum Hold {
    /// The sample is held.
    Held,
    /// One was held under its key: a numbered one took its place, any other goes no further.
    Again,
    /// The hold-back had no room and refuses a new sample: it goes no further.
    Refused,
    /// The hold-back had no room, and room is to be made for the sample.
    Overflowed,
    /// The hold-back had no room and the sample comes before all its source holds, or is the first
    /// met of one nothing of which went on: it goes on, and what is held waits on.
    First,
}

#[cfg(feature = "advanced-recovery")]
impl Outlet<'_> {
    /// The row of `source` in `sources`, made when it has none, its block taken of the memory the
    /// samples are held back in: `None` when no row is left.
    // Out of line: a sample's, a beacon's and a token's meeting of their source are this one body.
    #[inline(never)]
    fn meet<'s>(
        &mut self,
        sources: &'s mut Sources<SourceKey, SourceState>,
        source: &SourceKey,
        now_ms: u64,
    ) -> Option<Met<'s>> {
        let mut held = self.held;
        let mut room = |bytes| held.as_mut()?.take_room(bytes);
        let (tag, made) =
            sources.entry_tag(source, || SourceState::new(now_ms), Room::new(&mut room))?;
        #[cfg(feature = "engine-host")]
        if made {
            if let (Some(host), Some((block, jobs))) = (self.host, sources.jobs_of(tag.slot())) {
                host.place_jobs(block, jobs);
            }
        }
        let (_, value) = sources.tagged_mut(tag)?;
        Some(Met { tag, made, value })
    }

    /// Ask for the periodic job of the sequenced source `state` whose row `tag` names, where the
    /// machine runs one per source and none was asked for it yet: handed to its host
    /// ([`Self::job`]). A start the host refuses leaves the source with no periodic gets and is not
    /// asked again until the history's end, as zenoh-pico ignores a refused spawn and its history
    /// end spawns the job of each source whose spawn left it none.
    // Out of line: a source first met by a sample, by its token or by a late get, and each source of
    // a history that ended, starts its job by this one body.
    #[inline(never)]
    fn start_job(&mut self, state: &mut SourceState, tag: SourceTag) {
        if self.source_jobs && !state.marks.has(SourceState::JOB) {
            let started = self.job(JobOut::Start(tag.word()));
            state.marks.set(SourceState::JOB, started);
        }
    }

    /// Ask for the periodic job of the sequenced source `state` whose row `tag` names again,
    /// whether it has one or not, where the machine runs one per source: zenoh's history end
    /// spawns each source's job anew, the one it had dropped
    /// (`zenoh-ext/src/advanced_subscriber.rs` @
    /// `spawn_periodic_queries(&self.statesref, states.period, *source_id);`). A start its host
    /// could not take leaves the job the source had running.
    #[cfg(feature = "advanced-history")]
    fn restart_job(&mut self, state: &mut SourceState, tag: SourceTag) {
        let had = state.marks.has(SourceState::JOB);
        state.marks.set(SourceState::JOB, false);
        self.start_job(state, tag);
        if had {
            state.marks.set(SourceState::JOB, true);
        }
    }

    /// Ask that the periodic job of the source `tag` named stops: the source was let go of.
    fn stop_job(&mut self, tag: SourceTag) {
        self.job(JobOut::Stop(tag.word()));
    }

    /// Hand a job's start or stop to the machine's host by its one outlet: its engine's host's,
    /// or its callback ([`State::with_source_jobs`]). Whether the host took it.
    fn job(&mut self, job: JobOut) -> bool {
        #[cfg(feature = "engine-host")]
        if let Some(host) = self.host {
            return host.job(job);
        }
        #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
        {
            self.on_job.as_mut().is_some_and(|on_job| on_job(job))
        }
        #[cfg(not(any(test, feature = "callback-outlet", not(feature = "engine-host"))))]
        {
            let _ = job;
            false
        }
    }

    /// Hold `sample` back in `tree`, in `order`; `false` when its share has no room for it.
    fn hold(&mut self, tree: &mut Tree, order: Order, sample: &Delivery<'_>) -> bool {
        self.held
            .as_mut()
            .is_some_and(|held| held.hold_in(tree, order, sample.0))
    }

    /// Hold `sample`, under `key` in its source's order, back in the source's tree until what
    /// comes before it is in: the one admission of a source's held samples, of either kind.
    ///
    /// A sample numbered as one held takes its place, as an insert into upstream's map does; at an
    /// instant held the first stays, upstream's `entry(..).or_insert(sample)`.
    ///
    /// A sample the share has no room for is not held. Under [`Overflow::EvictOldest`] room is made
    /// for it ([`Hold::Overflowed`], [`gives_up`]). Under [`Overflow::RefuseNew`] a numbered one goes
    /// no further and what is held stays: its source's cache is asked for it once the wait is over
    /// ([`State::recovery_after`]), or it goes on where nothing is held before it and the answer that
    /// brought it has what comes before no more. For one of no number its own source makes the room, as what goes is asked
    /// for again or counted lost ([`State::next_rest`]). A numbered sample that comes before all its source holds goes on under
    /// either ([`Hold::First`]), the hole before it told: once a later one went before it, it goes no
    /// more. So does the first met of a source nothing of which went on where an answer brought it, as
    /// that is the oldest there is. A live first of a source that waits for its history is not one: its
    /// older samples are on their way. Of a source ordered by time the first of those it asked for again
    /// goes on alone, held or not, as no other is known to be the oldest.
    // Out of line: both kinds and every site of each hold through it.
    #[inline(never)]
    fn hold_back(
        &mut self,
        source: &SourceKey,
        state: &mut SourceState,
        key: u64,
        sample: Delivery<'_>,
        (live, known): (bool, bool),
    ) -> Hold {
        #[cfg(not(feature = "advanced-history"))]
        let _ = known;
        let order = source.order();
        let mut again = false;
        #[cfg(feature = "advanced-history")]
        let mut before = None;
        if let Some(held) = self.held.as_mut() {
            match order {
                Order::Sn => {
                    if let Some(replaced) = held.take_at(&mut state.held, order, key) {
                        #[cfg(feature = "advanced-history")]
                        {
                            before = Some(held.answer_of(&replaced));
                        }
                        held.let_go(replaced);
                        again = true;
                    }
                }
                #[cfg(feature = "advanced-history")]
                Order::Time if held.holds_key(&state.held, order, key) => {
                    if !live {
                        state.answered(held, (order, key), None);
                    }
                    return Hold::Again;
                }
                #[cfg(feature = "advanced-history")]
                Order::Time if state.is_first_of_rest(key) => {
                    state.came_back(key, known);
                    return Hold::First;
                }
                #[cfg(feature = "advanced-history")]
                Order::Time => {}
            }
        }
        let held = self.hold(&mut state.held, order, &sample);
        let numbered = matches!(order, Order::Sn);
        let goes_first = !held && numbered && {
            let first = (self.held.as_ref()).and_then(|held| held.first(&state.held, order));
            first.map_or(!live && !state.delivers(), |(first, _)| {
                order.follows(key, first)
            })
        };
        #[cfg(feature = "advanced-history")]
        if held && !live {
            if !numbered {
                state.came_back(key, known);
            }
            if let Some(held) = self.held.as_mut() {
                state.answered(held, (order, key), before);
            }
        }
        if held {
            return if again { Hold::Again } else { Hold::Held };
        }
        if goes_first {
            return Hold::First;
        }
        if numbered && self.overflow == Overflow::RefuseNew {
            // An answer to the get that asked for the hole, and nothing held before it.
            if !live && state.went.has(SourceState::FILLS) && state.held.len() == 0 {
                return Hold::First;
            }
            return Hold::Refused;
        }
        Hold::Overflowed
    }
}

/// How a sample came to the machine ([`State::admit`]).
#[cfg(feature = "advanced-recovery")]
#[derive(Clone, Copy)]
pub(crate) enum Came {
    /// As it was put.
    Live,
    /// As it was put, over a link whose node's history is in, or by no link: none of the history asked
    /// of another link's node ([`State::ask_link`]) comes before it.
    #[cfg(feature = "link-history-gate")]
    Beside,
    /// By an answer of the entity this names (`held::answerer_of_notes`), zero for one that names none.
    Answer(#[cfg_attr(not(feature = "advanced-history"), allow(dead_code))] u32),
}

/// What a step of the machine hands on, in order, once its host let go of the state: the records
/// a source holds back that go first, the sample the step was handed when it goes, the records
/// that follow it, and then, for a live sample, whether its source asks for what it still waits
/// on. zenoh-pico hands them from inside its callback
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `static inline void __unsafe_ze_advanced_subscriber_deliver_and_flush(`); here each record is
/// taken out of its source's tree with the state borrowed ([`State::next_out`]) and handed with
/// the state let go of, so a call the program makes from inside its callback finds the state as
/// the hand-over left it and walks it at once.
#[cfg(feature = "advanced-recovery")]
#[must_use = "what a step hands on is handed once its host let go of the state"]
pub(crate) struct Run {
    first: Option<Drain>,
    lent: Handed,
    then: Option<Drain>,
    reads: Reads,
}

/// What is read once a step's state is let go of ([`Run`]).
#[cfg(feature = "advanced-recovery")]
#[derive(Clone, Copy)]
enum Reads {
    Nothing,
    /// The recovery of the source, once what the step hands on went ([`State::recovery_after`]).
    Recovery(SourceTag),
    /// The caches of the source's node, before anything goes ([`State::note_alone`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    Caches(SourceTag),
}

/// Whether the sample a step was handed goes on ([`Run`]).
#[cfg(feature = "advanced-recovery")]
#[derive(Clone, Copy)]
enum Handed {
    /// It does not: it is held back, a duplicate or refused.
    No,
    /// It does, after the hole before it, if any, is told.
    Now(Option<Miss>),
    /// It does not, and is told lost: an answer that came after a later sample of its source went on
    /// as the first ([`SourceState::lose_before`]).
    #[cfg(feature = "advanced-history")]
    Lost(Miss),
    /// It does if [`goes`] admits it in the row `tag` names at `key`: a sample the hold-back has no
    /// room for that waits no more ([`Hold::First`]).
    IfGoes(SourceTag, u64),
    /// Nothing is decided of it: it is the first of a source whose history may be asked for before
    /// it is admitted again ([`State::STOPS_AT_FIRST`]).
    #[cfg(feature = "engine-host")]
    First,
    /// Nothing is decided of it: it is admitted again once the records before it went on
    /// ([`Run::begins_again`]). It begins a new life of its publisher, and those are what its source
    /// held back of the one before, or the hold-back has no room for it until they left theirs.
    Again,
}

#[cfg(feature = "advanced-recovery")]
impl Run {
    /// A step that hands nothing on.
    pub(crate) const NONE: Self = Self {
        first: None,
        lent: Handed::No,
        then: None,
        reads: Reads::Nothing,
    };

    /// A step that hands on what `drain` takes out.
    const fn draining(drain: Drain) -> Self {
        Self {
            then: Some(drain),
            ..Self::NONE
        }
    }

    /// The records this step hands on before its sample.
    pub(crate) fn first(&mut self) -> Option<Drain> {
        self.first.take()
    }

    /// The records this step hands on after its sample.
    pub(crate) fn then(&mut self) -> Option<Drain> {
        self.then.take()
    }

    /// Whether the step stopped at the first sample of a source, to be admitted again
    /// ([`State::admit_first`]).
    #[cfg(feature = "engine-host")]
    pub(super) fn stopped_at_first(&self) -> bool {
        matches!(self.lent, Handed::First)
    }

    /// Whether the step's sample is admitted again once the records before it went on
    /// ([`Self::first`]).
    pub(crate) fn begins_again(&self) -> bool {
        matches!(self.lent, Handed::Again)
    }

    /// The source ordered by time whose first sample of an answer the step was handed, where nothing said
    /// yet that another cache answers for its node: what that has is read next ([`State::note_alone`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn begins(&self) -> Option<SourceTag> {
        match self.reads {
            Reads::Caches(tag) => Some(tag),
            _ => None,
        }
    }

    /// The source whose recovery is read once the step handed on what it hands
    /// ([`State::recovery_after`]).
    pub(crate) fn ask_after(&self) -> Option<SourceTag> {
        match self.reads {
            Reads::Recovery(tag) => Some(tag),
            _ => None,
        }
    }
}

/// The records a step takes out of its sources' trees one at a time ([`State::next_out`]): one
/// source's, by its tag, or every source's with no get of it in flight, the sequenced ones first,
/// as upstream's history end drains its two maps.
#[cfg(feature = "advanced-recovery")]
pub(crate) struct Drain {
    at: DrainAt,
    how: How,
}

#[cfg(feature = "advanced-recovery")]
#[derive(Clone, Copy)]
enum DrainAt {
    One(SourceTag),
    #[cfg(feature = "advanced-history")]
    Every {
        timestamped: bool,
        slot: usize,
        /// Whether the sources marked so ([`SourceState::GOES_ON`]) go alone.
        #[cfg(feature = "engine-host")]
        marked: bool,
    },
}

/// Which records of a source a drain hands on.
#[cfg(feature = "advanced-recovery")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// Every one, least key first, each that [`goes`] admits handed and the rest let go, a hole
    /// given up told (zenoh-pico's `flush_sequenced_source` and `flush_timestamped_source`).
    All,
    /// As [`How::All`], up to the first hole no recovery get asked for ([`SourceState::unasked`]),
    /// which is asked for next ([`State::recovery_after`]): a get of a source's history ends with
    /// the hole its bounds left, and both upstreams give that up unasked.
    Asked,
    /// As [`How::Asked`] of a source a full hold-back let go of a sample of ([`SourceState::LET_GO`]), and
    /// as [`How::All`] of any other: what the end of a get hands on where no hole is recovered.
    Rest,
    /// From the number after the last delivered on, for as long as the run has no hole
    /// (zenoh-pico's `deliver_and_flush`).
    Contiguous,
    /// The least one whatever its number, the hole before it told, then on as [`How::Contiguous`]:
    /// a sequenced source past its hold-back's bound (R2503: the oldest is delivered, never dropped).
    /// Of a source ordered by time, that one alone.
    First,
    /// The least one of a source ordered by time that waits, that one alone, for the room
    /// ([`SourceState::passes`]).
    #[cfg(feature = "advanced-history")]
    Pass,
    /// As [`How::Pass`], once that one was handed on.
    #[cfg(feature = "advanced-history")]
    Passed,
    /// As [`How::Pass`], and those after it, of a source whose answer goes on as it comes
    /// ([`SourceState::runs`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    Runs,
}

#[cfg(feature = "advanced-history")]
impl How {
    /// Whether what the drain leaves held waits still: it is of a source that waits.
    fn passes(self) -> bool {
        #[cfg(feature = "engine-host")]
        if self == Self::Runs {
            return true;
        }
        matches!(self, Self::Pass | Self::Passed)
    }
}

#[cfg(feature = "advanced-recovery")]
impl Drain {
    /// The records of the source `tag` names, as `how` says.
    const fn one(tag: SourceTag, how: How) -> Self {
        Self {
            at: DrainAt::One(tag),
            how,
        }
    }
}

/// One record a drain took out of its source's tree, and the hole before it, if any: told, then
/// handed, then let go of by its host.
#[cfg(feature = "advanced-recovery")]
pub(crate) struct Out {
    pub(crate) miss: Option<Miss>,
    pub(crate) kept: Kept,
}

#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
impl Out {
    /// The numbered source `source` whose numbers tell by this record what a history that came short left
    /// out of it ([`State::numbers_tell`]), where that is `untold`: its publisher put the record after all
    /// that, as it came live and no answer brought it. As [`State::note_following`] of one not held back.
    fn came_live(&self, untold: bool, source: &SourceKey, held: &Held) -> Option<SourceKey> {
        let live = untold
            && self.miss.is_none()
            && matches!(source, SourceKey::Sequenced(_))
            && held.answer_of(&self.kept) == crate::advanced_cache::records::Answered::Not;
        live.then(|| source.clone())
    }
}

/// The next record of the source `source`, whose state is `state`, that a drain hands on as
/// `how` says, taken out of its tree in `held` and counted delivered, with the hole before it:
/// `None` once there is none.
// Out of line: every drain of either kind of source takes its records through this one body.
#[cfg(feature = "advanced-recovery")]
#[inline(never)]
fn next_of(
    held: &mut Held,
    source: &SourceKey,
    state: &mut SourceState,
    how: &mut How,
) -> Option<Out> {
    let order = source.order();
    match how {
        How::Contiguous => {
            if !matches!(order, Order::Sn) {
                return None;
            }
            let next = u64::from(state.last_sn()?.wrapping_add(1));
            let kept = held.take_at(&mut state.held, Order::Sn, next)?;
            state.deliver(held.key_of(&kept, Order::Sn));
            Some(Out { miss: None, kept })
        }
        #[cfg(feature = "advanced-history")]
        How::Pass => {
            *how = How::Passed;
            pass(held, state)
        }
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        How::Runs => pass(held, state),
        #[cfg(feature = "advanced-history")]
        How::Passed => None,
        How::First | How::All | How::Asked | How::Rest => loop {
            let first = held.first(&state.held, order);
            // What went for the room from here on is asked for first.
            #[cfg(feature = "advanced-history")]
            if matches!(source, SourceKey::Timestamped(_)) {
                let from = state.let_go_from();
                if from.is_some_and(|from| first.is_some_and(|(key, _)| key >= from)) {
                    return None;
                }
            }
            let asks =
                *how == How::Asked || *how == How::Rest && state.went.has(SourceState::LET_GO);
            let asks = asks && !state.is_silent();
            if asks && matches!(order, Order::Sn) {
                let stops = first.is_none_or(|(key, _)| state.unasked(sn_of(key)));
                if stops {
                    if state.asking.out == 0 {
                        state.marks.set(SourceState::ASKED_WHOLE, false);
                    }
                    return None;
                }
            }
            let (key, _) = first?;
            let goes = goes(source, state, key);
            let kept = held.take_first(&mut state.held)?;
            match goes {
                Some(miss) => {
                    if *how == How::First {
                        *how = How::Contiguous;
                    }
                    return Some(Out { miss, kept });
                }
                None => held.let_go(kept),
            }
        },
    }
}

/// The least sample the source ordered by time whose state is `state` holds back in `held`, taken out while
/// the source waits still ([`SourceState::first_passes`]) and noted as handed on.
#[cfg(feature = "advanced-history")]
fn pass(held: &mut Held, state: &mut SourceState) -> Option<Out> {
    let time = state.first_passes(held)?;
    let kept = held.take_first(&mut state.held)?;
    #[cfg(feature = "engine-host")]
    state.hears_first(time);
    held.passed(state.noted()?, time);
    Some(Out { miss: None, kept })
}

/// The bit of the row in `slot` in a word of them ([`SourceState::over_at`]): two rows a word's bits
/// apart share one, so what waits for either waits for both.
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
const fn row_bit(slot: usize) -> u32 {
    1 << (slot % u32::BITS as usize)
}

/// Let go of what `held` notes of late samples of the sources that wait for nothing, while every publisher's
/// history is out or not (`history_pending`): whether that made any room
/// ([`SourceState::gives_notes`]).
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
#[cold]
#[inline(never)]
fn late_notes_go(
    sources: &mut Sources<SourceKey, SourceState>,
    held: Option<&mut Held>,
    history_pending: bool,
) -> bool {
    let (Some(held), mut slot, mut gave) = (held, 0, false) else {
        return false;
    };
    while let Some((_, source, state)) = sources.next_held(&mut slot) {
        let late =
            matches!(source, SourceKey::Timestamped(_)) && state.asking.said.has(SourceState::LATE);
        if late && !state.waits(source, history_pending) {
            state.gives_notes(held);
            gave = true;
        }
    }
    gave
}

/// The source a full hold-back makes room in for a sample of `bytes` bytes of the source `own` names,
/// and which it hands on for it, its newest let go of instead for none: the one that holds the most, so a source that holds little keeps
/// it while another's samples fill the room.
///
/// One that waits for older samples still on their way ([`SourceState::waits`]) lets go of its newest
/// but the last ([`Held::let_go_newest_but_one`]): handed on for the room, those would leave the older
/// ones behind them, where the numbers of what stays tell what went. So it keeps the first of what it
/// holds and the last, and another's sample takes none of it but where that leaves it no less than the
/// other. Of any other the oldest wait is given up, its least sample handed on with what follows it, the
/// hole before it told; one nothing of which went on goes before all, as nothing is lost by it. A
/// source ordered by time that waits hands on what an answer brought ([`SourceState::passes`]); of what
/// came live it lets go, asks for it again, and keeps no more of its own than the last.
///
/// `None` where none is to give room.
#[cfg(feature = "advanced-recovery")]
#[cold]
#[inline(never)]
fn gives_up(
    sources: &mut Sources<SourceKey, SourceState>,
    held: &Held,
    history_pending: bool,
    (own, bytes): (SourceTag, usize),
) -> Option<(SourceTag, Option<How>)> {
    let (own_holds, own_weight) = (sources.tagged_mut(own)).map_or((0, 0), |(_, state)| {
        (state.held.len(), held.weight(&state.held))
    });
    let (mut slot, mut most, mut gives) = (0, (false, 0), None);
    while let Some((tag, source, state)) = sources.next_held(&mut slot) {
        let (count, weight) = (state.held.len(), held.weight(&state.held));
        let waits = state.waits(source, history_pending);
        let keeps = if tag == own {
            count < 1 + usize::from(waits && matches!(source, SourceKey::Sequenced(_)))
        } else {
            count == 0 || waits && (count < 3 || weight < own_weight.saturating_add(bytes))
        };
        let holds = (!waits && !state.delivers(), weight);
        if !keeps && holds >= most {
            let how = if !waits {
                Some(How::First)
            } else {
                passing(state, source, held, history_pending)
            };
            (most, gives) = (holds, Some((tag, how)));
        }
    }
    gives.or((own_holds != 0).then_some((own, Some(How::First))))
}

/// Whether the source `tag` names is to wait for its history no more, the hold-back being full: nothing
/// of it was handed on, no answer of its node's brought a sample since that was asked for one, and none it
/// holds back was let go of. What is live has no end and a history is as long as its cache is deep, so
/// where there is no room for both the live goes on, and the history is not heard. One that let go of a
/// live sample had room for it no more behind an answer that did come, and waits for the next to bring it
/// back: to go on would lose it.
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
#[cold]
fn unanswered(
    sources: &mut Sources<SourceKey, SourceState>,
    history_pending: bool,
    tag: SourceTag,
) -> bool {
    let waits = |source: &SourceKey, state: &SourceState| {
        let keeps_all = match source {
            SourceKey::Sequenced(_) => !state.delivers() && !state.went.has(SourceState::LET_GO),
            SourceKey::Timestamped(_) => state.untold == 0,
        };
        keeps_all && state.waits(source, history_pending)
    };
    let Some((source, state)) = sources.tagged_mut(tag) else {
        return false;
    };
    // A get of its own asks its own node, which has none of what another's keeps: nothing would bring back
    // what it let go of.
    if state.asking.out == 0 && !history_pending && state.beside(source.order()) {
        return true;
    }
    if !waits(source, state) {
        return false;
    }
    let of = source.clone();
    let mut slot = 0;
    while let Some((_, source, state)) = sources.next_held(&mut slot) {
        let out = state.behind(source.order(), history_pending) || state.asking.out != 0;
        if out
            && state.marks.has(SourceState::ANSWERS)
            && wz_session_core::peer_target::names_node(source.node(), of.node())
        {
            return false;
        }
    }
    true
}

/// What the source `source` that waits hands on for the room, `None` where it lets its newest go.
#[cfg(feature = "advanced-recovery")]
fn passing(
    state: &SourceState,
    source: &SourceKey,
    held: &Held,
    history_pending: bool,
) -> Option<How> {
    #[cfg(feature = "advanced-history")]
    if state.passes(source, held, history_pending) {
        return Some(How::Pass);
    }
    #[cfg(not(feature = "advanced-history"))]
    let _ = (state, source, held, history_pending);
    None
}

/// The source `tag` names, which waits, lets go of its newest sample but the last
/// ([`gives_up`]), the one at `key`, where it is the sample to be held and `live` or an answer's,
/// counted among them, one an answer brought before where that is `known`. Whether that one went.
#[cfg(feature = "advanced-recovery")]
fn lets_go_newest(
    sources: &mut Sources<SourceKey, SourceState>,
    held: &mut Held,
    tag: SourceTag,
    key: Option<u64>,
    (live, known): (bool, bool),
) -> bool {
    let Some((source, state)) = sources.tagged_mut(tag) else {
        return false;
    };
    let gone = held.let_go_newest_but_one(&mut state.held, source.order(), key);
    let went = gone.map(|(went, _)| went);
    #[cfg(feature = "advanced-history")]
    if let (SourceKey::Timestamped(_), Some((time, answered))) = (source, gone) {
        let answer = !live && went == key;
        if answer {
            state.came_back(time, known);
        }
        state.let_go(time);
        if answer || answered {
            state.went.set(SourceState::LEFT_ANSWER, true);
        }
    }
    #[cfg(not(feature = "advanced-history"))]
    let _ = (live, known);
    if went.is_some() && matches!(source, SourceKey::Sequenced(_)) {
        state.went.set(SourceState::LET_GO, true);
    }
    went.is_some() && went == key
}

/// What a recovery trigger asks the caller to do AFTER releasing the state
/// lock: issue a recovery GET against `source`'s `@adv` cache. Returned
/// (not issued inline) so the re-entrant `Session::query` runs without the
/// state mutex held. `to_sn = None` is the OPEN `_sn={from_sn}..` selector
/// (sample-driven + periodic); `Some(hb)` is the BOUNDED `_sn={from_sn}..{hb}`
/// the heartbeat trigger uses (it knows the publisher's last sn).
#[cfg(feature = "advanced-recovery")]
pub struct RecoveryRequest {
    /// The publisher.
    pub source: EntityGlobalId,
    /// The publisher's row, which the get's end closes (`State::finish_recovery`).
    pub tag: SourceTag,
    /// The first sequence number to ask for; `None` before anything of the source was delivered,
    /// which asks from no first number (`_sn=..`), as zenoh and zenoh-pico do.
    pub from_sn: Option<u32>,
    /// The last one, when the request is bounded.
    pub to_sn: Option<u32>,
}

/// The get that asks the sequenced source `source`, whose row `tag` names and whose state is
/// `state`, for what followed its last delivered sample, the source marked as asked; with
/// `waits`, or while its first samples wait for one ([`SourceState::first_waits`]), none while a
/// get of it is in flight. The end of a get its host does not send
/// takes its mark back, as zenoh-pico takes it back at once
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @ `_Z_WARN("Failed to run periodic query");`),
/// and the next period asks again.
#[cfg(feature = "advanced-recovery")]
fn periodic_request(
    source: EntityGlobalId,
    tag: SourceTag,
    state: &mut SourceState,
    waits: bool,
    history_pending: bool,
) -> Option<RecoveryRequest> {
    let history_pending = state.behind(Order::Sn, history_pending);
    if (waits && state.asking.out != 0) || state.first_waits(history_pending) {
        return None;
    }
    state.asking.out += 1;
    Some(RecoveryRequest {
        source,
        tag,
        from_sn: state.asks(true),
        to_sn: None,
    })
}

/// A sample the machine is handed or hands on, read where it lies for the length of the call: a
/// live one where the session lent it, one the subscriber held back where its share holds it, or a
/// reply where its answerer lent it, each part in one slice. A sample is
/// copied only where the machine keeps it past the call, into its share, so a delivery is a
/// reference whatever the sample holds.
#[derive(Clone, Copy)]
pub struct Delivery<'a>(&'a SampleRef<'a>);

impl<'a> Delivery<'a> {
    /// A delivery of `sample`, read where it lies.
    #[cfg(feature = "engine-host")]
    pub(crate) const fn of(sample: &'a SampleRef<'a>) -> Self {
        Self(sample)
    }

    /// Read the sample where it lies, each of its parts in one slice.
    pub fn with_view<R>(&self, read: impl FnOnce(&SampleRef<'_>) -> R) -> R {
        read(self.0)
    }

    /// Who published the sample, when it says.
    pub fn source_info(&self) -> Option<wz_session_core::sample::SourceRef<'a>> {
        self.0.source_info
    }

    /// The sample's timestamp, when it carries one.
    pub fn timestamp_hint(&self) -> Option<wz_session_core::sample::TimestampHint> {
        self.0
            .timestamp
            .and_then(|(time, zid)| wz_session_core::sample::TimestampHint::new(time, zid))
    }

    /// The sample as a value of its own, copied out once.
    pub fn into_sample(self) -> Sample {
        self.with_view(Sample::from_record)
    }
}

/// The machine's callback for a consumer that keeps every sample it is handed.
pub fn owned_samples(
    mut on_sample: impl FnMut(Sample) + Send + 'static,
) -> Box<dyn FnMut(Delivery<'_>) + Send> {
    Box::new(move |delivery: Delivery<'_>| on_sample(delivery.into_sample()))
}

/// Per-source last-in-order-delivered tracking + the user callbacks.
/// Behind an `Arc<Mutex>` because the session may fire the subscriber
/// callback from different worker threads (the storage-service idiom).
///
/// R311y95 (review L1) — the `on_sample` / miss-listener callbacks are invoked
/// WHILE this `State` mutex is held (the admission and every drain of a
/// source call them under the guard). This matches zenoh holding
/// the `zlock` across `callback.call` (advanced_subscriber.rs): a callback that
/// re-enters this same subscriber's `State` (e.g. by inspecting it) would
/// deadlock, so callbacks must stay self-contained. Issuing a recovery / history
/// GET is deliberately deferred OUTSIDE the lock (the `RecoveryRequest` return +
/// the host's `issue_recovery_get`) for exactly this reason.
// `repr(C)`, the words by their size and the table of sources past them: a step reads many of the
// words and each is reached by the shortest form an instruction has. Laid by the compiler the table,
// the widest, came first and every word lay past it.
#[repr(C)]
pub struct State {
    /// What the hold-back does with a sample it has no room for (`HoldBack`).
    #[cfg(feature = "advanced-recovery")]
    overflow: Overflow,
    /// R311y82 — whether forward gaps BUFFER + trigger a recovery GET (true)
    /// or report a [`Miss`] and deliver past the gap (false, the plain
    /// declare).
    #[cfg(feature = "advanced-recovery")]
    retransmission: bool,
    /// What is so of the subscriber of [`Self::SOURCE_JOBS`] and the marks after it.
    #[cfg(feature = "advanced-recovery")]
    marks: Marks,
    /// What is so of [`Self::RESTS`] and the marks after it.
    #[cfg(feature = "advanced-history")]
    history: Marks,
    /// What is so of [`Self::UNHEARD`] and the marks after it.
    #[cfg(feature = "engine-host")]
    unheard: Marks,
    /// What is so of [`Self::LOSS`] and the marks after it.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    losses: Marks,
    /// The upstream whose rules the recovery triggers follow where zenoh and zenoh-pico differ: a
    /// beacon's and the periodic gets'. Each preset's door hands its own, as data, so the one
    /// machine keeps both rule sets and no build switch picks between them.
    #[cfg(feature = "advanced-recovery")]
    contract: AdvancedContract,
    /// How many of those ask the node one new link reaches ([`Self::ask_link`]).
    #[cfg(feature = "link-history-gate")]
    links_asked: u16,
    /// The nodes its engine had come to reach as that get was last asked ([`Self::note_nodes`]).
    #[cfg(feature = "engine-host")]
    nodes_at_ask: u32,
    /// The histories that ran out of their time, told to the log ([`Self::out_of_time`]).
    #[cfg(feature = "engine-host")]
    late_histories: Doublings,
    /// How long an answer says nothing before it is taken for silent, as the engine answered at the
    /// last get asked; zero where none is.
    #[cfg(feature = "engine-host")]
    silence_ms: u32,
    /// How long a get waits on its last answer.
    #[cfg(feature = "engine-host")]
    patience_ms: u32,
    /// The low bits of the millisecond a history cut short is counted at ([`Self::history_cut`]).
    #[cfg(feature = "engine-host")]
    cut_by: u32,
    /// Whether a source's get is owed ([`Self::owe_recovery`], [`Self::owe_to_node`]) or a live sample of
    /// one waits ([`Self::note_wait`]), and the low bits of the millisecond the first of them is given up at.
    #[cfg(feature = "engine-host")]
    recoveries_owed: Option<u32>,
    /// What the engine answered of its links as the subscriber was made, which its host reads at
    /// a stop of [`Self::STOPS_AT_FIRST`].
    #[cfg(feature = "engine-host")]
    links_at_first: u64,
    /// The millisecond the last answer to any of those gets that brought a new sample lets what it
    /// brought wait until ([`Self::brought_new`]).
    #[cfg(feature = "engine-host")]
    heard_by: u64,
    /// The samples lost that no miss listener is told of outside a host's walk
    /// ([`Self::unattributed_losses`]).
    lost: u64,
    /// R311y86 — the gets of every publisher's history: how many GLOBAL ones are in flight. While it is
    /// non-zero a live sample from an as-yet-undelivered source BUFFERS instead
    /// of delivering, so the (older) history delivers first; the buffers flush
    /// when the last one's terminal Final fires ([`State::finish_history`]).
    ///
    /// # Why a COUNT and not the `bool` this was until R2555
    ///
    /// Upstream's is a count — `zenoh-ext/src/advanced_subscriber.rs` @ `global_pending_queries: u64,`
    /// — and wz's `bool` was adequate only because wz issued exactly ONE global
    /// GET, at declare. A `bool` cannot tell "one outstanding" from "two", so
    /// the FIRST completion would clear it and release every buffered sample
    /// while a second GET was still returning older ones — which the
    /// strictly-newer and dup-drop tests would then discard. The ordering this
    /// module exists to provide would be silently lost, with no failing test,
    /// because nothing today issues a second one.
    ///
    /// R2555 WIDENS IT BEFORE THE FEATURE THAT NEEDS IT, and the widening is
    /// provably inert at the old population: this value was written exactly
    /// twice — once at construction (0 or 1) and once to `false` in
    /// `finish_history` — and nothing ever set it back, so it was monotonic 1
    /// to 0 and never exceeded 1. The whole suite passing unchanged across the
    /// change is therefore not merely reassuring, it is the proof.
    #[cfg(feature = "advanced-history")]
    every: Asking,
    /// R2503 — the pending buffer's CEILING, from the same config the history
    /// GET's `_max` selector uses. `usize::MAX` when the user set no bound,
    /// which is upstream's own answer rather than a wz choice:
    /// `zenoh-ext/src/advanced_subscriber.rs` @ `let max_history_depth = conf`
    /// reads `.history.as_ref().and_then(|h| h.max_samples).unwrap_or(usize::MAX)`,
    /// with the comment that an unbounded query "can receive unbounded number
    /// of responses". So the buffer bound exists BECAUSE the selector bound
    /// does, and one field carrying both roles is upstream's coupling, not a
    /// second meaning invented here.
    #[cfg(feature = "advanced-history")]
    max_history_depth: usize,
    /// The samples the sources hold back until they may go on: trees of the records of the
    /// subscriber's own share, the root of each source's in its row. A sequenced source's
    /// are found by their sequence number and a timestamped source's by their time alone, since
    /// every sample of one timestamped row carries that row's timestamp id.
    ///
    /// A handle and not the table, so a host that hands on a record kept apart from every tree
    /// reads it by its token with no lock held while a walk of the state takes and gives other
    /// records (`held::Kept`): a borrow of the state claims none of the share's bytes. `None` for a
    /// subscriber with no share.
    #[cfg(feature = "advanced-recovery")]
    held: Option<Held>,
    /// Every source the subscriber orders, of both kinds, in one table of up to
    /// `MAX_ADVANCED_SOURCES` rows keyed by the source's name ([`SourceKey`]), each row one
    /// [`SourceState`]: a sequenced source by its `(zid, eid)`, a timestamped one by its
    /// timestamp's id. Both kinds share the rows, so a subscriber that hears both orders as many
    /// sources as one that hears one kind.
    ///
    /// R2522 — a timestamped source is keyed by its TIMESTAMP's id and not a source_info zid: its
    /// samples carry no source_info, and upstream keys on `*timestamp.get_id()`, so two
    /// publishers sharing a zid share a state exactly as they do upstream. Its instants are
    /// admitted only STRICTLY newer than the last delivered, as upstream's
    /// `last_delivered.map(|t| t < *timestamp)` admits them, so a retransmission at an equal
    /// instant is dropped.
    sources: Sources<SourceKey, SourceState>,
    /// The job outlet of the engine's host that walks the machine as its column
    /// ([`Self::write_in`]); none where the machine calls its callbacks.
    #[cfg(feature = "engine-host")]
    host: Option<HostOut>,
    /// The share and the span [`Self::new`] made for the state, which [`Self::held`] names; none
    /// where the host keeps the share (`Self::write_in`).
    #[cfg(all(
        feature = "advanced-recovery",
        any(test, feature = "callback-outlet", not(feature = "engine-host"))
    ))]
    _own_hold: Option<Block<OwnHold>>,
    /// The sample callback a machine walked with no engine's column delivers to.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    on_sample: OnSample,
    /// R2814 — every declared sample-miss listener; see [`MissHandlers`].
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    miss_handlers: MissHandlers,
    /// Where a job's start or stop goes outside a walk of an engine's column: the host's callback.
    #[cfg(all(
        feature = "advanced-recovery",
        any(test, feature = "callback-outlet", not(feature = "engine-host"))
    ))]
    on_job: OnJob,
}

// Every word before the table, and the table's count, lie in the first 128 bytes of the state.
const _: () = assert!(core::mem::offset_of!(State, sources) < 128);

// SAFETY: the share the state names by its address is its own (`State::_own_hold`) or one its
// host keeps for its life (`State::write_in`), reached through the state alone but for the records
// the state keeps for its host; every other field is `Send` and `Sync` as the state was before
// it named the span by address.
unsafe impl Send for State {}
// SAFETY: as `Send`.
unsafe impl Sync for State {}

#[cfg(feature = "advanced-recovery")]
impl State {
    /// The periodic gets are one job per sequenced source, each started when the source is first met,
    /// as both upstreams run them (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    /// `static z_result_t __unsafe_ze_advanced_subscriber_spawn_periodic_query(`), the history get
    /// out or not as [`Self::contract`] says, rather than one job of the subscriber's host over
    /// every source.
    const SOURCE_JOBS: Marks = Marks(1);
    /// A publisher's history was not asked for, for want of a row for its get or for its source: one
    /// get of every publisher's history is owed ([`Self::owe_history`]), counted in
    /// `global_pending_queries` meanwhile, so what is live is held back for it as for one that is
    /// out.
    #[cfg(feature = "engine-host")]
    const HISTORY_OWED: Marks = Marks(1 << 1);
    /// A get of every publisher's history found no node to ask, or one that went before it
    /// answered: it is owed once another comes ([`Self::node_came`]), and not counted until then, as
    /// what is live meanwhile is of the nodes that answered or this node's own.
    #[cfg(feature = "engine-host")]
    const AWAITS_NODE: Marks = Marks(1 << 2);
    /// A node the links of the session's opening come to may be one to ask still
    /// ([`Self::await_opening`]).
    #[cfg(feature = "engine-host")]
    const AWAITS_OPENING: Marks = Marks(1 << 3);
    /// A get of every publisher's history ran out of its time and no node came since: the next that
    /// comes is asked, of it alone ([`Self::await_later`]).
    #[cfg(feature = "engine-host")]
    const AWAITS_LATER: Marks = Marks(1 << 4);
    /// The node such a get waited for was asked, which is done once.
    #[cfg(feature = "engine-host")]
    const ASKED_LATER: Marks = Marks(1 << 5);
    /// The first live sample of a numbered source no get was asked of stops for its host
    /// ([`Handed::First`]), as its publisher's token may still be on its way.
    #[cfg(feature = "engine-host")]
    const STOPS_AT_FIRST: Marks = Marks(1 << 6);
    /// The gets of every publisher's history that are out are asked once more if they fall silent
    /// ([`Self::silent_every`]).
    #[cfg(feature = "engine-host")]
    /// The history asked for came short, and is counted ([`Self::count_unheard`]).
    #[cfg(feature = "engine-host")]
    const UNHEARD: Marks = Marks(1);
    /// All of it that came is of numbered sources, whose numbers tell what it left out, so it is
    /// counted no more once each did.
    #[cfg(feature = "engine-host")]
    const NUMBERED: Marks = Marks(1 << 1);
    /// The one counted is to be taken off the count its host keeps ([`Self::takes_back`]).
    #[cfg(feature = "engine-host")]
    const TOLD_SINCE: Marks = Marks(1 << 2);
    /// A get was asked for the history asked for last, or for a hole ([`Self::asks_history`]).
    #[cfg(feature = "engine-host")]
    const ASKED: Marks = Marks(1 << 3);
    /// And a second beside it or after it, whose answer brings again what the first brought.
    #[cfg(feature = "engine-host")]
    const REPEATS: Marks = Marks(1 << 4);
    /// An answer brought a new sample since a history that may have a hole was last asked for again
    /// ([`Self::asks_holed`]).
    #[cfg(feature = "engine-host")]
    const BRINGS: Marks = Marks(1 << 5);
    /// A get of the history was cut from its node, and no node came since to ask it of: it comes short
    /// once the wait for one is over ([`Self::history_cut`]).
    #[cfg(feature = "engine-host")]
    const CUT: Marks = Marks(1 << 6);
    /// The one counted of the history asked for was taken back ([`Self::numbers_tell`]).
    #[cfg(feature = "engine-host")]
    const TOLD: Marks = Marks(1 << 7);
    /// Whether a source may be one to ask for the rest of its history ([`Self::next_rest`]).
    #[cfg(feature = "advanced-history")]
    const RESTS: Marks = Marks(1);
    /// A message of a node every publisher's history is asked of was lost, and no answer brought a sample
    /// since ([`Self::note_answer`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const LOSS: Marks = Marks(1);
    /// One was since a get was asked with none beside it, whether an answer brought a sample after it or
    /// not: a source met first may have lost what came before.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const LOST: Marks = Marks(1 << 1);
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const LOSS_OR_LOST: Marks = Marks(Self::LOSS.0 | Self::LOST.0);
    /// The answer walked is to a get of a source's own ([`Self::note_answer`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const OWN: Marks = Marks(1 << 4);
    /// As [`Self::LOSS`], of a source's own get.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const OWN_LOSS: Marks = Marks(1 << 5);
    /// An answerer said an error of what it gave since a history was asked for again last
    /// ([`Self::asks_barren`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const REFUSED: Marks = Marks(1 << 6);
    /// As [`Self::LOSS`], of the node alone that answers next, in a build whose gets tell one node's losses
    /// from another's.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const LOSS_OF_ONE: Marks = Marks(1 << 1);
    /// As [`Self::LOST`], of one node or another, each told of the sources it has one of.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const LOST_OF_ONE: Marks = Marks(1 << 2);
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const LOSS_OR_LOST_OF_ONE: Marks = Marks(Self::LOSS_OF_ONE.0 | Self::LOST_OF_ONE.0);
    /// An answer began past what came before it ([`Held::begins_past`]), and is not over.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const LET_GO: Marks = Marks(1 << 7);
    /// How many times in turn the history was asked for again for an answer that brought nothing new and said
    /// nothing of what is missing ([`Self::asks_barren`]): the count, in units of its lowest bit, and the
    /// most of them.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const BARREN: Marks = Marks(1 << 3);
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const BARREN_ANY: Marks = Marks(7 << 3);
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    const BARREN_MOST: Marks = Marks(6 << 3);
}

impl State {
    /// A machine that delivers to `on_sample` and reports holes to `miss_handlers`, with
    /// forward gaps reported and delivered past (the plain subscriber) and no history get in
    /// flight. [`Self::with_retransmission`] and [`Self::with_history`] configure the rest. `None`
    /// where the heap has no room for what the machine holds samples back in.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub fn new(
        on_sample: Box<dyn FnMut(Delivery<'_>) + Send>,
        miss_handlers: MissHandlers,
    ) -> Option<Self> {
        Self::delivering_to(OnSample::boxed_mut(on_sample), miss_handlers)
    }

    /// [`Self::new`] over a sample callback in either of its forms.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub fn delivering_to(on_sample: OnSample, miss_handlers: MissHandlers) -> Option<Self> {
        // Reached by its address alone until the block keeps it: a reference to the whole of it would
        // end the share's pointer into the span, and the hold-back's into the share.
        #[cfg(feature = "advanced-recovery")]
        // SAFETY: the block is an `OwnHold` once its share is written, as its span is any bytes; it
        // stays where it is as the state moves, and is the state's alone.
        let (own, held) = unsafe {
            let at = Block::into_raw(Block::<core::mem::MaybeUninit<OwnHold>>::try_zeroed()?)
                .cast::<OwnHold>();
            let own = at.as_ptr();
            let span = NonNull::new_unchecked(core::ptr::addr_of_mut!((*own).span));
            core::ptr::addr_of_mut!((*own).share).write(lent_table(PendingSpan::at(span)));
            let held = Held::over(&mut (*own).share);
            (Block::from_raw(at), held)
        };
        Some(Self {
            sources: Sources::new(),
            #[cfg(feature = "advanced-recovery")]
            held,
            #[cfg(feature = "advanced-recovery")]
            _own_hold: Some(own),
            #[cfg(feature = "advanced-recovery")]
            overflow: Overflow::EvictOldest,
            #[cfg(feature = "engine-host")]
            host: None,
            on_sample,
            miss_handlers,
            lost: 0,
            #[cfg(feature = "advanced-recovery")]
            retransmission: false,
            #[cfg(feature = "advanced-history")]
            every: Asking::NEW,
            #[cfg(feature = "link-history-gate")]
            links_asked: 0,
            #[cfg(feature = "advanced-recovery")]
            marks: Marks::NONE,
            #[cfg(feature = "advanced-history")]
            history: Marks::NONE,
            #[cfg(feature = "engine-host")]
            nodes_at_ask: 0,
            #[cfg(feature = "engine-host")]
            late_histories: Doublings::new(),
            #[cfg(feature = "engine-host")]
            links_at_first: 0,
            #[cfg(feature = "engine-host")]
            recoveries_owed: None,
            #[cfg(feature = "engine-host")]
            silence_ms: 0,
            #[cfg(feature = "engine-host")]
            patience_ms: 0,
            #[cfg(feature = "engine-host")]
            heard_by: 0,
            #[cfg(feature = "engine-host")]
            cut_by: 0,
            #[cfg(feature = "engine-host")]
            unheard: Marks::NONE,
            #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
            losses: Marks::NONE,
            #[cfg(feature = "advanced-history")]
            max_history_depth: usize::MAX,
            #[cfg(feature = "advanced-recovery")]
            on_job: None,
            #[cfg(feature = "advanced-recovery")]
            contract: AdvancedContract::default(),
        })
    }

    /// Buffer forward gaps and ask for a retransmission (the recovering subscriber), where the
    /// plain one reports a [`Miss`] and delivers past the hole.
    #[cfg(feature = "advanced-recovery")]
    pub fn with_retransmission(mut self, retransmission: bool) -> Self {
        self.retransmission = retransmission;
        self
    }

    /// Run the periodic gets as one job for each sequenced source, each job's start and stop handed
    /// to `on_job`, which answers whether it took it: a host with no engine's column runs a job of
    /// its own for each, and asks each period's gets of [`Self::periodic_next`].
    #[cfg(all(
        feature = "advanced-recovery",
        any(test, feature = "callback-outlet", not(feature = "engine-host"))
    ))]
    pub fn with_source_jobs(mut self, on_job: Box<dyn FnMut(JobOut) -> bool + Send>) -> Self {
        self.marks.set(Self::SOURCE_JOBS, true);
        self.on_job = Some(on_job);
        self
    }

    /// Follow `contract`'s rules where zenoh and zenoh-pico differ (zenoh's unless set).
    #[cfg(feature = "advanced-recovery")]
    pub fn with_contract(mut self, contract: AdvancedContract) -> Self {
        self.contract = contract;
        self
    }

    /// Start with `global_pending_queries` history gets in flight (the startup get is one), the
    /// pending buffer bounded at `max_history_depth` samples.
    #[cfg(feature = "advanced-history")]
    pub fn with_history(mut self, global_pending_queries: usize, max_history_depth: usize) -> Self {
        self.every.out = counted_out(global_pending_queries);
        self.max_history_depth = max_history_depth;
        self
    }

    /// The state [`Self::delivering_to`] makes, its retransmission and history set as
    /// [`Self::with_retransmission`] and [`Self::with_history`] set them, made in `place`, so a
    /// host that keeps it in a place of its own writes it there rather than moving it there.
    ///
    /// The sources hold samples back where `hold` says ([`HoldIn`]). With `source_jobs` the machine asks for a job of each
    /// sequenced source it meets ([`Self::stage_periodic`]); `contract` is
    /// [`Self::with_contract`]'s.
    ///
    /// The place is zeroed memory, so a field whose empty state is zero is left as it lies. A
    /// source's job is started and stopped through `host`.
    ///
    /// # Safety
    /// `place` is zero, and holds none. `hold`'s share and its bytes stand while the state does, and
    /// nothing but the state reaches them but a host reading a record the state keeps for it.
    #[cfg(feature = "engine-host")]
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn write_in(
        place: &mut core::mem::MaybeUninit<Self>,
        hold: HoldIn,
        host: HostOut,
        retransmission: bool,
        global_pending_queries: usize,
        max_history_depth: usize,
        source_jobs: bool,
        contract: AdvancedContract,
    ) -> &mut Self {
        let at = place.as_mut_ptr();
        // SAFETY: each field is written once through a pointer to it, inside the place, or left as
        // the zeroes its type is empty in.
        unsafe {
            left_empty(core::ptr::addr_of_mut!((*at).sources));
            core::ptr::addr_of_mut!((*at).held).write(hold.held);
            #[cfg(any(test, feature = "callback-outlet"))]
            core::ptr::addr_of_mut!((*at)._own_hold).write(None);
            core::ptr::addr_of_mut!((*at).overflow).write(hold.overflow);
            core::ptr::addr_of_mut!((*at).host).write(Some(host));
            #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
            core::ptr::addr_of_mut!((*at).on_sample).write(OnSample::none());
            #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
            core::ptr::addr_of_mut!((*at).miss_handlers).write(MissHandlers::default());
            left_empty(core::ptr::addr_of_mut!((*at).lost));
            core::ptr::addr_of_mut!((*at).retransmission).write(retransmission);
            let mut every = Asking::NEW;
            every.out = counted_out(global_pending_queries);
            core::ptr::addr_of_mut!((*at).every).write(every);
            #[cfg(feature = "link-history-gate")]
            left_empty(core::ptr::addr_of_mut!((*at).links_asked));
            let jobs = if source_jobs {
                Self::SOURCE_JOBS
            } else {
                Marks::NONE
            };
            core::ptr::addr_of_mut!((*at).marks).write(jobs);
            core::ptr::addr_of_mut!((*at).history).write(Marks::NONE);
            left_empty(core::ptr::addr_of_mut!((*at).nodes_at_ask));
            core::ptr::addr_of_mut!((*at).late_histories).write(Doublings::new());
            left_empty(core::ptr::addr_of_mut!((*at).links_at_first));
            core::ptr::addr_of_mut!((*at).recoveries_owed).write(None);
            core::ptr::addr_of_mut!((*at).silence_ms).write(0);
            core::ptr::addr_of_mut!((*at).patience_ms).write(0);
            core::ptr::addr_of_mut!((*at).heard_by).write(0);
            core::ptr::addr_of_mut!((*at).cut_by).write(0);
            core::ptr::addr_of_mut!((*at).unheard).write(Marks::NONE);
            core::ptr::addr_of_mut!((*at).losses).write(Marks::NONE);
            core::ptr::addr_of_mut!((*at).max_history_depth).write(max_history_depth);
            #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
            core::ptr::addr_of_mut!((*at).on_job).write(None);
            core::ptr::addr_of_mut!((*at).contract).write(contract);
        }
        // Every field is named here, so a field added to the state and neither written nor left
        // empty above fails to compile.
        let _every_field_written = |state: &Self| {
            let Self {
                sources: _,
                held: _,
                #[cfg(any(test, feature = "callback-outlet"))]
                    _own_hold: _,
                overflow: _,
                host: _,
                #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
                    on_sample: _,
                #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
                    miss_handlers: _,
                lost: _,
                retransmission: _,
                every: _,
                #[cfg(feature = "link-history-gate")]
                    links_asked: _,
                marks: _,
                history: _,
                nodes_at_ask: _,
                late_histories: _,
                links_at_first: _,
                recoveries_owed: _,
                silence_ms: _,
                patience_ms: _,
                heard_by: _,
                cut_by: _,
                unheard: _,
                losses: _,
                max_history_depth: _,
                #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
                    on_job: _,
                contract: _,
            } = state;
        };
        // SAFETY: every field was written above.
        unsafe { place.assume_init_mut() }
    }

    /// Whether `address` lies in the share the sources hold samples back in: the span the state
    /// made or its host lent, or its session's table, apart from the state's own place.
    #[cfg(feature = "advanced-recovery")]
    pub fn holds_at(&self, address: usize) -> bool {
        self.held.is_some_and(|held| held.holds(address))
    }

    /// The listener registry, for declaring and retracting a listener.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub fn miss_handlers(&mut self) -> &mut MissHandlers {
        &mut self.miss_handlers
    }

    /// The samples this subscriber lost that no miss listener was told of as they were: a sample of
    /// no source (timestamped or plain) it had no room to hold back, and, where an engine's host
    /// walks it, those of a hole no listener was told of yet ([`Self::keep_untold`]). A host that
    /// takes the count (`Self::take_unattributed_losses`) keeps what it took itself.
    pub fn unattributed_losses(&self) -> u64 {
        self.lost
    }

    /// Keep `miss`, which no listener stood to be told of, for the next one declared
    /// ([`Self::next_untold`]), counted lost until then.
    #[cfg(feature = "engine-host")]
    pub(super) fn keep_untold(&mut self, miss: Miss) {
        self.lost = self.lost.saturating_add(u64::from(miss.nb));
        let source = SourceKey::Sequenced(miss.source);
        if let Some((_, state)) = self.sources.get_mut(&source) {
            state.untold = state.untold.saturating_add(miss.nb);
        }
    }

    /// What the next source, from the slot `from` on, lost while no miss listener stood, as one hole
    /// however many there were: its caller tells it, and counts it lost no more.
    #[cfg(feature = "engine-host")]
    pub(super) fn next_untold(&mut self, from: &mut usize) -> Option<Miss> {
        loop {
            let (_, source, state) = self.sources.next_held(from)?;
            if let (SourceKey::Sequenced(source), true) = (source, state.untold != 0) {
                return Some(Miss {
                    source: *source,
                    nb: core::mem::take(&mut state.untold),
                });
            }
        }
    }

    /// [`Self::unattributed_losses`], taken: counted from zero again.
    #[cfg(feature = "engine-host")]
    pub(crate) fn take_unattributed_losses(&mut self) -> u64 {
        core::mem::take(&mut self.lost)
    }

    /// No fewer records than the span a subscriber holds samples back in when its host lends none
    /// holds at once.
    #[cfg(all(test, feature = "engine-host"))]
    pub(crate) fn inline_span_records() -> usize {
        INLINE_SPAN_BYTES / wz_heap::tlsf::LEAST_BLOCK
    }

    /// The next record `drain` hands on, taken out of its source's tree and counted delivered,
    /// with the hole before it: `None` once the drain is done. Each call finds the source again by
    /// its tag, so a call the program made between two of them, which walked the state, is read
    /// as it left it.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn next_out(&mut self, drain: &mut Drain) -> Option<Out> {
        let mut held = self.held?;
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        let untold = self.unheard.has(Self::NUMBERED);
        match &mut drain.at {
            DrainAt::One(tag) => {
                let (source, state) = self.sources.tagged_mut(*tag)?;
                let out = next_of(&mut held, source, state, &mut drain.how);
                #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
                if let Some(source) = out
                    .as_ref()
                    .and_then(|out| out.came_live(untold, source, &held))
                {
                    self.numbers_tell(&source);
                    return out;
                }
                #[cfg(feature = "advanced-history")]
                if out.is_none() && !drain.how.passes() {
                    let (lost, rests) = state.drained(source, &mut held);
                    self.lost = self.lost.saturating_add(lost);
                    self.history.0 |= u8::from(rests) * Self::RESTS.0;
                }
                out
            }
            #[cfg(feature = "advanced-history")]
            DrainAt::Every {
                timestamped,
                slot,
                #[cfg(feature = "engine-host")]
                marked,
            } => loop {
                let Some((tag, source, state)) = self.sources.next_held(slot) else {
                    if *timestamped {
                        return None;
                    }
                    *timestamped = true;
                    *slot = 0;
                    continue;
                };
                let kind_now = matches!(source, SourceKey::Timestamped(_)) == *timestamped;
                #[cfg(feature = "engine-host")]
                let goes = !*marked || state.marks.has(SourceState::GOES_ON);
                #[cfg(not(feature = "engine-host"))]
                let goes = true;
                #[cfg(feature = "engine-host")]
                let goes = goes && !state.beside(source.order());
                if kind_now && goes && state.asking.out == 0 {
                    if let Some(out) = next_of(&mut held, source, state, &mut drain.how) {
                        // The next step goes on with this source.
                        *slot = tag.slot();
                        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
                        if let Some(source) = out.came_live(untold, source, &held) {
                            self.numbers_tell(&source);
                        }
                        return Some(out);
                    }
                    let (lost, rests) = state.drained(source, &mut held);
                    self.lost = self.lost.saturating_add(lost);
                    self.history.0 |= u8::from(rests) * Self::RESTS.0;
                    #[cfg(feature = "engine-host")]
                    {
                        state.marks.set(SourceState::GOES_ON, false);
                    }
                }
            },
        }
    }

    /// The hole to tell for the sample `run`'s step was handed, and whether the sample goes on after:
    /// read once the records before it went on, so a sample the hold-back had no room for is admitted
    /// past them.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn lent_goes(&mut self, run: &Run) -> (Option<Miss>, bool) {
        let miss = match run.lent {
            Handed::No | Handed::Again => None,
            #[cfg(feature = "engine-host")]
            Handed::First => None,
            Handed::Now(miss) => Some(miss),
            #[cfg(feature = "advanced-history")]
            Handed::Lost(miss) => return (Some(miss), false),
            Handed::IfGoes(tag, key) => {
                (self.sources.tagged_mut(tag)).and_then(|(source, state)| goes(source, state, key))
            }
        };
        (miss.flatten(), miss.is_some())
    }

    /// The sample-driven recovery of the sequenced source `tag` names, read once a live sample of
    /// it was handed on with what followed it: a get for `_sn=last_delivered+1..` when the source
    /// still holds samples back and no get of it is in flight, as both upstreams' subscriber
    /// callbacks ask after the sample (zenoh advanced_subscriber.rs: 704-712, and
    /// `vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    /// `if (state != NULL && states->_retransmission && state->_pending_queries == 0 &&`).
    ///
    /// And of a source a full hold-back let go of a sample of while it waited ([`SourceState::LET_GO`]),
    /// read once a get of it ended, whether the subscriber recovers holes or not: its history or what
    /// followed was not lost on the way, and its cache has it still. Asked again as each get ends that
    /// more was let go of in, so what the cache no longer has alone is told as missed.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn recovery_after(&mut self, tag: SourceTag) -> Option<RecoveryRequest> {
        let recovers = self.retransmission;
        let (SourceKey::Sequenced(source), state) = self.sources.tagged_mut(tag)? else {
            return None;
        };
        if state.asking.out != 0 {
            return None;
        }
        let let_go = state.went.take(SourceState::LET_GO);
        // Nothing of it went on, and its own get is over while every publisher's history is asked still,
        // which asks again by itself and ever more seldom: one more of its own at each live sample would
        // have a cache that goes on with the newest question alone begin again each time.
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        let asked = !state.delivers()
            && state.marks.has(SourceState::ASKED_FIRST)
            && !state.went.has(SourceState::WAITED)
            && self.every.out != 0
            && self.every.owes() == Owes::ANSWER;
        #[cfg(not(all(feature = "engine-host", feature = "advanced-history")))]
        let asked = false;
        let asks = if state.held.len() != 0 {
            recovers && !asked || let_go
        } else {
            // Asked in vain from here before, it is told by the number of the next that comes.
            let next = state.last_sn().map(|last| last.wrapping_add(1));
            let_go && next != Some(state.asked_from)
        };
        if !asks {
            return None;
        }
        state.asking.out += 1;
        state.went.set(SourceState::FILLS, let_go);
        let from_sn = state.asks(true);
        if let_go {
            // The live samples that come before the answer begins wait for it as those that come after.
            state.marks.set(SourceState::ANSWERS, from_sn.is_some());
        }
        Some(RecoveryRequest {
            source: *source,
            tag,
            from_sn,
            to_sn: None,
        })
    }

    /// The recovery of the next source, from the slot `from` on, whose hole no get asked for, read
    /// once the history's end handed on what it lets go (`How::Asked`), as
    /// `Self::recovery_after` reads one source's: `None` past the last, while a history get is
    /// still out. Where the subscriber recovers no hole, those a full hold-back left alone.
    #[cfg(feature = "advanced-history")]
    pub fn next_hole(&mut self, from: &mut usize) -> Option<RecoveryRequest> {
        if self.every.out != 0 {
            return None;
        }
        loop {
            let (tag, ..) = self.sources.next_held(from)?;
            let request = self.recovery_after(tag);
            if request.is_some() {
                return request;
            }
        }
    }

    /// The next timestamped source a full hold-back let go of samples of while it waited, whose wait is
    /// over and which handed on all that came before the first of them ([`SourceState::drained`]): with
    /// its name where its history is to be asked for again, by a host that `asks`, and none where what
    /// did not come back is lost ([`SourceState::asks_again`]). Counted as one more get of it out,
    /// which its caller gives back ([`Self::recovery_ended`]). `None` past the last.
    ///
    /// From there on ([`Self::asks_since`]), a time the samples themselves bear, as no range counted back
    /// from now would do: that is read by the clock of the cache's node, which this one's may not agree
    /// with. A cache that reads no such time answers with all it has, and what went on goes on no more.
    #[cfg(feature = "advanced-history")]
    pub(super) fn next_rest(&mut self, asks: bool) -> Option<(SourceTag, Option<SourceKey>)> {
        if !self.history.has(Self::RESTS) {
            return None;
        }
        let history_pending = self.every.out != 0;
        #[cfg(feature = "engine-host")]
        let out = self.rows_out();
        let (mut slot, mut waits) = (0, false);
        while let Some((tag, source, state)) = self.sources.next_held(&mut slot) {
            #[cfg(feature = "engine-host")]
            let late = matches!(source, SourceKey::Timestamped(_))
                && state.asking.said.has(SourceState::LATE);
            #[cfg(feature = "engine-host")]
            if late && state.let_go_from().is_none() {
                if let (false, 0, Some(held)) = (history_pending, out, self.held.as_mut()) {
                    state.keeps_late(held);
                } else {
                    waits = true;
                }
            }
            #[cfg(feature = "engine-host")]
            if matches!(source, SourceKey::Timestamped(_)) && state.over_at != 0 {
                if state.over_at & out == 0 {
                    state.over_at = 0;
                    state.asking.out += 1;
                    return Some((tag, None));
                }
                waits = true;
            }
            if state.behind(source.order(), history_pending) {
                waits = true;
                continue;
            }
            let from = match source {
                SourceKey::Timestamped(_) if state.asking.out == 0 => state.let_go_from(),
                _ => None,
            };
            let mut held = self.held;
            let first = (held.as_ref()).and_then(|held| held.first(&state.held, source.order()));
            // A drain that is on its way to the first of them comes here at its end.
            let Some(from) = from.filter(|&from| first.is_none_or(|(key, _)| key >= from)) else {
                continue;
            };
            state.asking.out = 1;
            let again = state.asks_again(from, held.as_mut()) && asks;
            return Some((tag, again.then(|| source.clone())));
        }
        self.history.set(Self::RESTS, waits);
        None
    }

    /// The rows of the sources ordered by time a get of which is out, a bit for each ([`row_bit`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn rows_out(&mut self) -> u32 {
        let (mut slot, mut out) = (0, 0);
        while let Some((tag, source, state)) = self.sources.next_held(&mut slot) {
            if matches!(source, SourceKey::Timestamped(_)) && state.asking.out != 0 {
                out |= row_bit(tag.slot());
            }
        }
        out
    }

    /// The live `sample` of `source` came over the link of a node whose own history is out: the source
    /// waits beside it, as that may bring older samples the same session stamped, until it is over
    /// ([`Self::next_rest`]). And whether none of that node's history was asked since its link came up, over
    /// which its token may still come ([`is_unasked`]). `None` for a sample that node stamped, and for one
    /// of no such link.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    #[inline(never)]
    pub(super) fn waits_beside(
        &mut self,
        source: &SourceKey,
        sample: &Delivery<'_>,
    ) -> Option<(u32, bool)> {
        let node = node_beside(source, sample)?;
        // A history of every publisher that is out holds back no source that was heard already.
        let every = match self.every.out {
            0 => self.nodes_at_ask,
            _ => 0,
        };
        let Some((slot, state)) = self.sources.get_mut(&node) else {
            return Some((0, is_unasked(sample, [0, every])));
        };
        if state.asking.out == 0 {
            return Some((0, is_unasked(sample, [state.asked_at_nodes, every])));
        }
        self.history.set(Self::RESTS, true);
        Some((row_bit(slot), false))
    }

    /// Admit `sample` ([`Self::admit`]) and hand on what its step says, with the state borrowed.
    #[cfg(all(
        feature = "advanced-recovery",
        any(test, feature = "callback-outlet", not(feature = "engine-host"))
    ))]
    fn step_here(
        &mut self,
        sample: Delivery<'_>,
        came: Came,
        now_ms: u64,
    ) -> Option<RecoveryRequest> {
        loop {
            let mut run = self.admit(sample, came, now_ms);
            if !run.begins_again() {
                return self.run_here(run, Some(sample));
            }
            if let Some(mut drain) = run.first() {
                self.drain_here(&mut drain);
            }
        }
    }

    /// Hand on what `run` says with the state borrowed: the sample callback and the miss listeners
    /// are called with it, as upstream calls them under its lock, so a callback that reaches this
    /// state again is refused by the host's lock. What a host with no engine's column does with a
    /// step; the sample-driven recovery it asks for, if any.
    #[cfg(all(
        feature = "advanced-recovery",
        any(test, feature = "callback-outlet", not(feature = "engine-host"))
    ))]
    fn run_here(&mut self, mut run: Run, lent: Option<Delivery<'_>>) -> Option<RecoveryRequest> {
        if let Some(mut drain) = run.first() {
            self.drain_here(&mut drain);
        }
        if let Some(sample) = lent {
            let (miss, goes) = self.lent_goes(&run);
            if let Some(miss) = miss {
                self.miss_handlers.fire(miss);
            }
            if goes {
                self.on_sample.call(sample);
            }
        }
        if let Some(mut drain) = run.then() {
            self.drain_here(&mut drain);
        }
        // What went for the room is asked for by an engine's host alone.
        #[cfg(feature = "advanced-history")]
        while let Some((tag, _)) = self.next_rest(false) {
            if let Some(mut drain) = self.recovery_ended(tag).then() {
                self.drain_here(&mut drain);
            }
        }
        run.ask_after().and_then(|tag| self.recovery_after(tag))
    }

    /// Hand on every record `drain` takes out, each read where it lies and let go of after.
    #[cfg(all(
        feature = "advanced-recovery",
        any(test, feature = "callback-outlet", not(feature = "engine-host"))
    ))]
    fn drain_here(&mut self, drain: &mut Drain) {
        while let Some(Out { miss, kept }) = self.next_out(drain) {
            if let Some(miss) = miss {
                self.miss_handlers.fire(miss);
            }
            let Some(mut held) = self.held else {
                return;
            };
            self.on_sample.call(Delivery(&held.read(&kept)));
            held.let_go(kept);
        }
    }

    /// The table of the sources, and what a step reaches beside them.
    // Out of line: each step of a source's samples inlined the hold-back's place and the outlet.
    #[cfg(feature = "advanced-recovery")]
    #[inline(never)]
    fn parts(&mut self) -> (&mut Sources<SourceKey, SourceState>, Outlet<'_>) {
        // Under zenoh-pico's contract a source's job waits for the history get's end.
        #[cfg(feature = "advanced-history")]
        let jobs_now = self.contract.linked() == AdvancedContract::Zenoh || self.every.out == 0;
        #[cfg(not(feature = "advanced-history"))]
        let jobs_now = true;
        (
            &mut self.sources,
            Outlet {
                _of: core::marker::PhantomData,
                held: self.held,
                overflow: self.overflow,
                #[cfg(feature = "engine-host")]
                host: self.host,
                source_jobs: self.marks.has(Self::SOURCE_JOBS) && jobs_now,
                #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
                on_job: &mut self.on_job,
            },
        )
    }
}

/// R2554 — THE SHAPE FORK, and there is exactly one of it: the source a sample is ordered under
/// and its key in that source's order, read once for every ingest path of every build, where the
/// arms of upstream's one `handle_sample` would otherwise be forked again at each path:
///
/// * WITH `source_info` — the SEQUENCED arm, keyed by the publisher's `(zid, eid)` and ordered
///   by the sample's number.
/// * WITH a timestamp — the TIMESTAMPED arm
///   (`zenoh-ext/src/advanced_subscriber.rs` @ `} else if let Some(timestamp) = sample.timestamp() {`),
///   keyed by the timestamp's id and ordered by its time.
/// * WITH neither — nothing to order by and nothing to de-duplicate against: `None`, and the
///   sample goes on as it came. It stays LAST: it is the fallback, not the rule.
pub(super) fn ordered_by(sample: &Delivery<'_>) -> Option<(SourceKey, u64)> {
    if let Some(info) = sample.source_info() {
        let time = sample.0.timestamp.map_or(0, |(time, _)| time);
        let key = numbered_key(info.sn(), time);
        return Some((SourceKey::Sequenced(info.source_id()), key));
    }
    sample
        .timestamp_hint()
        .map(|ts| (SourceKey::Timestamped(ts.zid), ts.time))
}

/// The source that is the node at the far end of the link `sample` came over, where the samples of
/// `source` are ordered by the time another session stamped.
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
pub(super) fn node_beside(source: &SourceKey, sample: &Delivery<'_>) -> Option<SourceKey> {
    let SourceKey::Timestamped(stamper) = source else {
        return None;
    };
    let peer = (sample.0.stated_sender())
        .filter(|peer| !wz_session_core::peer_target::names_node(stamper.as_slice(), peer))?;
    TimestampZid::new(peer.as_slice()).map(SourceKey::Timestamped)
}

/// Whether the live `sample` came over a link whose node may still declare what it held as the link came up,
/// and that came up after each of `asked`, the nodes the engine had come to reach as a get was asked that
/// the node would have answered: what it keeps was asked for by none.
#[cfg(all(feature = "engine-host", feature = "advanced-history"))]
fn is_unasked(sample: &Delivery<'_>, asked: [u32; 2]) -> bool {
    let link = sample.0.stated_untold_link();
    link != 0
        && asked
            .into_iter()
            .all(|asked| wz_capi_port::came_after(link, asked))
}

/// Whether the sample of `source` at `key`, its place in the source's order, goes on now past the
/// last delivered of `state`, which then moves to it: `None` when it does not, and the hole before it, if
/// any, when it does. A sequenced source's goes when it is the first, the next, or one past a hole
/// (zenoh advanced_subscriber.rs:521-535); a timestamped source's when it is strictly newer. A
/// duplicate or a late one does not.
fn goes(source: &SourceKey, state: &mut SourceState, key: u64) -> Option<Option<Miss>> {
    let last_delivered = state.last_delivered();
    let mut miss = None;
    match source {
        SourceKey::Sequenced(id) => {
            let sn = sn_of(key);
            match last_delivered.map(sn_of) {
                None => {}
                Some(last) if sn == last.wrapping_add(1) => {}
                Some(last) if sn_follows(last, sn) => {
                    miss = Some(Miss {
                        source: *id,
                        nb: sn_gap(last, sn),
                    });
                }
                Some(_) => return None,
            }
        }
        SourceKey::Timestamped(_) => {
            if last_delivered.is_some_and(|last| key <= last) {
                return None;
            }
            #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
            if last_delivered.is_none() {
                state.hears_first(key);
            }
            state.last = key;
            state.went.set(SourceState::DELIVERS, true);
            return Some(None);
        }
    }
    state.deliver(key);
    Some(miss)
}

#[cfg(not(feature = "advanced-recovery"))]
impl State {
    /// The zenoh `handle_sample` state machine (retransmission-off subset): each source's samples
    /// go on as `goes` admits them, a forward gap told as a [`Miss`] and passed, where the
    /// recovery build holds them back and asks.
    pub fn handle(&mut self, view: &SampleRef<'_>, now_ms: u64) {
        let sample = Delivery(view);
        let miss = match ordered_by(&sample) {
            Some((source, key)) => {
                let mut heap = sources::heap_room;
                let room = Room::new(&mut heap);
                match self
                    .sources
                    .entry(&source, || SourceState::new(now_ms), room)
                {
                    Some((_, state)) => {
                        if matches!(source, SourceKey::Sequenced(_)) {
                            match state.life_of(key, true) {
                                Life::Same => {}
                                Life::Before => return,
                                Life::Over => state.begin_again(key),
                            }
                        }
                        match goes(&source, state, key) {
                            Some(miss) => miss,
                            None => return,
                        }
                    }
                    // A source with no row left for it goes on as it came, ordered by nothing.
                    None => {
                        tell_unordered(&mut self.sources);
                        None
                    }
                }
            }
            None => None,
        };
        if let Some(miss) = miss {
            self.miss_handlers.fire(miss);
        }
        self.on_sample.call(sample);
    }
}

#[cfg(feature = "advanced-recovery")]
impl State {
    /// Ingest a LIVE sample (the subscriber callback path). Returns a
    /// [`RecoveryRequest`] when a forward gap on a retransmission-enabled
    /// source needs a `_sn`-range recovery GET; the caller issues it OUTSIDE
    /// the state lock. `now_ms` is the host's clock reading.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub fn handle_live(&mut self, view: &SampleRef<'_>, now_ms: u64) -> Option<RecoveryRequest> {
        self.step_here(Delivery(view), Came::Live, now_ms)
    }

    /// R2554 — THE ONE INGEST ENTRY of a recovery-enabled build, and upstream's
    /// own shape: `zenoh-ext/src/advanced_subscriber.rs` @ `fn handle_sample(states: &mut State, sample: Sample) -> bool {`
    /// is one function that every one of its nine call sites passes an owned
    /// sample to — the live subscription and eight GET callbacks alike.
    ///
    /// `live` is the ONLY thing those callers differ by, and it means exactly
    /// one thing: whether a forward gap may trigger a NEW recovery GET. A
    /// recovered sample must not, because the GET that produced it is the one
    /// already in flight.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub fn ingest(&mut self, sample: Sample, live: bool, now_ms: u64) -> Option<RecoveryRequest> {
        let record = sample.record();
        let came = if live { Came::Live } else { Came::Answer(0) };
        self.step_here(Delivery(&record), came, now_ms)
    }

    /// Ingest a RECOVERED sample read where its reply lies (a recovery or history get's reply),
    /// as [`Self::ingest`] does an owned one: `live = false`, as the get that produced it is the
    /// one in flight. A sample handed on at once is not copied.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub fn handle_recovered(
        &mut self,
        view: &SampleRef<'_>,
        now_ms: u64,
    ) -> Option<RecoveryRequest> {
        self.step_here(Delivery(view), Came::Answer(0), now_ms)
    }

    /// [`Self::ingest`] of an answer that names `by`, a node and an entity of it, its maker.
    #[cfg(all(test, feature = "engine-host"))]
    fn ingest_answer(&mut self, sample: Sample, by: (&[u8], u32), now_ms: u64) {
        let came = Came::Answer(super::held::answerer_of_notes(by));
        let _ = self.step_here(Delivery(&sample.record()), came, now_ms);
    }

    /// [`Self::ingest`] of a sample lent, held or walked: THE ONE ADMISSION of a sample of either
    /// kind of source (zenoh `handle_sample`, advanced_subscriber.rs:497-540 and its timestamped
    /// arm), over the order its source's key names ([`ordered_by`]). What the sample lets go on is handed by its host once it let go of the
    /// state ([`Run`]).
    pub(crate) fn admit(&mut self, sample: Delivery<'_>, came: Came, now_ms: u64) -> Run {
        let live = !matches!(came, Came::Answer(_));
        #[cfg(feature = "advanced-history")]
        let answerer = match came {
            Came::Answer(answerer) => answerer,
            _ => 0,
        };
        let retransmission = self.retransmission;
        #[cfg(feature = "advanced-history")]
        let held_for_history = self.every.out != 0;
        #[cfg(feature = "link-history-gate")]
        let held_for_history = held_for_history
            && !(matches!(came, Came::Beside) && self.every.out <= self.links_asked);
        // Over a new link, or one that is not known, while a link's history is out.
        #[cfg(feature = "link-history-gate")]
        let over_new_link = matches!(came, Came::Live) && self.links_asked != 0;
        #[cfg(not(feature = "link-history-gate"))]
        let over_new_link = false;
        #[cfg(not(feature = "advanced-history"))]
        let held_for_history = false;
        #[cfg(feature = "engine-host")]
        let stops_at_first = live && self.marks.has(Self::STOPS_AT_FIRST);
        #[cfg(feature = "advanced-history")]
        let max_history_depth = self.max_history_depth;
        // With no history config there is no bound, which is upstream's answer (below).
        #[cfg(not(feature = "advanced-history"))]
        let max_history_depth = usize::MAX;
        #[cfg(feature = "engine-host")]
        let silence_ms = self.silence_ms;
        #[cfg(feature = "engine-host")]
        if live && self.unheard.has(Self::NUMBERED) {
            self.note_following(&sample);
        }
        #[cfg(feature = "engine-host")]
        let waits_until = now_ms.saturating_add(u64::from(self.patience_ms));
        // Only a second get brings again what went on for the room.
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        let repeats = self.unheard.has(Self::REPEATS) || !self.unheard.has(Self::ASKED);
        #[cfg(all(not(feature = "engine-host"), feature = "advanced-history"))]
        let repeats = true;
        // An answer that brings nothing new, as each asked again after a silence does from its start, is
        // heard for as long as it speaks and has nothing wait a get's time anew
        // ([`Self::brought_new`]).
        #[cfg(feature = "engine-host")]
        let patience_ms = self.patience_ms;
        #[cfg(feature = "engine-host")]
        let speaks_until =
            |of: Attempt, waited: bool| of.speaks_until(now_ms, (silence_ms, patience_ms), waited);
        let ordered = ordered_by(&sample);
        #[cfg(feature = "engine-host")]
        if !live && self.every.owes() == Owes::ANSWER {
            if self.patience_ms != 0 {
                let waited = (ordered.as_ref()).is_some_and(|(source, key)| {
                    (self.sources.get_mut(source))
                        .is_some_and(|(_, state)| state.waited_past(source, *key))
                });
                let until = speaks_until(self.every.attempt, waited);
                self.every.over = no_sooner(until, self.every.over);
            }
            self.every.speak(now_ms, silence_ms);
        }
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        let own = self.losses.has(Self::OWN);
        #[cfg(all(not(feature = "engine-host"), feature = "advanced-history"))]
        let own = false;
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        let after_loss = match &ordered {
            // Its get is asked for that source's samples alone.
            _ if live || own => (!live && self.losses.take(Self::OWN_LOSS), false),
            Some((source, _))
                if self.losses.has(Self::LOSS_OR_LOST)
                    || self.history.has(Self::LOSS_OR_LOST_OF_ONE) =>
            {
                self.follows_loss(source)
            }
            _ => (false, false),
        };
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        let (let_go, beside) = match &ordered {
            Some((source, _)) if live => (false, self.waits_beside(source, &sample)),
            Some((source, key)) => (self.begins_past(source, *key, own), None),
            None => (false, None),
        };
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        let nodes_at_ask = self.nodes_at_ask;
        #[cfg(feature = "engine-host")]
        let patient = patience_ms != 0;
        let (sources, mut out) = self.parts();
        // The one word of what the step hands on, whichever way it ends.
        let mut run = Run::NONE;
        let Some((source, key)) = ordered else {
            run.lent = Handed::Now(None);
            return run;
        };
        let Some(Met {
            tag,
            made,
            value: state,
        }) = out.meet(sources, &source, now_ms)
        else {
            // A source with no row left for it goes on as it came, ordered by nothing.
            tell_unordered(sources);
            run.lent = Handed::Now(None);
            return run;
        };
        // R2621 — delivery is activity.
        #[cfg(feature = "advanced-retention")]
        state.retention.touch(now_ms);
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        if let Some((beside, _)) = beside {
            if beside & !state.over_at != 0 {
                state.waits_beside(beside);
            }
        }
        // Before what the sample says of its source's life is read: what asks for its history tells the
        // source that its publisher may have begun another.
        #[cfg(feature = "engine-host")]
        if stops_at_first && state.asking.out == 0 {
            let numbered = matches!(source, SourceKey::Sequenced(_));
            let new = if numbered {
                state.last_sn().is_none()
            } else {
                made
            };
            // Where the sample says the node its link reaches, that link says whether word of it may come
            // behind.
            let linked = sample.0.stated_link_peer().is_some();
            let first = new && !held_for_history && (!linked || sample.0.stated_untold_link() != 0);
            // A node that orders by time is one source however often it came: it is asked once of each of
            // its links, and its token need not have been told gone.
            #[cfg(feature = "advanced-history")]
            let first = first
                || match beside {
                    Some((_, unasked)) => unasked,
                    None => {
                        (new || !numbered)
                            && is_unasked(&sample, [state.asked_at_nodes, nodes_at_ask])
                    }
                }
                || (numbered || !linked || beside.is_some())
                    && state.asking.said.has(SourceState::GONE);
            if first {
                if made && numbered {
                    out.start_job(state, tag);
                }
                run.lent = Handed::First;
                return run;
            }
        }
        // What another source waits for is asked of its own marks.
        let history_pending = held_for_history;
        let held_for_history = state.behind(source.order(), history_pending);
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        let is_first = !state.marks.has(SourceState::ANSWERS);
        if !live && (held_for_history || state.asking.out != 0) {
            state.marks.set(SourceState::ANSWERS, true);
            #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
            state.waits_for_every_no_more();
        }
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        let speaks = if own {
            SourceState::OWN_SPEAKS
        } else {
            SourceState::SPEAKS
        };
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        if !live {
            let (after, stays) = after_loss;
            let after = after || let_go;
            state.links.set(SourceState::AFTER_LOSS, after);
            if !own {
                state.links.set(SourceState::LOST, stays);
            }
            // What the answer brings from here on follows none it brought before.
            if after || !state.links.has(speaks) {
                let noted = state
                    .noted()
                    .filter(|_| matches!(source, SourceKey::Timestamped(_)));
                if let (Some(noted), Some(held)) = (noted, out.held.as_mut()) {
                    held.breaks(noted, own);
                }
            }
            // Whatever life it is of, the next is not the first its answer lost nothing before.
            if after {
                state.links.set(speaks, true);
            }
        }
        #[cfg(feature = "engine-host")]
        if !live && patient && state.asking.out != 0 {
            let over = if silence_ms == 0 {
                waits_until as u32
            } else {
                let until = speaks_until(state.asking.attempt, state.waited_past(&source, key));
                no_sooner(until, state.asking.over)
            };
            #[cfg(feature = "advanced-history")]
            if matches!(source, SourceKey::Sequenced(_)) && over != state.asking.over {
                state.asking.said.set(SourceState::PUT_OFF, true);
            }
            state.asking.over = over;
        }
        #[cfg(feature = "engine-host")]
        if !live && state.asking.owes() == Owes::ANSWER {
            state.asking.speak(now_ms, silence_ms);
        }
        // What the source is to hand on next is in that history, whatever is live before it.
        #[cfg(feature = "link-history-gate")]
        if over_new_link && matches!(source, SourceKey::Sequenced(_)) && state.delivers() {
            state.marks.set(SourceState::ANSWERS, true);
        }
        if matches!(source, SourceKey::Sequenced(_)) {
            #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
            if !live {
                state.went.set(SourceState::SILENT, false);
            }
            match state.life_of(key, live) {
                Life::Same => {}
                Life::Before => return run,
                // The answer begins the life that what is held back, put after it, is of.
                Life::Over
                    if !live
                        && (out.held.as_ref())
                            .and_then(|held| held.first(&state.held, Order::Sn))
                            .and_then(|(first, _)| stamp_of(key).zip(stamp_of(first)))
                            .is_some_and(|(answer, first)| stamped_after(answer, first, 1)) =>
                {
                    state.begin_again(key);
                }
                // What the source holds back is of the life that is over, and goes on before the
                // one that begins.
                Life::Over if state.held.len() != 0 => {
                    run.first = Some(Drain::one(tag, How::All));
                    run.lent = Handed::Again;
                    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
                    if !live {
                        self.comes_again(tag);
                    }
                    return run;
                }
                Life::Over => state.begin_again(key),
            }
            #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
            {
                if sn_of(key) == 0 {
                    state.links.set(SourceState::TELLS, true);
                }
                if live {
                    state.asking.said.set(SourceState::TOLD_LIVE, true);
                }
            }
            // A number past the last once the source's history is in: it came anew by a link.
            #[cfg(feature = "advanced-history")]
            if live
                && !over_new_link
                && state.asking.out == 0
                && state
                    .last_sn()
                    .is_some_and(|last| sn_follows(last, sn_of(key)))
            {
                state.marks.set(SourceState::RENEWED, false);
            }
        }
        // The first of an answer is the oldest its cache has: known once it is of no life before, and
        // goes on or waits.
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        if !live && !state.links.has(speaks) {
            let numbered = matches!(source, SourceKey::Sequenced(_));
            if !numbered && (is_first || state.links.has(SourceState::ALONE)) {
                run.reads = Reads::Caches(tag);
            }
            state.links.set(SourceState::TELLS, numbered);
            state.links.set(speaks, true);
        }

        // How many held samples spill, where the sample is held back.
        //
        // A sequenced source: R311y86 — while the startup history GET is in flight, a first
        // sample (live or recovered) is HELD so the whole history delivers in order on completion
        // (zenoh advanced_subscriber.rs:504-516), spilling at the history's depth, and so while a
        // get of its own is, whose answers the history's end may fall between: one handed on then as
        // the first drops the older ones held before it with no miss told, as both upstreams do,
        // which read the history's gets alone; past a forward
        // gap with retransmission no bound but the span's, as both upstreams hold a gap until its
        // get ends, the history's depth bounding only the history arm and the timestamped one
        // (`zenoh-ext/src/advanced_subscriber.rs` @ `if states.retransmission {`, and
        // `vendor/zenoh-pico/src/api/advanced_subscriber.c` @ `if (states->_retransmission) {`);
        // the recovery GET (below) back-fills the hole. One with no retransmission that holds
        // samples still, its first spilled while its history is out, holds what follows them
        // too: a later one handed on before them leaves them behind it.
        //
        // A timestamped source: STRICTLY newer, so a retransmission at an equal instant and a
        // late arrival at an older one are both dropped before anything else; held while a
        // history get is out, of all sources or of this one
        // (`zenoh-ext/src/advanced_subscriber.rs` @ `if (states.global_pending_queries == 0 && state.pending_queries == 0)`),
        // and not spilled at the history's depth, as both upstreams do: that is each publisher's bound
        // and the row is every one's of its node, so what one handed on by it would leave the older
        // samples of another behind with no word.
        //
        // Either: held while the source holds samples still, as a put the program makes from inside its
        // callback comes while the history's end hands on what was held, this source's yet to go.
        let holds = state.held.len() != 0;
        let waits_its_turn =
            holds && !state.delivers() && !held_for_history && state.asking.out == 0;
        // Its history had nothing as it was asked for, so what is before this one was put since: lost,
        // where the publisher numbers from zero. It waits for the one get that asks ([`Self::recovery_after`]),
        // and nothing tells of what was before until that is answered.
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        let begins_past = live
            && retransmission
            && matches!(source, SourceKey::Sequenced(_))
            && !state.delivers()
            && !holds
            && sn_of(key) != 0
            && state.links.take(SourceState::TELLS);
        #[cfg(not(all(feature = "engine-host", feature = "advanced-history")))]
        let begins_past = false;
        // Whether an answer brought the sample before, which is not held now.
        #[cfg_attr(not(feature = "advanced-history"), allow(unused_mut))]
        let mut known = false;
        #[cfg(feature = "advanced-history")]
        let name = match &source {
            SourceKey::Timestamped(_) => name_of_notes(sample.0.keyexpr, answerer),
            SourceKey::Sequenced(_) => 0,
        };
        #[cfg(feature = "advanced-history")]
        let repeats = repeats
            && !(matches!(source, SourceKey::Timestamped(_))
                && state.brings_once(held_for_history));
        let hold_depth = match &source {
            SourceKey::Sequenced(_) => match state.last_sn() {
                None => {
                    let out = held_for_history || state.asking.out != 0;
                    (out && !state.is_silent() || holds || begins_past).then_some(max_history_depth)
                }
                Some(last) => {
                    let sn = sn_of(key);
                    // No number tells whether what a source that came anew sends next is of the life
                    // before, which the history asked for as it came does.
                    let asked = over_new_link || held_for_history || state.asking.out != 0;
                    let next = sn == last.wrapping_add(1) && !(asked && state.is_renewed());
                    let past = !next && sn_follows(last, sn);
                    if retransmission || state.went.has(SourceState::FILLS) {
                        past.then_some(usize::MAX)
                    } else {
                        // How deep a history is says nothing of how much is put while it comes.
                        let depth = if asked && state.is_renewed() {
                            usize::MAX
                        } else {
                            max_history_depth
                        };
                        (past && (holds || state.waits(&source, held_for_history))).then_some(depth)
                    }
                }
            },
            SourceKey::Timestamped(_) => {
                if state.last_delivered().is_some_and(|last| key <= last) {
                    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
                    if let (true, Some(held)) = (!live && state.came_late(key), out.held.as_mut()) {
                        let new = state.late_is_new(held, (name, key), own);
                        self.lost = self.lost.saturating_add(u64::from(new));
                        self.history.set(Self::RESTS, true);
                    }
                    return run;
                }
                #[cfg(feature = "advanced-history")]
                // The one get there is brings nothing twice.
                if let (Some(noted), Some(held), true) =
                    (state.noted(), out.held.as_ref(), live || repeats)
                {
                    let unnoted = state.went.has(SourceState::UNNOTED);
                    let seen = held.seen(noted, (name, key), live, unnoted);
                    known = !live && seen == Seen::Known;
                    if matches!(seen, Seen::Again | Seen::Unsure)
                        && !held.holds_key(&state.held, Order::Time, key)
                    {
                        #[cfg(feature = "engine-host")]
                        if seen == Seen::Unsure {
                            self.count_unheard_of(tag);
                        }
                        return run;
                    }
                }
                let waits = state.waits(&source, held_for_history);
                #[cfg(feature = "advanced-history")]
                if live && waits {
                    state.waits_live(key);
                }
                (waits || holds).then_some(if waits { usize::MAX } else { max_history_depth })
            }
        };
        // A sequenced sample that is the first or the next one runs on into what follows it held.
        let in_run = matches!(source, SourceKey::Sequenced(_))
            && state
                .last_sn()
                .is_none_or(|last| sn_of(key) == last.wrapping_add(1));
        // The hole it waited on begins to fill, or nothing waits on it: the next one has a time of its
        // own.
        #[cfg(feature = "engine-host")]
        if state.delivers() && (in_run || state.held.len() == 0) {
            state.went.set(SourceState::WAITED, false);
            if state.waits_from != 0 {
                state.waits_from = part_mark(now_ms, patience_ms);
            }
        }
        // An answer to a source ordered by time that waits, noted once it is held or let go of.
        #[cfg(feature = "advanced-history")]
        let notes =
            matches!(source, SourceKey::Timestamped(_)) && state.waits(&source, held_for_history);
        #[cfg(feature = "advanced-history")]
        if let (true, None, Some(held)) = (notes, state.noted(), out.held.as_mut()) {
            state.began = held.first_notes().map_or(0, core::num::NonZeroU32::get);
        }
        #[cfg(feature = "advanced-history")]
        let notes = notes && !live;
        // Whether an answer brought a sample that was neither held nor handed on.
        #[cfg(feature = "engine-host")]
        let mut brings = false;
        // Whether the sample is the first live one to wait.
        #[cfg(feature = "engine-host")]
        let mut begins = false;
        let mut refused = false;
        if let Some(depth) = hold_depth {
            let hold = out.hold_back(&source, state, key, sample, (live, known));
            #[cfg(feature = "engine-host")]
            if !live {
                brings = matches!(hold, Hold::Held | Hold::First);
                #[cfg(feature = "advanced-history")]
                if (brings || matches!(hold, Hold::Again))
                    && matches!(source, SourceKey::Timestamped(_))
                    && !state.delivers()
                    && key < state.last
                {
                    state.asking.said.set(SourceState::BRINGS_OLDER, true);
                }
            }
            #[cfg(feature = "engine-host")]
            if matches!(hold, Hold::Held | Hold::Again) {
                if !holds {
                    state.waits_from = 0;
                }
                begins = live && patient && state.waits_from == 0;
                // A number more of its history is one less to come.
                let fewer = brings && matches!(source, SourceKey::Sequenced(_));
                #[cfg(feature = "advanced-history")]
                if begins {
                    state.asking.said.set(SourceState::BRINGS_OLDER, false);
                }
                if begins || (fewer && state.waits_from != 0) {
                    state.waits_from = part_mark(now_ms, patience_ms);
                }
            }
            match hold {
                // R2503 — upstream inserts FIRST and then checks, so the buffer transiently holds
                // depth + 1; check, then insert would drop the sample that just arrived instead of
                // the oldest one. What spills: a sequenced source hands on its least number and
                // what follows it with no hole (the oldest is delivered, never dropped, as a
                // "bounded" buffer that dropped would pass a length check and lose a sample); a
                // timestamped one, with no get of it out, hands on all it holds, as a clock defines
                // no hole to wait for (`zenoh-ext/src/advanced_subscriber.rs` @
                // `fn flush_timestamped_source(`).
                #[cfg(feature = "advanced-history")]
                Hold::Held | Hold::Again if notes => {
                    if let Some(held) = out.held.as_mut() {
                        state.note_came(held, (name, key), (own, repeats));
                        #[cfg(feature = "engine-host")]
                        if state.runs(&source, held, history_pending, name) {
                            run.then = Some(Drain::one(tag, How::Runs));
                        }
                    }
                }
                Hold::Held | Hold::Again if state.held.len() >= depth => {
                    run.then = match source {
                        SourceKey::Sequenced(_) => Some(Drain::one(tag, How::First)),
                        SourceKey::Timestamped(_) => {
                            (state.asking.out == 0).then_some(Drain::one(tag, How::All))
                        }
                    };
                }
                Hold::Held | Hold::Again => {}
                Hold::Refused => refused = true,
                // Admitted again once room was made, and so until the sample is held or goes on: past
                // its hole where nothing is left to give up. One longer than what the share has beside
                // the sources' rows gives up its own source's waits alone, as no room of another's
                // holds it. One of a source ordered by time that waits is let go of there, as what is
                // older than it may still come.
                Hold::Overflowed => {
                    let its_first = (state.held.len() != 0).then_some((tag, Some(How::First)));
                    let timed = matches!(source, SourceKey::Timestamped(_))
                        && state.waits(&source, held_for_history);
                    let passes = (out.held.as_ref())
                        .and_then(|held| passing(state, &source, held, history_pending));
                    // A live one past a hole an answer is filling makes no hole told for its own room.
                    let past = live
                        && matches!(source, SourceKey::Sequenced(_))
                        && state.delivers()
                        && state.waits(&source, held_for_history);
                    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
                    if late_notes_go(sources, out.held.as_mut(), history_pending) {
                        run.lent = Handed::Again;
                        if !live {
                            self.comes_again(tag);
                        }
                        return run;
                    }
                    // Another's samples are given up for none under this rule.
                    let alone = out.overflow == Overflow::RefuseNew;
                    let gives = match (out.held.as_mut(), Record::bytes(sample.0, 0)) {
                        (Some(held), Some(bytes))
                            if !held.is_outgrown_by(sample.0, sources.blocks()) =>
                        {
                            let gives = if alone {
                                its_first
                                    .map(|(tag, first)| (tag, if timed { passes } else { first }))
                            } else {
                                gives_up(sources, held, history_pending, (tag, bytes))
                                    .filter(|&(of, how)| !past || of != tag || how.is_none())
                            };
                            #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
                            {
                                let of = gives.map_or(tag, |(of, _)| of);
                                if unanswered(sources, history_pending, of) {
                                    return self.waits_no_more(of);
                                }
                            }
                            if let Some((newest, None)) = gives {
                                let mine = (newest == tag).then_some(key);
                                if lets_go_newest(sources, held, newest, mine, (live, known)) {
                                    #[cfg(feature = "advanced-history")]
                                    if let (true, Some((_, state))) =
                                        (notes, sources.tagged_mut(tag))
                                    {
                                        state.note_came(held, (name, key), (own, repeats));
                                    }
                                    return run;
                                }
                            }
                            gives
                        }
                        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
                        _ if unanswered(sources, history_pending, tag) => {
                            return self.waits_no_more(tag);
                        }
                        _ if timed || past => None,
                        _ => its_first,
                    };
                    if let (None, true, Some((_, state))) = (gives, past, sources.tagged_mut(tag)) {
                        state.went.set(SourceState::LET_GO, true);
                        return run;
                    }
                    #[cfg(feature = "advanced-history")]
                    if let (None, true, Some((_, state))) = (gives, timed, sources.tagged_mut(tag))
                    {
                        if !live {
                            state.came_back(key, known);
                            state.went.set(SourceState::LEFT_ANSWER, true);
                        }
                        state.let_go(key);
                        if let (true, Some(held)) = (notes, out.held.as_mut()) {
                            state.note_came(held, (name, key), (own, repeats));
                        }
                        return run;
                    }
                    #[cfg(not(feature = "advanced-history"))]
                    let _ = timed;
                    run.lent = match gives {
                        Some((oldest, how)) => {
                            run.first = how.map(|how| Drain::one(oldest, how));
                            #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
                            if !live {
                                self.comes_again(tag);
                            }
                            Handed::Again
                        }
                        None => {
                            #[cfg(feature = "engine-host")]
                            if !live {
                                self.brought_new(tag, key, now_ms);
                            }
                            Handed::IfGoes(tag, key)
                        }
                    };
                    return run;
                }
                Hold::First => {
                    run.lent = Handed::IfGoes(tag, key);
                    run.then = Some(Drain::one(tag, How::Contiguous));
                }
            }
        } else if let Some(miss) = goes(&source, state, key) {
            run.lent = Handed::Now(miss);
            #[cfg(feature = "engine-host")]
            if !live {
                brings = true;
            }
            if in_run {
                run.then = Some(Drain::one(tag, How::Contiguous));
            }
        } else {
            #[cfg(feature = "advanced-history")]
            if let (SourceKey::Sequenced(id), false) = (&source, live) {
                if let Some(nb) = state.lose_before(sn_of(key)) {
                    run.lent = Handed::Lost(Miss { source: *id, nb });
                }
            }
        }

        // Of an answer nothing follows: it starts no job and asks no recovery.
        #[cfg(feature = "engine-host")]
        if brings {
            self.brought_new(tag, key, now_ms);
            return run;
        }
        // What follows is a sequenced source's: a timestamped one runs no job and asks no
        // recovery.
        if !matches!(source, SourceKey::Sequenced(_)) {
            #[cfg(feature = "engine-host")]
            if begins {
                self.note_wait(now_ms);
            }
            return run;
        }
        // A source first met by a live sample asks for its periodic job, as zenoh-pico's
        // subscriber callback spawns it (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
        // `if (state != NULL && new_source) {`); a recovered sample's source waits for the
        // history. A job is the engine's and calls nothing the program runs, so it starts here.
        if live && made {
            out.start_job(state, tag);
        }
        // Sample-driven trigger, read once the sample and what follows it went on
        // ([`Self::recovery_after`]): none for what a history that ended is about to hand on.
        if live && retransmission && !waits_its_turn {
            run.reads = Reads::Recovery(tag);
        }
        if refused {
            #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
            if unanswered(sources, history_pending, tag) {
                return self.waits_no_more(tag);
            }
            if let Some((_, state)) = sources.tagged_mut(tag) {
                state.went.set(SourceState::LET_GO, true);
            }
        }
        #[cfg(feature = "engine-host")]
        if begins {
            self.note_wait(now_ms);
        }
        run
    }

    /// A source's get completed (its terminal Final fired): a sequenced source's recovery or
    /// late-publisher GET, or a timestamped one's history GET. Decrement the in-flight count and,
    /// when it reaches 0, hand on what the source holds back in its order, reporting a [`Miss`]
    /// for any hole a recovery asked for and did not fill (zenoh `SequencedRepliesHandler::drop` ->
    /// `flush_sequenced_source`, advanced_subscriber.rs:1362-1382 / 1266-1306, and
    /// `zenoh-ext/src/advanced_subscriber.rs` @ `impl Drop for TimestampedRepliesHandler`).
    /// `saturating_sub` because the failed-to-issue rollback runs this too. The recovery of the
    /// first hole nobody asked for, if any, is its caller's to issue: what lies behind it waits.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub fn finish_recovery(&mut self, tag: SourceTag) -> Option<RecoveryRequest> {
        let run = self.recovery_ended(tag);
        self.run_here(run, None)
    }

    /// [`Self::finish_recovery`]'s step, what it hands on handed by its host.
    pub(crate) fn recovery_ended(&mut self, tag: SourceTag) -> Run {
        self.get_over(tag, true)
    }

    /// A get of the source `tag` names is over: what it holds back goes on once no other is out for
    /// it. Where it was `answered`, as far as holes were asked for, the next one its caller's to ask
    /// for ([`Self::recovery_ended`]). Where no node came for what was owed, every hole told, as the
    /// get that was cut asked for each and there is nobody to ask again.
    // Out of line: a get's end, one refused at once and one owed whose time is come end it by this one
    // body.
    #[inline(never)]
    pub(super) fn get_over(&mut self, tag: SourceTag, answered: bool) -> Run {
        // R311y87 (review C2) — do NOT flush while the startup history GET is
        // still in flight: a per-source GET can complete mid-history; flushing then advances
        // `last_delivered`, so a later (older) history reply for this source hits the dup-drop
        // arm and is silently LOST. Defer the flush to `finish_history` (zenoh gates both
        // handlers' drop on `global_pending_queries == 0`, advanced_subscriber.rs:1368).
        #[cfg(feature = "advanced-history")]
        let history_pending = self.every.out != 0;
        // Its first sample waited, so the hole it leaves has what is left of that wait.
        #[cfg(feature = "engine-host")]
        let watched = self.silence_ms != 0;
        let Some((source, state)) = self.sources.tagged_mut(tag) else {
            return Run::NONE;
        };
        #[cfg(feature = "engine-host")]
        let waited = matches!(source, SourceKey::Sequenced(_))
            .then(|| watched && !state.delivers() && state.held.len() != 0);
        let may_flush = state.one_less();
        // One that waited a whole get before this one waits for no other's.
        #[cfg(feature = "engine-host")]
        let history_pending = history_pending && !state.marks.has(SourceState::GOES_ON);
        #[cfg(feature = "advanced-history")]
        let may_flush = may_flush && !state.behind(source.order(), history_pending);
        if may_flush {
            #[cfg(feature = "engine-host")]
            if let Some(waited) = waited {
                state.went.set(SourceState::WAITED, waited);
            }
            state.marks.set(SourceState::SECOND_GET, false);
            // The bit is another mark of a source ordered by time ([`SourceState::HEARD_TIMED`]).
            if matches!(source, SourceKey::Sequenced(_)) {
                state.went.set(SourceState::FILLS, false);
            }
            if !answered {
                state.went.set(SourceState::LET_GO, false);
            }
            let how = if answered { self.at_an_end() } else { How::All };
            Run {
                reads: if answered {
                    Reads::Recovery(tag)
                } else {
                    Reads::Nothing
                },
                ..Run::draining(Drain::one(tag, how))
            }
        } else {
            Run::NONE
        }
    }

    /// R311y86 — a GLOBAL history GET completed (its terminal Final fired):
    /// close its slot and, when it was the LAST one, flush every source's
    /// buffer in order, so the history accumulated during the query delivers
    /// oldest-first (zenoh `InitialRepliesHandler::drop` -> per-source
    /// `flush_sequenced_source`, advanced_subscriber.rs:1334-1352). A source
    /// with a per-source recovery GET still in flight is left for
    /// [`Self::finish_recovery`] to flush.
    ///
    /// R2555 — "when it was the LAST one" is the new half, and it is upstream's
    /// own gate: `zenoh-ext/src/advanced_subscriber.rs` @ `if states.global_pending_queries == 0 {`
    /// guards both of that handler's flush loops. Flushing on any completion
    /// rather than the last would release buffered samples while another global
    /// GET is still returning OLDER ones, which the strictly-newer and dup-drop
    /// arms would then discard — losing history the subscriber had already
    /// recovered. `saturating_sub` because the failed-to-issue rollback in
    /// the host's `issue_recovery_get` runs this too.
    ///
    /// R2555 — and the TIMESTAMPED sources too, which is the half that was
    /// missing. Upstream's same handler drains both maps under the one
    /// `global_pending_queries == 0` test: `zenoh-ext/src/advanced_subscriber.rs` @ `flush_timestamped_source(state, states.callback.as_ref());`
    /// sits directly under the sequenced loop in `InitialRepliesHandler::drop`.
    /// Without it a timestamped sample buffered during the startup GET would
    /// never be handed back — the buffer would fill and stay full, which is
    /// strictly worse than not buffering at all.
    #[cfg(all(
        feature = "advanced-history",
        any(test, feature = "callback-outlet", not(feature = "engine-host"))
    ))]
    pub fn finish_history(&mut self) {
        self.close_global_history_slot();
        if self.every.out == 0 {
            let run = self.every_source_goes_on();
            let _ = self.run_here(run, None);
        }
    }

    /// Give back the slot of a get of every publisher's history, each source's periodic job asked for
    /// with the last one's.
    #[cfg(feature = "advanced-history")]
    fn close_global_history_slot(&mut self) {
        self.every.out = self.every.out.saturating_sub(1);
        if self.every.out != 0 {
            return;
        }
        #[cfg(feature = "engine-host")]
        let (waited, by) = (self.every.owes() == Owes::ANSWER, self.every.over);
        #[cfg(feature = "engine-host")]
        {
            self.every.owe(Owes::NOTHING);
            self.every.attempt.rest();
        }
        let contract = self.contract.linked();
        let (sources, mut out) = self.parts();
        let mut slot = 0;
        while let Some((tag, key, state)) = sources.next_held(&mut slot) {
            if state.asking.out == 0 {
                state.marks.set(SourceState::SECOND_GET, false);
            }
            #[cfg(feature = "engine-host")]
            state.went.set(SourceState::heard(key.order()), false);
            if let SourceKey::Sequenced(_) = key {
                #[cfg(feature = "engine-host")]
                if waited
                    && state.asking.out == 0
                    && !state.delivers()
                    && state.held.len() != 0
                    && !state.went.has(SourceState::WAITED)
                {
                    state.went.set(SourceState::WAITED, true);
                    state.asking.over = by;
                }
                // Each source met while the history was out asks for its periodic job now, as
                // zenoh-pico's history end spawns the job of each source that has none
                // (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
                // `if (_z_fut_handle_is_null(sequenced_state->_periodic_query_handle)) {`);
                // zenoh's spawns every source's anew.
                if contract == AdvancedContract::Zenoh {
                    out.restart_job(state, tag);
                } else {
                    out.start_job(state, tag);
                }
            }
        }
    }

    /// Every source with no get of it in flight hands on what it holds back; while a get of every
    /// publisher's history is out still, those marked so alone ([`SourceState::GOES_ON`]).
    #[cfg(feature = "advanced-history")]
    fn every_source_goes_on(&self) -> Run {
        // The sequenced sources first, then the timestamped ones, as upstream's handler drains
        // its two maps.
        Run::draining(Drain {
            at: DrainAt::Every {
                timestamped: false,
                slot: 0,
                #[cfg(feature = "engine-host")]
                marked: self.every.out != 0,
            },
            how: self.at_an_end(),
        })
    }

    /// Whether the get that ran out of its time, of the source `recovery` names where it asked for a
    /// hole and none for one that asked for a history, was a history's: a source's hole is told as
    /// missed, and of one nothing was handed on of the get asked for all there is, of which nothing
    /// tells what is missing. A history's is counted, and told to the log by the subscriber's `key`.
    #[cfg(feature = "engine-host")]
    pub(super) fn out_of_time(&mut self, recovery: Option<SourceTag>, key: &str) -> bool {
        let hole = recovery.is_some_and(|tag| {
            let row = self.sources.tagged_mut(tag);
            row.is_none_or(|(source, state)| state.asks_hole(source))
        });
        if !hole {
            if let Some(gets) = self.late_histories.count() {
                tell_out_of_time(gets, key);
            }
            #[cfg(feature = "advanced-history")]
            self.silent_to_the_end(recovery);
        }
        !hole
    }

    /// The source `tag` names waits for its history no more ([`SourceState::SILENT`]): the step that hands
    /// on all it holds back, before the sample it was handed is admitted again.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn waits_no_more(&mut self, tag: SourceTag) -> Run {
        if let Some((source, state)) = self.sources.tagged_mut(tag) {
            let lost = state.waits_no_more(source);
            self.lost = self.lost.saturating_add(lost);
            self.history.set(Self::RESTS, true);
        }
        Run {
            first: Some(Drain::one(tag, How::All)),
            lent: Handed::Again,
            ..Run::NONE
        }
    }

    /// A get of a history, of the source `of` names or of every publisher's, is over by its time: each
    /// source it alone was out for, and that no answer brought a sample of, waits for no other.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn silent_to_the_end(&mut self, of: Option<SourceTag>) {
        let mut slot = 0;
        while let Some((tag, source, state)) = self.sources.next_held(&mut slot) {
            // One whose node was heard waits for a get of its own alone.
            let every = state.behind(source.order(), true);
            if of.is_none() && !every {
                continue;
            }
            let every = usize::from(every) * usize::from(self.every.out);
            let out = every + usize::from(state.asking.out);
            let kept = state.held.len() != 0 || state.let_go_from().is_some();
            let waits = match source {
                // One that goes on already waits for no history.
                SourceKey::Sequenced(_) => {
                    !state.delivers() && (kept || state.went.has(SourceState::LET_GO))
                }
                SourceKey::Timestamped(_) => kept,
            };
            let alone = out == 1 && of.is_none_or(|of| of == tag);
            if alone && waits && !state.marks.has(SourceState::ANSWERS) {
                // What it holds goes on as the get's end drains it.
                let _ = self.waits_no_more(tag);
            }
        }
    }

    /// The next source, from the slot `from` on, a get of every publisher's history brought a sample
    /// of before it ran out of its time, so its node's answer may be cut short. Passed over are the
    /// sources of `own`, this session's node, those whose node gave all of its answer, and those that
    /// wait for a second get already.
    // Out of line, as [`Self::node_asked`] is: the walk that asks each had it laid out twice.
    #[cfg(feature = "engine-host")]
    #[inline(never)]
    pub(super) fn node_to_ask_again(
        &mut self,
        from: &mut usize,
        own: &[u8],
    ) -> Option<(SourceTag, SourceKey)> {
        let held = self.held;
        loop {
            let (tag, source, state) = self.sources.next_held(from)?;
            if state.is_asked_again(source, own, held.as_ref()) {
                return Some((tag, source.clone()));
            }
        }
    }

    /// The next source, from the slot `from` on, a sample came of, and whether its node is asked again as
    /// a get of every publisher's history ends out of its time ([`Self::node_to_ask_again`]).
    #[cfg(feature = "engine-host")]
    pub(super) fn next_come(
        &mut self,
        from: &mut usize,
        own: &[u8],
    ) -> Option<(SourceTag, SourceKey, bool)> {
        let held = self.held;
        loop {
            let (tag, source, state) = self.sources.next_held(from)?;
            let again = state.is_asked_again(source, own, held.as_ref());
            if again || state.delivers() || state.held.len() != 0 {
                return Some((tag, source.clone(), again));
            }
        }
    }

    /// Count a get that asks the node of the source `tag` names once more for every history it
    /// holds: over by [`Self::node_answered_again`].
    #[cfg(feature = "engine-host")]
    pub(super) fn count_node_again(&mut self, tag: SourceTag) {
        self.open_global_history_slot();
        if let Some((_, state)) = self.sources.tagged_mut(tag) {
            state.marks.set(SourceState::ASKS_NODE, true);
        }
    }

    /// The node `node`, or each node for none, is asked by a second get: what its sources hold back
    /// waits for that and for none after it. Told once the get is taken, as one that is not leaves
    /// them waiting for the history owed.
    #[cfg(feature = "engine-host")]
    #[inline(never)]
    pub(super) fn node_asked(&mut self, node: Option<&[u8]>) {
        let mut slot = 0;
        while let Some((_, source, state)) = self.sources.next_held(&mut slot) {
            if node.is_none_or(|node| wz_session_core::peer_target::names_node(source.node(), node))
            {
                state.marks.set(SourceState::ANSWERS, false);
                state.marks.set(SourceState::AGAIN, true);
            }
        }
    }

    /// The get that asked the node of the source `tag` names again did not reach it, its link having had
    /// no room: what its sources hold back waits as it did before that was asked. The source, by which
    /// its node is asked still, or none where it is let go of.
    #[cfg(feature = "engine-host")]
    pub(super) fn node_unasked(&mut self, tag: SourceTag) -> Option<SourceKey> {
        let (source, state) = self.sources.tagged_mut(tag)?;
        state.marks.set(SourceState::ASKS_NODE, false);
        let node = source.clone();
        let mut slot = 0;
        while let Some((_, source, state)) = self.sources.next_held(&mut slot) {
            if wz_session_core::peer_target::names_node(source.node(), node.node()) {
                state.marks.set(SourceState::AGAIN, false);
            }
        }
        Some(node)
    }

    /// The source `tag` names, if its history, whose get ran out of its time, is to be asked for
    /// once more: it began to come, and what is held back for it waited no get before.
    #[cfg(feature = "engine-host")]
    pub(super) fn source_to_ask_again(&mut self, tag: SourceTag) -> Option<SourceKey> {
        let (source, state) = self.sources.tagged_mut(tag)?;
        state.begun().then(|| source.clone())
    }

    /// The source `tag` names is asked by a second get of its own, as [`Self::node_asked`] says of
    /// a node's: what it holds back goes on at that one's end.
    #[cfg(feature = "engine-host")]
    pub(super) fn source_asked(&mut self, tag: SourceTag) {
        if let Some((_, state)) = self.sources.tagged_mut(tag) {
            state.marks.set(SourceState::ANSWERS, false);
            state.marks.set(SourceState::AGAIN, true);
            state.marks.set(SourceState::GOES_ON, true);
        }
    }

    /// Whether the get of every publisher's history that ends is the only one of its kind out but
    /// for those that ask a node again.
    #[cfg(feature = "engine-host")]
    pub(super) fn ends_alone(&mut self) -> bool {
        let (mut slot, mut asks) = (0, 0);
        while let Some((_, _, state)) = self.sources.next_held(&mut slot) {
            asks += usize::from(state.marks.has(SourceState::ASKS_NODE));
        }
        usize::from(self.every.out) <= 1 + asks
    }

    /// A get of every publisher's history ran out of its time: what a source holds back whose node
    /// is asked nothing more goes on at its end, where it was the only one out (`alone`), or at the
    /// end of a get of its own that is out, for which no other is asked.
    #[cfg(feature = "engine-host")]
    pub(super) fn waited_whole_get(&mut self, alone: bool) {
        let mut slot = 0;
        while let Some((_, source, state)) = self.sources.next_held(&mut slot) {
            let waited = state.held.len() != 0 && state.behind(source.order(), true);
            if waited && !state.marks.has(SourceState::AGAIN) {
                if alone {
                    state.marks.set(SourceState::GOES_ON, true);
                }
                state.marks.set(SourceState::AGAIN, state.asking.out != 0);
            }
        }
    }

    /// The get that asked the node of the source `tag` names again is over: what its sources hold
    /// back goes on at its end.
    #[cfg(feature = "engine-host")]
    pub(super) fn node_answered_again(&mut self, tag: SourceTag) {
        let Some(node) = self.sources.tagged_mut(tag).map(|(source, state)| {
            state.marks.set(SourceState::ASKS_NODE, false);
            source.clone()
        }) else {
            return;
        };
        let mut slot = 0;
        while let Some((_, source, state)) = self.sources.next_held(&mut slot) {
            if state.marks.has(SourceState::AGAIN)
                && wz_session_core::peer_target::names_node(source.node(), node.node())
            {
                state.marks.set(SourceState::AGAIN, false);
                state.marks.set(SourceState::GOES_ON, true);
            }
        }
    }

    /// The next source, from the slot `from` on, that holds back for a get of every publisher's history
    /// that is out and whose node is not known to have given all of its answer, or whose token waits for
    /// it to bring its own ([`Self::joins_every`]): with the nodes the engine had come to reach as the
    /// last such get was asked, by which its host asks the engine whether it did
    /// ([`Self::node_answered`]). None while such a history is owed, which every node is asked.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn next_unheard(&mut self, from: &mut usize) -> Option<(SourceTag, SourceKey, u32)> {
        if self.every.out == 0 || self.marks.has(Self::HISTORY_OWED) {
            return None;
        }
        loop {
            let (tag, source, state) = self.sources.next_held(from)?;
            let let_go = match source {
                SourceKey::Sequenced(_) => state.went.has(SourceState::LET_GO),
                SourceKey::Timestamped(_) => state.let_go_from().is_some(),
            };
            // The token of another publisher of a node heard already waits for no other node's.
            let owed = state.asking.owes() == Owes::EVERY;
            let waits = state.held.len() != 0 || let_go;
            if owed || waits && state.behind(source.order(), true) {
                return Some((tag, source.clone(), self.nodes_at_ask));
            }
        }
    }

    /// The node of the source `tag` names gave all of its answer to each get of every publisher's
    /// history it was asked, and what it sent was walked: the source waits for no other node's, and what
    /// it holds back goes on, as at the end of a get of its own ([`Self::recovery_ended`]). Until the
    /// last such get is over, or another is asked of every node.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn node_answered(&mut self, tag: SourceTag) -> Run {
        let (watched, by, held) = (
            self.every.owes() == Owes::ANSWER,
            self.every.over,
            self.held,
        );
        if let Some((source, state)) = self.sources.tagged_mut(tag) {
            state.went.set(SourceState::heard(source.order()), true);
            if let (SourceKey::Timestamped(_), Some(held)) = (source, held) {
                // None it holds that an answer brought is one that brought nothing of it.
                let holed = held.all_answered(&state.held, Order::Time).0
                    == crate::advanced_cache::records::Answered::Loose;
                let whole = !holed && !state.went_on();
                state.marks.set(SourceState::WENT_WHOLE, whole);
            }
            if watched && state.asking.out == 0 {
                state.asking.over = by;
            }
            // Given back by the end below.
            state.asking.out += 1;
        }
        self.recovery_ended(tag)
    }

    /// A get of every publisher's history is about to be asked for more than those out: no source's node
    /// is known to have answered it.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn unhear_nodes(&mut self) {
        let mut slot = 0;
        while let Some((_, source, state)) = self.sources.next_held(&mut slot) {
            state.went.set(SourceState::heard(source.order()), false);
            if matches!(source, SourceKey::Timestamped(_)) {
                state.marks.set(SourceState::WENT_WHOLE, false);
            }
        }
    }

    /// A get of every publisher's history is over, others out still or not: what its end hands on,
    /// handed by its host.
    #[cfg(feature = "engine-host")]
    pub(crate) fn ended_beside_others(&mut self) -> Run {
        self.close_global_history_slot();
        self.every_source_goes_on()
    }

    /// Which of a source's held records a get's end hands on: a subscriber that recovers a hole
    /// gives up none it asked nobody for, and any other none a full hold-back left.
    fn at_an_end(&self) -> How {
        if self.retransmission {
            How::Asked
        } else {
            How::Rest
        }
    }

    /// R2621 — RECLAIM SOURCE STATES NOBODY HAS HEARD FROM, the sweep wz had
    /// none of. Returns how many sources were dropped, of both kinds.
    ///
    /// This is the deterministic core; the background task is thin timer glue
    /// over it, the same split the periodic job uses over
    /// [`Self::periodic_next`]. Written that way so the policy is unit
    /// tested at an instant the test chooses rather than through a sleep.
    ///
    /// THE RULE IS UPSTREAM'S, CLAUSE FOR CLAUSE
    /// (`zenoh-ext/src/advanced_subscriber.rs` @ `async fn gc_task(statesref: Weak<Mutex<State>>, retention_period: Duration) {`):
    /// a state younger than the retention period stays; an older one whose
    /// publisher is still ALIVE has its access refreshed instead of being
    /// dropped; an older one that is not alive is reclaimed. The middle arm is
    /// the one that matters — without it a live but quiet publisher loses its
    /// `last_delivered` and its next sample reads as a gap.
    ///
    /// ⚠ A FULL SCAN WHERE UPSTREAM POPS AN LRU, and the cost is stated rather
    /// than hidden: upstream holds an `LruCache` and walks from the
    /// least-recently-accessed end, stopping at the first entry young enough,
    /// so it touches only what it reclaims. wz holds one fixed table of the
    /// sources, so this is O(sources) per tick. That is a deliberate trade — an
    /// LRU here would be a second index to keep coherent with a table that is
    /// otherwise keyed lookups — and it is bounded by the same retention period,
    /// which is hours by default rather than milliseconds.
    #[cfg(feature = "advanced-retention")]
    pub fn reclaim_expired_sources(&mut self, now_ms: u64, retention_period: Duration) -> usize {
        /// Whether the source whose retention is `retention` stays.
        fn stays(retention: &mut Retention, now_ms: u64, retention_period_ms: u64) -> bool {
            if now_ms.saturating_sub(retention.latest_access_ms) <= retention_period_ms {
                return true;
            }
            if retention.alive {
                // Spare it AND refresh, so a live-but-quiet publisher is not
                // re-examined every tick for the rest of the session.
                retention.latest_access_ms = now_ms;
                return true;
            }
            false
        }

        let retention_period_ms = u64::try_from(retention_period.as_millis()).unwrap_or(u64::MAX);
        let (sources, mut out) = self.parts();
        // A source that goes lets go of what it holds back with it, as upstream's state takes its
        // buffer when it is popped.
        // And its periodic job, by the tag the row held it under.
        #[cfg_attr(not(feature = "advanced-history"), allow(unused_variables))]
        let mut sweep = |tag: SourceTag, source: &SourceKey, state: &mut SourceState| {
            let keep = stays(&mut state.retention, now_ms, retention_period_ms);
            if !keep {
                if let Some(back) = out.held.as_mut() {
                    back.let_go_all(&mut state.held);
                    #[cfg(feature = "advanced-history")]
                    if matches!(source, SourceKey::Timestamped(_)) {
                        back.let_go_notes(state.noted());
                    }
                }
                if matches!(source, SourceKey::Sequenced(_)) && state.marks.has(SourceState::JOB) {
                    out.stop_job(tag);
                }
            }
            keep
        };
        sources.retain(|tag, source, state| sweep(tag, source, state))
    }

    /// R2621 — the liveliness token's writer for the retention's `alive` flag, both
    /// arms through one function: a Put says the publisher is live and a Delete
    /// says it is gone, which is upstream's pair
    /// (`zenoh-ext/src/advanced_subscriber.rs` @ `state.alive = true;` and its
    /// Delete twin).
    ///
    /// Both SHAPES, because a `uhlc` publisher and a sequenced one are equally
    /// live or gone when their token says so. The sequenced map is keyed by
    /// `(zid, eid)` and the timestamped one by `zid` alone, which is why a token
    /// naming only a zid reaches every sequenced entry sharing it.
    ///
    /// Gated with its callers and its reader: the liveliness subscriber that drives
    /// it exists only under the history feature and the sweep that reads the flag
    /// only under the retention one, and a writer compiled where nothing can call it
    /// is the dead code this module already refuses.
    #[cfg(all(feature = "advanced-history", feature = "advanced-retention"))]
    pub fn set_source_alive(&mut self, zid: &[u8], eid: Option<u32>, alive: bool) {
        let mut slot = 0;
        while let Some((_, key, state)) = self.sources.next_held(&mut slot) {
            if let SourceKey::Sequenced(source) = key {
                if source.zid() == zid && eid.is_none_or(|e| e == source.eid()) {
                    state.retention.alive = alive;
                }
            }
        }
        let sources = &mut self.sources;
        if let Some((_, state)) =
            TimestampZid::new(zid).and_then(|id| sources.get_mut(&SourceKey::Timestamped(id)))
        {
            state.retention.alive = alive;
        }
    }

    /// The next get of one period of the periodic job `job`, its source marked as asked, `from`
    /// the place the period has reached, zero at its start: `None` once the period asks no more. A
    /// get its host does not send has its mark taken back by the get's end, and is asked again the
    /// next period. The one body of every host's periodic
    /// gets, a job of the declaration's or one of a source's, whichever host runs it.
    ///
    /// The declaration's job (`Job::Periodic`, wz's, `PeriodicJobs::AtDeclare`) asks every
    /// sequenced source with no get of it in flight, one shared job over all of them. Re-asking
    /// past `last_delivered` catches a lost LAST sample that no later live sample would trigger
    /// sample-driven recovery for. Asked whether or not the subscriber recovers: a host asks each
    /// period only where one was given, which zenoh gives with the recovery and zenoh-pico apart
    /// from it (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    /// `state->_has_period = options->recovery.last_sample_miss_detection.periodic_queries_period_ms != 0;`).
    ///
    /// A source's job (`Job::Source`) asks its one source as [`Self::contract`] says: under
    /// zenoh-pico's none while the history get is out or the source's own get is, as zenoh-pico's
    /// job waits (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    /// `static _z_fut_fn_result_t _ze_advanced_subscriber_periodic_query_handler(`); under zenoh's
    /// every period, whatever is out (`zenoh-ext/src/advanced_subscriber.rs` @
    /// `fn periodic_query(statesref: &Arc<Mutex<State>>, source_id: EntityGlobalId) {`). A tag
    /// that names no sequenced source any more stops its job: the row was let go of or holds
    /// another kind.
    pub fn periodic_next(&mut self, job: Job, from: &mut usize) -> Option<RecoveryRequest> {
        let waits = self.contract.linked() == AdvancedContract::ZenohPico;
        #[cfg(feature = "advanced-history")]
        let history_pending = self.every.out != 0;
        #[cfg(not(feature = "advanced-history"))]
        let history_pending = false;
        let (sources, mut out) = self.parts();
        match job {
            // Only an image that links the declaration's job ever ticks one; in another the
            // arm is a constant false and its walk over every source is not linked.
            Job::Periodic => {
                if super::options::PeriodicJobs::AtDeclare.linked()
                    != super::options::PeriodicJobs::AtDeclare
                {
                    return None;
                }
                loop {
                    let (tag, key, state) = sources.next_held(from)?;
                    if let SourceKey::Sequenced(source) = key {
                        let request = periodic_request(*source, tag, state, true, history_pending);
                        if request.is_some() {
                            return request;
                        }
                    }
                }
            }
            Job::Source(word) => {
                if core::mem::replace(from, 1) != 0 {
                    return None;
                }
                let tag = SourceTag::of_word(word);
                let Some((SourceKey::Sequenced(source), state)) = sources.tagged_mut(tag) else {
                    out.stop_job(tag);
                    return None;
                };
                if waits && history_pending {
                    return None;
                }
                periodic_request(*source, tag, state, waits, history_pending)
            }
            Job::Retention => None,
        }
    }

    /// R311y84 — the heartbeat trigger: a beacon reporting the publisher's last
    /// sn `hb_sn` for source `(zid, eid)`. A beacon ahead of `last_delivered`
    /// asks a BOUNDED `_sn=last+1..hb_sn` recovery GET when no GET of the source
    /// is in flight; a source nothing of which was delivered asks `_sn=..hb_sn`.
    /// No-op when retransmission is off.
    ///
    /// Two rules are the contract's ([`Self::with_contract`]): whether a beacon
    /// from a source not met while a history get is out makes the source's row,
    /// and whether one from a source met and nothing of which was delivered asks
    /// while that get is out.
    pub fn handle_heartbeat(
        &mut self,
        zid: &[u8],
        eid: u32,
        hb_sn: u32,
        now_ms: u64,
    ) -> Option<RecoveryRequest> {
        // A beacon's zid is one a token decoded, 1..=16 bytes: no other names a source.
        self.beacon_of(EntityGlobalId::new(zid, eid)?, hb_sn, now_ms)
    }

    /// [`Self::handle_heartbeat`] of the publisher `source`.
    pub(super) fn beacon_of(
        &mut self,
        source: EntityGlobalId,
        hb_sn: u32,
        now_ms: u64,
    ) -> Option<RecoveryRequest> {
        if !self.retransmission {
            return None;
        }
        // R2617 — A BEACON FROM A SOURCE NOT MET WHILE A HISTORY GET IS OUT ASKS
        // NOTHING: the history get is already fetching that publisher in full,
        // so a per-source `_sn=..hb` GET would ask for the same samples twice.
        // Both upstreams skip it; they differ on whether the source is met by it.
        // zenoh inserts the row first and then decides, so the next beacon
        // finds a met source
        // (`zenoh-ext/src/advanced_subscriber.rs` @ `if states.global_pending_queries > 0 {`);
        // zenoh-pico returns before it makes a row, so every beacon until the
        // history get ends is skipped alike
        // (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
        // `_Z_TRACE("Skipping heartbeat due to pending global query");`).
        //
        // The `history` cfg is the honest scope: `global_pending_queries` only
        // exists where a global pull can exist, and with history compiled out
        // there is nothing for this guard to be about.
        #[cfg(feature = "advanced-history")]
        let global_pull_in_flight = self.every.out != 0;
        #[cfg(not(feature = "advanced-history"))]
        let global_pull_in_flight = false;
        let contract = self.contract.linked();
        let key = SourceKey::Sequenced(source);
        if global_pull_in_flight
            && contract == AdvancedContract::ZenohPico
            && !self.sources.contains_key(&key)
        {
            return None;
        }
        let (sources, mut out) = self.parts();
        // A beacon from a source the table has no row left for asks nothing.
        let Met {
            tag,
            made,
            value: state,
        } = out.meet(sources, &key, now_ms)?;
        // R2621 — a beacon is the publisher saying it is still there, which is
        // exactly what upstream's heartbeat arm refreshes `latest_access` for.
        #[cfg(feature = "advanced-retention")]
        state.retention.touch(now_ms);
        #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
        state.asking.said.set(SourceState::TOLD_LIVE, true);
        if made && global_pull_in_flight {
            return None;
        }
        // A source nothing of which was delivered is asked only with no GET of it in flight, as
        // zenoh asks it (`zenoh-ext/src/advanced_subscriber.rs` @
        // `|| state.last_delivered.is_some_and(|sn| heartbeat_sn > sn))`). zenoh-pico asks one more
        // on every beacon (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
        // `(_z_seqnumber_diff(heartbeat_sn, state->_last_delivered) > 0 && state->_pending_queries == 0)) {`),
        // and the source's first samples wait for the end of each: its contract is not followed
        // there, and asks nothing under the history get either, which brings the same.
        let asks = match state.last_sn() {
            Some(last) => sn_follows(last, hb_sn) && state.asking.out == 0,
            None => {
                state.asking.out == 0
                    && !(global_pull_in_flight && contract == AdvancedContract::ZenohPico)
            }
        };
        if !asks {
            #[cfg(feature = "engine-host")]
            if state.last_sn() == Some(hb_sn) && self.unheard.has(Self::NUMBERED) {
                self.numbers_tell(&key);
            }
            return None;
        }
        state.asking.out += 1;
        let to_sn = Some(hb_sn);
        Some(RecoveryRequest {
            source,
            tag,
            from_sn: state.asks(false),
            to_sn,
        })
    }

    /// R311y100 — the late-publisher trigger: a publisher `(zid, eid)` appeared
    /// (its `@adv` liveliness token Put was detected). Open a recovery slot
    /// (`pending_queries += 1`) so the per-publisher history GET's replies flush
    /// in order, a GET of this source in flight or not, as both upstreams open
    /// one for every token. Answers the source's tag, which the GET's end closes
    /// (`Self::finish_recovery`), and none for a source no row is left for.
    /// NOT gated on
    /// `retransmission`: late-publisher detection is a HISTORY trigger,
    /// independent of the sample-driven recovery flag (zenoh gates it on
    /// `historyconf.liveliness`, not retransmission).
    #[cfg(feature = "advanced-history")]
    pub fn handle_late_publisher(
        &mut self,
        zid: &[u8],
        eid: u32,
        now_ms: u64,
    ) -> Option<SourceTag> {
        // A token's zid is 1..=16 bytes; no other names a source to recover.
        let source = EntityGlobalId::new(zid, eid)?;
        self.late_source(&SourceKey::Sequenced(source), now_ms)
    }

    /// R2553 — the same trigger for a TIMESTAMPED publisher, keyed by zid
    /// alone. Upstream's is the `uhlc` half of the one liveliness callback:
    /// `zenoh-ext/src/advanced_subscriber.rs` @ `.timestamped_states` reached
    /// through `get_or_insert_mut(ID::from(zid), Default::default)` followed by
    /// `state.pending_queries += 1`.
    ///
    /// THE KEY IS THE ZID AND NOT A `(zid, eid)` PAIR, which is the whole
    /// reason this is a second method rather than the one above taking an
    /// `Option<u32>`: a `uhlc` token names no entity, and the samples it will
    /// recover are keyed by the TIMESTAMP's id — so the identity the GET opens
    /// a slot for has to be the identity the replies land under, or the slot
    /// belongs to a source no reply will ever close.
    ///
    /// Every token asks, as [`Self::handle_late_publisher`]'s does; the RETURN,
    /// the source's tag or none for a source no row is left for, is what says
    /// whether to issue, and the tag is what the GET's end closes
    /// (`Self::finish_recovery`).
    #[cfg(feature = "advanced-history")]
    pub fn handle_late_timestamped_publisher(
        &mut self,
        zid: &[u8],
        now_ms: u64,
    ) -> Option<SourceTag> {
        let id = TimestampZid::new(zid)?;
        self.late_source(&SourceKey::Timestamped(id), now_ms)
    }

    /// The late-publisher trigger of either kind ([`Self::handle_late_publisher`],
    /// [`Self::handle_late_timestamped_publisher`]): the source's row, made for it when it has
    /// none, opens one more get. Every token but one every publisher's history answers for
    /// ([`Self::joins_every`]) asks, a get of the source out or not, as both upstreams' liveliness
    /// callbacks do (`zenoh-ext/src/advanced_subscriber.rs` @
    /// `// we should query with the appropriate range to avoid unnecessary retransmissions`).
    /// None when no row is left: the history of a source with none is not asked for by a get of its
    /// own.
    #[cfg(feature = "advanced-history")]
    pub(super) fn late_source(&mut self, source: &SourceKey, now_ms: u64) -> Option<SourceTag> {
        #[cfg(feature = "engine-host")]
        self.asks_history();
        let (sources, mut out) = self.parts();
        let Met {
            tag,
            made,
            value: state,
        } = out.meet(sources, source, now_ms)?;
        // A sequenced source first met by its token asks for its periodic job before its history
        // is asked for, as zenoh-pico's liveliness callback spawns it
        // (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
        // `if (state != NULL && new_source) {`, the second of the two).
        if made && matches!(source, SourceKey::Sequenced(_)) {
            out.start_job(state, tag);
        }
        state.asking.out += 1;
        state.came_anew();
        // It is asked for more than the gets out before it.
        #[cfg(feature = "engine-host")]
        state.asking.attempt.rest();
        Some(tag)
    }

    /// Whether the token of `source`, one that stood before the subscriber heard of it, asks for
    /// nothing, as a get of every publisher's history is out that was asked of its node, the engine
    /// having come to reach `nodes` nodes, or is owed: the same samples would be sent twice. An answer
    /// that brings one of the source, before the token or after, answers for all of it, those of
    /// another publisher under the same name too: what a node puts once it was asked comes live. Where
    /// none does by the end of every publisher's, a router may not have known of the source's cache as
    /// it passed the get on, and the source is asked then ([`Self::next_detected`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn joins_every(&mut self, source: &SourceKey, nodes: u32, now_ms: u64) -> bool {
        let reached = self.marks.has(Self::HISTORY_OWED) || self.nodes_at_ask == nodes;
        if self.every.out == 0 || !reached {
            return false;
        }
        let patience_ms = self.patience_ms;
        let (sources, mut out) = self.parts();
        let Some(Met {
            tag,
            made,
            value: state,
        }) = out.meet(sources, source, now_ms)
        else {
            return false;
        };
        // As [`Self::late_source`] does.
        if made && matches!(source, SourceKey::Sequenced(_)) {
            out.start_job(state, tag);
        }
        // One that goes on already, its node having given all of its answer, is brought nothing more.
        let goes_on = state.delivers() && !state.behind(source.order(), true);
        if !goes_on && !state.marks.has(SourceState::ANSWERS) {
            match state.asking.owes() {
                Owes::EVERY => {}
                // Counted beside the gets of its own that are out.
                Owes::NOTHING => {
                    state.asking.owe(Owes::EVERY);
                    if state.asking.out == 0 {
                        state.asking.over = (now_ms as u32).wrapping_add(patience_ms);
                    }
                    state.asking.out += 1;
                }
                // One of its own is asked again, by an instant of its own.
                _ => return false,
            }
        }
        state.came_anew();
        true
    }

    /// The next source, from the slot `from` on, no answer to every publisher's history brought a
    /// sample of, though its token stood ([`Self::joins_every`]): `None` past the last, and while such
    /// a get is out.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn next_detected(&mut self, from: &mut usize) -> Option<SourceTag> {
        if self.every.out != 0 {
            return None;
        }
        loop {
            let (tag, _, state) = self.sources.next_held(from)?;
            if state.asking.owes() == Owes::EVERY {
                return Some(tag);
            }
        }
    }

    /// The source `tag` names, if its history waits for every publisher's to bring it: to be asked for
    /// by itself, the count it waited by the asking's ([`Self::recovery_ended`]), and within how many
    /// milliseconds of `now_ms`. What it holds back waited for the others already, so that is what they
    /// left of a get's time, and an eighth of one at the least, in which a node that answers does.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn take_detected(
        &mut self,
        tag: SourceTag,
        now_ms: u64,
    ) -> Option<(SourceKey, u32)> {
        let patience_ms = self.patience_ms;
        let (source, state) = self.sources.tagged_mut(tag)?;
        if state.asking.owes() != Owes::EVERY {
            return None;
        }
        state.asking.owe(Owes::NOTHING);
        // It is asked for more than the gets out before it.
        state.asking.attempt.rest();
        let within_ms = if state.held.len() == 0 {
            patience_ms
        } else {
            let left_ms = instant(state.asking.over, now_ms).saturating_sub(now_ms) as u32;
            left_ms.max(patience_ms / 8)
        };
        Some((source.clone(), within_ms))
    }

    /// The node `node` is reached by a new link, where none reached it: each of its sources came
    /// anew, as its token would say ([`Self::late_source`]).
    #[cfg(feature = "link-history-gate")]
    pub(super) fn node_came_anew(&mut self, node: &wz_session_core::link_gate::GateKey) {
        let mut slot = 0;
        while let Some((_, key, state)) = self.sources.next_held(&mut slot) {
            if matches!(key, SourceKey::Sequenced(source)
                if wz_session_core::peer_target::names_node(source.zid(), node))
            {
                state.came_anew();
            }
        }
    }

    /// The history of the node one new link reaches is about to be asked for, `again` where an answer
    /// may have had a hole: a get of every publisher's to the machine, but that what is live over
    /// another link does not wait for it ([`Came::Beside`]).
    #[cfg(feature = "link-history-gate")]
    pub(super) fn ask_link(&mut self, again: bool) {
        self.open_global_history_slot();
        self.links_asked = self.links_asked.saturating_add(1);
        self.unheard.set(Self::BRINGS, !again);
    }

    /// A get [`Self::ask_link`] counted ended with an answer that may have a hole: whether it is asked
    /// for again, as [`Self::asks_holed`] says of every publisher's. The gets of the other links go on.
    #[cfg(feature = "link-history-gate")]
    pub(super) fn asks_link_holed(&mut self) -> bool {
        let brought = self.unheard.has(Self::BRINGS);
        let (told, mended) = self.history_told(None);
        if told == Some(true) {
            return false;
        }
        let asks = brought
            || mended
            || told.is_some() && Self::asks_barren(&mut self.history, &mut self.losses);
        self.losses.set(Self::REFUSED, false);
        if brought || mended {
            self.history.set(Self::BARREN_ANY, false);
        }
        if !asks {
            self.count_unheard();
        }
        asks
    }

    /// The get that asked the node of the source `tag` names again ended with an answer that may have a
    /// hole: the history is counted as one that came short, but where the answers together left nothing
    /// out ([`Self::history_told`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn node_answered_holed(&mut self, tag: SourceTag) {
        if self.history_told(Some(tag)).0 != Some(true) {
            self.count_unheard_by(tag);
        }
    }

    /// A get [`Self::ask_link`] counted is over, before the machine takes its end.
    #[cfg(feature = "link-history-gate")]
    pub(super) fn link_answered(&mut self) {
        // None is counted of a need that was given up, whose ends may come still.
        self.links_asked = self.links_asked.saturating_sub(1);
    }

    /// What waited for a node to ask ([`Self::await_node`]) waits for the history of the one a new link
    /// reaches, which was asked.
    #[cfg(feature = "link-history-gate")]
    pub(super) fn node_asked_by_link(&mut self) {
        self.waits_for_no_node();
    }

    /// R2555 — open a GLOBAL history slot for a publisher with no readable
    /// identity. Upstream's `states.global_pending_queries += 1` in the third
    /// liveliness arm.
    ///
    /// UNCONDITIONAL, as the two keyed triggers are and as upstream's third arm
    /// increments without testing: repeated tokens from unidentifiable
    /// publishers each cost a GET. De-duplicating on the token key expression
    /// would be a wz invention rather than a mirror, so it is not taken here.
    // Out of line: each asker of a history had the walk of the sources laid out for itself.
    #[cfg(feature = "advanced-history")]
    #[inline(never)]
    pub fn open_global_history_slot(&mut self) {
        #[cfg(feature = "engine-host")]
        {
            self.asks_history();
            self.unhear_nodes();
        }
        self.every.out += 1;
        // It is asked for more than the gets out before it.
        #[cfg(feature = "engine-host")]
        self.every.attempt.rest();
    }

    /// A publisher's history was not asked for, for want of a row: one get of every publisher's is
    /// owed, however many publishers were passed over, numbered or not, since its key reaches each
    /// one's cache and a source that has a row takes nothing of its own again. Until that get ends
    /// the machine holds back what it holds back while one is out, so a history that comes late is
    /// not older than what was delivered: the debt is counted once, by the call that makes it
    /// unless `counted` says the count it was taken up with ([`Self::takes_owed_history`]) is
    /// still held.
    #[cfg(feature = "engine-host")]
    pub(super) fn owe_history(&mut self, counted: bool) {
        if !self.marks.has(Self::HISTORY_OWED) && !counted {
            self.asks_history();
            self.every.out += 1;
        }
        self.marks.set(Self::HISTORY_OWED, true);
    }

    /// Whether the get of the owed history may go out: it may, once no other get of every
    /// publisher's history is out, whose end comes here again. Its get is counted beside the debt's
    /// own count, which its asker gives back once it knows whether the get was taken, so a refused
    /// one lets nothing go.
    #[cfg(feature = "engine-host")]
    pub(super) fn takes_owed_history(&mut self) -> bool {
        let takes = self.marks.has(Self::HISTORY_OWED) && self.every.out == 1;
        if takes {
            self.marks.set(Self::HISTORY_OWED, false);
            self.unheard.set(Self::CUT, false);
            self.every.out = 2;
            #[cfg(feature = "advanced-history")]
            self.unhear_nodes();
            // Every node there is is asked by it.
            if self.marks.take(Self::AWAITS_LATER) {
                self.marks.set(Self::ASKED_LATER, true);
            }
        }
        takes
    }

    /// Stop at the first live sample of each source from here on, and at the first of one whose token was
    /// told gone ([`Self::admit_first`]), the engine's links as `links` says.
    #[cfg(feature = "engine-host")]
    pub(super) fn stop_at_first(&mut self, links: u64) {
        self.marks.set(Self::STOPS_AT_FIRST, true);
        self.links_at_first = links;
    }

    /// The token of `source` was told gone, the last of it or not: past the `last` one the next live
    /// sample of it, or one over the link of the node it is, stops ([`Self::admit_first`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn token_gone(&mut self, source: &SourceKey, last: bool) {
        if let Some((_, state)) = self.sources.get_mut(source) {
            state.tokens_begin_anew();
            state.asking.said.set(SourceState::GONE, last);
        }
    }

    /// Whether the token of `source` was told gone, which its live sample says it is back from: from here
    /// on it is not.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn is_back(&mut self, source: &SourceKey) -> bool {
        (self.sources.get_mut(source)).is_some_and(|(_, state)| {
            let gone = state.asking.said.has(SourceState::GONE);
            state.asking.said.set(SourceState::GONE, false);
            gone
        })
    }

    /// As [`Self::late_source`], for a live sample of `source` that came ahead of its token.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn first_source(&mut self, source: &SourceKey, now_ms: u64) -> Option<SourceTag> {
        let tag = self.late_source(source, now_ms)?;
        let (_, state) = self.sources.tagged_mut(tag)?;
        state.asking.said.set(SourceState::BY_SAMPLE, true);
        Some(tag)
    }

    /// Whether the node that keeps the live `sample` of `source`, the one its link reaches, was asked for none
    /// of its history since that link came up, over which its token may still come ([`is_unasked`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn is_first_of_its_link(
        &mut self,
        source: &SourceKey,
        sample: &Delivery<'_>,
    ) -> bool {
        if let Some((_, unasked)) = self.waits_beside(source, sample) {
            return unasked;
        }
        let every = self.nodes_at_ask;
        (self.sources.get_mut(source))
            .is_some_and(|(_, state)| is_unasked(sample, [state.asked_at_nodes, every]))
    }

    /// Whether the history of `source`, whose token came, is asked for by a get that is out, as a sample
    /// of it came first ([`Self::first_source`]): whoever put that had declared the cache before.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn is_asked_by_sample(&mut self, source: &SourceKey) -> bool {
        (self.sources.get_mut(source))
            .is_some_and(|(_, state)| state.asking.said.has(SourceState::BY_SAMPLE))
    }

    /// The engine's links as they were at [`Self::stop_at_first`].
    #[cfg(feature = "engine-host")]
    pub(super) fn links_at_first(&self) -> u64 {
        self.links_at_first
    }

    /// Admit a live sample a step stopped at ([`Run::stopped_at_first`]), its source's history asked
    /// for by now or not to be.
    #[cfg(feature = "engine-host")]
    pub(super) fn admit_first(&mut self, sample: Delivery<'_>, now_ms: u64) -> Run {
        let stops = self.marks.take(Self::STOPS_AT_FIRST);
        let run = self.admit(sample, Came::Live, now_ms);
        self.marks.set(Self::STOPS_AT_FIRST, stops);
        run
    }

    /// The engine came to reach `nodes` nodes so far, as a get of every publisher's history is
    /// about to be asked: one that comes after is what such a get may wait for.
    #[cfg(feature = "engine-host")]
    pub(super) fn note_nodes(&mut self, nodes: u32) {
        self.nodes_at_ask = nodes;
    }

    /// The get of every publisher's history asked at `noted` ([`Self::note_nodes`]) chose its links once
    /// the engine had come to reach `asked` nodes: one that came between is asked by it, and none is
    /// waited for. Not where the get's end, made within its asking, noted others.
    #[cfg(feature = "engine-host")]
    pub(super) fn every_node_asked(&mut self, noted: u32, asked: u32) {
        if self.nodes_at_ask == noted && asked != noted {
            self.nodes_at_ask = asked;
            self.waits_for_no_node();
        }
    }

    /// What the last [`Self::note_nodes`] noted.
    #[cfg(feature = "engine-host")]
    pub(super) fn nodes_at_ask(&self) -> u32 {
        self.nodes_at_ask
    }

    /// An answer brought a new sample of the source `tag` names, under `key`, at `now_ms`: what a node
    /// that goes leaves held waits for the next a get's time from there, and, where answers fall silent,
    /// what is out for that source and for every publisher's history does, asked for again or not: a cache
    /// may give its values more slowly than an answer falls silent, and each comes new once. Not once its
    /// numbers leave a hole ([`SourceState::leaves_hole`]), which what comes past it does not fill: that
    /// is waited for by one instant, a get's time after the hole was seen, past which only what comes still
    /// is (RFC 6298, section 5.3: the timer begins anew as new data is acknowledged in order).
    #[cfg(feature = "engine-host")]
    fn brought_new(&mut self, tag: SourceTag, key: u64, now_ms: u64) {
        let (silence_ms, patience_ms) = (self.silence_ms, self.patience_ms);
        self.heard_by = now_ms.saturating_add(u64::from(patience_ms));
        self.unheard.set(Self::BRINGS, true);
        if silence_ms == 0 || patience_ms == 0 {
            return;
        }
        let by = self.heard_by as u32;
        let comes_by = |of: Attempt| of.speaks_until(now_ms, (silence_ms, patience_ms), true);
        let mut waited = false;
        if let Some((source, state)) = self.sources.tagged_mut(tag) {
            waited = state.waited(source);
            if matches!(source, SourceKey::Sequenced(_)) {
                state.went.set(SourceState::BRINGS, true);
                if !waited && self.held.is_some_and(|held| state.leaves_hole(&held, key)) {
                    state.went.set(SourceState::WAITED, true);
                    state.asking.over = by;
                }
            }
            // A hole just seen is waited for by `by` too.
            if waited {
                state.asking.over = no_sooner(comes_by(state.asking.attempt), state.asking.over);
            } else if state.asking.out != 0 {
                state.asking.over = by;
                #[cfg(feature = "advanced-history")]
                if matches!(source, SourceKey::Sequenced(_)) {
                    state.asking.said.set(SourceState::PUT_OFF, false);
                }
            }
            if state.asking.owes() == Owes::ANSWER {
                state.asking.speak(now_ms, silence_ms);
            }
        }
        if self.every.owes() == Owes::ANSWER {
            self.every.over = if waited {
                no_sooner(comes_by(self.every.attempt), self.every.over)
            } else {
                by
            };
            self.every.speak(now_ms, silence_ms);
        }
    }

    /// The node of the source `tag` names has one cache alone to answer with, or it is not known to
    /// (`alone`): read at the first sample of an answer ([`Run::begins`]), as every declaration the node
    /// made before it answered came before that.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn note_alone(&mut self, tag: SourceTag, alone: bool) {
        if let Some((_, state)) = self.sources.tagged_mut(tag) {
            state.links.set(SourceState::ALONE, alone);
        }
    }

    /// The source `tag` names.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn source_at(&mut self, tag: SourceTag) -> Option<SourceKey> {
        (self.sources.tagged_mut(tag)).map(|(source, _)| source.clone())
    }

    /// Each get of the subscriber waits `patience_ms` on its last answer.
    #[cfg(feature = "engine-host")]
    pub(super) fn waits_for(&mut self, patience_ms: u32) {
        self.patience_ms = patience_ms;
    }

    /// The get of every publisher's history finds no node, or lost one before it answered: it is
    /// asked again once another comes, however long that takes, as nobody answered for what the
    /// node holds. A timestamped source holds back what came of it meanwhile, and the answer is the
    /// millisecond until when: its publishers of one node answer one after another, so with it handed
    /// on what the later ones hold would come behind it. No longer than the get that was cut would
    /// have waited on the last answer that brought a new one, as a node that comes later than that may
    /// be another, and each that comes brings the same again: past that it goes on at this walk's end,
    /// the history counted as one that came short.
    #[cfg(feature = "engine-host")]
    pub(super) fn await_node(&mut self, now_ms: u64) -> Option<u64> {
        self.marks.set(Self::AWAITS_NODE, true);
        let by = self.heard_by.max(now_ms);
        let mut waits = false;
        let mut slot = 0;
        while let Some((_, source, state)) = self.sources.next_held(&mut slot) {
            if matches!(source, SourceKey::Timestamped(_))
                && matches!(
                    state.asking.owes(),
                    Owes::NOTHING | Owes::ANSWER | Owes::EVERY
                )
                && state.behind(source.order(), true)
                && (state.held.len() != 0 || state.let_go_from().is_some())
            {
                // What it waited for every publisher's to bring is asked of that node too.
                state.waits_for_every_no_more();
                state.asking.owe(Owes::NODE);
                state.asking.over = by as u32;
                state.asking.out += 1;
                waits = true;
            }
        }
        if waits {
            self.note_owed(by as u32);
        }
        waits.then_some(by)
    }

    /// A get of a history lost its node before it answered, at `now_ms`: the history comes short unless
    /// a node comes to ask it of ([`Self::wait_ends`]), and the answer is the millisecond by when, past
    /// `now_ms` by what a get waits for. None where it is asked for again already, or is counted.
    #[cfg(feature = "engine-host")]
    #[cold]
    pub(super) fn history_cut(&mut self, now_ms: u64) -> Option<u64> {
        let waits = self.marks.has(Self::AWAITS_NODE) && !self.marks.has(Self::HISTORY_OWED);
        if !waits || self.unheard.has(Self::UNHEARD) {
            return None;
        }
        self.unheard.set(Self::CUT, true);
        let by = (now_ms as u32).wrapping_add(self.patience_ms);
        self.cut_by = by;
        self.note_owed(by);
        Some(instant(by, now_ms))
    }

    /// Whether the history that was cut short is to be counted: once the time of it is come at
    /// `now_ms`, or, by `room`'s word, no node comes any more. One that is not over is noted again.
    #[cfg(feature = "engine-host")]
    pub(super) fn cut_ends(&mut self, now_ms: u64, room: RoomWord) -> bool {
        if !self.unheard.has(Self::CUT) {
            return false;
        }
        let over = room == RoomWord::Over || is_come(self.cut_by, now_ms);
        if !over {
            self.note_owed(self.cut_by);
        }
        over
    }

    /// The millisecond the subscriber is to be told by of what waits for a node yet, as its engine tells
    /// once, and the end of any get may be what it told of. None where nothing does.
    #[cfg(feature = "engine-host")]
    pub(super) fn wait_ends(&self, now_ms: u64) -> Option<u64> {
        let by = self
            .recoveries_owed
            .filter(|_| self.marks.has(Self::AWAITS_NODE))?;
        Some(instant(by, now_ms))
    }

    /// A get of every publisher's history ran out of its time: the next node that comes is asked, of
    /// it alone, as the one that said nothing may be the one that comes back. Once, and not where
    /// every node is to be asked as one comes ([`Self::await_node`]).
    #[cfg(feature = "engine-host")]
    pub(super) fn await_later(&mut self) {
        let done = Marks(Self::ASKED_LATER.0 | Self::AWAITS_NODE.0);
        self.marks.set(Self::AWAITS_LATER, !self.marks.has(done));
    }

    /// Whether a node that comes from now on is asked ([`Self::await_later`]).
    #[cfg(feature = "engine-host")]
    pub(super) fn awaits_later(&self) -> bool {
        self.marks.has(Self::AWAITS_LATER)
    }

    /// The nodes that came were asked: none that comes after is.
    #[cfg(feature = "engine-host")]
    pub(super) fn later_asked(&mut self) {
        self.marks.set(Self::AWAITS_LATER, false);
        self.marks.set(Self::ASKED_LATER, true);
    }

    /// Whether a node the links of the session's opening come to is still to be asked its history as
    /// it comes: nothing is held back for it until then, as the nodes reached are asked already.
    #[cfg(feature = "engine-host")]
    pub(super) fn await_opening(&mut self, awaited: bool) {
        self.marks.set(Self::AWAITS_OPENING, awaited);
    }

    /// What [`Self::await_opening`] last noted.
    #[cfg(feature = "engine-host")]
    pub(super) fn awaits_opening(&self) -> bool {
        self.marks.has(Self::AWAITS_OPENING)
    }

    /// Whether a history waits for a node to ask ([`Self::await_node`]).
    #[cfg(feature = "engine-host")]
    pub(super) fn awaits_node(&self) -> bool {
        self.marks.has(Self::AWAITS_NODE)
    }

    /// There is a node to ask for the history that waited for one: it is owed from here, so what is
    /// live is held back for it.
    #[cfg(feature = "engine-host")]
    pub(super) fn node_came(&mut self) {
        if self.marks.has(Self::AWAITS_NODE) {
            self.owe_history(false);
            self.waits_for_no_node();
        }
    }

    /// No history waits for a node: what each source held back for one waits for the history that is
    /// asked or owed from here.
    #[cfg(feature = "engine-host")]
    fn waits_for_no_node(&mut self) {
        if !self.marks.take(Self::AWAITS_NODE) {
            return;
        }
        self.unheard.set(Self::CUT, false);
        let mut slot = 0;
        while let Some((_, source, state)) = self.sources.next_held(&mut slot) {
            if matches!(source, SourceKey::Timestamped(_)) && state.asking.owes() == Owes::NODE {
                state.asking.owe(Owes::NOTHING);
                let _ = state.one_less();
            }
        }
    }

    /// Whether the source `tag` names is ordered by time.
    #[cfg(feature = "engine-host")]
    pub(super) fn is_timestamped(&mut self, tag: SourceTag) -> bool {
        (self.sources.tagged_mut(tag))
            .is_some_and(|(key, _)| matches!(key, SourceKey::Timestamped(_)))
    }

    /// The history the subscriber asked for came short of a node nothing says which: what came of any
    /// source may be that one's ([`Self::count_owed`]).
    #[cfg(feature = "engine-host")]
    pub(super) fn count_unheard(&mut self) {
        self.count_unheard_where(None);
    }

    /// The history of the source `tag` names alone came short, whatever came of another.
    #[cfg(feature = "engine-host")]
    fn count_unheard_of(&mut self, tag: SourceTag) {
        let came = self.came_of(tag);
        self.count_owed(came);
    }

    /// Every publisher's history came short of the node of the source `tag` names, which owes it for all
    /// its sources: what tells of one of them tells nothing of another that does not.
    #[cfg(feature = "engine-host")]
    fn count_unheard_by(&mut self, tag: SourceTag) {
        if let Some(of) = (self.sources.tagged_mut(tag)).map(|(source, _)| source.clone()) {
            self.count_unheard_where(Some(&of));
        }
    }

    /// The history came short: what came of every source, or of those of the node of `of` alone, is what
    /// it is counted by ([`Self::count_owed`]).
    #[cfg(feature = "engine-host")]
    #[cold]
    #[inline(never)]
    fn count_unheard_where(&mut self, of: Option<&SourceKey>) {
        let (held, mut came, mut slot) = (self.held, CameOf::Nothing, 0);
        while let Some((_, source, state)) = self.sources.next_held(&mut slot) {
            if of
                .is_none_or(|of| wz_session_core::peer_target::names_node(source.node(), of.node()))
            {
                came = came.max(state.owes(source, held.as_ref()));
            }
        }
        // A node nothing names may be another than those all of whose histories came.
        if of.is_none() && came == CameOf::Whole {
            came = CameOf::Nothing;
        }
        self.count_owed(came);
    }

    /// The history a get asked for came short: of the source `of` names, or of every publisher's.
    #[cfg(feature = "engine-host")]
    fn count_short(&mut self, of: Option<SourceTag>) {
        match of {
            Some(tag) => self.count_unheard_of(tag),
            None => self.count_unheard(),
        }
    }

    /// What came of the source `tag` names, whose node owes its history the end of its answer: its
    /// numbers, if it has any, are among those that are to tell from here on ([`Self::numbers_tell`]).
    #[cfg(feature = "engine-host")]
    pub(super) fn came_of(&mut self, tag: SourceTag) -> CameOf {
        let held = self.held;
        (self.sources.tagged_mut(tag)).map_or(CameOf::Nothing, |(source, state)| {
            state.owes(source, held.as_ref())
        })
    }

    /// The history asked for came short of nodes that `came` says all of that came of: counted as
    /// [`Counted::owed`] says.
    #[cfg(feature = "engine-host")]
    #[cold]
    #[inline(never)]
    pub(super) fn count_owed(&mut self, came: CameOf) {
        self.unheard.set(Self::CUT, false);
        let counted = match self.unheard {
            stands if !stands.has(Self::UNHEARD) => Counted::Nothing,
            stands if stands.has(Self::TOLD) => Counted::TakenBack,
            stands if stands.has(Self::NUMBERED) => Counted::UntilTold,
            _ => Counted::ForGood,
        };
        let (counted, more) = counted.owed(came);
        if more {
            self.lost = self.lost.saturating_add(1);
            self.unheard.set(Self::BRINGS, false);
        }
        self.unheard.set(Self::UNHEARD, counted != Counted::Nothing);
        self.unheard.set(Self::TOLD, counted == Counted::TakenBack);
        self.unheard
            .set(Self::NUMBERED, counted == Counted::UntilTold);
        #[cfg(feature = "advanced-history")]
        if counted == Counted::UntilTold {
            self.told_already();
        }
    }

    /// The numbers of each source that owes the history which came short and was heard live since it was
    /// asked for told already what they are to tell: nothing is waited for to say so.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn told_already(&mut self) {
        let mut slot = 0;
        while let Some((_, source, state)) = self.sources.next_held(&mut slot) {
            let told = state.went.has(SourceState::UNHEARD)
                && state.links.has(SourceState::TELLS)
                && state.asking.said.has(SourceState::TOLD_LIVE);
            if told {
                let source = source.clone();
                self.numbers_tell(&source);
            }
        }
    }

    /// The numbers of `source` told what the history that came short left out of it, or that it left
    /// out nothing: of what was before its first sample once an answer reached that alone
    /// ([`SourceState::TELLS`]), the one counted for it staying once no get is out that may bring one.
    #[cfg(feature = "engine-host")]
    pub(super) fn numbers_tell(&mut self, source: &SourceKey) {
        if !self.unheard.has(Self::NUMBERED) {
            return;
        }
        let out = self.every.out;
        let Some((_, state)) = self.sources.get_mut(source) else {
            return;
        };
        if !state.links.has(SourceState::TELLS) {
            // No answer is to come that tells what was before its first.
            if state.went.has(SourceState::UNHEARD) && out == 0 && state.asking.out == 0 {
                self.unheard.set(Self::NUMBERED, false);
            }
            return;
        }
        if !state.went.take(SourceState::UNHEARD) {
            return;
        }
        let mut slot = 0;
        while let Some((_, _, state)) = self.sources.next_held(&mut slot) {
            if state.went.has(SourceState::UNHEARD) {
                return;
            }
        }
        self.unheard.set(Self::NUMBERED, false);
        self.unheard.set(Self::TOLD, true);
        match self.lost.checked_sub(1) {
            Some(lost) => self.lost = lost,
            None => self.unheard.set(Self::TOLD_SINCE, true),
        }
    }

    /// Whether one is to be taken off the count [`Self::take_unattributed_losses`] gave its host, once:
    /// kept through the asks and the losses noted before it is read, as a walk reads it at its end.
    #[cfg(feature = "engine-host")]
    pub(super) fn takes_back(&mut self) -> bool {
        self.unheard.take(Self::TOLD_SINCE)
    }

    /// The live `sample` follows the last one handed on of its source, whose history came short: it
    /// left out nothing.
    #[cfg(feature = "engine-host")]
    #[cold]
    fn note_following(&mut self, sample: &Delivery<'_>) {
        let Some((source @ SourceKey::Sequenced(_), key)) = ordered_by(sample) else {
            return;
        };
        let follows = (self.sources.get_mut(&source)).is_some_and(|(_, state)| {
            (state.last_sn()).is_some_and(|last| sn_of(key) == last.wrapping_add(1))
        });
        if follows {
            self.numbers_tell(&source);
        }
    }

    /// A history is about to be asked for: another than the last where no get of that is out, so it is
    /// counted of its own if it comes short.
    #[cfg(feature = "engine-host")]
    fn asks_history(&mut self) {
        if self.unheard.0 == 0 || self.every.out != 0 {
            return;
        }
        let mut slot = 0;
        while let Some((_, source, state)) = self.sources.next_held(&mut slot) {
            let hole = matches!(source, SourceKey::Sequenced(_)) && state.delivers();
            if state.asking.out != 0 && !hole {
                return;
            }
        }
        slot = 0;
        while let Some((_, _, state)) = self.sources.next_held(&mut slot) {
            // What was before its first is counted by the one that stands.
            if state.went.take(SourceState::UNHEARD) {
                state.links.set(SourceState::TELLS, true);
            }
        }
        self.unheard.0 &= Self::TOLD_SINCE.0;
    }

    /// A get is asked, for a history or for a hole.
    #[cfg(feature = "engine-host")]
    fn note_get(&mut self) {
        let repeats = self.unheard.has(Self::ASKED);
        self.unheard.set(Self::REPEATS, repeats);
        self.unheard.set(Self::ASKED, true);
    }

    /// The get last noted ([`Self::note_get`]), of what `of` names as [`Self::asked`] does, asked nobody, so
    /// none brings what another does for it, and its end, which was walked, was no answer of the source's
    /// node: that said as much before it of what is before its first as it does now, `told`.
    #[cfg(feature = "engine-host")]
    pub(super) fn asked_nobody(&mut self, of: Option<SourceTag>, told: bool) {
        let before = self.unheard.has(Self::REPEATS);
        self.unheard.set(Self::ASKED, before);
        if let Some((_, state)) = of.and_then(|tag| self.sources.tagged_mut(tag)) {
            state.links.set(SourceState::TELLS, told);
        }
    }

    /// Whether the numbers of the source `of` names tell all that is missing of it
    /// ([`SourceState::TELLS`]).
    #[cfg(feature = "engine-host")]
    pub(super) fn tells(&mut self, of: Option<SourceTag>) -> bool {
        of.and_then(|tag| self.sources.tagged_mut(tag))
            .is_some_and(|(_, state)| state.links.has(SourceState::TELLS))
    }

    /// Count the asking of a get of the source `tag` names beside the get's own count, so a get
    /// that ends as it is asked gives up no hole before its asker knows why: given back by
    /// [`Self::recovery_ended`], or kept by [`Self::owe_recovery`] or [`Self::owe_to_node`].
    #[cfg(feature = "engine-host")]
    pub(super) fn count_asking(&mut self, tag: SourceTag) {
        if let Some((_, state)) = self.sources.tagged_mut(tag) {
            state.asking.out += 1;
        }
    }

    /// The instant a recovery get of the source `tag` names is over at, about to be asked for one that
    /// would be at `by_ms`. While the source's first samples are held back it is no later than the
    /// first such get's: every live sample asks one more for as long as a get of every publisher's
    /// history is out, and the samples would wait for the end of the last of them.
    #[cfg(feature = "engine-host")]
    pub(super) fn first_by(&mut self, tag: SourceTag, by_ms: u64) -> u64 {
        let Some((_, state)) = self.sources.tagged_mut(tag) else {
            return by_ms;
        };
        if state.delivers() || state.held.len() == 0 {
            return by_ms;
        }
        if !state.marks.has(SourceState::ASKED_FIRST) {
            state.marks.set(SourceState::ASKED_FIRST, true);
            return by_ms;
        }
        no_later(by_ms, state.asking.over)
    }

    /// A get of the source `of` names, or of every publisher's history for none, is about to be asked
    /// at `now_ms`, over at `by_ms`, of an engine that came to reach `nodes` nodes so far (read for a
    /// source alone) and takes an answer for silent once it said nothing for `silence_ms`, zero for one
    /// that takes none so: the instant it is over at, which is the first get's for one that asks again.
    #[cfg(feature = "engine-host")]
    pub(super) fn note_asking(
        &mut self,
        of: Option<SourceTag>,
        by_ms: u64,
        nodes: u32,
        (now_ms, silence_ms): (u64, u32),
    ) -> u64 {
        self.silence_ms = silence_ms;
        self.note_get();
        // The instant the gets are over at, and how often they were asked.
        let (by_ms, over, attempt) = match of {
            Some(tag) => {
                let Some((source, state)) = self.sources.tagged_mut(tag) else {
                    return by_ms;
                };
                #[cfg(feature = "advanced-history")]
                {
                    if matches!(source, SourceKey::Timestamped(_)) {
                        let lone = state.noted().is_none();
                        state.went.set(SourceState::LONE_GET, lone);
                    }
                    let again = state.asking.attempt.step() != 0 || state.asks_hole(source);
                    state.waits_anew(source, now_ms, self.patience_ms, again);
                }
                let waited = state.waited(source);
                #[cfg(feature = "advanced-history")]
                let put_off = matches!(source, SourceKey::Sequenced(_))
                    && state.asking.said.take(SourceState::PUT_OFF);
                #[cfg(not(feature = "advanced-history"))]
                let put_off = true;
                let by_ms = match state.asking.attempt.step() {
                    0 if !waited => by_ms,
                    // What the history's words that brought nothing new had it wait past that is
                    // its own, but for a silence and, asked once more after it, twice that.
                    0 if put_off => {
                        let by_ms = no_later(by_ms, state.asking.over);
                        let twice = now_ms.saturating_add(3 * u64::from(silence_ms));
                        no_later(by_ms, no_sooner(twice, self.heard_by as u32))
                    }
                    _ => no_later(by_ms, state.asking.over),
                };
                (state.asking.over, state.asked_at_nodes) = (by_ms as u32, nodes);
                // One more get of a source beside others that are out is no word of theirs.
                if silence_ms == 0 || state.asking.owes() != Owes::NOTHING {
                    return by_ms;
                }
                state.asking.owe(Owes::ANSWER);
                state.asking.silent =
                    silent_after(now_ms, silence_ms, state.asking.attempt, state.asking.over);
                (by_ms, state.asking.over, state.asking.attempt)
            }
            None => {
                #[cfg(feature = "advanced-history")]
                self.asks_anew(now_ms);
                if silence_ms == 0 {
                    return by_ms;
                }
                let by_ms = if self.every.attempt.step() == 0 {
                    by_ms
                } else {
                    no_later(by_ms, self.every.over)
                };
                let over = by_ms as u32;
                let silent = silent_after(now_ms, silence_ms, self.every.attempt, over);
                (self.every.over, self.every.silent) = (over, silent);
                self.every.owe(Owes::ANSWER);
                (by_ms, over, self.every.attempt)
            }
        };
        // One that speaks may be silent sooner, and tells nobody of it.
        self.note_owed(silent_after(now_ms, silence_ms, attempt.before(), over));
        by_ms
    }

    /// A get went out: of the source `of` names, or of every publisher's history for none.
    #[cfg(feature = "engine-host")]
    pub(super) fn asked(&mut self, of: Option<SourceTag>) {
        match of.map(|tag| self.sources.tagged_mut(tag)) {
            Some(Some((_, state))) => state.asking.attempt.asked(),
            Some(None) => {}
            None => self.every.attempt.asked(),
        }
    }

    /// The number of the need a get asked now is of, as [`Self::asked`] names its kind: what its tag
    /// keeps and [`Self::takes_end`] reads.
    #[cfg(feature = "engine-host")]
    pub(super) fn need_of(&mut self, of: Option<SourceTag>) -> u8 {
        match of.map(|tag| self.sources.tagged_mut(tag)) {
            Some(row) => row.map_or(0, |(_, state)| state.asking.attempt.need()),
            None => self.every.attempt.need(),
        }
    }

    /// The end `end` of a get of the need `need`, of the kind [`Self::asked`] names, as the machine takes
    /// it: not one of a need that is over, nor one another get of the need answers for. An answer whole by
    /// itself has a hole where it began past what came before it, though nothing was lost of it. An answer ends its need, however many gets of it are out. In a session whose
    /// answers fall silent a source whose own get was answered waits for no other's: the history of
    /// every publisher is out for as long as one node of them all is not heard to the end.
    #[cfg(feature = "engine-host")]
    pub(super) fn takes_end(
        &mut self,
        of: Option<SourceTag>,
        need: u8,
        end: GetOutcome,
        now_ms: u64,
    ) -> Option<GetOutcome> {
        #[cfg(not(feature = "advanced-history"))]
        let _ = now_ms;
        #[cfg(feature = "advanced-history")]
        let another_speaks = self.another_speaks(of, end, now_ms);
        #[cfg(feature = "advanced-history")]
        let end =
            if !another_speaks && self.losses.take(Self::LET_GO) && end == GetOutcome::Answered {
                GetOutcome::HOLED_EARLIER
            } else {
                end
            };
        // What one out of its time left is its second's, a hole of it among that.
        let short = end.short();
        let holed = short.has(ShortOf::HOLED) && !short.has(ShortOf::TIMED_OUT);
        let Some(tag) = of else {
            if self.every.attempt.need() != need {
                return None;
            }
            #[cfg(feature = "advanced-history")]
            if !another_speaks {
                self.note_ends(None, end);
            }
            let debt = u16::from(self.marks.has(Self::HISTORY_OWED));
            let left = holed && self.every.attempt.step() != 0;
            let takes = self.every.settle(debt, end, left);
            #[cfg(feature = "link-history-gate")]
            if self.every.attempt.need() != need {
                self.links_asked = 0;
            }
            return takes.map(|_| end);
        };
        let watched = self.silence_ms != 0;
        #[cfg(feature = "advanced-history")]
        if !another_speaks
            && (self.sources.tagged_mut(tag))
                .is_some_and(|(_, state)| state.asking.attempt.need() == need)
        {
            self.note_ends(of, end);
        }
        let Some((source, state)) = self.sources.tagged_mut(tag) else {
            return Some(end);
        };
        let is_numbered = matches!(source, SourceKey::Sequenced(_));
        if state.asking.attempt.need() != need {
            return None;
        }
        if watched
            && matches!(
                end,
                GetOutcome::Answered | GetOutcome::HOLED | GetOutcome::HOLED_EARLIER
            )
        {
            state.marks.set(SourceState::GOES_ON, true);
        }
        let out = usize::from(state.asking.out);
        // What it left is asked for at once, but for a hole the get beside it may fill.
        let left = holed
            && state.asking.attempt.step() != 0
            && (!is_numbered || !state.delivers() || state.went.has(SourceState::BRINGS));
        let takes = state.asking.settle(0, end, left);
        if takes.is_some_and(|counted| counted != out) {
            state.asking.owe(Owes::NOTHING);
        }
        takes.map(|_| end)
    }

    /// Whether the engine takes an answer that says nothing for silent, so what is not whole is asked
    /// for again as it falls silent and not at the end of its get's time.
    #[cfg(feature = "engine-host")]
    pub(super) fn is_watching(&self) -> bool {
        self.silence_ms != 0
    }

    /// The instant past `now_ms` the first get watched may fall silent at or the first owed is given
    /// up at, for an engine to tell the subscriber by; `None` where no answer falls silent.
    #[cfg(feature = "engine-host")]
    pub(super) fn told_by(&self, now_ms: u64) -> Option<u64> {
        let by = self.recoveries_owed.filter(|_| self.is_watching())?;
        Some(instant(by, now_ms))
    }

    /// Whether the gets of every publisher's history that are out fell silent by `now_ms`: `None`
    /// where none is watched or one may say more, its instant noted. Those asked for more than one
    /// need are given up for the one asked now, which asks for all of them.
    #[cfg(feature = "engine-host")]
    pub(super) fn silent_every(&mut self, now_ms: u64) -> Option<EverySilent> {
        let debt = u16::from(self.marks.has(Self::HISTORY_OWED));
        if self.every.out <= debt || self.every.owes() != Owes::ANSWER {
            return None;
        }
        let (over, silent) = (self.every.over, self.every.silent);
        if !is_come(silent, now_ms) {
            self.note_owed(silent);
            return None;
        }
        // One of every node's asks for a link's too.
        #[cfg(feature = "link-history-gate")]
        {
            self.links_asked = 0;
        }
        if is_come(over, now_ms) {
            self.every.owe(Owes::NOTHING);
            self.every.attempt.over();
            self.every.out = debt + 1;
            return Some(EverySilent::Over);
        }
        self.every.silenced(debt);
        self.unheard.set(Self::BRINGS, false);
        self.every.out += 2;
        Some(EverySilent::Ask)
    }

    /// The answer the source `tag` names waits for fell silent ([`Owed::Silent`]): what is asked
    /// at this, counted. The gets of more than one need are given up for it, as
    /// [`Self::silent_every`] gives up every publisher's.
    #[cfg(feature = "engine-host")]
    pub(super) fn asks_silent(&mut self, tag: SourceTag, bounded: bool) -> Option<AskedMore> {
        let (source, state) = self.sources.tagged_mut(tag)?;
        if matches!(source, SourceKey::Sequenced(_)) {
            state.went.set(SourceState::BRINGS, false);
        }
        state.asking.silenced(0);
        state.asking.out += 1;
        let asked = self.asked_more(tag, bounded);
        if let (Some(AskedMore::Nothing), Some((_, state))) = (&asked, self.sources.tagged_mut(tag))
        {
            state.asking.attempt.left_by_the_others();
            state.asking.out = 1;
            state.marks.set(SourceState::GOES_ON, true);
        }
        asked
    }

    /// An answer to a get is about to be walked: whether that is a source's `own`, not of every publisher's
    /// history, and whether something the get is asked for was lost since its answer before (`lost`), or was
    /// not given with an error said of it (`refused`). The loss stays until a sample comes, as an answer may
    /// bring none.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    pub(super) fn note_answer(
        &mut self,
        own: bool,
        lost: wz_session_core::reply_sink::LostBefore,
        refused: bool,
    ) {
        use wz_session_core::reply_sink::LostBefore;
        self.losses.set(Self::OWN, own);
        if refused {
            self.losses.set(Self::REFUSED, true);
        }
        if lost == LostBefore::OfResponder && !own && !refused {
            self.history.set(Self::LOSS_OF_ONE, true);
        } else if lost != LostBefore::Nothing || refused {
            self.losses
                .set(if own { Self::OWN_LOSS } else { Self::LOSS }, true);
        }
    }

    /// How many gets of every publisher's history, or of a node's, are out.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn every_out(&self) -> usize {
        let debt = u16::from(self.marks.has(Self::HISTORY_OWED));
        usize::from(self.every.out.saturating_sub(debt))
    }

    /// An answer to every publisher's history brings a sample of `source`: whether something was lost since
    /// the last one it brought of that source, and whether that stays so past this one. A loss names no
    /// source, so it is each one's, or each one's of its node's where that is known, until an answer brings
    /// the next of it; and while another such get is out the next may be that one's.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    #[cold]
    #[inline(never)]
    fn follows_loss(&mut self, source: &SourceKey) -> (bool, bool) {
        let met = self.sources.get_mut(source);
        let met = met.map(|(slot, state)| (slot, state.links.has(SourceState::LOST)));
        let (of_any, of_one) = (
            self.losses.take(Self::LOSS),
            self.history.take(Self::LOSS_OF_ONE),
        );
        if of_any {
            self.losses.set(Self::LOST, true);
        }
        // The first of a source may follow any loss there was of its node's, which may be known by another
        // source of it.
        let mut before = self.losses.has(Self::LOST);
        let (mut slot, one_lost) = (0, self.history.has(Self::LOST_OF_ONE));
        while let Some((tag, beside, state)) = self.sources.next_held(&mut slot) {
            if of_any && matches!(beside, SourceKey::Timestamped(_)) {
                // Another node may have kept a sample of it, lost past its own node's answer.
                state.marks.set(SourceState::WENT_WHOLE, false);
            }
            if met.is_some_and(|(own, _)| own == tag.slot()) {
                continue;
            }
            let of_its_node =
                wz_session_core::peer_target::names_node(beside.node(), source.node());
            if of_any || of_one && of_its_node {
                state.links.set(SourceState::LOST, true);
            }
            before |= one_lost && of_its_node;
        }
        if of_one {
            self.history.set(Self::LOST_OF_ONE, true);
        }
        let before = met.map_or(before, |(_, before)| before);
        (of_any || of_one || before, before && self.every_out() > 1)
    }

    /// Whether an answer, to a get of the source's `own` or of every publisher's history, begins with the
    /// sample of `source` under `key` past what came of that before. One begins with the oldest its cache
    /// keeps, or with the one it was asked from, so nothing tells then of what lay between, which the cache
    /// let go of since: the answer has a hole there, whole as it is by itself ([`Self::takes_end`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    #[inline(never)]
    fn begins_past(&mut self, source: &SourceKey, key: u64, own: bool) -> bool {
        let speaks = if own {
            SourceState::OWN_SPEAKS
        } else {
            SourceState::SPEAKS
        };
        let (Some(held), SourceKey::Timestamped(_)) = (self.held, source) else {
            return false;
        };
        let past = (self.sources.get_mut(source)).is_some_and(|(_, state)| {
            !state.links.has(speaks) && held.begins_past(&state.held, key)
        });
        if past {
            self.losses.set(Self::LET_GO, true);
        }
        past
    }

    /// The answer this step was handed, of the source `tag` names, is admitted again ([`Handed::Again`]):
    /// what was lost before it still was.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    #[cold]
    fn comes_again(&mut self, tag: SourceTag) {
        let own = self.losses.has(Self::OWN);
        let after = self.sources.tagged_mut(tag).is_some_and(|(_, state)| {
            let after = state.links.has(SourceState::AFTER_LOSS);
            if after && !own {
                state.links.set(SourceState::LOST, true);
            }
            after
        });
        if own && after {
            self.losses.set(Self::OWN_LOSS, true);
        }
    }

    /// Every publisher's history is about to be asked for: what was lost of the gets before says nothing of
    /// it, where none is out.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn asks_anew(&mut self, now_ms: u64) {
        let alone = self.every_out() <= 1;
        if alone {
            self.losses.set(Self::LOSS_OR_LOST, false);
            self.history.set(Self::LOSS_OR_LOST_OF_ONE, false);
        }
        let again = self.every.attempt.step() != 0;
        let mut slot = 0;
        while let Some((_, source, state)) = self.sources.next_held(&mut slot) {
            state.waits_anew(source, now_ms, self.patience_ms, again);
            if alone {
                state.links.set(SourceState::LOST, false);
                state.links.set(SourceState::SPEAKS, false);
            }
        }
    }

    /// Whether the get that ended as `end` says at `now_ms`, of the source `of` names or of every publisher's
    /// history, leaves another of its kind amid its answer: a get is out of its time a get's time after its
    /// last answer, so a sample that came within that is another's, which its end says nothing of. A new
    /// one says so, and of a need asked again any, as each of those alone has it over later
    /// ([`Attempt::speaks_until`]).
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn another_speaks(&mut self, of: Option<SourceTag>, end: GetOutcome, now_ms: u64) -> bool {
        let (out, attempt, over) = match of {
            Some(tag) => {
                (self.sources.tagged_mut(tag)).map_or((0, Attempt::NEW, 0), |(_, state)| {
                    (
                        usize::from(state.asking.out),
                        state.asking.attempt,
                        state.asking.over,
                    )
                })
            }
            None => (self.every_out(), self.every.attempt, self.every.over),
        };
        let heard = self.heard_by > now_ms
            || self.silence_ms != 0 && attempt.step() != 0 && !is_come(over, now_ms);
        end == GetOutcome::TIMED_OUT && out > 1 && heard
    }

    /// The get that is over, of the source `of` names or of every publisher's history, ended as `end` says:
    /// each source it brought a sample of has none after its last one, where nothing was lost past that
    /// and no other get may have brought it.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn note_ends(&mut self, of: Option<SourceTag>, end: GetOutcome) {
        let every = of.is_none();
        let (loss, speaks) = if every {
            (Self::LOSS, SourceState::SPEAKS)
        } else {
            (Self::OWN_LOSS, SourceState::OWN_SPEAKS)
        };
        let lost = self.losses.take(loss) | (every && self.history.take(Self::LOSS_OF_ONE));
        let heard = !lost
            && matches!(end, GetOutcome::Answered | GetOutcome::HOLED_EARLIER)
            && (!every || self.every_out() <= 1);
        let mut slot = 0;
        while let Some((tag, source, state)) = self.sources.next_held(&mut slot) {
            if of.is_some_and(|of| of != tag) {
                continue;
            }
            // Its cache gave all it has, so nothing is before its first.
            let numbered = matches!(source, SourceKey::Sequenced(_));
            if heard && !every && numbered && !state.asks_hole(source) {
                state.links.set(SourceState::TELLS, true);
            }
            let ends =
                state.links.take(speaks) && heard && !(every && state.links.has(SourceState::LOST));
            if ends && !state.links.has(SourceState::ENDS) {
                state.links.set(SourceState::ENDS, true);
                state.links.set(SourceState::MENDED, true);
            }
        }
    }

    /// Whether the answers that came, each of which may have lost something, brought all there is of the
    /// history of the source `of` names, or of every one they brought a sample of: `Some(true)` where one
    /// answer or another lost nothing right before each sample, nor after the last, so nothing lies
    /// between two that came. `None` where that says nothing: none of it is held, or some went on or was
    /// let go of. What went on whole ([`SourceState::WENT_WHOLE`]) leaves the others' to say so, and
    /// `Some(false)` where they say nothing: no end was heard that tells of a node all of whose answer was
    /// lost. And whether the last answer said it of a place none had before.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn history_told(&mut self, of: Option<SourceTag>) -> (Option<bool>, bool) {
        let Some(held) = self.held else {
            return (None, false);
        };
        let (mut told, mut went, mut mended, mut slot) = (None, None, false, 0);
        while let Some((tag, source, state)) = self.sources.next_held(&mut slot) {
            let came = state.delivers() || state.held.len() != 0;
            if !came || of.is_some_and(|of| of != tag) {
                continue;
            }
            mended |= state.links.take(SourceState::MENDED);
            let timed = matches!(source, SourceKey::Timestamped(_));
            if timed && state.marks.has(SourceState::WENT_WHOLE) {
                went = Some(false);
                continue;
            }
            let left = timed && state.went.has(SourceState::LEFT_ANSWER);
            if state.delivers() || state.untold != 0 || left {
                return (None, mended);
            }
            let whole = match held.all_answered(&state.held, source.order()).0 {
                crate::advanced_cache::records::Answered::Not => continue,
                said => {
                    said == crate::advanced_cache::records::Answered::Linked
                        && state.links.has(SourceState::ENDS)
                }
            };
            told = Some(whole && told.unwrap_or(true));
        }
        (told.or(went), mended)
    }

    /// What a history's get is asked from. Of the source `of` names whose rest is asked for
    /// ([`Self::next_rest`]), the time past the last of it. Of a history asked for again, of that source or
    /// of each that the answers of every node, or of the one a `link` reaches, brought, the words
    /// ([`from_word`](wz_session_core::selector_params::from_word)) of the last sample up to which they left
    /// nothing out. What an answer lost it loses again where a socket is full, as that is at the same place of
    /// each: one that begins where those before were whole to has its loss further on (as a sender goes back
    /// to the first not acknowledged, RFC 6582). One that is whole is named too, or its answer would take
    /// the room of the others': one the get has no room to name is answered from its first. None is the
    /// first time, and once more before the history is given up.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    #[cold]
    #[inline(never)]
    pub(super) fn asks_from(
        &mut self,
        of: Option<SourceTag>,
        link: bool,
    ) -> super::plans::AsksFrom {
        let mut from = super::plans::AsksFrom::default();
        let again = match of.map(|tag| self.sources.tagged_mut(tag)) {
            Some(row) => row.is_some_and(|(source, state)| {
                if matches!(source, SourceKey::Timestamped(_)) {
                    from.since = state.asks_since();
                }
                state.asking.attempt.step() != 0
            }),
            None if link => !self.unheard.has(Self::BRINGS),
            None => self.every.attempt.step() != 0,
        };
        if !again || from.since.is_some() || Self::is_barren_last(self.history) {
            return from;
        }
        let (held, mut slot) = (self.held, 0);
        while let Some((tag, source, state)) = self.sources.next_held(&mut slot) {
            if state.lets_go() || of.is_some_and(|of| of != tag) {
                continue;
            }
            let (whole, last) = state.came_to(source, held.as_ref());
            let word = last
                .and_then(|time| wz_session_core::selector_params::from_word(time, source.node()));
            if let Some(word) = word {
                from.name(word, whole || state.went_on());
            }
        }
        from
    }

    /// Whether a history that brought nothing new was asked for again as often in turn as it is.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn is_barren_last(history: Marks) -> bool {
        history.0 & Self::BARREN_ANY.0 == Self::BARREN_MOST.0
    }

    /// Whether a history asked for again that brought nothing new is asked for once more, as it is a few
    /// times over where what is missing can be told ([`Self::history_told`]): one more loss at the same
    /// place says little of what lies there, as both the datagrams about it are to come in one answer. An
    /// answerer that says an error of it again says it all.
    #[cfg(all(feature = "engine-host", feature = "advanced-history"))]
    fn asks_barren(history: &mut Marks, losses: &mut Marks) -> bool {
        let asks = !losses.take(Self::REFUSED) && !Self::is_barren_last(*history);
        if asks {
            history.0 += Self::BARREN.0;
        } else {
            history.set(Self::BARREN_ANY, false);
        }
        asks
    }

    /// A get of a history ended whose answer may lack a sample no number tells
    /// ([`GetOutcome::HOLED`]), of the source `of` names or of every publisher's for none: whether the
    /// history is asked for again, as it is once and then for as long as the answers bring a new sample,
    /// each losing others of a burst. One that brought none is counted as one that came short. Not for
    /// a hole of a source with numbers, which they tell. The gets of more than one need are given up for
    /// the one asked, as [`Self::silent_every`] gives them up; that of every publisher's is counted.
    ///
    /// Over where the answers together left nothing out ([`Self::history_told`]), and not given up while
    /// one of them says so of one more place.
    #[cfg(feature = "engine-host")]
    pub(super) fn asks_holed(&mut self, of: Option<SourceTag>, now_ms: u64) -> Holed {
        let debt = u16::from(self.marks.has(Self::HISTORY_OWED));
        let mut brought = self.unheard.has(Self::BRINGS);
        let (told, mended) = self.history_told(of);
        if told == Some(true) {
            self.history.set(Self::BARREN_ANY, false);
            return Holed::Over;
        }
        // What it asks for is too old by now to go on.
        if of
            .and_then(|tag| self.sources.tagged_mut(tag))
            .is_some_and(|(source, state)| {
                matches!(source, SourceKey::Sequenced(_))
                    && state.delivers()
                    && !state.asks_hole(source)
            })
        {
            self.count_short(of);
            return Holed::Over;
        }
        let (recovers, watched) = (self.retransmission, self.silence_ms != 0);
        let attempt = match of.map(|tag| self.sources.tagged_mut(tag)) {
            None => &mut self.every.attempt,
            Some(Some((source, state)))
                if !matches!(source, SourceKey::Sequenced(_)) || !state.delivers() =>
            {
                if state.asking.out > 1 && state.asking.attempt.step() == 0 {
                    state.asking.attempt.over();
                    state.asking.out = 1;
                }
                if matches!(source, SourceKey::Sequenced(_)) {
                    brought = state.went.take(SourceState::BRINGS);
                }
                &mut state.asking.attempt
            }
            Some(Some((_, state)))
                if recovers
                    && state.asking.out == 1
                    && state.held.len() != 0
                    && !is_come(state.asking.over, now_ms) =>
            {
                if state.went.take(SourceState::BRINGS) {
                    state.asking.attempt.left();
                    return Holed::Ask;
                }
                return if watched && state.asking.owes() == Owes::ANSWER {
                    Holed::Stands
                } else {
                    Holed::Over
                };
            }
            _ => return Holed::Over,
        };
        let asked = attempt.step() != 0;
        let brought = brought || mended;
        if brought {
            self.history.set(Self::BARREN_ANY, false);
        }
        let barren = asked
            && !brought
            && !(told.is_some() && Self::asks_barren(&mut self.history, &mut self.losses));
        if barren {
            self.count_short(of);
            return Holed::Over;
        }
        if of.is_none() {
            if self.every.out > debt + 1 && attempt.step() == 0 {
                attempt.over();
                self.every.out = debt + 1;
                // One of every node's asks for a link's too.
                #[cfg(feature = "link-history-gate")]
                {
                    self.links_asked = 0;
                }
            }
            self.every.out += 1;
        }
        attempt.left();
        self.losses.set(Self::REFUSED, false);
        self.unheard.set(Self::BRINGS, false);
        Holed::Ask
    }

    /// The get of a history, of the source `of` names or of every publisher's, ran out of its time at
    /// `now_ms` in an engine that takes an answer for silent: whether what it left is asked for once more,
    /// with a get's time anew, as what an answer with a hole left is ([`Self::asks_holed`]): so it is for as
    /// long as each of them brought something in its time. Of samples in the order of their times alone: a
    /// publisher's numbers tell what is missing of its own, which waits no longer.
    #[cfg(feature = "engine-host")]
    pub(super) fn goes_on_past_its_time(&mut self, of: Option<SourceTag>, now_ms: u64) -> bool {
        if self.silence_ms == 0 || self.patience_ms == 0 {
            return false;
        }
        let (mut brought, mut timed, mut slot) = (self.unheard.has(Self::BRINGS), false, 0);
        while let Some((tag, source, state)) = self.sources.next_held(&mut slot) {
            if of.is_some_and(|of| of != tag) || !state.delivers() && state.held.len() == 0 {
                continue;
            }
            match source {
                SourceKey::Timestamped(_) => timed = true,
                SourceKey::Sequenced(_) if state.held.len() != 0 => return false,
                SourceKey::Sequenced(_) => {}
            }
            brought |= state.links.has(SourceState::MENDED);
        }
        if !brought || !timed {
            return false;
        }
        let by = now_ms.saturating_add(u64::from(self.patience_ms)) as u32;
        match of.map(|of| self.sources.tagged_mut(of)) {
            Some(Some((_, state))) => state.asking.over = by,
            Some(None) => {}
            None => self.every.over = by,
        }
        true
    }

    /// What is asked again for the source `tag` names, a get of its own not having reached the node
    /// that keeps it: none for what a subscriber that recovers nothing would ask as a hole, but for what
    /// went for the room.
    #[cfg(feature = "engine-host")]
    pub(super) fn asks_unasked(&mut self, tag: SourceTag) -> Option<AskedMore> {
        let (_, state) = self.sources.tagged_mut(tag)?;
        let recovers = self.retransmission || state.went.has(SourceState::FILLS);
        self.asked_more(tag, true)
            .filter(|asked| recovers || matches!(asked, AskedMore::History(_)))
    }

    /// What the source `tag` names lacks: what follows its last sample by its number, or its whole
    /// history where nothing of it was handed on. Of the latter, where the subscriber recovers holes and
    /// its history is not `bounded`, what comes before the least sample held: the numbers of what is held
    /// tell the rest, which is asked for once that sample went on.
    #[cfg(feature = "engine-host")]
    pub(super) fn asked_more(&mut self, tag: SourceTag, bounded: bool) -> Option<AskedMore> {
        let (held, recovers) = (self.held, self.retransmission && !bounded);
        let (source, state) = self.sources.tagged_mut(tag)?;
        let least = held
            .filter(|_| recovers && !state.delivers())
            .and_then(|held| held.first(&state.held, Order::Sn))
            .map(|(least, _)| sn_of(least));
        Some(match (source, least) {
            (SourceKey::Sequenced(_), Some(0)) => AskedMore::Nothing,
            (SourceKey::Sequenced(source), Some(least)) => {
                let from_sn = state.asks(false);
                AskedMore::Hole(RecoveryRequest {
                    source: *source,
                    tag,
                    from_sn,
                    to_sn: Some(least - 1),
                })
            }
            (source, _) => match source {
                SourceKey::Sequenced(source) if state.delivers() => {
                    AskedMore::Hole(RecoveryRequest {
                        source: *source,
                        tag,
                        from_sn: state.asks(true),
                        to_sn: None,
                    })
                }
                source => AskedMore::History(source.clone()),
            },
        })
    }

    /// Whether the get of the source `tag` names just asked, whose asking is still counted
    /// ([`Self::count_asking`]), ended as it was asked and left the source holding samples back.
    #[cfg(feature = "engine-host")]
    pub(super) fn ended_short(&mut self, tag: SourceTag) -> bool {
        (self.sources.tagged_mut(tag)).is_some_and(|(_, state)| {
            state.asking.attempt.asked();
            state.asking.out == 1 && state.held.len() != 0
        })
    }

    /// A get of the source `tag` names ended with a node it was asked of gone, or none to ask, so it
    /// says nothing of what that node holds: it is owed to the next that comes, until the get would
    /// have been over ([`Self::note_asking`]), the count the call would give back kept. Not owed,
    /// which the answer says, once that is past, for a source that holds nothing back, whose next
    /// sample asks, for a hole of a subscriber that recovers none, and for a first sample another get
    /// of every publisher's history is out for. What went for the room is owed, held behind or not and
    /// recovered or not.
    #[cfg(feature = "engine-host")]
    pub(super) fn owe_to_node(&mut self, tag: SourceTag, now_ms: u64) -> bool {
        let (recovers, history) = (self.retransmission, self.every.out != 0);
        let heard_by = self.heard_by;
        let Some((SourceKey::Sequenced(_), state)) = self.sources.tagged_mut(tag) else {
            return false;
        };
        // One that waited behind another's answer had its own time start with that.
        if heard_by > now_ms && no_later(heard_by, state.asking.over) != heard_by {
            state.asking.over = heard_by as u32;
        }
        let by = state.asking.over;
        let history = state.behind(Order::Sn, history);
        let owes = matches!(state.asking.owes(), Owes::NOTHING | Owes::ANSWER)
            && if state.went.has(SourceState::FILLS) {
                true
            } else {
                state.held.len() != 0 && if state.delivers() { recovers } else { !history }
            }
            && !is_come(by, now_ms);
        if owes {
            state.asking.owe(Owes::NODE);
            self.note_owed(by);
        }
        owes
    }

    /// The node a get of the source `tag` names was asked of went before it answered: whether the get is
    /// owed to the next that comes ([`Self::owe_to_node`]), which an engine that `tells` of one has it
    /// asked of. The history of a source with numbers that nobody is asked for again is counted.
    #[cfg(feature = "engine-host")]
    pub(super) fn own_cut(&mut self, tag: SourceTag, tells: bool, now_ms: u64) -> bool {
        let owed = tells && self.owe_to_node(tag, now_ms);
        let short = !owed
            && (self.sources.tagged_mut(tag)).is_some_and(|(source, state)| {
                matches!(source, SourceKey::Sequenced(_)) && !state.asks_hole(source)
            });
        if short {
            self.count_unheard_of(tag);
        }
        owed
    }

    /// The get owed for the source `tag` names, to be asked now: `None` where none is.
    #[cfg(feature = "engine-host")]
    pub(super) fn take_owed(&mut self, tag: SourceTag) -> Option<RecoveryRequest> {
        let (SourceKey::Sequenced(source), state) = self.sources.tagged_mut(tag)? else {
            return None;
        };
        if state.asking.takes_owed() == Owes::NOTHING {
            return None;
        }
        Some(RecoveryRequest {
            source: *source,
            tag,
            from_sn: state.asks(true),
            to_sn: None,
        })
    }

    /// The recovery get of the source `tag` names found no row in the engine's table of gets: it is
    /// owed until there is one or `by_ms` is come, the count of its asking ([`Self::count_asking`])
    /// kept, so what the source holds back waits for it as for one that is out. Not owed, which the
    /// answer says, for a source a get is owed for already, which asks for all this one would and is
    /// paid once, and for one nothing of which was handed on while a get of every publisher's
    /// history is out or owed: that get brings what this one asked for.
    #[cfg(feature = "engine-host")]
    pub(super) fn owe_recovery(&mut self, tag: SourceTag, by_ms: u64) -> bool {
        let by = by_ms as u32;
        let history = self.every.out != 0;
        let owes = match self.sources.tagged_mut(tag) {
            Some((source, state))
                if matches!(state.asking.owes(), Owes::NOTHING | Owes::ANSWER)
                    && (!state.behind(source.order(), history) || state.last_sn().is_some()) =>
            {
                state.asking.owe(Owes::ROOM);
                state.asking.over = by;
                true
            }
            _ => false,
        };
        if owes {
            self.note_owed(by);
        }
        owes
    }

    /// A live sample begins to wait at `now_ms`: as long as it may ([`Self::next_waited_out`]).
    #[cfg(feature = "engine-host")]
    fn note_wait(&mut self, now_ms: u64) {
        let patience_ms = self.patience_ms;
        self.note_owed(after_parts(now_ms, waits_parts(patience_ms), patience_ms));
    }

    /// What the next source, from the slot `from` on, holds back whose live samples waited as long as they
    /// may ([`WAITS_GETS`]) at `now_ms`. When the others are to be looked at again is noted. No timer tells
    /// it: the get such a sample waits for is over soon after its answer stops, and each answer is a walk.
    /// `None` past the last.
    ///
    /// Asked once [`Self::wait_ends`] read the instant noted, which is the one a wait for a node ends at.
    #[cfg(feature = "engine-host")]
    pub(super) fn next_waited_out(&mut self, from: &mut usize, now_ms: u64) -> Option<Run> {
        let patience_ms = self.patience_ms;
        #[cfg(feature = "advanced-history")]
        let every = self.every.out != 0;
        #[cfg(not(feature = "advanced-history"))]
        let every = false;
        let held = self.held;
        loop {
            let (tag, key, state) = self.sources.next_held(from)?;
            match state.waits_yet(now_ms, patience_ms) {
                None => {}
                Some(0) => {
                    #[cfg(feature = "advanced-history")]
                    let by_time = matches!(key, SourceKey::Timestamped(_));
                    let short = state.waited_out(key, every, held.as_ref());
                    if short && every {
                        self.count_unheard_by(tag);
                    } else if short {
                        self.count_unheard_of(tag);
                    }
                    #[cfg(feature = "advanced-history")]
                    if by_time {
                        return Some(self.waits_no_more(tag));
                    }
                    return Some(self.get_over(tag, false));
                }
                Some(parts) => self.note_owed(after_parts(now_ms, parts, patience_ms)),
            }
        }
    }

    /// A recovery given up at `by` is owed: the first of them all is kept.
    #[cfg(feature = "engine-host")]
    fn note_owed(&mut self, by: u32) {
        let first = self
            .recoveries_owed
            .is_none_or(|first| is_come(by, u64::from(first)));
        if first {
            self.recoveries_owed = Some(by);
        }
    }

    /// Whether the recoveries owed are to be taken up at `now_ms` ([`Self::next_owed`]): at a word
    /// of `room` for a get, or once the time of the first of them is come. One that stands after is
    /// noted again.
    #[cfg(feature = "engine-host")]
    pub(super) fn takes_owed_recoveries(&mut self, now_ms: u64, room: RoomWord) -> bool {
        let takes = self
            .recoveries_owed
            .is_some_and(|by| room != RoomWord::None || is_come(by, now_ms));
        if takes {
            self.recoveries_owed = None;
        }
        takes
    }

    /// The next recovery owed, from the slot `from` on, to be asked while there is `room` or given
    /// up once its time is come. One that waits on is noted again. `None` past the last.
    #[cfg(feature = "engine-host")]
    pub(super) fn next_owed(
        &mut self,
        from: &mut usize,
        now_ms: u64,
        room: RoomWord,
    ) -> Option<Owed> {
        loop {
            let (tag, key, state) = self.sources.next_held(from)?;
            if state.asking.owes() == Owes::ANSWER {
                let silent = state.asking.silent;
                if !is_come(silent, now_ms) {
                    self.note_owed(silent);
                    continue;
                }
                state.asking.owe(Owes::NOTHING);
                let left = state.asking.over.wrapping_sub(now_ms as u32);
                if !is_come(state.asking.over, now_ms) {
                    return Some(Owed::Silent(tag, left));
                }
                // The time of the first get is over: nothing out still is waited for.
                state.asking.attempt.over();
                state.asking.out = 1;
                state.marks.set(SourceState::GOES_ON, true);
                if !state.asks_hole(key) {
                    self.count_unheard_of(tag);
                }
                return Some(Owed::Unanswered(tag));
            }
            // One that waits for every publisher's history is asked at the end of that.
            if matches!(state.asking.owes(), Owes::NOTHING | Owes::EVERY) {
                continue;
            }
            let by = state.asking.over;
            if !matches!(key, SourceKey::Sequenced(_)) {
                // What it holds back waits for a node every history is asked of
                // ([`Self::await_node`]).
                if room != RoomWord::Over && !is_come(by, now_ms) {
                    self.note_owed(by);
                    continue;
                }
                state.asking.owe(Owes::NOTHING);
                self.count_unheard_of(tag);
                return Some(Owed::Unanswered(tag));
            }
            let left = by.wrapping_sub(now_ms as u32);
            if state.asking.owes() == Owes::NODE {
                let waits = state.held.len() != 0 || state.went.has(SourceState::FILLS);
                if room == RoomWord::Over || is_come(by, now_ms) || !waits {
                    state.asking.owe(Owes::NOTHING);
                    if waits && !state.delivers() {
                        self.count_unheard_of(tag);
                    }
                    return Some(Owed::Unanswered(tag));
                }
                let nodes = state.asked_at_nodes;
                self.note_owed(by);
                return Some(Owed::Node(tag, nodes, left));
            }
            let over = room == RoomWord::Over || is_come(by, now_ms);
            if !over && room == RoomWord::None {
                self.note_owed(by);
                continue;
            }
            if over {
                state.asking.owe(Owes::NOTHING);
                return Some(Owed::Over(tag));
            }
            return self.take_owed(tag).map(|request| Owed::Ask(request, left));
        }
    }
}

#[cfg(test)]
mod tests;
