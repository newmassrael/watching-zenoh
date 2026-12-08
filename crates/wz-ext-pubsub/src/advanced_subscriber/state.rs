// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The per-source ordering machine of an advanced subscriber, and the sample-miss listeners it
//! reports holes to.
//!
//! The machine takes a sample or an event, calls the sample callback and the miss listeners it
//! holds, and hands back the one thing its host must do: a [`RecoveryRequest`] (or whether to
//! issue a history get), so that the get is issued with the machine's lock released. It reads no
//! clock: every method that reaches a source's state takes the host's reading in milliseconds,
//! which is what a source's retention is measured in.

use alloc::collections::BTreeMap;
#[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
use alloc::sync::Weak;
use core::ffi::c_void;
#[cfg(feature = "advanced-recovery")]
use core::ptr::NonNull;
#[cfg(feature = "advanced-retention")]
use core::time::Duration;

#[cfg(feature = "advanced-recovery")]
use wz_session_core::caps;
#[cfg(feature = "advanced-history")]
use wz_session_core::sample::{timestamp_strictly_newer, TimestampHint};
use wz_session_core::sample::{EntityGlobalId, Sample, TimestampZid};
use wz_session_core::sink::SampleRef;

#[cfg(all(
    feature = "advanced-recovery",
    any(test, feature = "callback-outlet", not(feature = "engine-host"))
))]
use super::held::span_share;
#[cfg(feature = "advanced-recovery")]
use super::held::{Chain, Held, Kept, Order};
use super::walked::WalkedSample;
#[cfg(feature = "advanced-recovery")]
use crate::advanced_cache::Overflow;
#[cfg(feature = "advanced-recovery")]
use crate::advanced_contract::AdvancedContract;
use crate::prelude::*;
use crate::sync::{lock_or_panic, CalledGuard, Mutex};
#[cfg(feature = "advanced-recovery")]
pub use wz_capi_port::column::{Job, JobOut};
#[cfg(feature = "advanced-recovery")]
use wz_session_core::chunks::{ChunkId, ChunkShare};

mod sources;

#[cfg(feature = "advanced-recovery")]
pub use sources::SourceTag;

#[cfg(feature = "advanced-recovery")]
use sources::Met;
use sources::Sources;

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

/// What the state's lock panics with when a panic of its holder poisoned it.
pub(crate) const STATE_POISONED: &str = "advanced subscriber state mutex poisoned";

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
#[derive(Default)]
pub struct MissHandlers {
    next_id: usize,
    first: Option<FirstListener>,
    listeners: Option<Box<dyn Listeners>>,
}

/// Where a hole the machine finds is told: its miss listeners, or, where its host walks it as a
/// column of its subscriber's row, the host's, in order with the samples.
trait Report {
    /// Tell `miss`.
    fn fire(&mut self, miss: Miss);
}

impl Report for MissHandlers {
    fn fire(&mut self, miss: Miss) {
        MissHandlers::fire(self, miss);
    }
}

/// What a registry does with the listeners registered after the declaration, in the order of
/// their ids.
trait Listeners: Send {
    /// Hold `handler` under `id`.
    fn hold(&mut self, id: usize, handler: Box<dyn FnMut(Miss) + Send>);
    /// Let go of the handler held under `id`, if one is.
    fn let_go(&mut self, id: usize);
    /// Report `miss` to every handler held.
    fn report(&mut self, miss: Miss);
}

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
unsafe impl Send for MissHandlers {}

/// The listener a registry holds from the start ([`MissHandlers::lent`]), under the id it was
/// registered with.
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
/// callback links no code of a boxed one.
pub struct OnSample(Lent<unsafe fn(*mut c_void, Delivery<'_>)>);

/// A program's sample closure, as [`OnSample::boxed`] takes it.
type BoxedSample = Box<dyn FnMut(Delivery<'_>) + Send>;

impl OnSample {
    /// The program's closure.
    pub fn boxed(on_sample: BoxedSample) -> Self {
        // Boxed once more, so the context is one word.
        let context = Box::into_raw(Box::new(on_sample)).cast::<c_void>();
        // SAFETY: the context is the box made just above, read by `call_boxed` through the one
        // caller `Self::call`'s `&mut self` admits and dropped once by `drop_boxed`; the closure
        // is `Send`.
        unsafe { Self::lent(call_boxed, context, Some(drop_boxed)) }
    }

    /// `call(context, sample)`, with `drop(context)` run once after the last call, when this
    /// is dropped.
    ///
    /// # Safety
    /// As [`MissHandlers::lent`]'s.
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

    pub(crate) fn call(&mut self, sample: Delivery<'_>) {
        // SAFETY: the maker lets it be called from any thread until its drop (`Self::lent`).
        unsafe { (self.0.call)(self.0.context, sample) }
    }
}

/// Call the program's closure [`OnSample::boxed`] made `context` of.
///
/// # Safety
/// `context` is that box, not dropped yet, and no other call of it runs.
unsafe fn call_boxed(context: *mut c_void, sample: Delivery<'_>) {
    // SAFETY: the caller's.
    let on_sample = unsafe { &mut *context.cast::<BoxedSample>() };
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

/// The state under `lock`, locked. A lock a panic of its holder poisoned panics with the state's
/// own message: what it guards may be half changed.
pub fn lock_state(lock: &StateLock) -> CalledGuard<'_, State> {
    lock_or_panic(lock, STATE_POISONED)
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
/// ([`Self::pending_queries`]), and the samples a source holds back lie in the
/// subscriber's chunks as a chain its row heads (`State::held`)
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
/// gap. And `alive` shipped without the sweep is the write-only flag
/// [`TimestampedState`]'s own doc refuses — "a condition that can never be false
/// reads as coverage while grading nothing". Neither half is shippable alone,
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
/// goes) has no flag and no sweep: a source keeps its row until a new source takes
/// the one met longest ago among those that hold nothing back. Compiling the
/// bookkeeping into a build that can never sweep would be the dead surface this
/// module refuses elsewhere.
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

struct SourceState {
    /// R2621 — see [`Retention`]. Carried by both shapes, because the gap this
    /// closes is the SUBSCRIBER surface's and not either shape's.
    #[cfg(feature = "advanced-retention")]
    retention: Retention,
    /// Last in-order delivered sequence number (`None` before the first
    /// sample from this source).
    last_delivered: Option<u32>,
    /// In-flight recovery GETs for this source (zenoh `pending_queries`): a
    /// sample, a beacon or a period asks only when this is 0, a late
    /// publisher's every token asks whatever it is, as does zenoh-pico's beacon
    /// for a source nothing of which was delivered, and the buffer is flushed
    /// when it returns to 0. Upstream counts in a `u64`; a get in flight holds
    /// a row of the engine's table of gets, far fewer than a `u32` counts.
    #[cfg(feature = "advanced-recovery")]
    pending_queries: u32,
    /// The samples this source holds back, in sequence order, as a chain of the subscriber's
    /// chunks.
    #[cfg(feature = "advanced-recovery")]
    held: Chain,
    /// Whether this source's periodic job was asked to start, where the machine runs one per
    /// source (`State::source_jobs`): asked once, as zenoh-pico spawns it once, a refused start
    /// not asked again.
    #[cfg(feature = "advanced-recovery")]
    job: bool,
}

impl SourceState {
    /// A source first seen at `now_ms`. The reading is the retention clock's, so a build
    /// without the sweep, which has none, ignores it.
    fn new(now_ms: u64) -> Self {
        #[cfg(not(feature = "advanced-retention"))]
        let _ = now_ms;
        Self {
            #[cfg(feature = "advanced-retention")]
            retention: Retention::new(now_ms),
            last_delivered: None,
            #[cfg(feature = "advanced-recovery")]
            pending_queries: 0,
            #[cfg(feature = "advanced-recovery")]
            held: Chain::default(),
            #[cfg(feature = "advanced-recovery")]
            job: false,
        }
    }
}

/// R2553 — per-TIMESTAMPED-source state: the sibling of [`SourceState`] for a
/// publisher that orders by its timestamp's own id rather than by a sequence
/// number (the `uhlc` discriminator `AdvPublisherSource::Timestamped` names).
///
/// # Why a separate struct rather than the same one
///
/// Upstream shares it. At
/// `zenoh-ext/src/advanced_subscriber.rs` @ `timestamped_states: LruCache<ID, SourceState<Timestamp>>,`
/// it is the SAME
/// `SourceState<T>` the sequenced map holds, parameterised on `Timestamp`
/// instead of a sequence number. wz's [`SourceState`] is NOT generic (its
/// `last_delivered` is a `u32` and its held samples are found by sequence number), so
/// sharing it here would mean making the sequenced side generic over a
/// parameter only one arm ever varies. The fields that survive the change of
/// parameter are exactly the two below; the ones that do not — the miss
/// arithmetic — are the ones upstream never runs for a timestamped source
/// either. So the split follows the arithmetic rather than the type.
///
/// # What upstream carries here that this does not, and why it is not dropped quietly
///
/// * `pending_samples` — the reorder buffer. Absent by the deferral
///   `State::timestamped` documents; it is the NEXT part of this build.
/// * `alive` — upstream sets it from the liveliness Put/Delete pair and reads
///   it in ONE place:
///   `zenoh-ext/src/advanced_subscriber.rs` @ `} else if state.alive {`,
///   which is its LRU retention sweep. wz has no
///   retention sweep and no LRU: neither this map nor `sequenced` is ever
///   reclaimed, so an `alive` flag here would be written by the Delete arm and
///   read by nobody. That is the shape this module's own `timestamped` doc
///   calls out — "a condition that can never be false reads as coverage while
///   grading nothing" — so the flag waits for the sweep that would read it, and
///   the absence is recorded as a residual of the SUBSCRIBER surface (it is
///   missing for the sequenced shape in exactly the same way) rather than of
///   the `uhlc` shape this round builds.
#[cfg(feature = "advanced-history")]
struct TimestampedState {
    /// R2621 — see [`Retention`]. The `alive` flag this doc used to say was
    /// waiting for a sweep now HAS that sweep, so it lands here.
    #[cfg(feature = "advanced-retention")]
    retention: Retention,
    /// Newest instant delivered for this timestamp-id (`None` before the
    /// first). Upstream's `last_delivered: Option<T>` at `T = Timestamp`.
    last_delivered: Option<wz_session_core::sample::TimestampHint>,
    /// In-flight history GETs for this source, the timestamped twin of
    /// [`SourceState::pending_queries`]: each `uhlc` late-publisher token
    /// opens one and the GET's terminal Final closes it, and the source's held
    /// samples wait until none is open.
    pending_queries: u32,
    /// The samples this source holds back, in time order, as a chain of the subscriber's chunks.
    held: Chain,
}

#[cfg(feature = "advanced-history")]
impl TimestampedState {
    /// A timestamp-id first seen at `now_ms`.
    fn new(now_ms: u64) -> Self {
        #[cfg(not(feature = "advanced-retention"))]
        let _ = now_ms;
        Self {
            #[cfg(feature = "advanced-retention")]
            retention: Retention::new(now_ms),
            last_delivered: None,
            pending_queries: 0,
            held: Chain::default(),
        }
    }

    /// How many of this source's history gets are in flight: 0 or 1.
    fn queries_in_flight(&self) -> u32 {
        self.pending_queries
    }

    /// How many samples this source holds back.
    fn held_back(&self) -> usize {
        self.held.held()
    }
}

/// The timestamped ordering state when the history feature is OFF: the `uhlc`
/// late-publisher GET does not exist in that build, so there is no query to
/// count. Kept as a distinct definition rather than a `#[cfg]`-d-away field so
/// the history-off build carries no `pending_queries` it could never move —
/// the same reason [`SourceState`] gates its own two recovery fields.
#[cfg(not(feature = "advanced-history"))]
struct TimestampedState {
    /// R2621 — see [`Retention`]. Present in the history-off build too: an
    /// unreclaimed map grows the same either way, so the retention surface is
    /// not a history feature — though it IS a recovery one, because that is
    /// where its period is configured.
    #[cfg(feature = "advanced-retention")]
    retention: Retention,
    /// Newest instant delivered for this timestamp-id (`None` before the first).
    last_delivered: Option<wz_session_core::sample::TimestampHint>,
}

#[cfg(not(feature = "advanced-history"))]
impl TimestampedState {
    /// A timestamp-id first seen at `now_ms`.
    fn new(now_ms: u64) -> Self {
        #[cfg(not(feature = "advanced-retention"))]
        let _ = now_ms;
        Self {
            #[cfg(feature = "advanced-retention")]
            retention: Retention::new(now_ms),
            last_delivered: None,
        }
    }

    /// How many of this source's history gets are in flight: none, as a build without history
    /// asks for none.
    #[cfg(feature = "advanced-recovery")]
    fn queries_in_flight(&self) -> u32 {
        0
    }

    /// How many samples this source holds back: none, as a build without history holds back no
    /// timestamped sample.
    #[cfg(feature = "advanced-recovery")]
    fn held_back(&self) -> usize {
        0
    }
}

/// The name a source is ordered under, which is also its kind: the subscriber keeps both kinds in
/// one table ([`State::sources`]), a row of each kind keyed by its own name.
#[derive(Clone, PartialEq)]
enum SourceKey {
    /// A publisher that numbers its samples, by the `(zid, eid)` its samples' `source_info`
    /// names.
    Sequenced(EntityGlobalId),
    /// R2522 — a publisher that orders by its clock, by its TIMESTAMP's id and not by a
    /// `source_info` zid: its samples carry none, and upstream keys on `*timestamp.get_id()`, so
    /// two publishers sharing a zid share a state exactly as they do upstream.
    Timestamped(TimestampZid),
}

/// What a source's row holds, of its kind: the kind is a column of the row, written with it from
/// the key, and a row read as the other kind is no row of the source asked for.
enum SourceRow {
    /// A sequenced source's state ([`SourceState`]).
    Sequenced(SourceState),
    /// A timestamped source's state ([`TimestampedState`]).
    Timestamped(TimestampedState),
}

impl SourceRow {
    /// Whether this source may give its row to a new one: it holds no sample back and waits on no
    /// get.
    #[cfg(feature = "advanced-recovery")]
    fn idle(&self) -> bool {
        match self {
            Self::Sequenced(state) => state.pending_queries == 0 && state.held.held() == 0,
            Self::Timestamped(state) => state.queries_in_flight() == 0 && state.held_back() == 0,
        }
    }

    /// The samples this source holds back, for a sweep that lets it go or the subscriber's
    /// teardown: none for a timestamped source of a build without history, which holds none back.
    #[cfg(any(feature = "advanced-retention", feature = "engine-host"))]
    fn held_mut(&mut self) -> Option<&mut Chain> {
        match self {
            Self::Sequenced(state) => Some(&mut state.held),
            #[cfg(feature = "advanced-history")]
            Self::Timestamped(state) => Some(&mut state.held),
            #[cfg(not(feature = "advanced-history"))]
            Self::Timestamped(_) => None,
        }
    }

    /// The source's retention, whatever its kind.
    #[cfg(feature = "advanced-retention")]
    fn retention(&mut self) -> &mut Retention {
        match self {
            Self::Sequenced(state) => &mut state.retention,
            Self::Timestamped(state) => &mut state.retention,
        }
    }
}

/// What the first byte of a hold-back span lies on: its table's and its chunks' alignment.
#[cfg(feature = "advanced-recovery")]
const SPAN_ALIGN: usize = 8;

/// `n` rounded up to [`SPAN_ALIGN`]; `None` past the address space.
#[cfg(feature = "advanced-recovery")]
const fn span_aligned(n: usize) -> Option<usize> {
    match n.checked_add(SPAN_ALIGN - 1) {
        Some(n) => Some(n & !(SPAN_ALIGN - 1)),
        None => None,
    }
}

/// The bytes of the span a subscriber holds samples back in when neither its host nor its session
/// lends it chunks: `ADVANCED_SUBSCRIBER_PENDING_BYTES`.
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
/// session lends it chunks, as chains of the chunks of one share (`advanced_subscriber::held`)
/// sized at build (`ADVANCED_SUBSCRIBER_PENDING_BYTES`), made once with the subscriber, so holding
/// a sample takes no memory. Zeroed, it is shared whole, every chunk free.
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
    pub(crate) const fn empty() -> Self {
        Self([0; INLINE_SPAN_BYTES])
    }

    /// The span at `at`, as its address: what a share of its chunks is made over.
    pub(crate) fn at(at: NonNull<Self>) -> NonNull<[u8]> {
        NonNull::slice_from_raw_parts(at.cast::<u8>(), INLINE_SPAN_BYTES)
    }
}

#[cfg(all(
    feature = "advanced-recovery",
    any(test, feature = "callback-outlet", not(feature = "engine-host"))
))]
/// The share of chunks a state made for itself holds samples back in, and the span they lie in
/// (`State::delivering_to`): kept in one box, so the share stays where its hold-back names it.
struct OwnHold {
    share: ChunkShare,
    span: PendingSpan,
}

/// Where a state written in its place holds samples back: the chunks of the host's share, none for
/// a share of none, and what its sources do with a sample it has no chunks free for.
#[cfg(feature = "engine-host")]
pub(crate) struct HoldIn {
    pub(crate) held: Option<Held>,
    pub(crate) overflow: Overflow,
}

/// The chunks a subscriber holds samples back in, and what it does with a sample it has none
/// free for: a span its host lends it, sized for that subscriber, or a share of its session's
/// table reserved at its declaration (`ADVANCED_SUBSCRIBER_PENDING_BYTES`), or, for an engine
/// whose sessions keep no table, a span of that size its part keeps.
///
/// Under [`Overflow::EvictOldest`] a sample it has no chunks free for gives up the wait: what its
/// source holds goes on first, in order, with a [`Miss`] for each hole given up, and then it.
/// Under [`Overflow::RefuseNew`] it is not held and not handed on, and what is held stays:
/// a sequenced source's sample is then a hole its recovery asks for again, a timestamped one's is
/// gone.
#[cfg(feature = "engine-host")]
#[derive(Debug)]
pub struct HoldBack {
    pub(crate) from: HoldFrom,
    pub(crate) overflow: Overflow,
}

/// Where a subscriber's hold-back chunks come from ([`HoldBack`]).
#[cfg(feature = "engine-host")]
#[derive(Debug)]
pub(crate) enum HoldFrom {
    /// Bytes its host lent, shared whole.
    Lent(NonNull<[u8]>),
    /// A share of its session's table, given back to it as the subscriber goes.
    Session(ChunkShare),
    /// A span of [`PendingSpan`]'s size its part keeps, shared whole.
    #[cfg(any(test, feature = "cache-heap"))]
    Heap,
}

#[cfg(feature = "engine-host")]
impl HoldBack {
    /// A share of its session's table, which gives up the wait once it has no chunk free.
    pub(crate) fn session(share: ChunkShare) -> Self {
        Self {
            from: HoldFrom::Session(share),
            overflow: Overflow::EvictOldest,
        }
    }

    /// A span its part keeps, which gives up the wait once it has no chunk free.
    #[cfg(any(test, feature = "cache-heap"))]
    pub(crate) fn heap() -> Self {
        Self {
            from: HoldFrom::Heap,
            overflow: Overflow::EvictOldest,
        }
    }

    /// The span a host lends a subscriber, which does what `overflow` says once it has no chunk
    /// free: `None` for one whose first byte is off [`HOLD_BACK_ALIGN`], or shorter than one
    /// record of no sample takes (`hold_back_bytes(1, 0)`).
    ///
    /// # Safety
    /// `span` is valid for reads and writes, and nothing but the subscriber it is handed to reaches
    /// it until that subscriber's core is given back (`LentCore::new`).
    pub unsafe fn lent(span: NonNull<[u8]>, overflow: Overflow) -> Option<Self> {
        let least = hold_back_bytes(1, 0)?;
        (span.cast::<u8>().as_ptr() as usize % SPAN_ALIGN == 0 && span.len() >= least).then_some(
            Self {
                from: HoldFrom::Lent(span),
                overflow,
            },
        )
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
    span_aligned(super::held::span_for(samples, sample_bytes)?)
}

/// A record of a key alone: what the machine keeps of a token's own key for the get its host asks
/// on it.
#[cfg(feature = "engine-host")]
pub(crate) fn key_only(key: &str) -> SampleRef<'_> {
    SampleRef::new(
        key,
        &[],
        wz_session_core::sample::SampleKind::Del,
        wz_session_core::reliability::Reliability::Reliable,
    )
}

/// What a walk of the machine by its engine's host hands on as it goes ([`State::walk`]): the
/// host's sample callback, its miss listeners, its jobs, and the gets it asks, which it asks once
/// the walk let go of the state, as a get may be answered inside its own asking. Each is a
/// function of the host's over its place.
#[cfg(feature = "engine-host")]
#[derive(Clone, Copy)]
pub(crate) struct HostOut {
    at: *const (),
    sample: unsafe fn(*const (), Delivery<'_>),
    miss: unsafe fn(*const (), Miss),
    job: unsafe fn(*const (), JobOut) -> bool,
    ask: unsafe fn(*const (), wz_capi_port::column::Ask) -> bool,
}

#[cfg(feature = "engine-host")]
impl HostOut {
    /// The outs of the host at `at`: `sample` hands a sample to the program, `miss` tells a
    /// hole, `job` starts or stops a source's job and answers whether it took it, `ask` keeps a
    /// get to ask after the walk and answers whether it kept it.
    ///
    /// # Safety
    /// Each function may be called with `at` on the walk's thread while the walk it is handed to
    /// runs, the state borrowed by that walk.
    pub(crate) const unsafe fn new(
        at: *const (),
        sample: unsafe fn(*const (), Delivery<'_>),
        miss: unsafe fn(*const (), Miss),
        job: unsafe fn(*const (), JobOut) -> bool,
        ask: unsafe fn(*const (), wz_capi_port::column::Ask) -> bool,
    ) -> Self {
        Self {
            at,
            sample,
            miss,
            job,
            ask,
        }
    }

    /// Hand `sample` to the program.
    fn sample(self, sample: Delivery<'_>) {
        // SAFETY: `Self::new`'s: called inside the walk this out was handed to.
        unsafe { (self.sample)(self.at, sample) }
    }

    /// Start or stop a source's job: whether the host took it.
    fn job(self, job: JobOut) -> bool {
        // SAFETY: as `Self::sample`.
        unsafe { (self.job)(self.at, job) }
    }

    /// Keep `ask` to ask once the walk let go of the state: whether the host kept it.
    fn ask(self, ask: wz_capi_port::column::Ask) -> bool {
        // SAFETY: as `Self::sample`.
        unsafe { (self.ask)(self.at, ask) }
    }
}

#[cfg(feature = "engine-host")]
impl Report for HostOut {
    fn fire(&mut self, miss: Miss) {
        // SAFETY: as `HostOut::sample`.
        unsafe { (self.miss)(self.at, miss) }
    }
}

/// What a drain asks of each held record's key and timestamp, the hole listeners at hand: whether
/// the record goes on (`Outlet::drain`).
#[cfg(feature = "advanced-recovery")]
type Goes<'g> =
    dyn FnMut(u64, Option<&wz_session_core::sample::TimestampHint>, &mut dyn Report) -> bool + 'g;

/// What a source's samples go on through: the hold-back that holds them back, the sample callback
/// and the miss listeners, or, where the machine's host walks it, the host's outs.
struct Outlet<'a> {
    #[cfg(feature = "advanced-recovery")]
    held: Option<Held>,
    /// What the hold-back does with a sample it has no chunks free for.
    #[cfg(feature = "advanced-recovery")]
    overflow: Overflow,
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    on_sample: &'a mut OnSample,
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    miss_handlers: &'a mut MissHandlers,
    /// The samples lost that no miss listener is told of, outside a host's walk.
    #[cfg(feature = "advanced-history")]
    lost: &'a mut u64,
    /// The host's outs in a walk of the engine's column ([`State::walk`]).
    #[cfg(feature = "engine-host")]
    host: Option<HostOut>,
    /// Whether a source's periodic job may start at this moment: the machine runs one per sequenced
    /// source (`State::source_jobs`), and under zenoh-pico's contract no history get is out, as
    /// zenoh-pico starts none while one is; zenoh starts it the history get out or not.
    #[cfg(feature = "advanced-recovery")]
    source_jobs: bool,
    /// The host's taker of a job's start or stop outside a walk ([`State::with_source_jobs`]).
    #[cfg(all(
        feature = "advanced-recovery",
        any(test, feature = "callback-outlet", not(feature = "engine-host"))
    ))]
    on_job: &'a mut OnJob,
    /// Where a hole is told outside a walk in a build whose machine holds no listeners of its own:
    /// nowhere, as no machine of it is reached but by its column's walks.
    #[cfg(not(any(test, feature = "callback-outlet", not(feature = "engine-host"))))]
    quiet: Quiet,
}

/// A report that tells no one ([`Outlet::report`]).
#[cfg(not(any(test, feature = "callback-outlet", not(feature = "engine-host"))))]
struct Quiet;

#[cfg(not(any(test, feature = "callback-outlet", not(feature = "engine-host"))))]
impl Report for Quiet {
    fn fire(&mut self, _miss: Miss) {}
}

impl Outlet<'_> {
    /// Ask for the periodic job of the sequenced source `state` whose row `tag` names, where the
    /// machine runs one per source and none was asked for it yet: handed to its host
    /// ([`Self::job`]). A start the host refuses leaves the source with no periodic gets and is not
    /// asked again until the history's end, as zenoh-pico ignores a refused spawn and its history
    /// end spawns the job of each source whose spawn left it none.
    #[cfg(feature = "advanced-recovery")]
    fn start_job(&mut self, state: &mut SourceState, tag: SourceTag) {
        if !self.source_jobs || state.job {
            return;
        }
        state.job = self.job(JobOut::Start(tag.word()));
    }

    /// Ask for the periodic job of the sequenced source `state` whose row `tag` names again,
    /// whether it has one or not, where the machine runs one per source: zenoh's history end
    /// spawns each source's job anew, the one it had dropped
    /// (`zenoh-ext/src/advanced_subscriber.rs` @
    /// `spawn_periodic_queries(&self.statesref, states.period, *source_id);`). A start its host
    /// could not take leaves the job the source had running.
    #[cfg(feature = "advanced-history")]
    fn restart_job(&mut self, state: &mut SourceState, tag: SourceTag) {
        if !self.source_jobs {
            return;
        }
        let started = self.job(JobOut::Start(tag.word()));
        state.job |= started;
    }

    /// Ask that the periodic job of the source `tag` named stops: the source was let go of.
    #[cfg(feature = "advanced-recovery")]
    fn stop_job(&mut self, tag: SourceTag) {
        self.job(JobOut::Stop(tag.word()));
    }

    /// Hand a job's start or stop to the machine's host by its one outlet: its outs in a walk of
    /// the engine's column, its callback outside one ([`State::with_source_jobs`]). Whether the
    /// host took it.
    #[cfg(feature = "advanced-recovery")]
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

    /// Hand `sample` to the sample callback, or, in a walk of the engine's column, to the host's,
    /// where it lies.
    fn deliver(&mut self, sample: Delivery<'_>) {
        #[cfg(feature = "engine-host")]
        if let Some(host) = self.host {
            host.sample(sample);
            #[cfg(any(test, feature = "callback-outlet"))]
            return;
        }
        #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
        self.on_sample.call(sample);
    }

    /// Count `nb` samples of no source lost, which no miss listener can be told of.
    #[cfg(feature = "advanced-history")]
    fn lose_unattributed(&mut self, nb: u32) {
        *self.lost = self.lost.saturating_add(u64::from(nb));
    }

    /// Where a hole is told: the miss listeners, or the host's in a walk of its column.
    fn report(&mut self) -> &mut dyn Report {
        #[cfg(all(feature = "engine-host", any(test, feature = "callback-outlet")))]
        match self.host.as_mut() {
            Some(host) => host,
            None => &mut *self.miss_handlers,
        }
        #[cfg(all(feature = "engine-host", not(any(test, feature = "callback-outlet"))))]
        match self.host.as_mut() {
            Some(host) => host,
            None => &mut self.quiet,
        }
        #[cfg(not(feature = "engine-host"))]
        {
            &mut *self.miss_handlers
        }
    }

    /// The record of `chain` held under `key`.
    #[cfg(feature = "advanced-recovery")]
    fn find(&self, chain: &Chain, order: Order, key: u64) -> Option<ChunkId> {
        self.held.as_ref()?.chain_find(chain, order, key)
    }

    /// The first record of `chain`, held under its least key, with its key.
    #[cfg(feature = "advanced-recovery")]
    fn first(&self, chain: &Chain, order: Order) -> Option<(u64, ChunkId)> {
        self.held.as_ref()?.chain_first(chain, order)
    }

    /// Hold `sample` back in `chain`, in `order`; `false` when too few chunks are free for it.
    #[cfg(feature = "advanced-recovery")]
    fn hold(&mut self, chain: &mut Chain, order: Order, sample: &Delivery<'_>) -> bool {
        self.held
            .as_mut()
            .is_some_and(|held| held.hold_in(chain, order, &sample.walked()))
    }

    /// Hold `sample`, under `key` read in `order`, back in `chain` until
    /// what comes before it is in: the one admission of a source's held samples, whose order is its
    /// arm. Whether the sample is held, or one is held under its key.
    ///
    /// A sample numbered as one held takes its place, as an insert into upstream's map does; at an
    /// instant held the first stays, upstream's `entry(..).or_insert(sample)`.
    ///
    /// A sample too few chunks are free for is not held. Under [`Overflow::EvictOldest`] what the
    /// chain holds goes on first through `goes`, in order, with a [`Miss`] for each hole it gives
    /// up, and then the sample when `goes` lets it: the span's bound gives up the wait, never a
    /// sample or its order. Under [`Overflow::RefuseNew`] it goes no further and what is held
    /// stays: a numbered sample is a hole its source's recovery asks for again or reports once it
    /// is given up, one of no number is counted lost on the subscriber.
    // Out of line, over a callback of one type: both arms and every site of each hold through it.
    #[cfg(feature = "advanced-recovery")]
    #[inline(never)]
    fn hold_back(
        &mut self,
        chain: &mut Chain,
        order: Order,
        key: u64,
        sample: Delivery<'_>,
        goes: &mut Goes<'_>,
    ) -> bool {
        if let Some(id) = self.find(chain, order, key) {
            match order {
                Order::Sn => self.let_go(chain, id),
                #[cfg(feature = "advanced-history")]
                Order::Time => return true,
            }
        }
        if self.hold(chain, order, &sample) {
            return true;
        }
        if self.overflow == Overflow::RefuseNew {
            match order {
                Order::Sn => {}
                #[cfg(feature = "advanced-history")]
                Order::Time => self.lose_unattributed(1),
            }
            return false;
        }
        self.drain(chain, order, goes);
        let stamp = sample.timestamp_hint();
        if goes(key, stamp.as_ref(), self.report()) {
            self.deliver(sample);
        }
        false
    }

    /// Let the record `id` of `chain` go unseen.
    #[cfg(feature = "advanced-recovery")]
    fn let_go(&mut self, chain: &mut Chain, id: ChunkId) {
        if let Some(held) = self.held.as_mut() {
            held.chain_let_go(chain, id);
        }
    }

    /// Hand the record `id` of `chain` on ([`Self::pass`]), taken out of the chain.
    #[cfg(feature = "advanced-recovery")]
    fn hand_on(&mut self, chain: &mut Chain, id: ChunkId) {
        let Some(mut held) = self.held else {
            return;
        };
        let kept = held.chain_unlink(chain, id);
        self.pass(held, kept);
    }

    /// Hand the record `kept` holds on, lent where it lies to the sample callback, or the host's
    /// in a walk of its column, then let it go.
    // Out of line: a held record handed in order and a drain both hand a record on through this
    // one body.
    #[cfg(feature = "advanced-recovery")]
    #[inline(never)]
    fn pass(&mut self, mut held: Held, kept: Kept) {
        if let Some(runs) = held.read(&kept) {
            self.deliver(Delivery::Walked(&runs.sample()));
        }
        held.let_go(kept);
    }

    /// Go through every record of `chain`, least key by `order` first, handing each on
    /// ([`Self::pass`]) when `goes` says so of its key and its timestamp, and letting it go
    /// otherwise. `goes` is handed where a hole is told ([`Self::report`]), to report one it gives
    /// up. The one walk of a source's held records, which the sequenced and the timestamped arms
    /// share.
    // Out of line, over a callback of one type: every flush of either arm is this one body.
    #[cfg(feature = "advanced-recovery")]
    #[inline(never)]
    fn drain(&mut self, chain: &mut Chain, order: Order, goes: &mut Goes<'_>) {
        let Some(mut held) = self.held else {
            return;
        };
        while let Some((key, id)) = held.chain_first(chain, order) {
            let stamp = held.chained(chain, id).map(|runs| runs.timestamp());
            let goes_on = stamp.is_some_and(|stamp| goes(key, stamp.as_ref(), self.report()));
            if goes_on {
                let kept = held.chain_unlink(chain, id);
                self.pass(held, kept);
            } else {
                held.chain_let_go(chain, id);
            }
        }
    }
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
    /// The publisher's row, which the get's end closes ([`State::finish_recovery`]).
    pub tag: SourceTag,
    /// The first sequence number to ask for; `None` before anything of the source was delivered,
    /// which asks from no first number (`_sn=..`), as zenoh and zenoh-pico do.
    pub from_sn: Option<u32>,
    /// The last one, when the request is bounded.
    pub to_sn: Option<u32>,
}

/// Each source of `sources` with no get in flight marked as asked, and the get that asks it for
/// what followed its last delivered sample handed to `each` ([`State::periodic_requests`]),
/// which answers whether the get goes out.
#[cfg(feature = "advanced-recovery")]
fn each_periodic(
    sources: &mut Sources<SourceKey, SourceRow>,
    mut each: impl FnMut(RecoveryRequest) -> bool,
) {
    for (tag, key, row) in sources.iter_mut() {
        if let (SourceKey::Sequenced(source), SourceRow::Sequenced(state)) = (key, row) {
            ask_periodic(*source, tag, state, true, &mut each);
        }
    }
}

/// The sequenced source `source`, whose row `tag` names and whose state is `state`, marked as
/// asked, and the get that asks it for what followed its last delivered sample handed to `ask`,
/// which answers whether the get goes out; with `waits`, none while a get of it is in flight.
#[cfg(feature = "advanced-recovery")]
fn ask_periodic(
    source: EntityGlobalId,
    tag: SourceTag,
    state: &mut SourceState,
    waits: bool,
    ask: impl FnOnce(RecoveryRequest) -> bool,
) {
    if waits && state.pending_queries != 0 {
        return;
    }
    state.pending_queries += 1;
    let asked = ask(RecoveryRequest {
        source,
        tag,
        from_sn: state.last_delivered.map(|s| s.wrapping_add(1)),
        to_sn: None,
    });
    // A get that does not go out never ends, so nothing would take its mark back and the source
    // would never be asked again; zenoh-pico takes it back at once
    // (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    // `_Z_WARN("Failed to run periodic query");`), and the next period asks again.
    if !asked {
        state.pending_queries -= 1;
    }
}

/// One period's requests, a row for each row of the table of sources, so a period cannot
/// overfill it ([`State::periodic_list`]).
#[cfg(feature = "advanced-recovery")]
pub type PeriodicList = wz_session_core::bounded::BoundedVec<
    RecoveryRequest,
    { caps::MAX_ADVANCED_SOURCES },
    wz_session_core::bounded::Static,
>;

/// A sample the machine is handed or hands on: a live one read where the session lent it, or
/// one the machine owns, because it held it in a reorder buffer or recovered it from a reply. A
/// sample is copied out of the session's memory only when the machine must keep it past the call
/// that lent it, so a sample delivered as it arrives takes no memory of its own. Both are borrowed,
/// so a delivery is as small as a reference whatever a sample holds.
pub enum Delivery<'a> {
    /// Read where it lies, for the length of the call.
    Lent(&'a SampleRef<'a>),
    /// One the machine owns, which the callback may take ([`Self::into_sample`]).
    Held(&'a mut Sample),
    /// Read where it lies for the length of the call, a part of it in several slices: one the
    /// subscriber held back in its chunks, or a reply lent walked across its answerer's memory.
    Walked(&'a WalkedSample<'a>),
}

impl Delivery<'_> {
    /// The sample, read where it lies, each part in one slice or walked.
    pub fn walked(&self) -> WalkedSample<'_> {
        match self {
            Self::Lent(view) => WalkedSample::of(view),
            Self::Held(sample) => WalkedSample::of(&sample.record()),
            Self::Walked(sample) => (*sample).clone(),
        }
    }

    /// Read the sample with each part in one slice: where it lies, or, where a part is walked,
    /// from a copy of the whole sample made for the call.
    pub fn with_view<R>(&self, read: impl FnOnce(&SampleRef<'_>) -> R) -> R {
        match self {
            Self::Lent(view) => read(view),
            Self::Held(sample) => read(&sample.record()),
            Self::Walked(sample) => match sample.flat() {
                Some(view) => read(&view),
                None => {
                    let mut whole = alloc::vec![0; sample.whole_len()];
                    read(&sample.copy_whole(&mut whole))
                }
            },
        }
    }

    /// Who published the sample, when it says.
    pub fn source_info(&self) -> Option<&wz_session_core::sample::SourceInfo> {
        match self {
            Self::Lent(view) => view.source_info,
            Self::Held(sample) => sample.record().source_info,
            Self::Walked(sample) => sample.source_info(),
        }
    }

    /// The sample's timestamp, when it carries one.
    pub fn timestamp_hint(&self) -> Option<wz_session_core::sample::TimestampHint> {
        match self {
            Self::Lent(view) => view.timestamp_hint(),
            Self::Held(sample) => sample.record().timestamp_hint(),
            Self::Walked(sample) => sample.timestamp_hint(),
        }
    }

    /// The sample as a value of its own: a lent or walked one is copied out once, a held one
    /// moved out, leaving the machine an empty one to drop, which holds no memory.
    pub fn into_sample(self) -> Sample {
        match self {
            Self::Lent(view) => Sample::from_record(view),
            Self::Held(sample) => core::mem::replace(sample, Sample::new_del(String::new())),
            walked @ Self::Walked(_) => walked.with_view(Sample::from_record),
        }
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
/// WHILE this `State` mutex is held (`deliver_and_flush` / `flush_sequenced` /
/// the ingest path all call them under the guard). This matches zenoh holding
/// the `zlock` across `callback.call` (advanced_subscriber.rs): a callback that
/// re-enters this same subscriber's `State` (e.g. by inspecting it) would
/// deadlock, so callbacks must stay self-contained. Issuing a recovery / history
/// GET is deliberately deferred OUTSIDE the lock (the `RecoveryRequest` return +
/// the host's `issue_recovery_get`) for exactly this reason.
pub struct State {
    /// Every source the subscriber orders, of both kinds, in one table of
    /// `MAX_ADVANCED_SOURCES` rows keyed by the source's name ([`SourceKey`]), each row's kind a
    /// column of it ([`SourceRow`]): a sequenced source by its `(zid, eid)`, a timestamped one by
    /// its timestamp's id. Both kinds share the rows, so a subscriber that hears both orders as
    /// many sources as one that hears one kind.
    ///
    /// # The timestamped kind
    ///
    /// R2522 — TIMESTAMP-mode ordering: the newest instant delivered per
    /// timestamp-id, which is the second of upstream's three `handle_sample`
    /// arms (`zenoh-ext/src/advanced_subscriber.rs` @ `} else if let Some(timestamp) = sample.timestamp() {`).
    ///
    /// # Why the key is the TIMESTAMP's id and not a source_info zid
    ///
    /// These samples carry no source_info at all — that is what makes them the
    /// timestamped case. Upstream keys on `*timestamp.get_id()`, so the identity
    /// is the clock's, and two publishers sharing a zid share a state exactly as
    /// they do upstream.
    ///
    /// # Why a bare instant and not a `SourceState`, and what that gives up
    ///
    /// Read at the pin rather than assumed, because the assumption was wrong:
    /// upstream does NOT keep a bare instant. `zenoh-ext/src/advanced_subscriber.rs`
    /// @ `timestamped_states: LruCache<ID, SourceState<Timestamp>>,` reuses the
    /// SAME struct as the sequenced side, so the timestamped state carries
    /// `pending_samples` and `pending_queries` too.
    ///
    /// Two of those fields genuinely do not apply here and one does:
    ///
    /// * `Miss` / `nb` — never computed for a timestamped source in either
    ///   implementation. "The sample after this one" is not a thing a clock
    ///   defines, and upstream's timestamped arm calls no miss handler.
    /// * `pending_queries` — R2553 BUILT it ([`TimestampedState`]), because the
    ///   `uhlc` late-publisher GET needs the same one-in-flight gate the
    ///   sequenced side has.
    /// * `pending_samples` — still absent, and still the named residual: upstream
    ///   buffers a timestamped sample while a history GET is in flight
    ///   (`if (states.global_pending_queries == 0 && state.pending_queries == 0)
    ///   || states.max_history_depth == 1`) so the older recovered samples
    ///   deliver before the live ones, spilling through
    ///   `flush_timestamped_source` at the depth bound. wz's map holds the
    ///   ordering core plus the query gate, so a timestamped source seen DURING
    ///   the startup history query still delivers live-first.
    ///
    /// That remaining gap is a named residual of `ext-pubsub-advanced-history`,
    /// not an oversight of this field: it is the same buffering the sequenced
    /// side gets from `history_pending` + `max_history_depth` above, and the
    /// order this doc prescribed — the `uhlc` shape first, so the buffering has
    /// a subject — is the order R2552 + R2553 took.
    ///
    /// The comparison is `wz_session_core::sample::timestamp_strictly_newer`,
    /// which already implements uhlc's `(time, 16-byte LE id)` `Ord` — the
    /// primitive the storage plane's newer-wins gate keys off. STRICTLY newer,
    /// so a retransmission at an equal instant is dropped; upstream's
    /// `last_delivered.map(|t| t < *timestamp)` says the same.
    ///
    /// Ungated on purpose: `ext-pubsub-advanced-subscriber` (this module's own
    /// gate) now pulls `pubsub-timestamp`, so a `#[cfg]` here would be
    /// vacuously true — a condition that can never be false reads as coverage
    /// while grading nothing.
    sources: Sources<SourceKey, SourceRow>,
    /// The samples the sources hold back until they may go on: chains of the chunks of the
    /// subscriber's own share, each source's chain headed in its row. A sequenced source's
    /// are found by their sequence number and a timestamped source's by their time alone, since
    /// every sample of one timestamped row carries that row's timestamp id.
    ///
    /// A handle and not the table, so a host that hands on a record kept apart from every chain
    /// reads it by its token with no lock held while a walk of the state takes and gives other
    /// chunks (`held::Kept`): a borrow of the state claims none of the chunks. `None` for a share
    /// of no chunk.
    #[cfg(feature = "advanced-recovery")]
    held: Option<Held>,
    /// The share and the span [`Self::new`] made for the state, which [`Self::held`] names; none
    /// where the host keeps the share (`Self::write_in`).
    #[cfg(all(
        feature = "advanced-recovery",
        any(test, feature = "callback-outlet", not(feature = "engine-host"))
    ))]
    _own_hold: Option<Box<OwnHold>>,
    /// What the hold-back does with a sample it has no chunks free for (`HoldBack`).
    #[cfg(feature = "advanced-recovery")]
    overflow: Overflow,
    /// The host's outs, set for a walk of its column alone ([`Self::walk`]); none outside one,
    /// where the machine calls its callbacks.
    #[cfg(feature = "engine-host")]
    host: Option<HostOut>,
    /// The sample callback a machine walked with no engine's column delivers to.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    on_sample: OnSample,
    /// R2814 — every declared sample-miss listener; see [`MissHandlers`].
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    miss_handlers: MissHandlers,
    /// The samples lost that no miss listener is told of outside a host's walk
    /// ([`Self::unattributed_losses`]).
    lost: u64,
    /// R311y82 — whether forward gaps BUFFER + trigger a recovery GET (true)
    /// or report a [`Miss`] and deliver past the gap (false, the plain
    /// declare).
    #[cfg(feature = "advanced-recovery")]
    retransmission: bool,
    /// R311y86 — how many GLOBAL history GETs are in flight. While it is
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
    global_pending_queries: usize,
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
    /// Whether the periodic gets are one job per sequenced source, each started when the source is
    /// first met, as both upstreams run them (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    /// `static z_result_t __unsafe_ze_advanced_subscriber_spawn_periodic_query(`), the history get
    /// out or not as [`Self::contract`] says, rather than one job of the subscriber's host over
    /// every source.
    #[cfg(feature = "advanced-recovery")]
    source_jobs: bool,
    /// Where a job's start or stop goes outside a walk of an engine's column: the host's callback.
    #[cfg(all(
        feature = "advanced-recovery",
        any(test, feature = "callback-outlet", not(feature = "engine-host"))
    ))]
    on_job: OnJob,
    /// The upstream whose rules the recovery triggers follow where zenoh and zenoh-pico differ: a
    /// beacon's and the periodic gets'. Each preset's door hands its own, as data, so the one
    /// machine keeps both rule sets and no build switch picks between them.
    #[cfg(feature = "advanced-recovery")]
    contract: AdvancedContract,
}

// SAFETY: the share the state names by its address is its own (`State::_own_hold`) or one its
// host keeps for its life (`State::write_in`), reached through the state alone but for the records
// the state keeps for its host; every other field is `Send` and `Sync` as the state was before
// it named the span by address.
unsafe impl Send for State {}
// SAFETY: as `Send`.
unsafe impl Sync for State {}

impl State {
    /// A machine that delivers to `on_sample` and reports holes to `miss_handlers`, with
    /// forward gaps reported and delivered past (the plain subscriber) and no history get in
    /// flight. [`Self::with_retransmission`] and [`Self::with_history`] configure the rest.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub fn new(
        on_sample: Box<dyn FnMut(Delivery<'_>) + Send>,
        miss_handlers: MissHandlers,
    ) -> Self {
        Self::delivering_to(OnSample::boxed(on_sample), miss_handlers)
    }

    /// [`Self::new`] over a sample callback in either of its forms.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub fn delivering_to(on_sample: OnSample, miss_handlers: MissHandlers) -> Self {
        // The box stays where it is as it moves into the state, and the share with it.
        #[cfg(feature = "advanced-recovery")]
        let mut own = Box::new(OwnHold {
            share: ChunkShare::none(),
            span: PendingSpan::empty(),
        });
        // SAFETY: the span was just made zero, and is the share's alone while the state lives.
        #[cfg(feature = "advanced-recovery")]
        let held = unsafe {
            own.share = span_share(PendingSpan::at(NonNull::from(&mut own.span)))
                .unwrap_or_else(ChunkShare::none);
            Held::over(NonNull::from(&mut own.share))
        };
        Self {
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
            global_pending_queries: 0,
            #[cfg(feature = "advanced-history")]
            max_history_depth: usize::MAX,
            #[cfg(feature = "advanced-recovery")]
            source_jobs: false,
            #[cfg(feature = "advanced-recovery")]
            on_job: None,
            #[cfg(feature = "advanced-recovery")]
            contract: AdvancedContract::default(),
        }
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
    /// its own for each, and asks each period's gets of [`Self::periodic_list`].
    #[cfg(all(
        feature = "advanced-recovery",
        any(test, feature = "callback-outlet", not(feature = "engine-host"))
    ))]
    pub fn with_source_jobs(mut self, on_job: Box<dyn FnMut(JobOut) -> bool + Send>) -> Self {
        self.source_jobs = true;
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
        self.global_pending_queries = global_pending_queries;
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
    /// # Safety
    /// `hold`'s share and chunks stand while the state does, and nothing but the state reaches them
    /// but a host reading a record the state keeps for it.
    #[cfg(feature = "engine-host")]
    pub(crate) unsafe fn write_in(
        place: &mut core::mem::MaybeUninit<Self>,
        hold: HoldIn,
        retransmission: bool,
        global_pending_queries: usize,
        max_history_depth: usize,
        source_jobs: bool,
        contract: AdvancedContract,
    ) -> &mut Self {
        let at = place.as_mut_ptr();
        // SAFETY: each field is written once through a pointer to it, inside the place.
        unsafe {
            core::ptr::addr_of_mut!((*at).sources).write(Sources::new());
            core::ptr::addr_of_mut!((*at).held).write(hold.held);
            #[cfg(any(test, feature = "callback-outlet"))]
            core::ptr::addr_of_mut!((*at)._own_hold).write(None);
            core::ptr::addr_of_mut!((*at).overflow).write(hold.overflow);
            core::ptr::addr_of_mut!((*at).host).write(None);
            #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
            core::ptr::addr_of_mut!((*at).on_sample).write(OnSample::none());
            #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
            core::ptr::addr_of_mut!((*at).miss_handlers).write(MissHandlers::default());
            core::ptr::addr_of_mut!((*at).lost).write(0);
            core::ptr::addr_of_mut!((*at).retransmission).write(retransmission);
            core::ptr::addr_of_mut!((*at).global_pending_queries).write(global_pending_queries);
            core::ptr::addr_of_mut!((*at).max_history_depth).write(max_history_depth);
            core::ptr::addr_of_mut!((*at).source_jobs).write(source_jobs);
            #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
            core::ptr::addr_of_mut!((*at).on_job).write(None);
            core::ptr::addr_of_mut!((*at).contract).write(contract);
        }
        // Every field is named here, so a field added to the state and not written above fails
        // to compile rather than leaving its place unwritten.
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
                global_pending_queries: _,
                max_history_depth: _,
                source_jobs: _,
                #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
                    on_job: _,
                contract: _,
            } = state;
        };
        // SAFETY: every field was written above.
        unsafe { place.assume_init_mut() }
    }

    /// Whether `address` lies in the chunks the sources hold samples back in: the span the state
    /// made or its host lent, or its session's table, apart from the state's own place.
    #[cfg(feature = "advanced-recovery")]
    pub fn holds_at(&self, address: usize) -> bool {
        self.held.is_some_and(|held| held.holds(address))
    }

    /// Let go of every record the sources hold back: the subscriber goes, and its chunks go back
    /// whole to the table that lent them.
    #[cfg(feature = "engine-host")]
    pub(crate) fn let_go_every_held(&mut self) {
        let Some(mut held) = self.held else {
            return;
        };
        for (_, _, row) in self.sources.iter_mut() {
            if let Some(chain) = row.held_mut() {
                held.chain_let_go_all(chain);
            }
        }
    }

    /// The listener registry, for declaring and retracting a listener.
    #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
    pub fn miss_handlers(&mut self) -> &mut MissHandlers {
        &mut self.miss_handlers
    }

    /// Walk the machine as its host does, as a column of its subscriber's row: `step` runs with
    /// what it hands on, holes and samples alike, handed to `host`'s outs as it goes, in order.
    #[cfg(feature = "engine-host")]
    pub(crate) fn walk(&mut self, host: HostOut, step: impl FnOnce(&mut Self)) {
        self.host = Some(host);
        step(self);
        self.host = None;
    }

    /// The samples this subscriber lost that no miss listener was told of: a sample of no source
    /// (timestamped or plain) it had no room to hold back. A host that takes the count
    /// (`Self::take_unattributed_losses`) keeps what it took itself.
    pub fn unattributed_losses(&self) -> u64 {
        self.lost
    }

    /// [`Self::unattributed_losses`], taken: counted from zero again.
    #[cfg(feature = "engine-host")]
    pub(crate) fn take_unattributed_losses(&mut self) -> u64 {
        core::mem::take(&mut self.lost)
    }

    /// The most records the span a subscriber holds samples back in when its host lends none
    /// holds at once.
    #[cfg(all(test, feature = "engine-host"))]
    pub(crate) fn inline_span_records() -> usize {
        super::held::most_records(INLINE_SPAN_BYTES)
    }

    /// Let go of the record `kept` holds.
    #[cfg(feature = "engine-host")]
    pub(crate) fn let_go_kept(&mut self, kept: Kept) {
        if let Some(mut held) = self.held {
            held.let_go(kept);
        }
    }

    /// Hand a get to the host in a walk of its column, which asks it once the walk let go of the
    /// state: `false` when the host could not keep it, or outside a walk, a get that does not go
    /// out, whose mark is the caller's to take back ([`Self::take_back_history`],
    /// [`Self::take_back_source`]).
    #[cfg(feature = "engine-host")]
    #[must_use]
    pub(crate) fn ask(&self, ask: wz_capi_port::column::Ask) -> bool {
        self.host.is_some_and(|host| host.ask(ask))
    }

    /// Take back the mark of a history get that did not go out, as if it had not been asked: no
    /// end of it ever comes to take it back, and the history would be out for good, holding every
    /// sample back. Nothing is flushed: the walk that marked it held nothing back under it, and
    /// zenoh-pico likewise takes back the mark of a get it could not issue
    /// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    /// `_Z_ERROR("Failed to query for timestamped samples");`).
    #[cfg(feature = "engine-host")]
    pub(crate) fn take_back_history(&mut self) {
        self.global_pending_queries = self.global_pending_queries.saturating_sub(1);
    }

    /// Take back the mark of a get of the source `tag` names that did not go out, as
    /// [`Self::take_back_history`] does the history's: the source is asked again on its next
    /// trigger, which the mark left standing would refuse for good.
    #[cfg(feature = "engine-host")]
    pub(crate) fn take_back_source(&mut self, tag: SourceTag) {
        match self.sources.tagged_mut(tag) {
            Some((_, SourceRow::Sequenced(state))) => {
                state.pending_queries = state.pending_queries.saturating_sub(1);
            }
            Some((_, SourceRow::Timestamped(state))) => {
                state.pending_queries = state.pending_queries.saturating_sub(1);
            }
            None => {}
        }
    }

    /// [`Self::handle_recovered`] of a recovery or history reply, read where it lies: lent when its
    /// parts lie in one slice each (`super::plans::recovered_record`), and walked across its
    /// answerer's memory otherwise ([`Delivery::Walked`]), copied only where it is held back. An
    /// error reply recovers nothing.
    // Out of line: every host's walk of its machine reads a reply through this one body.
    #[cfg(feature = "engine-host")]
    #[inline(never)]
    pub(crate) fn handle_recovered_reply(
        &mut self,
        reply: &wz_session_core::reply_sink::ReplyRef<'_>,
        now_ms: u64,
    ) -> Option<RecoveryRequest> {
        if let Some(sample) = super::plans::recovered_record(reply) {
            return self.handle_recovered(&sample, now_ms);
        }
        self.handle_walked(&WalkedSample::of_reply(reply)?, false, now_ms)
    }

    /// Keep `key`, a token's own key, apart from every chain for the get its host asks on it,
    /// held by the token answered until the get is asked: `None` when too few chunks are free.
    #[cfg(feature = "engine-host")]
    pub(crate) fn keep_key(&mut self, key: &str) -> Option<Kept> {
        self.held?.keep(&WalkedSample::of(&key_only(key)))
    }

    /// The table of the sources, and what their samples go on through.
    // Out of line: each step of a source's samples inlined the hold-back's place and the outlet.
    #[inline(never)]
    fn parts(&mut self) -> (&mut Sources<SourceKey, SourceRow>, Outlet<'_>) {
        // Under zenoh-pico's contract a source's job waits for the history get's end.
        #[cfg(feature = "advanced-history")]
        let jobs_now =
            self.contract.linked() == AdvancedContract::Zenoh || self.global_pending_queries == 0;
        #[cfg(all(feature = "advanced-recovery", not(feature = "advanced-history")))]
        let jobs_now = true;
        (
            &mut self.sources,
            Outlet {
                #[cfg(feature = "advanced-recovery")]
                held: self.held,
                #[cfg(feature = "advanced-recovery")]
                overflow: self.overflow,
                #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
                on_sample: &mut self.on_sample,
                #[cfg(any(test, feature = "callback-outlet", not(feature = "engine-host")))]
                miss_handlers: &mut self.miss_handlers,
                #[cfg(feature = "advanced-history")]
                lost: &mut self.lost,
                #[cfg(feature = "engine-host")]
                host: self.host,
                #[cfg(feature = "advanced-recovery")]
                source_jobs: self.source_jobs && jobs_now,
                #[cfg(all(
                    feature = "advanced-recovery",
                    any(test, feature = "callback-outlet", not(feature = "engine-host"))
                ))]
                on_job: &mut self.on_job,
                #[cfg(not(any(test, feature = "callback-outlet", not(feature = "engine-host"))))]
                quiet: Quiet,
            },
        )
    }

    /// R2522 — upstream's SECOND and THIRD `handle_sample` arms: what to do
    /// with a sample that carries no `source_info`, and therefore no sequence
    /// number to order on.
    ///
    /// Upstream splits that case in two — `zenoh-ext/src/advanced_subscriber.rs` @ `} else if let Some(timestamp) = sample.timestamp() {`
    /// is the first half and its trailing `else` the second — and so does this:
    ///
    /// * WITH a timestamp — order by the clock. The sample is admitted only
    ///   when its instant is STRICTLY newer than the newest already delivered
    ///   for the same timestamp-id, so a retransmission at an equal instant and
    ///   a late arrival at an older one are both dropped. Upstream's
    ///   `state.last_delivered.map(|t| t < *timestamp).unwrap_or(true)` is the
    ///   same predicate; [`wz_session_core::sample::timestamp_strictly_newer`]
    ///   is the uhlc `(time, 16-byte LE id)` comparison it resolves to.
    /// * WITHOUT one — there is nothing to order by and nothing to
    ///   de-duplicate against, so deliver unconditionally. This is the arm wz
    ///   already had, and the reason it must stay LAST: it is the fallback, not
    ///   the rule.
    ///
    /// R2554 — ONE arm table, reached by every ingest path in every build. It
    /// used to be two (a `&SampleRef<'_>` copy for the live paths and an owned
    /// `Sample` copy for the recovered one), which is the duplication
    /// [`State::route_sample`] documents the cost of.
    /// R2555 — and it now BUFFERS as well as orders, which is the arm's second
    /// half and this atom's last residual. Upstream holds a timestamped sample
    /// while a history GET is in flight so the older recovered samples deliver
    /// ahead of it: `zenoh-ext/src/advanced_subscriber.rs` @ `if (states.global_pending_queries == 0 && state.pending_queries == 0)`
    /// selects between delivering now and buffering, and the buffer drains
    /// through `flush_timestamped_source`. wz's `history_pending` is that
    /// `global_pending_queries == 0` test and [`TimestampedState::pending_queries`]
    /// the per-source one.
    ///
    /// THE `max_history_depth == 1` ESCAPE IS UPSTREAM'S AND IS KEPT: a buffer
    /// of one can hold nothing that reordering would help, so that build
    /// delivers live rather than storing a single sample to hand straight back.
    fn deliver_unsequenced(&mut self, sample: Delivery<'_>, now_ms: u64) {
        let Some(ts) = sample.timestamp_hint() else {
            self.parts().1.deliver(sample);
            return;
        };
        #[cfg(feature = "advanced-history")]
        let history_pending = self.global_pending_queries != 0;
        #[cfg(feature = "advanced-history")]
        let max_history_depth = self.max_history_depth;
        let (sources, mut out) = self.parts();
        #[cfg(feature = "advanced-recovery")]
        let may_go = |_: usize, row: &SourceRow| row.idle();
        #[cfg(not(feature = "advanced-recovery"))]
        let may_go = |_: usize, _: &SourceRow| true;
        let key = SourceKey::Timestamped(ts.zid.clone());
        let made = || SourceRow::Timestamped(TimestampedState::new(now_ms));
        let Some((_, SourceRow::Timestamped(state))) = sources.entry(&key, made, may_go) else {
            // A source the table has no row for goes on as it came, ordered by nothing.
            out.deliver(sample);
            return;
        };
        // R2621 — a sample IS being heard from, so the retention clock restarts.
        #[cfg(feature = "advanced-retention")]
        state.retention.touch(now_ms);

        // STRICTLY newer, so a retransmission at an equal instant and a late
        // arrival at an older one are both dropped before anything else.
        if let Some(last) = &state.last_delivered {
            if !wz_session_core::sample::timestamp_strictly_newer(&ts, last) {
                return;
            }
        }

        #[cfg(feature = "advanced-history")]
        if (history_pending || state.pending_queries != 0) && max_history_depth != 1 {
            // Past the depth the source is flushed, as upstream's bound flushes it.
            let held = out.hold_back(
                &mut state.held,
                Order::Time,
                ts.time,
                sample,
                &mut newer_goes(&mut state.last_delivered),
            );
            if held && state.held.held() >= max_history_depth {
                flush_timestamped(state, &mut out);
            }
            return;
        }

        state.last_delivered = Some(ts);
        out.deliver(sample);
    }

    /// R2554 — THE SHAPE FORK, and there is exactly one of it.
    ///
    /// Upstream's `handle_sample` is a single function with three arms, called
    /// from nine sites; wz had the arms spread over THREE independent forks on
    /// `source_info` — the recovery-off live path, the recovery-on live path,
    /// and the reply path — and that is not a tidiness observation, it is the
    /// measured generator of a shipped defect. R2522 built the timestamped arm
    /// into TWO of the three; its commit message names the two it knew about
    /// ("shared by handle and handle_live") and its diff never touches the
    /// third, which sat 700 lines away over a different input type. A
    /// timestamped publisher's whole cache was therefore unreachable through
    /// every GET this module issues, for thirty rounds, and nothing could say
    /// so because no single place listed the arms.
    ///
    /// So the fork lives here, once, and the terminal arms are taken here:
    ///
    /// * WITH a timestamp and no `source_info` — order by the clock
    ///   ([`Self::deliver_unsequenced`]), STRICTLY newer per timestamp-id.
    /// * WITH neither — nothing to order by and nothing to de-duplicate
    ///   against, so deliver unconditionally. It must stay LAST: it is the
    ///   fallback, not the rule.
    /// * WITH `source_info` — the SEQUENCED arm, which is the one case this
    ///   cannot finish itself, because what a forward gap may do differs by
    ///   build (a recovery-off build reports a [`Miss`] and advances; a
    ///   recovery-on build buffers and asks for a retransmission). That case is
    ///   handed back to the caller with the source identity already read off
    ///   the sample, so no caller re-derives it.
    ///
    /// Returning the identity rather than taking a `key` argument also removes
    /// a state that could previously be constructed: the old
    /// `ingest_sequenced(key, sn, sample, ..)` let a caller pass a key that
    /// DISAGREED with the sample's own `source_info`. Every test did pass them
    /// redundantly; production could not, but nothing said so.
    ///
    /// R2814 — the identity comes back as an [`EntityGlobalId`] plus the
    /// sequence number, and a record whose zid is outside `1..=16` bytes takes
    /// the unsequenced arm. That is [`wz_session_core::sample::SourceInfo`]'s
    /// own contract ("any value outside `1..=16` should be treated by consumers
    /// as an absence-of-source"), and it is now decided here, once, instead of
    /// every sequenced arm keying on an empty zid.
    fn route_sample<'a>(
        &mut self,
        sample: Delivery<'a>,
        now_ms: u64,
    ) -> Option<(EntityGlobalId, u32, Delivery<'a>)> {
        let sequenced = sample
            .source_info()
            .and_then(|info| info.source_id().map(|id| (id, info.sn)));
        match sequenced {
            Some((source, sn)) => Some((source, sn, sample)),
            None => {
                self.deliver_unsequenced(sample, now_ms);
                None
            }
        }
    }
}

/// R2555 — flush ONE timestamped source's reorder buffer, oldest instant
/// first. The wz mirror of `zenoh-ext/src/advanced_subscriber.rs` @ `fn flush_timestamped_source(`,
/// including both of its guards and its whole-buffer drain.
///
/// ⚠ THE `pending_queries != 0` GUARD IS UPSTREAM'S AND IS NOT A MISTAKE TO
/// CORRECT HERE, though it reads like one: it means the depth-bound spill
/// does NOTHING while this source's own GET is outstanding, so the buffer
/// can exceed the bound until that GET completes. Upstream carries exactly
/// that, and the guard is what makes the flush safe to call from all three
/// of its sites without each re-testing it. The bound is honoured the
/// moment the GET's terminal Final runs
/// ([`State::finish_timestamped_recovery`]).
///
/// ⚠⚠ It drains the WHOLE buffer where the sequenced spill (R2503) pops
/// only the oldest. That difference is upstream's too, and it follows from
/// the ordering: the sequenced buffer is waiting for a specific missing
/// sequence number to arrive and must keep the rest, while a clock defines
/// no hole to wait for — everything held is simply older than now.
///
/// The held samples are the records of the source's own chain, each compared by its
/// own timestamp through [`wz_session_core::sample::timestamp_strictly_newer`]
/// rather than an open-coded `u64` test.
#[cfg(feature = "advanced-history")]
fn flush_timestamped(state: &mut TimestampedState, out: &mut Outlet<'_>) {
    if state.pending_queries != 0 {
        return;
    }
    out.drain(
        &mut state.held,
        Order::Time,
        &mut newer_goes(&mut state.last_delivered),
    );
}

/// What a timestamped source's held sample goes on by: only when it is newer than the last handed
/// on, which it then is; the others are let go.
#[cfg(feature = "advanced-history")]
fn newer_goes(
    last_delivered: &mut Option<TimestampHint>,
) -> impl FnMut(u64, Option<&TimestampHint>, &mut dyn Report) -> bool + '_ {
    move |_: u64, ts: Option<&TimestampHint>, _: &mut dyn Report| match ts {
        Some(ts)
            if last_delivered
                .as_ref()
                .is_none_or(|last| timestamp_strictly_newer(ts, last)) =>
        {
            *last_delivered = Some(ts.clone());
            true
        }
        _ => false,
    }
}

#[cfg(not(feature = "advanced-recovery"))]
impl State {
    /// The zenoh `handle_sample` state machine (retransmission-off subset).
    ///
    /// R2554 — the shape decision is NOT made here any more; it is made once,
    /// in [`State::route_sample`], which also takes the two terminal arms. What
    /// is left here is the part that genuinely differs by build: a forward gap
    /// in a build with no retransmission reports a [`Miss`] and advances past
    /// it, where the recovery build buffers and asks.
    pub fn handle(&mut self, view: &SampleRef<'_>, now_ms: u64) {
        let Some((source, sn, sample)) = self.route_sample(Delivery::Lent(view), now_ms) else {
            return;
        };
        let (sources, mut out) = self.parts();
        // With nothing held back and no get, every row may go to a new source.
        let key = SourceKey::Sequenced(source);
        let made = || SourceRow::Sequenced(SourceState::new(now_ms));
        let Some((_, SourceRow::Sequenced(state))) = sources.entry(&key, made, |_, _| true) else {
            // A table of no rows orders nothing.
            out.deliver(sample);
            return;
        };
        match state.last_delivered {
            // First sample from this source: deliver, record.
            None => {
                out.deliver(sample);
                state.last_delivered = Some(sn);
            }
            // In order: deliver, advance.
            Some(last) if sn == last.wrapping_add(1) => {
                out.deliver(sample);
                state.last_delivered = Some(sn);
            }
            // Forward gap (no retransmission): report the miss, deliver,
            // advance past it (zenoh advanced_subscriber.rs:521-535).
            Some(last) if sn_follows(last, sn) => {
                out.report().fire(Miss {
                    source,
                    nb: sn_gap(last, sn),
                });
                out.deliver(sample);
                state.last_delivered = Some(sn);
            }
            // At or before the last delivered on the ring: duplicate / out-of-order-late — drop.
            Some(_) => {}
        }
    }
}

#[cfg(feature = "advanced-recovery")]
impl State {
    /// Ingest a LIVE sample (the subscriber callback path). Returns a
    /// [`RecoveryRequest`] when a forward gap on a retransmission-enabled
    /// source needs a `_sn`-range recovery GET; the caller issues it OUTSIDE
    /// the state lock. `now_ms` is the host's clock reading.
    pub fn handle_live(&mut self, view: &SampleRef<'_>, now_ms: u64) -> Option<RecoveryRequest> {
        self.admit(Delivery::Lent(view), true, now_ms)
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
    pub fn ingest(
        &mut self,
        mut sample: Sample,
        live: bool,
        now_ms: u64,
    ) -> Option<RecoveryRequest> {
        self.admit(Delivery::Held(&mut sample), live, now_ms)
    }

    /// Ingest a RECOVERED sample read where its reply lies (a recovery or history get's reply),
    /// as [`Self::ingest`] does an owned one: `live = false`, as the get that produced it is the
    /// one in flight. A sample handed on at once is not copied.
    pub fn handle_recovered(
        &mut self,
        view: &SampleRef<'_>,
        now_ms: u64,
    ) -> Option<RecoveryRequest> {
        self.admit(Delivery::Lent(view), false, now_ms)
    }

    /// [`Self::ingest`] of a sample read where it lies with a part of it walked: one its host kept
    /// for its turn, or a reply lent walked. `live` is [`Self::ingest`]'s.
    #[cfg(feature = "engine-host")]
    pub(crate) fn handle_walked(
        &mut self,
        sample: &WalkedSample<'_>,
        live: bool,
        now_ms: u64,
    ) -> Option<RecoveryRequest> {
        self.admit(Delivery::Walked(sample), live, now_ms)
    }

    /// [`Self::ingest`] of a sample lent, held or walked.
    fn admit(&mut self, sample: Delivery<'_>, live: bool, now_ms: u64) -> Option<RecoveryRequest> {
        let (source, sn, sample) = self.route_sample(sample, now_ms)?;
        self.ingest_sequenced(source, sn, sample, live, now_ms)
    }

    /// The sequenced-ordering arm (zenoh `handle_sample`
    /// advanced_subscriber.rs:497-540), reached only through [`Self::ingest`].
    ///
    /// R2554 — the `key` / `sn` parameters are gone: they were always the
    /// sample's own `source_info` read back out, and passing them separately
    /// let a caller state an identity the sample contradicted.
    fn ingest_sequenced(
        &mut self,
        source: EntityGlobalId,
        sn: u32,
        sample: Delivery<'_>,
        live: bool,
        now_ms: u64,
    ) -> Option<RecoveryRequest> {
        let retransmission = self.retransmission;
        #[cfg(feature = "advanced-history")]
        let history_pending = self.global_pending_queries != 0;
        #[cfg(feature = "advanced-history")]
        let max_history_depth = self.max_history_depth;
        // With no history config there is no bound, which is upstream's answer (below).
        #[cfg(not(feature = "advanced-history"))]
        let max_history_depth = usize::MAX;
        let (sources, mut out) = self.parts();
        let Some(Met {
            tag,
            made,
            value: SourceRow::Sequenced(state),
        }) = sources.entry_met(
            &SourceKey::Sequenced(source),
            || SourceRow::Sequenced(SourceState::new(now_ms)),
            |_, row| row.idle(),
        )
        else {
            // Every row holds samples back or waits on a get: a source with none goes on as it
            // came, ordered by nothing.
            out.deliver(sample);
            return None;
        };
        // R2621 — delivery is activity, as on the two paths above.
        #[cfg(feature = "advanced-retention")]
        state.retention.touch(now_ms);

        // R311y86 — while the startup history GET is in flight, a first sample (live or
        // recovered) is HELD so the whole history delivers in order on completion (zenoh
        // advanced_subscriber.rs:504-516). The trigger below still asks the source from no number,
        // as both upstreams' subscriber callbacks ask after the sample whatever get is out:
        // `zenoh-ext/src/advanced_subscriber.rs` @ `&& !state.pending_samples.is_empty()`, and
        // `vendor/zenoh-pico/src/api/advanced_subscriber.c` @
        // `if (state != NULL && states->_retransmission && state->_pending_queries == 0 &&`.
        #[cfg(feature = "advanced-history")]
        let held_for_history = history_pending;
        #[cfg(not(feature = "advanced-history"))]
        let held_for_history = false;
        // How many held samples spill the oldest, where the sample is held: the history's depth
        // for a first sample, and past a forward gap with retransmission no bound but the span's,
        // as both upstreams hold a gap until its get ends, the history's depth bounding only the
        // history arm and the timestamped one (`zenoh-ext/src/advanced_subscriber.rs` @
        // `if states.retransmission {`, and `vendor/zenoh-pico/src/api/advanced_subscriber.c` @
        // `if (states->_retransmission) {`); the recovery GET (below) back-fills the hole.
        let hold_depth = match state.last_delivered {
            None => held_for_history.then_some(max_history_depth),
            Some(last) => (retransmission && sn != last.wrapping_add(1) && sn_follows(last, sn))
                .then_some(usize::MAX),
        };
        if let Some(depth) = hold_depth {
            let held = out.hold_back(
                &mut state.held,
                Order::Sn,
                u64::from(sn),
                sample,
                &mut in_order_goes(&mut state.last_delivered, source),
            );
            // R2503 — SPILL, and note the order: upstream inserts FIRST and then checks, so the
            // buffer transiently holds depth + 1; check, then insert would drop the sample that
            // just arrived instead of the oldest one. The spill DELIVERS the oldest and drains
            // its contiguous successors rather than dropping it: a "bounded" buffer that dropped
            // would pass a length assertion and silently lose a sample.
            if held && state.held.held() >= depth {
                if let Some((first, at)) = out.first(&state.held, Order::Sn) {
                    out.hand_on(&mut state.held, at);
                    state.last_delivered = u32::try_from(first).ok();
                    drain_contiguous(state, &mut out);
                }
            }
        } else {
            match state.last_delivered {
                // First sample / in order: deliver, advance, drain contiguous buffer.
                None => deliver_and_flush(state, sn, sample, &mut out),
                Some(last) if sn == last.wrapping_add(1) => {
                    deliver_and_flush(state, sn, sample, &mut out)
                }
                // Forward gap, no retransmission: report the miss, deliver, advance.
                Some(last) if sn_follows(last, sn) => {
                    out.report().fire(Miss {
                        source,
                        nb: sn_gap(last, sn),
                    });
                    out.deliver(sample);
                    state.last_delivered = Some(sn);
                }
                // At or before the last delivered on the ring: duplicate / out-of-order-late —
                // drop.
                Some(_) => {}
            }
        }

        // A source first met by a live sample asks for its periodic job, after the sample, as
        // zenoh-pico's subscriber callback spawns it
        // (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
        // `if (state != NULL && new_source) {`); a recovered sample's source waits for the history.
        if live && made {
            out.start_job(state, tag);
        }

        // Sample-driven trigger (zenoh sub_callback advanced_subscriber.rs:
        // 704-712): a live sample that left the buffer non-empty with no GET
        // in flight issues one for `_sn=last_delivered+1..`.
        if live && retransmission && state.pending_queries == 0 && state.held.held() != 0 {
            state.pending_queries += 1;
            let from_sn = state.last_delivered.map(|s| s.wrapping_add(1));
            Some(RecoveryRequest {
                source,
                tag,
                from_sn,
                to_sn: None,
            })
        } else {
            None
        }
    }

    /// A recovery GET completed (its terminal Final fired): decrement the
    /// in-flight count and, when it reaches 0, flush the reorder buffer —
    /// delivering recovered + buffered samples in order and reporting a
    /// [`Miss`] for any hole the recovery did not fill (zenoh
    /// `SequencedRepliesHandler::drop` -> `flush_sequenced_source`,
    /// advanced_subscriber.rs:1362-1382 / 1266-1306).
    pub fn finish_recovery(&mut self, tag: SourceTag) {
        // R311y87 (review C2) — do NOT flush while the startup history GET is
        // still in flight: a per-source recovery GET (heartbeat/periodic) can
        // complete mid-history; flushing then advances `last_delivered`, so a
        // later (older-sn) history reply for this source hits the dup-drop arm
        // and is silently LOST. Defer the flush to `finish_history` (zenoh gates
        // SequencedRepliesHandler::drop on `global_pending_queries == 0`,
        // advanced_subscriber.rs:1368).
        #[cfg(feature = "advanced-history")]
        let history_pending = self.global_pending_queries != 0;
        let (sources, mut out) = self.parts();
        if let Some((SourceKey::Sequenced(source), SourceRow::Sequenced(state))) =
            sources.tagged_mut(tag)
        {
            state.pending_queries = state.pending_queries.saturating_sub(1);
            let may_flush = state.pending_queries == 0;
            #[cfg(feature = "advanced-history")]
            let may_flush = may_flush && !history_pending;
            if may_flush {
                flush_sequenced(state, *source, &mut out);
            }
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
    #[cfg(feature = "advanced-history")]
    pub fn finish_history(&mut self) {
        self.global_pending_queries = self.global_pending_queries.saturating_sub(1);
        if self.global_pending_queries != 0 {
            return;
        }
        let contract = self.contract.linked();
        let (sources, mut out) = self.parts();
        // The sequenced sources first, then the timestamped ones, as upstream's handler drains
        // its two maps.
        for (tag, key, row) in sources.iter_mut() {
            if let (SourceKey::Sequenced(source), SourceRow::Sequenced(state)) = (key, row) {
                if state.pending_queries == 0 {
                    flush_sequenced(state, *source, &mut out);
                }
                // Each source met while the history was out asks for its periodic job now, as
                // zenoh-pico's history end spawns the job of each source that has none
                // (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
                // `if (_z_fut_handle_is_null(sequenced_state->_periodic_query_handle)) {`);
                // zenoh's spawns every source's anew.
                match contract {
                    AdvancedContract::Zenoh => out.restart_job(state, tag),
                    AdvancedContract::ZenohPico => out.start_job(state, tag),
                }
            }
        }
        for (_, _, row) in sources.iter_mut() {
            if let SourceRow::Timestamped(state) = row {
                flush_timestamped(state, &mut out);
            }
        }
    }

    /// R2621 — RECLAIM SOURCE STATES NOBODY HAS HEARD FROM, the sweep wz had
    /// none of. Returns how many sources were dropped, of both kinds.
    ///
    /// This is the deterministic core; the background task is thin timer glue
    /// over it, the same split the periodic job uses over
    /// [`Self::periodic_requests`]. Written that way so the policy is unit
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
        let mut sweep = |tag: SourceTag, row: &mut SourceRow| {
            let keep = stays(row.retention(), now_ms, retention_period_ms);
            if !keep {
                if let (Some(back), Some(chain)) = (out.held.as_mut(), row.held_mut()) {
                    back.chain_let_go_all(chain);
                }
                if let SourceRow::Sequenced(SourceState { job: true, .. }) = row {
                    out.stop_job(tag);
                }
            }
            keep
        };
        sources.retain(|tag, _, row| sweep(tag, row))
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
        for (_, key, row) in self.sources.iter_mut() {
            if let (SourceKey::Sequenced(source), SourceRow::Sequenced(state)) = (key, row) {
                if source.zid() == zid && eid.is_none_or(|e| e == source.eid()) {
                    state.retention.alive = alive;
                }
            }
        }
        let sources = &mut self.sources;
        if let Some((_, SourceRow::Timestamped(state))) =
            TimestampZid::new(zid).and_then(|id| sources.get_mut(&SourceKey::Timestamped(id)))
        {
            state.retention.alive = alive;
        }
    }

    /// One period of the periodic job `job`, each `_sn=last+1..` recovery request handed to `ask`
    /// with the outlet, which answers whether the request will be asked: one it refuses leaves its
    /// source unmarked, to be asked again the next period. The one body of every host's periodic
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
    fn periodic(
        &mut self,
        job: Job,
        mut ask: impl FnMut(&mut Outlet<'_>, RecoveryRequest) -> bool,
    ) {
        let waits = self.contract.linked() == AdvancedContract::ZenohPico;
        #[cfg(feature = "advanced-history")]
        let history_pending = self.global_pending_queries != 0;
        #[cfg(not(feature = "advanced-history"))]
        let history_pending = false;
        let (sources, mut out) = self.parts();
        match job {
            // Only an image that links the declaration's job ever ticks one; in another the
            // arm is a constant false and its walk over every source is not linked.
            Job::Periodic => {
                if super::options::PeriodicJobs::AtDeclare.linked()
                    == super::options::PeriodicJobs::AtDeclare
                {
                    each_periodic(sources, |request| ask(&mut out, request));
                }
            }
            Job::Source(word) => {
                let tag = SourceTag::of_word(word);
                let Some((SourceKey::Sequenced(source), SourceRow::Sequenced(state))) =
                    sources.tagged_mut(tag)
                else {
                    out.stop_job(tag);
                    return;
                };
                if waits && history_pending {
                    return;
                }
                ask_periodic(*source, tag, state, waits, |request| ask(&mut out, request));
            }
            Job::Retention => {}
        }
    }

    /// One period of `job` (`Self::periodic`), each request handed to `each`, which answers
    /// whether it will be asked.
    pub fn periodic_requests(&mut self, job: Job, mut each: impl FnMut(RecoveryRequest) -> bool) {
        self.periodic(job, |_, request| each(request));
    }

    /// One period's requests of `job` ([`Self::periodic_requests`]) in a list of fixed rows, for a
    /// host that issues them once its lock of the state is let go.
    pub fn periodic_list(&mut self, job: Job) -> PeriodicList {
        let mut list = PeriodicList::new_static();
        self.periodic_requests(job, |request| list.push(request).is_ok());
        list
    }

    /// Hand one period's gets of `job` ([`Self::periodic`]) to the host, each made into the
    /// engine's ask by `ask_of`: a walk's, which holds no list of its own.
    #[cfg(feature = "engine-host")]
    pub(crate) fn ask_periodic(
        &mut self,
        job: Job,
        ask_of: impl Fn(RecoveryRequest) -> wz_capi_port::column::Ask,
    ) {
        self.periodic(job, |out, request| {
            out.host.is_some_and(|host| host.ask(ask_of(request)))
        });
    }

    /// R311y84 — the heartbeat trigger: a beacon reporting the publisher's last
    /// sn `hb_sn` for source `(zid, eid)`. A beacon ahead of `last_delivered`
    /// asks a BOUNDED `_sn=last+1..hb_sn` recovery GET when no GET of the source
    /// is in flight; a source nothing of which was delivered asks `_sn=..hb_sn`.
    /// No-op when retransmission is off.
    ///
    /// Two rules are the contract's ([`Self::with_contract`]): whether a beacon
    /// from a source not met while a history get is out makes the source's row,
    /// and whether a source nothing of which was delivered waits for its GET in
    /// flight.
    pub fn handle_heartbeat(
        &mut self,
        zid: &[u8],
        eid: u32,
        hb_sn: u32,
        now_ms: u64,
    ) -> Option<RecoveryRequest> {
        if !self.retransmission {
            return None;
        }
        // A beacon's zid is one a token decoded, 1..=16 bytes: no other names a source.
        let source = EntityGlobalId::new(zid, eid)?;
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
        let global_pull_in_flight = self.global_pending_queries != 0;
        #[cfg(not(feature = "advanced-history"))]
        let global_pull_in_flight = false;
        let contract = self.contract.linked();
        let key = SourceKey::Sequenced(source);
        let newly_seen = !self.sources.contains_key(&key);
        if newly_seen && global_pull_in_flight && contract == AdvancedContract::ZenohPico {
            return None;
        }
        let sources = &mut self.sources;
        // A beacon from a source the table has no row for asks nothing: every row is busy.
        let Some((slot, SourceRow::Sequenced(state))) = sources.entry(
            &key,
            || SourceRow::Sequenced(SourceState::new(now_ms)),
            |_, row| row.idle(),
        ) else {
            return None;
        };
        // R2621 — a beacon is the publisher saying it is still there, which is
        // exactly what upstream's heartbeat arm refreshes `latest_access` for.
        #[cfg(feature = "advanced-retention")]
        state.retention.touch(now_ms);
        if newly_seen && global_pull_in_flight {
            return None;
        }
        // A source nothing of which was delivered: zenoh asks only with no GET
        // of it in flight
        // (`zenoh-ext/src/advanced_subscriber.rs` @
        // `|| state.last_delivered.is_some_and(|sn| heartbeat_sn > sn))`),
        // zenoh-pico whatever is in flight, every beacon one more GET
        // (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
        // `(_z_seqnumber_diff(heartbeat_sn, state->_last_delivered) > 0 && state->_pending_queries == 0)) {`).
        let asks = match state.last_delivered {
            Some(last) => sn_follows(last, hb_sn) && state.pending_queries == 0,
            None => match contract {
                AdvancedContract::Zenoh => state.pending_queries == 0,
                AdvancedContract::ZenohPico => true,
            },
        };
        if !asks {
            return None;
        }
        state.pending_queries += 1;
        let from_sn = state.last_delivered.map(|s| s.wrapping_add(1));
        Some(RecoveryRequest {
            source,
            tag: sources.tag(slot),
            from_sn,
            to_sn: Some(hb_sn),
        })
    }

    /// R311y100 — the late-publisher trigger: a publisher `(zid, eid)` appeared
    /// (its `@adv` liveliness token Put was detected). Open a recovery slot
    /// (`pending_queries += 1`) so the per-publisher history GET's replies flush
    /// in order, a GET of this source in flight or not, as both upstreams open
    /// one for every token. Answers the source's tag, which the GET's end closes
    /// ([`Self::finish_recovery`]), and none for a source no row is left for.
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
        let (sources, mut out) = self.parts();
        let Some(Met {
            tag,
            made,
            value: SourceRow::Sequenced(state),
            ..
        }) = sources.entry_met(
            &SourceKey::Sequenced(source),
            || SourceRow::Sequenced(SourceState::new(now_ms)),
            |_, row| row.idle(),
        )
        else {
            // Every row is busy: the history of a source with none is not asked for.
            return None;
        };
        // A source first met by its token asks for its periodic job before its history is asked
        // for, as zenoh-pico's liveliness callback spawns it
        // (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
        // `if (state != NULL && new_source) {`, the second of the two).
        if made {
            out.start_job(state, tag);
        }
        // Every token asks, a get of the source out or not, as both upstreams' liveliness
        // callbacks do (`zenoh-ext/src/advanced_subscriber.rs` @
        // `// we should query with the appropriate range to avoid unnecessary retransmissions`).
        state.pending_queries += 1;
        Some(tag)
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
    /// ([`Self::finish_timestamped_recovery`]).
    #[cfg(feature = "advanced-history")]
    pub fn handle_late_timestamped_publisher(
        &mut self,
        zid: &[u8],
        now_ms: u64,
    ) -> Option<SourceTag> {
        let id = TimestampZid::new(zid)?;
        let sources = &mut self.sources;
        let Some((slot, SourceRow::Timestamped(state))) = sources.entry(
            &SourceKey::Timestamped(id),
            || SourceRow::Timestamped(TimestampedState::new(now_ms)),
            |_, row| row.idle(),
        ) else {
            // Every row is busy: the history of a source with none is not asked for.
            return None;
        };
        state.pending_queries += 1;
        Some(sources.tag(slot))
    }

    /// R2555 — open a GLOBAL history slot for a publisher with no readable
    /// identity. Upstream's `states.global_pending_queries += 1` in the third
    /// liveliness arm.
    ///
    /// UNCONDITIONAL, as the two keyed triggers are and as upstream's third arm
    /// increments without testing: repeated tokens from unidentifiable
    /// publishers each cost a GET. De-duplicating on the token key expression
    /// would be a wz invention rather than a mirror, so it is not taken here.
    #[cfg(feature = "advanced-history")]
    pub fn open_global_history_slot(&mut self) {
        self.global_pending_queries += 1;
    }

    /// R2553 — a timestamped publisher's history GET completed: close the slot
    /// its trigger opened. The twin of [`Self::finish_recovery`], and upstream's
    /// `zenoh-ext/src/advanced_subscriber.rs` @ `impl Drop for TimestampedRepliesHandler`.
    /// `saturating_sub` for the same reason the sequenced side uses it: the
    /// failed-to-issue rollback runs this too.
    ///
    /// R2555 — and it now FLUSHES, which R2553 recorded as the missing half:
    /// the buffer this closes the last query on is the buffer
    /// `flush_timestamped` drains, and upstream's handler does both in that
    /// order. The `!history_pending` test is upstream's
    /// `global_pending_queries == 0` guard — a per-source GET can complete
    /// while the startup history GET is still running, and flushing then would
    /// advance `last_delivered` past instants the startup GET is about to
    /// return, dropping them on the strictly-newer test. That is the same trap
    /// [`Self::finish_recovery`] documents on the sequenced side.
    #[cfg(feature = "advanced-history")]
    pub fn finish_timestamped_recovery(&mut self, tag: SourceTag) {
        let history_pending = self.global_pending_queries != 0;
        let (sources, mut out) = self.parts();
        if let Some((_, SourceRow::Timestamped(state))) = sources.tagged_mut(tag) {
            state.pending_queries = state.pending_queries.saturating_sub(1);
            if !history_pending {
                flush_timestamped(state, &mut out);
            }
        }
    }
}

#[cfg(test)]
mod tests;

/// Deliver `sample` (sn = `sn`), advance `last_delivered`, then drain every
/// contiguous buffered sample (`last+1`, `last+2`, ...) in order. The wz
/// mirror of zenoh's `deliver_and_flush` (advanced_subscriber.rs:482-495).
#[cfg(feature = "advanced-recovery")]
fn deliver_and_flush(state: &mut SourceState, sn: u32, sample: Delivery<'_>, out: &mut Outlet<'_>) {
    out.deliver(sample);
    state.last_delivered = Some(sn);
    drain_contiguous(state, out);
}

/// Hand on what the source holds back from the sequence number after the last delivered on, for
/// as long as the run has no hole.
#[cfg(feature = "advanced-recovery")]
fn drain_contiguous(state: &mut SourceState, out: &mut Outlet<'_>) {
    while let Some(next) = state.last_delivered.map(|sn| sn.wrapping_add(1)) {
        let Some(at) = out.find(&state.held, Order::Sn, u64::from(next)) else {
            return;
        };
        out.hand_on(&mut state.held, at);
        state.last_delivered = Some(next);
    }
}

/// Whether the `sn` of `source` goes on now, past `last_delivered`: the first, the next, or
/// one past a hole, which is reported to the listeners as a [`Miss`]. One at or before the last
/// delivered is a duplicate or late, and does not. Moves the last delivered to `sn` when it goes.
#[cfg(feature = "advanced-recovery")]
fn admit_in_order(
    last_delivered: &mut Option<u32>,
    source: EntityGlobalId,
    sn: u32,
    miss_handlers: &mut dyn Report,
) -> bool {
    match *last_delivered {
        None => {}
        Some(last) if sn == last.wrapping_add(1) => {}
        Some(last) if sn_follows(last, sn) => miss_handlers.fire(Miss {
            source,
            nb: sn_gap(last, sn),
        }),
        Some(_) => return false,
    }
    *last_delivered = Some(sn);
    true
}

/// Flush the reorder buffer after a recovery GET completed: drain it
/// sn-ordered, delivering each contiguous sample and reporting a [`Miss`] for
/// any hole the recovery did not fill (zenoh `flush_sequenced_source`,
/// advanced_subscriber.rs:1266-1306). Caller guarantees `pending_queries == 0`.
#[cfg(feature = "advanced-recovery")]
fn flush_sequenced(state: &mut SourceState, source: EntityGlobalId, out: &mut Outlet<'_>) {
    out.drain(
        &mut state.held,
        Order::Sn,
        &mut in_order_goes(&mut state.last_delivered, source),
    );
}

/// What a sequenced source's held sample goes on by: [`admit_in_order`] of its number.
#[cfg(feature = "advanced-recovery")]
fn in_order_goes(
    last_delivered: &mut Option<u32>,
    source: EntityGlobalId,
) -> impl FnMut(u64, Option<&wz_session_core::sample::TimestampHint>, &mut dyn Report) -> bool + '_
{
    move |key: u64,
          _: Option<&wz_session_core::sample::TimestampHint>,
          miss_handlers: &mut dyn Report| {
        u32::try_from(key).is_ok_and(|sn| admit_in_order(last_delivered, source, sn, miss_handlers))
    }
}
