// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An advanced subscriber hosted on an engine's port: what declares its entities, asks its gets,
//! runs its periodic jobs and takes it down, written over [`SessionApi`] and nothing else.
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
//! it names runs there, exactly once ([`MadeReply::of_owner`]).
//!
//! # How a subscriber is taken down
//!
//! Dropping the handle retracts the entities in the order the tokio runtime's does, and in the
//! middle of them ends the gets in flight, every one the engine holds of this subscriber
//! ([`wz_capi_port::SessionApi::cancel_gets_of`]), so that nothing arriving afterwards reaches the
//! application's callback, which the application may free the moment the handle is dropped. A
//! cancelled get's callback is dropped by the engine, and a dropped callback is a get's end for
//! any reason, so the subscription is retracted first: a get that ends after it walks a column the
//! engine holds for no row, and flushes nothing into a callback that is going away.
//!
//! The machine keeps no lock of its own: it is the column of the subscription's row
//! ([`wz_capi_port::SessionApi::attach_column`]), every entry of it (a sample, a heartbeat, a late
//! publisher's token, a get's reply and end, a job's run) walked by the engine in the column's
//! turn, one thread at a time, with no lock of the engine held, the walk handing on what it lets
//! go as it goes. A walk made from inside a callback the walk calls, on its thread, is kept for
//! its turn and walked after, in the order made (`Afters`). The application may drop the
//! handle inside one of its callbacks, a walk of the column: an engine waits there for no call
//! of a get, which may wait behind the walk, and a walk made after the teardown finds no
//! column for the row and reaches nothing. Made anywhere else, the teardown waits until no call of
//! a get runs.
//!
//! What the callbacks, the gets and the jobs share (the part) is the engine's once the column
//! stands: the engine holds the part for each reach it makes of it, and the last of them lets the
//! part go ([`ColumnLife`]). The handle is a name of the subscriber, as the engine's other entity
//! handles are, and holds nothing of the part.
//!
//! This is the widest form (history, which implies recovery), the one a C ABI's option struct
//! asks for. A build that wants less links the machine and the plans alone.

use alloc::sync::Arc;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::fmt::Write as _;
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use wz_capi_port::column::{
    Ask, AskOn, Column, ColumnLife, Entry, Job, JobOut, OwnerTurn, Side, SnRange,
};
use wz_capi_port::{
    EngineHolder, EntityOrder, EntityRow, MadeLiveliness, MadeReply, MadeSample, Refusal,
    Retraction, SessionApi, Tick, TickerId, Tickers, WireKey,
};
use wz_session_core::bounded::{left_empty, ZeroEmpty};
use wz_session_core::cache_chunk::CacheTable;
use wz_session_core::callbacks::AbiCallbacks;
use wz_session_core::caps;
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::locality::Locality;
use wz_session_core::query_mode::{ConsolidationMode, QueryTarget};
use wz_session_core::query_parts::{QueryAsk, QueryParts};
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::sample::EntityGlobalId;
use wz_session_core::sample_kind::SampleKind;
use wz_session_core::sink::SampleRef;
use wz_session_core::text_out::FixedText;
use wz_session_core::timestamp_visibility::ExposeTimestamp;

use super::held::{span_table, Held, HeldRuns, Kept};
use super::options::{AdvancedSubscriberOptions, PeriodicJobs};
use super::plans::{
    heartbeat_number, parse_heartbeat_source, recovery_query_timeout_ms, AdvPublisherSource,
    GetParameters,
};
#[cfg(any(test, feature = "cache-heap"))]
use super::state::PendingSpan;
use super::state::{
    key_only, Delivery, HoldBack, HoldFrom, HoldIn, HostOut, Miss, OnSample, RecoveryRequest,
    SampleMissListener, SourceTag, State,
};
use super::walked::WalkedSample;
use crate::advanced_cache::CacheMemoryAt;
use crate::advanced_contract::AdvancedContract;
use crate::prelude::*;

use super::miss_listeners::{ListenerName, MissCallback, MissListeners};

/// Why declaring an advanced subscriber on an engine failed.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostError {
    /// The engine does not carry what the subscriber needs in this build (a liveliness plane, a
    /// requesting end, periodic jobs); the text says which. A refusal and not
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
    /// The engine refused the subscriber, or a declaration it is made of, for this cause: a
    /// session closed, a key longer than a session stores, a table with no row left.
    Declined(Refusal),
    /// The heap had no room for what the subscriber's callbacks and jobs share, so nothing was
    /// declared.
    NoRoom,
    /// The session's memory had too few chunks free to reserve the subscriber's hold-back whole
    /// (`ADVANCED_SUBSCRIBER_PENDING_BYTES`), so nothing was declared: each advanced subscriber
    /// the session was planned for holds one until it goes.
    HoldBackSpent,
    /// A gate of each link on its history was asked of a subscriber that asks no history, which
    /// is what the gate waits on, so nothing was declared.
    #[cfg(feature = "link-history-gate")]
    LinkGateWithoutHistory,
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
            Self::HoldBackSpent => f.write_str(
                "the session has no chunks free to hold an advanced subscriber's samples",
            ),
            Self::Declined(refused) => {
                write!(f, "the engine refused an advanced subscriber: {refused}")
            }
            #[cfg(feature = "link-history-gate")]
            Self::LinkGateWithoutHistory => f.write_str(
                "a link's gate waits on the history of the node it reaches, and the subscriber asks none",
            ),
        }
    }
}

impl core::error::Error for HostError {}

/// What every callback and job of one subscriber shares.
// `repr(C)`, the part the build sizes last (the key's room): every
// field the subscriber's code reads lies at the same offset whatever their capacities (R4800).
#[repr(C)]
struct Shared<E: SubscriberHost> {
    /// Held weakly: the engine holds the callbacks that hold this.
    engine: E::Handle,
    /// The machine, the column of the subscription's row: walked by the engine in the column's
    /// turn, one walk at a time ([`walk_machine`]), so it keeps no lock of its own.
    state: UnsafeCell<State>,
    /// The application's sample callback, called by the column's walks, which the engine makes
    /// one at a time.
    on_sample: UnsafeCell<OnSample>,
    /// The scope the walks tell the miss listeners in, its host's ([`Callbacks::scope`]).
    scope: Option<CallScope>,
    /// The subscription's row, whose column the machine is: its word, 0 until it is declared.
    row: AtomicU64,
    /// The destination of every get.
    dest: Locality,
    /// The timeout of every get, in milliseconds.
    timeout_ms: u32,
    /// Which upstream's `@adv` keys the subscriber writes and reads.
    contract: AdvancedContract,
    /// The bounds of a detected late publisher's history get: its depth and its age.
    late: (Option<usize>, Option<core::time::Duration>),
    /// How long a source nobody hears from is kept, which the retention sweep reads each run.
    #[cfg(feature = "advanced-retention")]
    retention: core::time::Duration,
    /// The period of each source's periodic job, in milliseconds ([`PeriodicJobs::PerSource`]).
    period_ms: u64,
    /// Set as the subscriber is taken down, before its sources' jobs are stopped: a job a walk
    /// starts after it is stopped by that walk, so none outlives the teardown.
    closing: AtomicBool,
    /// What lets go of the count of this part the engine holds for the subscription's column,
    /// which the engine runs once it is done with the row: written by [`attach_machine`] with
    /// that count, before the engine is handed it, and run by no one before.
    column_life: UnsafeCell<ColumnLife>,
    /// How the place goes back once the column's let-go drops the part ([`let_go_part`]).
    place_back: PlaceBack,
    /// The hold-back the machine holds samples back in, in the span beside it or in one its host
    /// lent ([`LentCore::holding_back_in`]): a key a get is asked on, and an entry kept for its
    /// turn, is read there by its token, where it lies, with the state let go of ([`ask_kept`],
    /// [`walk_reentered`]). Written once, with the machine.
    held: HeldAt,
    /// The periodic job of each row of the machine's table of sources, where the machine asks for
    /// one per source ([`PeriodicJobs::PerSource`]): sized by the table, so meeting a source takes
    /// no memory for its job.
    source_jobs: [SourceJob; caps::MAX_ADVANCED_SOURCES],
    /// What the column's walks leave to do once they let go of the state, and whether one holds
    /// it now ([`walk_machine`]).
    afters: UnsafeCell<Afters>,
    /// The gate of each link the live samples come over, where the subscriber asked for them
    /// ([`links`]): read and written in the column's turn alone.
    #[cfg(feature = "link-history-gate")]
    links: UnsafeCell<Option<links::Gates>>,
    /// The share of chunks the machine holds samples back in, which its hold-back names by its
    /// address ([`Held`]).
    share: UnsafeCell<CacheTable>,
    /// Where the share's chunks came from, and so where they go as the part goes.
    hold_owner: HoldOwner,
    /// The key expression this subscriber subscribes to, kept inline.
    base_keyexpr: FixedKey,
    /// Where the samples the subscriber loses that no miss listener is told of are counted, when
    /// its host lent a count ([`LentCore::counting_losses_in`]).
    losses: LossesAt,
    /// The sample-miss listeners, read and written in the column's turn alone ([`in_turn`]).
    listeners: MissListeners,
}

/// The count a subscriber's host lent it for the samples it loses that no miss listener is told
/// of ([`State::unattributed_losses`]), by its address.
#[derive(Clone, Copy)]
struct LossesAt(Option<NonNull<AtomicU64>>);

// SAFETY: the address of an atomic its host keeps until the part is dropped (`LentCore::new`),
// only ever added to.
unsafe impl Send for LossesAt {}
// SAFETY: as `Send`.
unsafe impl Sync for LossesAt {}
// SAFETY: the address of no count is null.
unsafe impl ZeroEmpty for LossesAt {}

/// Where the chunks of a subscriber's share came from ([`HoldFrom`]): what lent them is what
/// they go back to as the part goes.
enum HoldOwner {
    /// Bytes its host lent, which go back with the core, or nowhere, for a share of none.
    Lent,
    /// A memory its host keeps, which takes them back ([`give_back_hold`]).
    Memory(CacheMemoryAt),
    /// A span of the heap the part keeps, freed with it.
    #[cfg(any(test, feature = "cache-heap"))]
    Heap { _span: Box<PendingSpan> },
}

/// The hold-back a subscriber's machine holds samples back in, read by its walks with the state
/// let go of.
#[derive(Clone, Copy)]
struct HeldAt(Option<Held>);

// SAFETY: a handle, written once before any walk reads it; what is read and written through it is
// reached by the column's walks, one at a time (`ask_kept`, `walk_reentered`).
unsafe impl Send for HeldAt {}
// SAFETY: as `Send`.
unsafe impl Sync for HeldAt {}

/// The periodic job of one row of a subscriber's table of sources ([`Shared::source_jobs`]).
struct SourceJob {
    /// The tag of the source the job was started for, as the machine names it
    /// ([`SourceTag::word`]).
    tag: AtomicU64,
    /// The job's id inverted (`!id`), zero when none runs: a table of rows zeroed whole runs no
    /// job, and an id of `TickerId::MAX` reads as none, which no engine reaches, as each counts
    /// its jobs' ids up from the bottom.
    id: AtomicU64,
}

// SAFETY: zeroes are the two words' zeroes, no job running.
unsafe impl ZeroEmpty for SourceJob {}

impl SourceJob {
    /// Run the job `id` for the source `word` names in this row: the job it ran before, if one.
    fn run(&self, word: u64, id: TickerId) -> Option<TickerId> {
        self.tag.store(word, Ordering::Relaxed);
        Self::job(self.id.swap(!id, Ordering::SeqCst))
    }

    /// The job this row runs, taken out of it: the row runs none after.
    fn take(&self) -> Option<TickerId> {
        Self::job(self.id.swap(0, Ordering::SeqCst))
    }

    /// The job an inverted id names, none for zero.
    fn job(inverted: u64) -> Option<TickerId> {
        (inverted != 0).then_some(!inverted)
    }
}

/// How the place of a subscriber's part goes back once the part is dropped: a box of its own, or
/// a place its host lent, given back by `give_back(context)` ([`LentCore::new`]).
#[derive(Clone, Copy)]
enum PlaceBack {
    Boxed,
    Lent {
        give_back: unsafe fn(*mut c_void),
        context: *mut c_void,
    },
}

impl<E: SubscriberHost> Shared<E> {
    /// A subscriber of `engine` on `base_keyexpr` with no get in flight, made in `place`, where it
    /// stays: its machine is written by `state` in its place, handed the hold-back over the share
    /// of chunks `hold_back` names, which the part keeps, and what to do once it has none free
    /// ([`State::write_in`]); it hands its samples to `on_sample` and its holes to the listener
    /// rows of its subscription, in `scope`, through its column's walks.
    ///
    /// The place is zeroed memory, so each field whose empty state is zero is left as it lies
    /// ([`left_empty`]) and the rest are written.
    ///
    /// # Safety
    /// `place` is zero, valid for writes of a `Self`, aligned for it and holds none; what is made
    /// there is not moved until it is dropped there. A span `hold_back` lends stands until then.
    #[allow(clippy::too_many_arguments)]
    unsafe fn write_in(
        place: NonNull<Self>,
        engine: E::Handle,
        hold_back: HoldBack,
        state: impl FnOnce(&mut MaybeUninit<State>, HoldIn) -> &mut State,
        on_sample: OnSample,
        scope: Option<CallScope>,
        base_keyexpr: &str,
        dest: Locality,
        timeout_ms: u32,
        contract: AdvancedContract,
        place_back: PlaceBack,
    ) {
        let at = place.as_ptr();
        let HoldBack { from, overflow } = hold_back;
        // SAFETY: the caller's: each field is written once, or left as the zeroes its type is empty
        // in, through a pointer to it, not null as it is inside the place; a span the hold-back
        // lends is zeroed whole once, then shared.
        unsafe {
            addr_of_mut!((*at).engine).write(engine);
            let (share, owner) = match from {
                HoldFrom::Lent(span) => {
                    span.cast::<u8>().as_ptr().write_bytes(0, span.len());
                    (span_table(span), HoldOwner::Lent)
                }
                HoldFrom::Memory(memory, share) => (
                    Some(share),
                    memory.map_or(HoldOwner::Lent, HoldOwner::Memory),
                ),
                #[cfg(any(test, feature = "cache-heap"))]
                HoldFrom::Heap => {
                    let mut span = Box::new(PendingSpan::empty());
                    // The box's bytes stay where they are as the box moves into the part.
                    let share = span_table(PendingSpan::at(NonNull::from(&mut *span)));
                    (share, HoldOwner::Heap { _span: span })
                }
            };
            let cell = addr_of_mut!((*at).share);
            cell.write(UnsafeCell::new(share.unwrap_or_else(CacheTable::none)));
            addr_of_mut!((*at).hold_owner).write(owner);
            let held = Held::over(NonNull::new_unchecked(UnsafeCell::raw_get(cell)));
            let machine = &mut *addr_of_mut!((*at).state).cast::<MaybeUninit<State>>();
            state(machine, HoldIn { held, overflow });
            addr_of_mut!((*at).held).write(HeldAt(held));
            addr_of_mut!((*at).on_sample).write(UnsafeCell::new(on_sample));
            addr_of_mut!((*at).scope).write(scope);
            left_empty(addr_of_mut!((*at).row));
            // Written where the part keeps it, the length the declaration admitted.
            let key = addr_of_mut!((*at).base_keyexpr);
            FixedKey::init_at(NonNull::new_unchecked(key));
            let _ = (*key).write_str(base_keyexpr);
            addr_of_mut!((*at).dest).write(dest);
            addr_of_mut!((*at).timeout_ms).write(timeout_ms);
            addr_of_mut!((*at).contract).write(contract);
            addr_of_mut!((*at).late).write((None, None));
            #[cfg(feature = "advanced-retention")]
            addr_of_mut!((*at).retention).write(core::time::Duration::ZERO);
            left_empty(addr_of_mut!((*at).period_ms));
            left_empty(addr_of_mut!((*at).closing));
            left_empty(addr_of_mut!((*at).source_jobs));
            left_empty(addr_of_mut!((*at).afters));
            #[cfg(feature = "link-history-gate")]
            addr_of_mut!((*at).links).write(UnsafeCell::new(None));
            // The place's own address: the column's let-go drops the part in it and gives it back.
            addr_of_mut!((*at).column_life).write(UnsafeCell::new(ColumnLife::new(
                let_go_part::<E>,
                at.cast::<c_void>(),
            )));
            addr_of_mut!((*at).place_back).write(place_back);
            left_empty(addr_of_mut!((*at).losses));
            left_empty(addr_of_mut!((*at).listeners));
        }
    }

    /// Add `lost` to the count of the samples lost that no miss listener is told of, where the
    /// host lent one; it stops at its greatest value.
    // Out of line: every loss a walk, a keep and a recovery counts goes through this one body.
    #[inline(never)]
    fn count_losses(&self, lost: u64) {
        let Some(at) = self.losses.0 else {
            return;
        };
        if lost == 0 {
            return;
        }
        // SAFETY: the host keeps the count until the part is dropped (`LentCore::new`).
        let count = unsafe { at.as_ref() };
        let _ = count.try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            Some(n.saturating_add(lost))
        });
    }

    /// The key expression this subscriber subscribes to.
    fn base(&self) -> &str {
        self.base_keyexpr.prefix()
    }

    /// The part's place, by its address: the column's place, the owner of its gets and jobs, and
    /// the context of its callbacks, none of which holds anything of it.
    fn place(&self) -> *mut c_void {
        core::ptr::from_ref(self).cast_mut().cast::<c_void>()
    }

    /// The subscription's row, once it is declared.
    fn row(&self) -> Option<EntityRow> {
        match self.row.load(Ordering::Acquire) {
            0 => None,
            bits => Some(EntityRow::from_bits(bits)),
        }
    }

    /// Walk the machine with `entry` through the engine, as the column of the subscription's row:
    /// what the walk hands on is handed with no lock of the engine held. Nothing before the row
    /// stands, and nothing once it is retracted: the engine walks the column of a standing row
    /// alone.
    // Out of line: a sample, a reply, a get's end and every tick walk the column through this one
    // body.
    #[inline(never)]
    fn walk(&self, entry: Entry<'_>) {
        if let (Some(engine), Some(row)) = (E::upgrade(&self.engine), self.row()) {
            engine.walk_column(row, entry);
        }
    }

    /// The hold-back the machine holds samples back in.
    fn held(&self) -> Option<Held> {
        self.held.0
    }

    /// Hand `sample` to the application's callback.
    ///
    /// # Safety
    /// From a walk of the machine's column, which the engine makes one at a time, and only for a
    /// row that stands.
    unsafe fn hand_sample(&self, sample: Delivery<'_>) {
        // SAFETY: the caller's: no other walk reaches the callback meanwhile.
        unsafe { (*self.on_sample.get()).call(sample) };
    }

    /// `with` the column's [`Afters`], borrowed for the call alone.
    ///
    /// # Safety
    /// In the column's turn: the walks reach the afters one at a time, each for one call of this,
    /// none of which calls out.
    unsafe fn with_afters<R>(&self, with: impl FnOnce(&mut Afters) -> R) -> R {
        // SAFETY: the caller's.
        with(unsafe { &mut *self.afters.get() })
    }
}

// SAFETY: the machine, the sample callback, the afters and the gates of the links are reached by
// the engine's walks, each made by one thread at a time as the engine's column contract has them;
// every other field is `Send` and `Sync`.
unsafe impl<E: SubscriberHost> Sync for Shared<E> {}

/// What the machine does when a get is over: a source's get names the source's row, which its
/// end closes with no search and no copy of the source's name. Carried by the get's row as its
/// tag ([`Self::tag`]), which its end hands back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Finish {
    /// The startup get, or a late publisher's whose source is not identified.
    History,
    /// A source's get, of either kind: a sequenced source's recovery or late-publisher get, a
    /// timestamped late publisher's get. The tag names the row, whose key is its kind.
    Source(SourceTag),
    /// The history get of one link's node, whose end opens the gate the ticket closed
    /// ([`links::stops`]), before the machine is walked.
    #[cfg(feature = "link-history-gate")]
    Link(wz_session_core::link_gate::GateTicket),
}

/// The bits of a get's tag its finish's kind takes, below its source's tag.
const FINISH_KIND_BITS: u32 = 1;

const _: () = assert!(
    SourceTag::WORD_BITS + FINISH_KIND_BITS <= u64::BITS,
    "a finish's kind and its source's tag fit one tag"
);

#[cfg(feature = "link-history-gate")]
const _: () = assert!(
    wz_session_core::link_gate::GateTicket::WORD_BITS + FINISH_KIND_BITS <= u64::BITS,
    "a finish's kind and a gate's ticket fit one tag"
);

impl Finish {
    fn run(self, state: &mut State) {
        match self {
            Self::History => state.finish_history(),
            Self::Source(tag) => state.finish_recovery(tag),
            // Its end opened its gate before the walk reached the machine.
            #[cfg(feature = "link-history-gate")]
            Self::Link(_) => {}
        }
    }

    /// Take back the mark of the get this finish ends, which did not go out: no end of it comes.
    fn take_back(self, state: &mut State) {
        match self {
            Self::History => state.take_back_history(),
            Self::Source(tag) => state.take_back_source(tag),
            // The machine marks nothing for a link's get.
            #[cfg(feature = "link-history-gate")]
            Self::Link(_) => {}
        }
    }

    /// The finish as the tag a get's row keeps and its end hands back: its kind in the low bits,
    /// its source's tag above them. A link's get shares the history's kind, its ticket above it,
    /// which is never zero, so the history's tag stays zero.
    // Out of line: a get's ask, its end and its finish write the tag through this one body.
    #[inline(never)]
    fn tag(self) -> u64 {
        match self {
            Self::History => 0,
            Self::Source(source) => 1 | (source.word() << FINISH_KIND_BITS),
            #[cfg(feature = "link-history-gate")]
            Self::Link(ticket) => ticket.word() << FINISH_KIND_BITS,
        }
    }

    /// The finish [`Self::tag`] made `tag` of.
    fn of_tag(tag: u64) -> Self {
        match tag & ((1 << FINISH_KIND_BITS) - 1) {
            1 => Self::Source(SourceTag::of_word(tag >> FINISH_KIND_BITS)),
            #[cfg(feature = "link-history-gate")]
            _ if tag != 0 => {
                wz_session_core::link_gate::GateTicket::of_word(tag >> FINISH_KIND_BITS)
                    .map_or(Self::History, Self::Link)
            }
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
unsafe fn on_reply<E: SubscriberHost>(owner: *mut c_void, reply: &ReplyRef<'_>) {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(owner) };
    shared.walk(Entry::Reply { tag: 0, reply });
}

/// The get's end, its callback let go of with the tag its row kept: the finish the tag names is
/// walked through the machine. The engine lets its hold of the part go after this.
///
/// # Safety
/// As [`on_reply`]'s, called once, after the get's last call.
unsafe fn end_get<E: SubscriberHost>(owner: *mut c_void, tag: u64) {
    // SAFETY: the caller's.
    unsafe { held::<E>(owner) }.walk(Entry::GetEnd { tag });
}

/// The subscription's callback, in the engine's raw form over the subscriber's part, which the
/// engine's column holds while the row's callback stands, the subscription's own row being the
/// column's. No memory is taken for it, and it holds nothing.
fn own_sink<E: SubscriberHost>(
    shared: &Shared<E>,
    call: unsafe fn(context: *mut c_void, sample: &SampleRef<'_>),
) -> SampleOf<E> {
    // SAFETY: the context is the part, which stands while the row's callback does (above); a
    // call reads it through a shared borrow, which it admits from any thread.
    unsafe { SampleOf::<E>::raw(call, shared.place(), None) }
}

/// The subscriber's part a callback's context names ([`Shared::place`]).
///
/// # Safety
/// `context` is the part of a subscriber, which the engine's hold of its column keeps for `'a`
/// ([`own_sink`], [`issue_get`], [`start_job`], [`column_of`]).
unsafe fn held<'a, E: SubscriberHost>(context: *mut c_void) -> &'a Shared<E> {
    // SAFETY: the caller's.
    unsafe { &*context.cast::<Shared<E>>() }
}

/// The column's let-go: the part dropped where it lies, and its place given back as it was made.
///
/// # Safety
/// `at` is a part made by [`write_shared_part`], which nothing reaches again: the engine let go of
/// its last hold of the column. Called once.
unsafe fn let_go_part<E: SubscriberHost>(at: *mut c_void) {
    let part = at.cast::<Shared<E>>();
    // SAFETY: the caller's: nothing walks the column now, nor will.
    unsafe { give_back_hold(&*part) };
    // SAFETY: the caller's: read before the part is dropped, then the part dropped once, here.
    let place_back = unsafe { (*part).place_back };
    // SAFETY: as above.
    unsafe { core::ptr::drop_in_place(part) };
    match place_back {
        // SAFETY: the box's block, which `declare_with` allocated for one part.
        PlaceBack::Boxed => unsafe {
            alloc::alloc::dealloc(at.cast::<u8>(), core::alloc::Layout::new::<Shared<E>>());
        },
        // SAFETY: `LentCore::new`'s: given back once, after the part.
        PlaceBack::Lent { give_back, context } => unsafe { give_back(context) },
    }
}

/// Where a subscriber whose host lent it no chunks holds samples back: a span its part keeps,
/// where the build keeps samples on the heap.
fn own_hold_back() -> Result<HoldBack, HostError> {
    #[cfg(any(test, feature = "cache-heap"))]
    return Ok(HoldBack::heap());
    #[cfg(not(any(test, feature = "cache-heap")))]
    Err(HostError::Refused(
        "the host lends no memory to hold an advanced subscriber's samples back in",
    ))
}

/// Give the share of a memory `shared` held samples back in back to it, once it let go of every
/// record: the part goes, and nothing reads them after. A share of bytes its host lent or its
/// part keeps goes with them.
///
/// # Safety
/// In the part's let-go, before its place goes back: no walk of the column runs, nor will.
unsafe fn give_back_hold<E: SubscriberHost>(shared: &Shared<E>) {
    if let HoldOwner::Memory(memory) = shared.hold_owner {
        // SAFETY: the caller's.
        let share = unsafe { take_share_back(shared) };
        memory.get().release(share);
    }
}

/// The share `shared` held samples back in, every record it holds let go of first: those its
/// sources hold, and those its walks kept for their turn or for a get they ask on a key; the part
/// is left holding a share of no chunk.
///
/// # Safety
/// As [`give_back_hold`]'s.
unsafe fn take_share_back<E: SubscriberHost>(shared: &Shared<E>) -> CacheTable {
    // SAFETY: the caller's: no walk holds the state or the afters, nor will.
    let (state, afters) = unsafe { (&mut *shared.state.get(), &mut *shared.afters.get()) };
    state.let_go_every_held();
    if let Some(mut held) = shared.held() {
        while let Some(after) = afters.pop() {
            match after {
                After::Ask(Ask {
                    on: AskOn::Key(word),
                    ..
                }) => {
                    // SAFETY: the word was made of the token the machine kept the key by, and the
                    // ask that carries it is let go of once, here.
                    held.let_go(unsafe { Kept::of_word(word) });
                }
                After::Entry(Reentered::Lent(kept, _)) => held.let_go(kept),
                After::Ask(_) | After::Entry(_) => {}
            }
        }
    }
    // SAFETY: as above: nothing reads the share again but its taking here.
    core::mem::replace(unsafe { &mut *shared.share.get() }, CacheTable::none())
}

/// The live subscription's callback where the engine does not walk the row's column itself as it
/// dispatches the sample: the sample walked through the machine. Before the column stands, the
/// sample reaches no machine and is let go, as one that came before the declaration.
///
/// # Safety
/// As [`held`]'s.
unsafe fn on_live<E: SubscriberHost>(context: *mut c_void, view: &SampleRef<'_>) {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(context) };
    shared.walk(Entry::Sample(view));
}

/// A program's miss callback as a listener holds it: called by the column's walks alone
/// ([`out_miss`]), which the engine makes one at a time, so no call overlaps another and none
/// needs a lock of its own.
type MissFn = UnsafeCell<Box<dyn FnMut(Miss) + Send>>;

/// What a listener of a subscription is called with: the hole's source and count laid out as
/// zenoh-pico's `ze_miss_t` is (the zid padded to sixteen bytes, the entity id, the count), so a C
/// program's row reads it as its own, and the hole as the machine found it, which a Rust row reads.
#[repr(C)]
pub struct MissEvent {
    zid: [u8; 16],
    eid: u32,
    nb: u32,
    miss: Miss,
}

// zenoh-pico's `ze_miss_t`: a sixteen-byte zid, then the entity id, then the count.
const _: () = {
    assert!(core::mem::offset_of!(MissEvent, zid) == 0);
    assert!(core::mem::offset_of!(MissEvent, eid) == 16);
    assert!(core::mem::offset_of!(MissEvent, nb) == 20);
};

impl MissEvent {
    /// The event of `miss`.
    fn of(miss: Miss) -> Self {
        let source = miss.source();
        let mut zid = [0u8; 16];
        for (to, from) in zid.iter_mut().zip(source.zid()) {
            *to = *from;
        }
        Self {
            zid,
            eid: source.eid(),
            nb: miss.nb(),
            miss,
        }
    }
}

/// The scope its host calls a subscription's miss listeners in, handed what tells them all: the
/// C ABI's, which marks the thread as inside one of the program's callbacks for the calls, so an
/// undeclare made from inside one does not wait for itself.
pub type CallScope = fn(tell: &mut dyn FnMut());

/// A listener's call of a program's miss callback.
///
/// # Safety
/// `event` is a [`MissEvent`] that stands for the call; `context` is a [`MissFn`] the row holds.
unsafe extern "C" fn call_miss(event: *const c_void, context: *mut c_void) {
    // SAFETY: the caller's.
    let (miss, callback) = unsafe {
        (
            (*event.cast::<MissEvent>()).miss,
            &*context.cast::<MissFn>(),
        )
    };
    // SAFETY: `MissFn`'s: the calls of one subscription's rows are its column's walks, made one at
    // a time, so this call holds the callback alone.
    unsafe { (*callback.get())(miss) };
}

/// A listener's let-go of a program's miss callback.
///
/// # Safety
/// `context` is a [`MissFn`] boxed by [`EngineSubscriber::sample_miss_listener`], let go of once.
unsafe extern "C" fn drop_miss(context: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { Box::from_raw(context.cast::<MissFn>()) });
}

/// What a sample-miss listener's handle reaches its subscriber by: the engine, held weakly, and
/// the subscription's row, whose column holds the listeners, as zenoh-pico's listener holds its
/// subscriber's state weakly (`vendor/zenoh-pico/include/zenoh-pico/api/advanced_subscriber.h` @
/// `_ze_advanced_subscriber_state_weak_t _statesref;`).
struct MissReach<E: SubscriberHost> {
    engine: E::Handle,
    /// None for a listener the subscriber holds no row of, which retracts nothing.
    row: Option<EntityRow>,
}

/// A sample-miss listener's retraction, walked to its subscription's column if the engine stands:
/// a listener its subscriber already took with it names nothing.
///
/// # Safety
/// `context` is a box of a [`MissReach`] ([`EngineSubscriber::sample_miss_listener`]) not yet
/// let go of.
unsafe fn retract_miss<E: SubscriberHost>(context: *mut c_void, word: usize) {
    // SAFETY: the caller's.
    let reach = unsafe { &*context.cast::<MissReach<E>>() };
    if let (Some(engine), Some(row)) = (E::upgrade(&reach.engine), reach.row) {
        retract_miss_callback(&engine, row, ListenerName::from_word(word));
    }
}

/// Let go of a sample-miss listener's box of what it reaches its subscriber by.
///
/// # Safety
/// As [`retract_miss`]'s, called once, last.
unsafe fn let_go_miss<E: SubscriberHost>(context: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { Box::from_raw(context.cast::<MissReach<E>>()) });
}

/// Run `turn` with the part of the subscription `row` names, in its column's turn
/// ([`Entry::Turn`]): one at a time with the column's walks, from inside one of them on its own
/// thread too, and not at all once the row is gone.
fn in_turn<E: SubscriberHost>(engine: &E, row: EntityRow, turn: impl FnOnce(&Shared<E>)) {
    let mut turn = Some(turn);
    engine.walk_column(
        row,
        Entry::Turn(OwnerTurn::new(&mut |at| {
            if let Some(turn) = turn.take() {
                // SAFETY: the column of a subscription's row is its part, which the engine holds
                // while it walks the column.
                turn(unsafe { held::<E>(at) });
            }
        })),
    );
}

/// Retract the sample-miss listener `name` names of the subscription `row` names on `engine`,
/// if both still stand: its callback let go of here, or by its call as it returns when the
/// retraction is made from inside it. What a C ABI's listener handle retracts by.
pub fn retract_miss_callback<E: SubscriberHost>(engine: &E, row: EntityRow, name: ListenerName) {
    let mut taken = MissCallback::NONE;
    in_turn(engine, row, |shared| {
        // SAFETY: in the column's turn, which alone reads and writes the table.
        taken = unsafe { shared.listeners.retract(name) };
    });
    // Let go of out of the turn, as a callback's drop may reach the session.
    drop(taken);
}

/// Why a subscriber holds no listener for a callback, which it hands back.
pub enum MissRefused {
    /// Every row of the subscriber's listeners is held: the callback, for the caller to let go of.
    Full(MissCallback),
    /// The subscription is retracted, or its session closed: the callback was let go of.
    Gone,
}

/// What a subscriber declared on its engine, as the rows of the engine's tables it took and the
/// one count of the engine it retracts them on: the subscription, the two jobs, the end of the
/// gets in flight, the late-publisher subscription, the heartbeat subscription and the detection
/// token, retracted in that order, the tokio runtime's, when this is dropped. Filled as each part
/// stands, so a declaration refused part way retracts exactly what stood.
struct Rows<E: SubscriberHost> {
    engine: E,
    /// The place of the subscriber's part, whose sources' periodic jobs are stopped first, while
    /// the subscription's column holds the part ([`stop_source_jobs`]): an address, read as the
    /// part only while that column stands. None where the machine asks for no job of its own.
    source_jobs: Option<usize>,
    subscriber: Option<EntityRow>,
    periodic: Option<TickerId>,
    #[cfg(feature = "advanced-retention")]
    retention: Option<TickerId>,
    /// The name of the subscriber's part as the owner of its gets in flight, which the engine
    /// finds them by and the teardown names to end them. None once the subscriber goes to the
    /// background, which leaves them running to their Final.
    gets: Option<wz_capi_port::GetsOwner>,
    late_publishers: Option<EntityRow>,
    heartbeat: Option<EntityRow>,
    detection_token: Option<EntityRow>,
    /// The watch of the session's faces that meets the links the gates close on, stopped first.
    #[cfg(feature = "link-history-gate")]
    face_watch: Option<u64>,
}

impl<E: SubscriberHost> Rows<E> {
    /// No row yet, on `engine`.
    fn on(engine: &E) -> Self {
        Self {
            engine: E::clone(engine),
            source_jobs: None,
            subscriber: None,
            periodic: None,
            #[cfg(feature = "advanced-retention")]
            retention: None,
            gets: None,
            late_publishers: None,
            heartbeat: None,
            detection_token: None,
            #[cfg(feature = "link-history-gate")]
            face_watch: None,
        }
    }

    /// Let every row stand with nothing left to retract it: the jobs run on until their weak counts
    /// stop upgrading, and the gets in flight run to their Final.
    fn let_stand(&mut self) {
        self.source_jobs = None;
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
        #[cfg(feature = "link-history-gate")]
        {
            self.face_watch = None;
        }
    }
}

impl<E: SubscriberHost> Rows<E> {
    /// Retract every row that stands, in the order [`Rows`] names, and answer what the
    /// undeclarations of its subscriptions found, as zenoh-pico's undeclaration of an advanced
    /// subscriber answers: the first of the subscription's, the late-publisher subscription's and
    /// the heartbeat subscription's that did not end its entity, as a close had, and
    /// [`Retraction::Retracted`] where each did
    /// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @ `_Z_SET_IF_OK(ret, ret2)`). A row
    /// retracted before stands no more, so a second call retracts nothing.
    fn retract(&mut self) -> Retraction {
        let engine = &self.engine;
        let mut found = Retraction::Retracted;
        // No face is walked to the column after this: a watch stopped from inside one of its own
        // calls is told nothing more.
        #[cfg(feature = "link-history-gate")]
        if let Some(watch) = self.face_watch.take() {
            engine.unwatch_faces(watch);
        }
        // A retraction made before let go of the column already, and joined it.
        let holds_column = self.subscriber.is_some();
        if let Some(part) = self.source_jobs.take() {
            // SAFETY: the part the subscription's column holds, which stands until its row is
            // retracted below.
            stop_source_jobs(engine, unsafe { held::<E>(part as *mut c_void) });
        }
        if let Some(row) = self.subscriber.take() {
            // The listeners first, while the row stands to walk them: from another thread the
            // turn waits for a walk calling one; from inside one, its call lets it go.
            let mut taken = None;
            in_turn(engine, row, |shared| {
                // SAFETY: in the column's turn, which alone reads and writes the table.
                taken = Some(unsafe { shared.listeners.retract_all() });
            });
            drop(taken);
            found = first_not_ended(found, engine.undeclare_entity(row));
        }
        if let Some(job) = self.periodic.take() {
            engine.stop_ticker(job);
        }
        #[cfg(feature = "advanced-retention")]
        if let Some(job) = self.retention.take() {
            engine.stop_ticker(job);
        }
        if let Some(owner) = self.gets.take() {
            // An engine waits for no call of the gets from inside one of its own deliveries or of
            // the column's own walks, where such a call may wait behind this thread; a get's
            // end after this walks a column the engine no longer holds for a row, and reaches
            // nothing, and the engine's hold of the part goes with the get.
            engine.cancel_gets_of(owner, true);
        }
        if let Some(row) = self.late_publishers.take() {
            found = first_not_ended(found, engine.undeclare_entity(row));
        }
        if let Some(row) = self.heartbeat.take() {
            found = first_not_ended(found, engine.undeclare_entity(row));
        }
        // zenoh-pico's advanced subscriber declares no token, so the token's answer joins none.
        if let Some(row) = self.detection_token.take() {
            engine.undeclare_entity(row);
        }
        // The column's place goes with the last of the reaches retracted above, wherever that one
        // was let go of: a job's runner, a get's last call, a delivery in flight its let-go was
        // deferred behind. Joined last, so the retraction returns after the program's drops it
        // makes, as zenoh-pico's undeclare waits for its closure's dropper.
        if holds_column {
            engine.join_let_gos();
        }
        found
    }
}

/// `so_far`, the answer of the undeclarations made before, unless each of those ended its entity,
/// then `next`: the first that did not end its entity is the answer of them all.
fn first_not_ended(so_far: Retraction, next: Retraction) -> Retraction {
    match so_far {
        Retraction::Retracted => next,
        not_ended => not_ended,
    }
}

impl<E: SubscriberHost> Drop for Rows<E> {
    fn drop(&mut self) {
        let _ = self.retract();
    }
}

/// The place of what an advanced subscriber's callbacks and jobs share, which a host that keeps
/// its objects in places of its own lends [`EngineSubscriber::declare_in`]: sized for it, and
/// holding nothing, all zero, until a declaration makes the part there.
#[repr(transparent)]
pub struct SubscriberCore<E: SubscriberHost>(MaybeUninit<Shared<E>>);

// SAFETY: the bytes of a part not made yet, which any bytes are valid for.
unsafe impl<E: SubscriberHost> ZeroEmpty for SubscriberCore<E> {}

impl<E: SubscriberHost> SubscriberCore<E> {
    /// A place holding no subscriber's part.
    pub const fn vacant() -> Self {
        Self(MaybeUninit::zeroed())
    }
}

/// A [`SubscriberCore`] its host lends one declaration, and how the host takes it back.
pub struct LentCore<E: SubscriberHost> {
    core: NonNull<SubscriberCore<E>>,
    give_back: unsafe fn(*mut c_void),
    context: *mut c_void,
    /// The chunks the host lends the subscriber to hold samples back in, when it lends some.
    hold_back: Option<HoldBack>,
    /// The count the host lends the subscriber for the samples it loses that no miss listener is
    /// told of, when it lends one.
    losses: Option<NonNull<AtomicU64>>,
}

impl<E: SubscriberHost> LentCore<E> {
    /// `core`, given back by `give_back(context)` once the part made in it is dropped: by the
    /// engine's let-go of the subscriber's column, the part's one owner, or at once by a
    /// declaration refused before the column stands.
    ///
    /// # Safety
    /// `core` is all zero, as [`SubscriberCore::vacant`] and a place its host zeroed whole are, valid
    /// for writes, holds no subscriber's part, and stands until
    /// `give_back(context)` runs, which a declaration made with it does once. That may be on any
    /// thread the engine lets the column go on, with no lock of its own held, so `give_back` takes
    /// no lock the engine holds then.
    pub unsafe fn new(
        core: NonNull<SubscriberCore<E>>,
        give_back: unsafe fn(*mut c_void),
        context: *mut c_void,
    ) -> Self {
        Self {
            core,
            give_back,
            context,
            hold_back: None,
            losses: None,
        }
    }

    /// The core, its subscriber holding samples back in `hold_back`'s chunks, with what it does
    /// with a sample it has none free for, rather than in the span the core keeps. They are read
    /// until the core is given back, as the core is ([`HoldBack::lent`], [`HoldBack::share_of`]).
    pub fn holding_back_in(self, hold_back: HoldBack) -> Self {
        Self {
            hold_back: Some(hold_back),
            ..self
        }
    }

    /// The core, its subscriber adding to `count` each sample it loses that no miss listener is
    /// told of ([`State::unattributed_losses`]): a sample of no source it had no room to hold back,
    /// and an entry walked from inside a walk it had no place or no room to keep for its turn.
    ///
    /// # Safety
    /// `count` stands until the core is given back, as the core does, and nothing but adds to it
    /// and reads it.
    pub unsafe fn counting_losses_in(self, count: NonNull<AtomicU64>) -> Self {
        Self {
            losses: Some(count),
            ..self
        }
    }
}

/// What a subscriber hands its samples to, kept as long as it stands, and the scope its holes are
/// told to the listener rows of its subscription in: refused, a declaration drops the callback, and
/// its shared part is made with both.
pub struct Callbacks {
    /// What each sample is delivered to, in order.
    pub on_sample: OnSample,
    /// The scope the listeners are called in; none for a host whose calls need none.
    pub scope: Option<CallScope>,
}

/// A live advanced subscriber on an engine's port, named by the engine's type `E` (the port's
/// object unless the holder names its engine's own).
///
/// The handle is a name of the subscriber, as the engine's other entity handles are: its engine,
/// its rows and its identity. What its callbacks and jobs share (its part) is the engine's, held for
/// the subscription's column and let go of with it; the handle reads none of it.
pub struct EngineSubscriber<E: SubscriberHost = Arc<wz_capi_port::PortEngine>> {
    rows: Rows<E>,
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
    /// The plane an engine lacks when it refuses this entity with [`Refusal::NotBuilt`], as a
    /// refusal names it.
    pub fn plane(self) -> &'static str {
        match self {
            Self::Subscriber | Self::Heartbeat => "the engine has no subscribers",
            Self::LatePublishers | Self::Token => "the engine has no liveliness plane",
        }
    }
}

/// What holds an engine the host runs an advanced subscriber over: one whose callbacks the host
/// makes itself, whichever callback set the engine takes ([`HostCallbacks`]).
pub trait SubscriberHost: EngineHolder<Target: SessionApi<Callbacks: HostCallbacks>> {}

impl<E: EngineHolder<Target: SessionApi<Callbacks: HostCallbacks>>> SubscriberHost for E {}

/// The callbacks the host makes itself on its engine's set: the subscriber's as a Rust function
/// and as a side subscription ([`MadeSample`]), the late-publisher liveliness subscription's as a
/// side subscription ([`MadeLiveliness`]), and each of its gets' as an owner's ([`MadeReply`]).
pub trait HostCallbacks:
    AbiCallbacks<Sample: MadeSample, Liveliness: MadeLiveliness, Reply: MadeReply>
{
}

impl<A: AbiCallbacks<Sample: MadeSample, Liveliness: MadeLiveliness, Reply: MadeReply>>
    HostCallbacks for A
{
}

/// The subscriber callback of the engine `E` holds.
type SampleOf<E> =
    <<<E as core::ops::Deref>::Target as SessionApi>::Callbacks as AbiCallbacks>::Sample;

/// The liveliness subscriber callback of the engine `E` holds.
type LivelinessOf<E> =
    <<<E as core::ops::Deref>::Target as SessionApi>::Callbacks as AbiCallbacks>::Liveliness;

/// The get callback of the engine `E` holds.
type ReplyOf<E> =
    <<<E as core::ops::Deref>::Target as SessionApi>::Callbacks as AbiCallbacks>::Reply;

/// An order of an entity on the engine `E` holds, its callbacks of that engine's set.
pub type OrderOf<E> = EntityOrder<<<E as core::ops::Deref>::Target as SessionApi>::Callbacks>;

/// How a host declares the four entities an advanced subscriber is made of on its engine, by one
/// entry with the entity's role and order as data, as the engine declares every kind by one entry
/// ([`wz_capi_port::SessionApi::declare_entity_on_wire`]): the subscription on the subscriber's key, the
/// late-publisher liveliness subscription and the heartbeat subscription on the publishers' `@adv`
/// key, and the detection token. An ABI declares them by its own plain declarations, so each entity
/// names its key on the wire as that ABI's plain entry point does and the session's record of the
/// entity holds what names it while the entity stands, in the background too. The provided method
/// declares each entity on its literal key ([`Literal`]).
pub trait Declarer<E: SubscriberHost> {
    /// The entity `order` asks for, in `role`, on `keyexpr`, its callback carried in `order`.
    fn entity(
        &self,
        engine: &E,
        keyexpr: &str,
        role: EntityRole,
        order: OrderOf<E>,
    ) -> Result<EntityRow, HostError> {
        literal_entity(engine, keyexpr, role, order)
    }
}

/// Every entity of an advanced subscriber declared on its literal key, retracted by its id: what
/// a host with no plain declarations of its own declares them by.
pub struct Literal;

impl<E: SubscriberHost> Declarer<E> for Literal {}

/// The entity `order` asks for, in `role`, on `keyexpr`'s literal key, retracted by its id.
fn literal_entity<E: SubscriberHost>(
    engine: &E,
    keyexpr: &str,
    role: EntityRole,
    order: OrderOf<E>,
) -> Result<EntityRow, HostError> {
    engine
        .declare_entity_on_wire(keyexpr, WireKey::literal(), None, order)
        .map(|declared| declared.id)
        .map_err(HostError::of(role.plane()))
}

impl<E: SubscriberHost> EngineSubscriber<E> {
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
                scope: None,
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
    /// are lent ([`OnSample::lent`]) declares with no memory taken for
    /// them. Each entity is declared on its literal key ([`Literal`]); the options' `forms` are
    /// the tokio runtime's subscriber's and are not read here.
    pub fn declare_with(
        engine: &E,
        keyexpr: impl AsRef<str>,
        options: AdvancedSubscriberOptions,
        callbacks: Callbacks,
    ) -> Result<Self, HostError> {
        admitted(engine, keyexpr.as_ref(), &options)?;
        let hold_back = own_hold_back()?;
        let layout = core::alloc::Layout::new::<Shared<E>>();
        // SAFETY: a part is never of size zero. Refused, the callbacks go with this call.
        let at = NonNull::new(unsafe { alloc::alloc::alloc_zeroed(layout) }.cast::<Shared<E>>())
            .ok_or(HostError::NoRoom)?;
        // SAFETY: the block is zero, valid for one `Shared`, aligned for it, holding none, and stays
        // where it is until the column's let-go frees it (`let_go_part`).
        unsafe {
            write_shared_part(
                at,
                engine,
                keyexpr.as_ref(),
                &options,
                callbacks,
                PlaceBack::Boxed,
                hold_back,
            );
        };
        let mut place = MaybeUninit::uninit();
        // SAFETY: the part was made just above, and nothing reaches it but this declaration.
        unsafe { Self::declare_over(&mut place, engine, at, &options, &Literal) }?;
        // SAFETY: `declare_over` answered `Ok`, which it does with every field written.
        Ok(unsafe { place.assume_init() })
    }

    /// [`Self::declare_with`] with the subscriber made in `place` and what its callbacks and jobs
    /// share lodged in `core`, both places its host lends: a host that keeps its objects in places
    /// of its own declares with no memory taken for it and moves no subscriber into its place.
    /// Refused, `place` is left holding none.
    ///
    /// The options are read where the caller holds them, and the entities are declared by
    /// `declarer`, which nothing keeps past the call: the session's record of each entity holds
    /// what names it.
    ///
    /// The core is given back once ([`LentCore::new`]): at once when the declaration is refused
    /// before the subscription's column stands, and otherwise by the column's let-go. A span the
    /// host lent with it ([`LentCore::holding_back_in`]) is where the subscriber holds samples
    /// back, read until the core is given back.
    pub fn declare_in<'p, D: Declarer<E>>(
        place: &'p mut MaybeUninit<Self>,
        engine: &E,
        keyexpr: impl AsRef<str>,
        options: &AdvancedSubscriberOptions,
        declarer: &D,
        callbacks: Callbacks,
        core: LentCore<E>,
    ) -> Result<&'p mut Self, HostError> {
        let hold_back =
            admitted(engine, keyexpr.as_ref(), options).and_then(|()| match core.hold_back {
                Some(lent) => lent.reserved().ok_or(HostError::HoldBackSpent),
                None => own_hold_back(),
            });
        let hold_back = match hold_back {
            Ok(hold_back) => hold_back,
            Err(refused) => {
                drop(callbacks);
                // Nothing was made: the place goes back now, once (`LentCore::new`).
                // SAFETY: `LentCore::new`'s.
                unsafe { (core.give_back)(core.context) };
                return Err(refused);
            }
        };
        // A `SubscriberCore` is the place of one part (`repr(transparent)`).
        let at = core.core.cast::<Shared<E>>();
        // SAFETY: `LentCore::new`'s: the place is zero, valid for one `Shared`, holding none, and stands
        // until it is given back, which the part's let-go does (`let_go_part`).
        unsafe {
            write_shared_part(
                at,
                engine,
                keyexpr.as_ref(),
                options,
                callbacks,
                PlaceBack::Lent {
                    give_back: core.give_back,
                    context: core.context,
                },
                hold_back,
            );
            // The host keeps the count until the core is given back (`LentCore::counting_losses_in`).
            addr_of_mut!((*at.as_ptr()).losses).write(LossesAt(core.losses));
        };
        // SAFETY: the part was made just above, and nothing reaches it but this declaration.
        unsafe { Self::declare_over(place, engine, at, options, declarer) }
    }

    /// Declare what `options` asks for over `part`, the subscriber's shared part, made, and
    /// write the subscriber in `place`, which a refusal leaves holding none. The options are read where the caller holds them, as nothing declared keeps them;
    /// the entities are declared by `declarer`, in zenoh-pico's order ([`Self::declare_entities`]).
    /// From the subscription's column on, the part is the engine's, let go of with the column; a
    /// refusal before it stands drops the part here.
    ///
    /// # Safety
    /// `part` was made by [`write_shared_part`] and nothing else reaches it.
    unsafe fn declare_over<'p, D: Declarer<E>>(
        place: &'p mut MaybeUninit<Self>,
        engine: &E,
        part: NonNull<Shared<E>>,
        options: &AdvancedSubscriberOptions,
        declarer: &D,
    ) -> Result<&'p mut Self, HostError> {
        let at = place.as_mut_ptr();
        // What stands is written into the rows as it stands, where the subscriber keeps them: a
        // refusal retracts it here, as the rows go, and nowhere else.
        // SAFETY: the field is inside the place, which is the caller's to write, and is written
        // once; nothing else reaches it until the subscriber is handed out.
        let rows = unsafe {
            let rows = addr_of_mut!((*at).rows);
            rows.write(Rows::on(engine));
            &mut *rows
        };
        let mut attached = false;
        // SAFETY: the caller's: the part stands until the column's let-go, or the refusal below.
        let shared = unsafe { part.as_ref() };
        let declared =
            Self::declare_entities(rows, engine, shared, options, declarer, &mut attached);
        let id = match declared {
            Ok(id) => id,
            Err(refused) => {
                // The retraction goes first: once the column stands, it lets the part go.
                // SAFETY: the rows written above, read by no one after.
                unsafe { core::ptr::drop_in_place(rows) };
                if !attached {
                    // SAFETY: no column held the part, and the retraction let its callbacks go.
                    unsafe { let_go_part::<E>(part.as_ptr().cast::<c_void>()) };
                }
                return Err(refused);
            }
        };
        rows.gets = Some(wz_capi_port::GetsOwner::of_place(shared.place()));
        // SAFETY: the field is inside the place and is written once, the rows having been above.
        unsafe { addr_of_mut!((*at).id).write(id) };
        // Every field is named here, so a field added to the subscriber and not written above fails
        // to compile rather than leaving its place unwritten.
        let _every_field_written = |subscriber: &Self| {
            let Self { rows: _, id: _ } = subscriber;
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
        shared: &Shared<E>,
        options: &AdvancedSubscriberOptions,
        declarer: &D,
        attached: &mut bool,
    ) -> Result<EntityGlobalId, HostError> {
        let zid = engine.session_zid();
        let recovery = options.recovery;
        let history = options.history;
        let base = shared.base();

        // The links that stand now, whose history the startup get asks, with their gates open; met
        // before the subscription, while nothing else reaches the part.
        #[cfg(feature = "link-history-gate")]
        if options.link_history {
            // SAFETY: the subscription is not declared yet, so this declaration holds the part alone.
            unsafe { links::meet_links(engine, shared) };
        }

        // The live subscription.
        let subscriber = declarer.entity(
            engine,
            base,
            EntityRole::Subscriber,
            EntityOrder::subscriber(options.allowed_origin, own_sink(shared, on_live::<E>)),
        )?;
        rows.subscriber = Some(subscriber);
        // The machine is the column of the subscription's row: every entry of it is walked under
        // the engine's lock, and what it hands on is handed by the column with none held.
        shared.row.store(subscriber.bits(), Ordering::Release);
        attach_machine(engine, shared, subscriber)
            .map_err(HostError::of("the engine holds no subscriber's machine"))?;
        *attached = true;
        // Each link that comes up from here closes its gate; one met between the links read above
        // and the watch is met by its first sample.
        #[cfg(feature = "link-history-gate")]
        if options.link_history {
            rows.face_watch = Some(links::watch(engine, subscriber).map_err(HostError::of(
                "the engine tells no face that comes up or goes, which a link's gate is closed by",
            ))?);
        }
        // A subscription its session's close retracted at once names the null id, as
        // zenoh-pico's `z_subscriber_id` answers for a closed session. The id is the one its
        // declaration carries, of the width an identity holds.
        let id =
            EntityGlobalId::of_session(zid, engine.entity_id_of(subscriber).unwrap_or_default());

        // The retention sweep and the periodic re-ask: jobs the engine runs, over one body
        // (`start_job`). The sweep is a build's that lets go of the sources that went away
        // (`advanced-retention`), run where the host asks for it.
        #[cfg(feature = "advanced-retention")]
        if let Some(recovery) = recovery.filter(|_| options.sweeps_sources) {
            rows.retention = Some(start_job(
                engine,
                shared,
                recovery.retention_period(),
                sweep_job::<E>,
            )?);
        }
        // One job over every source from here, or one for each source as the machine meets it,
        // which the declaration starts none of.
        match (
            options.periodic_queries_period(),
            options.periodic_jobs.linked(),
        ) {
            (Some(period), PeriodicJobs::AtDeclare) => {
                rows.periodic = Some(start_job(engine, shared, period, periodic_job::<E>)?);
            }
            (Some(_), PeriodicJobs::PerSource) => rows.source_jobs = Some(shared.place() as usize),
            (None, _) => {}
        }

        // The startup get, after the live subscription, so a live sample that arrives during it
        // is held until the history is in.
        if let Some(history) = history {
            ask(
                shared,
                GetOn::History,
                &GetParameters::history(shared.contract, history.sample_depth, history.max_age),
                Finish::History,
            );
        }

        // The key every publisher of the subscriber is detected on, written once for the two
        // subscriptions on it.
        let mut key = crate::advanced_ke::AdvKey::new();
        let detection = crate::advanced_ke::publisher_detection_key(base, &mut key);

        // The late-publisher subscription, declared to replay the tokens already alive: the
        // startup get is a snapshot, and a publisher whose cache filled after it is met here.
        if history.is_some_and(|h| h.detect_late_publishers) {
            let keyexpr = detection.ok_or(HostError::Declined(Refusal::KeyTooLong))?;
            // Each token, the ones its history replays among them, is walked through the
            // subscription's column; the row calls no callback of the host's.
            let row = declarer.entity(
                engine,
                keyexpr,
                EntityRole::LatePublishers,
                EntityOrder::liveliness_subscriber(true, LivelinessOf::<E>::column(subscriber)),
            )?;
            rows.late_publishers = Some(row);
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
                    EntityOrder::subscriber(
                        options.allowed_origin,
                        SampleOf::<E>::column(subscriber, Side::Heartbeat),
                    ),
                )?;
                rows.heartbeat = Some(row);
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

    /// The key expression this subscriber subscribes to, where the engine's record of the
    /// subscription keeps it; empty once the row is gone (its session closed), as the engine's
    /// other entity handles answer theirs.
    pub fn keyexpr(&self) -> &str {
        let Some(row) = self.rows.subscriber else {
            return "";
        };
        let key = self.engine().entity_key(row);
        if key.is_absent() {
            return "";
        }
        // SAFETY: the engine's record of the row keeps the text at one address while the row
        // stands (`KeyView`), which it does while this handle does, unless its session closes; and
        // the declaration lent it from the key expression it was handed, which is text.
        unsafe { core::str::from_utf8_unchecked(core::slice::from_raw_parts(key.start, key.len)) }
    }

    /// Whether the heartbeat channel is actually live: a request that the derived key made
    /// impossible degrades, and this is the outcome.
    pub fn heartbeat_channel_is_live(&self) -> bool {
        self.rows.heartbeat.is_some()
    }

    /// The subscription's row, whose column holds the subscriber's part and its listeners: what a
    /// listener's handle retracts by ([`retract_miss_callback`]). None once the subscription is
    /// retracted.
    pub fn subscription_row(&self) -> Option<EntityRow> {
        self.rows.subscriber
    }

    /// Declare `callback` a sample-miss listener of this subscriber, in a row of the table its
    /// part holds: its name, or why it holds none ([`MissRefused`]).
    pub fn declare_miss_callback(
        &self,
        callback: MissCallback,
    ) -> Result<ListenerName, MissRefused> {
        let Some(row) = self.rows.subscriber else {
            return Err(MissRefused::Gone);
        };
        let mut declared = None;
        // A turn that never runs lets go of the callback with its closure.
        in_turn(self.engine(), row, |shared| {
            // SAFETY: in the column's turn, which alone reads and writes the table.
            declared = Some(unsafe { shared.listeners.insert(callback) });
        });
        match declared {
            Some(Ok(name)) => Ok(name),
            Some(Err(full)) => Err(MissRefused::Full(full)),
            None => Err(MissRefused::Gone),
        }
    }

    /// Declare a sample-miss listener. Any number up to the subscriber's bound may be declared and
    /// each is retracted on its own, by dropping the handle or [`SampleMissListener::undeclare`].
    /// The listener is a row of the table the subscriber's part holds, and its handle names the
    /// engine and the subscription's row alone, so a listener that outlives its subscriber reaches
    /// nothing and retracts nothing. One past the bound, or of a subscriber whose subscription is
    /// gone, holds none: the callback is let go of here.
    pub fn sample_miss_listener(
        &self,
        callback: impl FnMut(Miss) + Send + 'static,
    ) -> SampleMissListener {
        let place: Box<MissFn> = Box::new(UnsafeCell::new(Box::new(callback)));
        // SAFETY: the context is the boxed callback, which `call_miss` reads from the column's
        // walks, one at a time, and `drop_miss` lets go of once, after the last call.
        let callback = unsafe {
            MissCallback::raw(
                call_miss,
                Box::into_raw(place).cast::<c_void>(),
                Some(drop_miss),
            )
        };
        let declared = self.declare_miss_callback(callback).ok();
        let reach = MissReach::<E> {
            engine: E::downgrade(self.engine()),
            row: self.rows.subscriber.filter(|_| declared.is_some()),
        };
        let handle = Box::into_raw(Box::new(reach)).cast::<c_void>();
        // SAFETY: the context is a box of what the listener reaches its subscriber by, which
        // `retract_miss` reads from any thread and `let_go_miss` lets go of once, last.
        unsafe {
            SampleMissListener::lent(
                declared.map_or(0, ListenerName::word),
                handle,
                retract_miss::<E>,
                let_go_miss::<E>,
            )
        }
    }

    /// Undeclare this subscriber: everything it holds is retracted, and the answer is what the
    /// undeclarations of its subscriptions found, as zenoh-pico's answers. A subscriber dropped rather
    /// than undeclared retracts the same, with no answer.
    pub fn undeclare(mut self) -> Retraction {
        self.rows.retract()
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
/// upstream's builder checks them, a session still open, and a key a session stores, which the
/// part keeps inline ([`Shared::write_in`]).
fn admitted<E: SubscriberHost>(
    engine: &E,
    keyexpr: &str,
    options: &AdvancedSubscriberOptions,
) -> Result<(), HostError> {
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
    #[cfg(feature = "link-history-gate")]
    if options.link_history && options.history.is_none() {
        return Err(HostError::LinkGateWithoutHistory);
    }
    if engine.is_closed() {
        return Err(HostError::Declined(Refusal::Closed));
    }
    if !FixedKey::fits(keyexpr.len()) {
        return Err(HostError::Declined(Refusal::KeyTooLong));
    }
    Ok(())
}

/// What a subscriber of `engine` on `base_keyexpr` shares among its callbacks and jobs, with the
/// machine `options` asks for delivering to `on_sample` and telling its holes in `scope`, made in
/// `place`, which goes back as `place_back` says once the part is dropped. The machine holds
/// samples back in the chunks `hold_back` names.
///
/// # Safety
/// As [`Shared::write_in`]; a lent span stands until the part's place goes back.
unsafe fn write_shared_part<E: SubscriberHost>(
    place: NonNull<Shared<E>>,
    engine: &E,
    base_keyexpr: &str,
    options: &AdvancedSubscriberOptions,
    callbacks: Callbacks,
    place_back: PlaceBack,
    hold_back: HoldBack,
) {
    let history = options.history;
    let period = options.periodic_queries_period();
    // SAFETY: the caller's, which is `write_in`'s; the part is whole before its bounds are set.
    unsafe {
        Shared::write_in(
            place,
            E::downgrade(engine),
            hold_back,
            // The machine hands nothing on itself: its host's column hands its samples to the
            // application's callback and its holes to the listeners, both kept beside it.
            |cell, hold| {
                State::write_in(
                    cell,
                    hold,
                    options.recovery.is_some(),
                    usize::from(history.is_some()),
                    history
                        .as_ref()
                        .and_then(|h| h.sample_depth)
                        .unwrap_or(usize::MAX),
                    period.is_some() && options.periodic_jobs.linked() == PeriodicJobs::PerSource,
                    options.contract,
                )
            },
            callbacks.on_sample,
            callbacks.scope,
            base_keyexpr,
            options.get_locality,
            recovery_query_timeout_ms(options.query_timeout),
            options.contract,
            place_back,
        );
        (*place.as_ptr()).late = history
            .map(|h| (h.sample_depth, h.max_age))
            .unwrap_or((None, None));
        (*place.as_ptr()).period_ms = period.map_or(0, period_ms);
        #[cfg(feature = "link-history-gate")]
        if options.link_history {
            *(*place.as_ptr()).links.get_mut() = Some(links::Gates::new());
        }
        #[cfg(feature = "advanced-retention")]
        if let Some(recovery) = options.recovery.as_ref() {
            (*place.as_ptr()).retention = recovery.retention_period();
        }
    }
}

/// Declare the `@adv/sub` detection token by `declarer` when the caller asked for it, else
/// `None`.
fn declare_detection_token<E: SubscriberHost, D: Declarer<E>>(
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
        options.contract,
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
        .entity(engine, ke, EntityRole::Token, EntityOrder::token())
        .map(Some)
}

/// What every get of this subscriber asks: it reads each reply's timestamp (it is the
/// runtime's own query, not an entity of the application), goes where the subscriber was told to,
/// is bounded by the timeout so a get nobody answers ends, asks every queryable and not the best
/// match, takes every sample of a range and not the latest of each key, and is asked at the
/// request default QoS, as upstream's subscriber asks with the session's get
/// (`zenoh-ext/src/advanced_subscriber.rs` @ `.get(Selector::from((query_expr, seq_num_range)))`),
/// so a link with no room holds the get and the Final that ends it rather than dropping them.
fn asked<'a, E: SubscriberHost>(shared: &Shared<E>, parameters: &'a GetParameters) -> QueryAsk<'a> {
    QueryAsk {
        expose_timestamp: ExposeTimestamp::Chosen(true),
        allowed_destination: shared.dest,
        parts: QueryParts {
            // `_anyke`: a cached sample comes back on its own key, which a get on the `@adv`
            // namespace does not intersect; the responder accepts it only with the flag, which
            // the get writes after the parameters unless they open with it.
            parameters: parameters.as_bytes(),
            anyke: !parameters.carries_anyke(),
            timeout_ms: shared.timeout_ms,
            target: Some(QueryTarget::All),
            consolidation: Some(ConsolidationMode::None),
            qos: QueryParts::PLAIN.dialect.request_qos(),
            ..QueryParts::PLAIN
        }
        .composed(),
        ..QueryAsk::PLAIN
    }
}

/// Issue one get of `query` on `keyexpr`, feeding each reply to the machine and running `finish`
/// when the get is over. MUST be called with the state lock released.
///
/// The get's callback names the subscriber's part, its owner, which the engine holds for the get
/// its column owns, and carries `finish` as its tag ([`Finish::tag`]): the engine keeps both in its row of the get and hands the tag back at the
/// get's end, within the call for a get it refused or that reached nobody, so the subscriber keeps
/// no record of the get and the teardown finds it by the subscriber
/// ([`wz_capi_port::SessionApi::cancel_gets_of`]).
fn issue_get<E: SubscriberHost>(
    shared: &Shared<E>,
    keyexpr: &str,
    query: &QueryAsk<'_>,
    finish: Finish,
) {
    let Some(engine) = E::upgrade(&shared.engine) else {
        return;
    };
    let part = shared.place();
    // SAFETY: the context is the part, which the engine holds for the get, its column owning it,
    // until the get's end has run; a call reads the part through a shared borrow, which it admits
    // from any thread, and takes no lock the engine holds as it calls.
    let callback = unsafe {
        ReplyOf::<E>::of_owner(
            on_reply::<E>,
            part,
            wz_capi_port::GetsOwner::of_place(part),
            finish.tag(),
            end_get::<E>,
        )
    };
    let _ = engine.get(
        wz_capi_port::GetAsk {
            keyexpr,
            wire: &WireKey::literal(),
            of: wz_capi_port::GetOf::Query(query),
        },
        None,
        callback,
    );
}

/// A get's finish, walked through the machine unless the subscriber is closing: at once for a get
/// that was not asked, as the engine walks the end of one it asked.
fn finish_get<E: SubscriberHost>(shared: &Shared<E>, finish: Finish) {
    shared.walk(Entry::GetEnd { tag: finish.tag() });
}

/// A key written where its holder keeps it (a subscriber's own, or one get's): as long as the
/// longest key a session stores, so a key past it is one no session would send.
type FixedKey = FixedText<{ caps::MAX_KEYEXPR_BYTES }>;

// A key is written in `key`, where its holder keeps it, and never returned: a key's room is not
// copied on the way (R4800).

/// The key of the startup get, `<base>/@adv/**`, written in `key`.
fn history_key(key: &mut FixedKey, base: &str) {
    key.clear();
    crate::advanced_ke::write_history_get_ke(key, base);
}

/// The key of a get of one source's cache, `<base>/@adv/*/<zid>/<eid>/**`, the zid in
/// `contract`'s text, written in `key`.
fn recovery_key(key: &mut FixedKey, contract: AdvancedContract, base: &str, zid: &[u8], eid: u32) {
    key.clear();
    crate::advanced_ke::write_recovery_get_ke(key, contract, base, zid, eid);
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
    /// The startup get's key, asked of the node a link reaches alone ([`links::addressed`]).
    #[cfg(feature = "link-history-gate")]
    Peer(wz_session_core::link_gate::GatePeer),
}

/// Ask one get of the subscriber: on the key `on` names, with `parameters`, running `finish` when
/// it is over. The one path every get of the subscriber takes, the selector and the key as data. A
/// key too long to write is a get no session sends, and it is over before it starts. MUST be
/// called with the state lock released.
// Out of line: the recovery, the history and the late publishers' gets call this one body.
#[inline(never)]
fn ask<E: SubscriberHost>(
    shared: &Shared<E>,
    on: GetOn<'_>,
    parameters: &GetParameters,
    finish: Finish,
) {
    // Written where this call keeps it, for the two keys the subscriber derives.
    let mut key = FixedKey::new();
    let keyexpr = match on {
        GetOn::History => {
            history_key(&mut key, shared.base());
            key.finish()
        }
        #[cfg(feature = "link-history-gate")]
        GetOn::Peer(_) => {
            history_key(&mut key, shared.base());
            key.finish()
        }
        GetOn::Source(zid, eid) => {
            recovery_key(&mut key, shared.contract, shared.base(), zid, eid);
            key.finish()
        }
        GetOn::Token(keyexpr) => Ok(keyexpr),
    };
    match keyexpr {
        Ok(keyexpr) => {
            let query = asked(shared, parameters);
            #[cfg(feature = "link-history-gate")]
            let query = match on {
                GetOn::Peer(peer) => links::addressed(query, peer),
                _ => query,
            };
            issue_get(shared, keyexpr, &query, finish);
        }
        Err(_) => finish_get(shared, finish),
    }
}

/// A late publisher's liveliness token, walked: on a `Put`, open a slot for the detected publisher
/// and ask its history get; on a `Delete`, only mark it gone. The token's key is read once, by
/// the one reader of the `@adv` key ([`parse_heartbeat_source`]), and a key it refuses asks
/// nothing; the get goes to the source's cache for a numbered publisher and to the token's own key
/// otherwise, which the machine keeps until the get is asked.
fn walk_late_publisher(
    state: &mut State,
    contract: AdvancedContract,
    token: &LivelinessSample<'_>,
    now: u64,
) {
    let Some(source) = parse_heartbeat_source(contract, token.keyexpr) else {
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
            .map(Finish::Source),
        AdvPublisherSource::Timestamped { zid } => state
            .handle_late_timestamped_publisher(zid, now)
            .map(Finish::Source),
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
        _ => state
            .keep_key(token.keyexpr)
            .map(|kept| AskOn::Key(kept.into_word())),
    };
    let Some(on) = on else {
        // A get no key could be kept for is over before it starts.
        finish.run(state);
        return;
    };
    let asked = state.ask(Ask {
        tag: finish.tag(),
        on,
        range: None,
    });
    if !asked {
        if let AskOn::Key(word) = on {
            // SAFETY: the word was made of the token the key was kept by just above, and the host
            // kept no ask that carries it.
            state.let_go_kept(unsafe { Kept::of_word(word) });
        }
        finish.take_back(state);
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

/// Hand the recovery get `request` asks for to the host, its mark taken back when it does not go
/// out.
// Out of line: a live sample's gap, a walked one's and a heartbeat's ask through this one body.
#[inline(never)]
fn ask_recovery(state: &mut State, request: RecoveryRequest) {
    let finish = Finish::Source(request.tag);
    if !state.ask(ask_of_recovery(request)) {
        finish.take_back(state);
    }
}

/// The engine's ask of the recovery get `request` names.
// Out of line: a recovery's ask and a periodic job's, which is handed it as a function, share
// this one body.
#[inline(never)]
fn ask_of_recovery(request: RecoveryRequest) -> Ask {
    Ask {
        tag: Finish::Source(request.tag).tag(),
        on: AskOn::Source(request.source),
        range: Some(SnRange::new(request.from_sn, request.to_sn)),
    }
}

/// The heartbeat `view` carries, walked: a publisher's last sequence number, which asks for what
/// the subscriber has not seen of it.
fn walk_heartbeat(state: &mut State, contract: AdvancedContract, view: &SampleRef<'_>, now: u64) {
    if view.kind != SampleKind::Put {
        return;
    }
    // Sequenced only: a heartbeat's payload IS a sequence number.
    let Some(AdvPublisherSource::Sequenced { zid, eid }) =
        parse_heartbeat_source(contract, view.keyexpr)
    else {
        return;
    };
    let Some(last_sn) = heartbeat_number(view.payload) else {
        return;
    };
    if let Some(request) = state.handle_heartbeat(&zid, eid, last_sn, now) {
        ask_recovery(state, request);
    }
}

/// The places of a subscriber's [`Afters`] its walks' gets take at most: one in flight for each
/// source row (its `pending_queries` gate, which keeps the row from going while it is up), the
/// history's, the one a late publisher's token asks on its own key, and one for each link's gate
/// ([`AFTER_LINK_ASKS`]). A get past them is not asked, its mark taken back, so the next trigger
/// asks it again.
const AFTER_ASKS: usize = caps::MAX_ADVANCED_SOURCES + 2 + AFTER_LINK_ASKS;

/// The places of a subscriber's [`Afters`] the history gets of its links' gates take at most: one
/// for each face a session holds, and none where no link is gated.
#[cfg(feature = "link-history-gate")]
const AFTER_LINK_ASKS: usize = caps::MAX_FACES;
/// See the form of a build that gates links.
#[cfg(not(feature = "link-history-gate"))]
const AFTER_LINK_ASKS: usize = 0;

/// The places of a subscriber's [`Afters`] the walks made from inside a walk take at most: as
/// many as the machine has rows of sources, and one more. An entry past them is counted lost on
/// the subscriber.
const AFTER_ENTRIES: usize = caps::MAX_ADVANCED_SOURCES + 1;

/// What a walk of the machine leaves to do once it let go of the state, in the order left.
enum After {
    /// A get to ask: asked with the state let go of, as a get may be answered, and end, inside
    /// its own asking, which walks the column again.
    Ask(Ask),
    /// The entry of a walk made from inside the walk, by a callback it called on its thread, kept
    /// to be walked in its turn, after the entry that walk was made inside.
    Entry(Reentered),
}

/// An entry walked from inside a walk, as kept for its turn: what is lent with it copied into a
/// record of the machine's hold-back apart from every chain, held by its token until it is walked.
enum Reentered {
    /// The record, and what it was lent as.
    Lent(Kept, KeptAs),
    GetEnd(u64),
    Tick(Job),
}

/// What an entry kept for its turn was lent as ([`Reentered::Lent`]).
#[derive(Clone, Copy)]
enum KeptAs {
    Sample,
    Side(Side),
    /// A token, its key the record.
    Token {
        kind: LivelinessSampleKind,
        token_id: u64,
    },
    Reply,
}

/// What a subscriber's walks leave to do, first in first out, in places of the subscriber's own,
/// counted by kind against its bound, and whether a walk holds the machine's state now: a walk
/// made meanwhile is made from inside that one, on its thread, and is kept here for its turn.
struct Afters {
    /// The `len` places from `first` on, around, hold what is kept; no other place is read, so
    /// none is written before it is kept in, and a subscriber's part is laid without them.
    items: [MaybeUninit<After>; AFTER_ASKS + AFTER_ENTRIES],
    first: usize,
    len: usize,
    asks: usize,
    entries: usize,
    walking: bool,
}

// SAFETY: zeroes are counts of nothing kept and no walk under way; the places are read only where a
// count says something is kept.
unsafe impl ZeroEmpty for Afters {}

impl Afters {
    /// None, and no walk under way.
    #[cfg(test)]
    fn new() -> Self {
        // SAFETY: `ZeroEmpty`'s: the zeroes are valid, and keep nothing.
        unsafe { MaybeUninit::zeroed().assume_init() }
    }

    /// Keep `after` last: handed back past its kind's bound, which keeps it not.
    // Out of line: the machine's walk, a kept loan and an ask each keep an after through this one
    // body, whose place is found by a division.
    #[inline(never)]
    fn push(&mut self, after: After) -> Result<(), After> {
        let (count, bound) = match after {
            After::Ask(_) => (&mut self.asks, AFTER_ASKS),
            After::Entry(_) => (&mut self.entries, AFTER_ENTRIES),
        };
        if *count >= bound {
            return Err(after);
        }
        *count += 1;
        let at = (self.first + self.len) % self.items.len();
        self.items[at].write(after);
        self.len += 1;
        Ok(())
    }

    /// The first thing kept, taken out.
    // Out of line: the machine's walk and a part's let-go each take the first after out through
    // this one body.
    #[inline(never)]
    fn pop(&mut self) -> Option<After> {
        if self.len == 0 {
            return None;
        }
        // SAFETY: the `len` places from `first` on hold what `push` wrote there, and the first
        // is read out once, here, as `first` moves past it.
        let after = unsafe { self.items[self.first].assume_init_read() };
        self.first = (self.first + 1) % self.items.len();
        self.len -= 1;
        match after {
            After::Ask(_) => self.asks -= 1,
            After::Entry(_) => self.entries -= 1,
        }
        Some(after)
    }
}

/// The column's walk: `entry` through the machine at the engine's time `now`, in one pass, what it
/// lets go handed on as it goes, then what it left to do ([`Afters`]): the gets it asks, and the
/// walks made from inside it, each in its turn. A walk made from inside one that holds the state
/// touches nothing of it: its entry is kept for its turn.
///
/// # Safety
/// `at` is the subscriber's part ([`Shared::place`]), which the engine holds while it walks the
/// column; the walks of the column are made one at a time, in its turn, with no lock of the engine
/// held, save one made from inside a walk on its own thread.
// Out of line: every entry of the machine, on every engine, walks this one body.
#[inline(never)]
unsafe fn walk_machine<E: SubscriberHost>(at: *mut c_void, entry: Entry<'_>, now: u64) {
    // An owner's call reaches no part a walk holds, so it runs at once, inside a walk too.
    let entry = match entry {
        Entry::Turn(mut turn) => return turn.call(at),
        entry => entry,
    };
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(at) };
    // A sample a link's gate drops, or a link's get's end, is done with at the gate, from inside a
    // walk too: the gates are no part of the state.
    // SAFETY: the caller's: in the column's turn.
    #[cfg(feature = "link-history-gate")]
    if unsafe { links::stops(shared, &entry, now) } {
        return;
    }
    // SAFETY: the caller's: in the column's turn.
    if unsafe { shared.with_afters(|afters| afters.walking) } {
        // SAFETY: as above: the walk around this one holds the state, and is inside a call it made.
        unsafe { keep_reentered(shared, entry) };
        return;
    }
    // SAFETY: as above, and no walk holds the state.
    unsafe { step(shared, Walk::Entry(entry), now) };
    // SAFETY: as above; each is taken up with the state let go of.
    while let Some(after) = unsafe { shared.with_afters(Afters::pop) } {
        match after {
            // SAFETY: as above.
            After::Ask(ask) => unsafe { ask_kept(shared, ask) },
            // SAFETY: as above.
            After::Entry(entry) => unsafe { walk_reentered(shared, entry, now) },
        }
    }
}

/// One step of the machine: an entry as the engine hands it, or a sample or a reply kept for its
/// turn and read where its record lies, `live` as [`State::handle_walked`]'s.
enum Walk<'w> {
    Entry(Entry<'w>),
    Kept {
        sample: &'w WalkedSample<'w>,
        live: bool,
    },
}

/// Walk `walk` through the machine of `shared` at the engine's time `now`, its outs the host's,
/// the state held for the step alone, and count what it lost that no listener is told of.
///
/// # Safety
/// In the column's turn, no walk holding the state.
// Out of line: every step of the machine, an entry's or a kept sample's, walks this one body.
#[inline(never)]
unsafe fn step<E: SubscriberHost>(shared: &Shared<E>, walk: Walk<'_>, now: u64) {
    // SAFETY: the caller's.
    unsafe { shared.with_afters(|afters| afters.walking = true) };
    // SAFETY: the caller's: this walk is the machine's one reach now; a walk made inside a call it
    // makes finds `walking` set and touches nothing of it.
    let state = unsafe { &mut *shared.state.get() };
    state.walk(host_out(shared), |state| match walk {
        Walk::Entry(entry) => walk_entry(shared, state, entry, now),
        Walk::Kept { sample, live } => {
            // A recovered sample asks nothing: the get that produced it is the one in flight.
            if let Some(request) = state.handle_walked(sample, live, now) {
                if live {
                    ask_recovery(state, request);
                }
            }
        }
    });
    let lost = state.take_unattributed_losses();
    // SAFETY: the caller's.
    unsafe { shared.with_afters(|afters| afters.walking = false) };
    shared.count_losses(lost);
}

/// `entry` through the machine `state` of `shared` at the engine's time `now`.
fn walk_entry<E: SubscriberHost>(
    shared: &Shared<E>,
    state: &mut State,
    entry: Entry<'_>,
    now: u64,
) {
    match entry {
        Entry::Sample(sample) => {
            if let Some(request) = state.handle_live(sample, now) {
                ask_recovery(state, request);
            }
        }
        Entry::Side(Side::Heartbeat, view) => walk_heartbeat(state, shared.contract, view, now),
        Entry::Side(Side::LatePublishers, _) => {}
        Entry::Token(token) => walk_late_publisher(state, shared.contract, token, now),
        Entry::Reply { reply, .. } => {
            // `_anyke` opts out of the responder's reply-keyexpr guard, and this is the local half
            // upstream pairs it with. Recovered, not live: the get that produced this reply is the
            // one in flight, so a gap here must not fan another.
            if wz_session_core::keyexpr_match::keyexpr_intersects(shared.base(), reply.keyexpr) {
                let _ = state.handle_recovered_reply(reply, now);
            }
        }
        Entry::GetEnd { tag } => Finish::of_tag(tag).run(state),
        Entry::Tick(job @ (Job::Periodic | Job::Source(_))) => {
            state.ask_periodic(job, ask_of_recovery);
        }
        #[cfg(feature = "advanced-retention")]
        Entry::Tick(Job::Retention) => {
            state.reclaim_expired_sources(now, shared.retention);
        }
        #[cfg(not(feature = "advanced-retention"))]
        Entry::Tick(Job::Retention) => {}
        Entry::Turn(mut turn) => turn.call(shared.place()),
    }
}

/// The bytes a key, or a side sample, kept for its turn is read from in one slice when its chunks
/// hold it in several: the longest key, and a heartbeat's number past it.
const KEPT_VIEW_BYTES: usize = caps::MAX_KEYEXPR_BYTES + 16;

/// Keep `entry`, walked from inside the walk that holds the state, for its turn: what is lent
/// with it copied into a record of the hold-back apart from every chain, held by its token. An
/// entry the subscriber has no place or too few chunks free for is counted lost on it.
///
/// # Safety
/// In the column's turn, inside a call the walk holding the state made, between two of the
/// hold-back's operations, none of which calls out: a record kept here takes only chunks no chain
/// and no token holds.
unsafe fn keep_reentered<E: SubscriberHost>(shared: &Shared<E>, entry: Entry<'_>) {
    let token_key;
    let (view, of) = match entry {
        Entry::Sample(sample) => (sample, KeptAs::Sample),
        Entry::Side(side, sample) => (sample, KeptAs::Side(side)),
        Entry::Token(token) => {
            token_key = key_only(token.keyexpr);
            (
                &token_key,
                KeptAs::Token {
                    kind: token.kind,
                    token_id: token.token_id,
                },
            )
        }
        Entry::Reply { reply, .. } => {
            // An error reply recovers nothing, and is no loss.
            if let Some(sample) = WalkedSample::of_reply(reply) {
                // SAFETY: the caller's.
                unsafe { keep_lent(shared, &sample, KeptAs::Reply) };
            }
            return;
        }
        Entry::GetEnd { tag } => {
            // SAFETY: the caller's.
            unsafe { keep_for_turn(shared, Reentered::GetEnd(tag)) };
            return;
        }
        Entry::Tick(job) => {
            // SAFETY: the caller's.
            unsafe { keep_for_turn(shared, Reentered::Tick(job)) };
            return;
        }
        Entry::Turn(mut turn) => return turn.call(shared.place()),
    };
    // SAFETY: the caller's.
    unsafe { keep_lent(shared, &WalkedSample::of(view), of) };
}

/// Keep `sample`, lent to a walk made from inside the walk that holds the state, as a record of the
/// hold-back for its turn as `of`: counted lost on the subscriber when too few chunks are free.
///
/// # Safety
/// As [`keep_reentered`]'s.
// Out of line: both arms of a walk that keep a lent sample keep it through this one body.
#[inline(never)]
unsafe fn keep_lent<E: SubscriberHost>(shared: &Shared<E>, sample: &WalkedSample<'_>, of: KeptAs) {
    match shared.held().and_then(|mut held| held.keep(sample)) {
        Some(kept) => {
            // SAFETY: the caller's.
            unsafe { keep_for_turn(shared, Reentered::Lent(kept, of)) };
        }
        None => shared.count_losses(1),
    }
}

/// Keep `kept` in the subscriber's [`Afters`] for its turn: when they are full, counted lost on the
/// subscriber, the record it holds let go of.
///
/// # Safety
/// As [`keep_reentered`]'s.
// Out of line: a get's end, a tick and a lent record are kept for their turn through this one body.
#[inline(never)]
unsafe fn keep_for_turn<E: SubscriberHost>(shared: &Shared<E>, kept: Reentered) {
    // SAFETY: the caller's.
    let Err(refused) = (unsafe { shared.with_afters(|afters| afters.push(After::Entry(kept))) })
    else {
        return;
    };
    if let (After::Entry(Reentered::Lent(kept, _)), Some(mut held)) = (refused, shared.held()) {
        held.let_go(kept);
    }
    shared.count_losses(1);
}

/// Walk `entry`, kept for its turn by [`keep_reentered`], at the engine's time `now` of the walk
/// that takes it up, read where its record lies by its token, which is let go of after.
///
/// # Safety
/// In the column's turn, no walk holding the state; `entry` was kept by a walk of this column.
unsafe fn walk_reentered<E: SubscriberHost>(shared: &Shared<E>, entry: Reentered, now: u64) {
    let (kept, of) = match entry {
        Reentered::Lent(kept, of) => (kept, of),
        Reentered::GetEnd(tag) => {
            // SAFETY: the caller's.
            unsafe { step(shared, Walk::Entry(Entry::GetEnd { tag }), now) };
            return;
        }
        Reentered::Tick(job) => {
            // SAFETY: the caller's.
            unsafe { step(shared, Walk::Entry(Entry::Tick(job)), now) };
            return;
        }
    };
    let Some(mut held) = shared.held() else {
        return;
    };
    if let Some(runs) = held.read(&kept) {
        // SAFETY: the caller's; the record is the token's alone, so what the walk takes and gives
        // meanwhile is other chunks.
        unsafe { walk_kept(shared, &runs.sample(), of, now) };
    }
    held.let_go(kept);
}

/// Walk `sample`, kept for its turn as `of`, through the machine of `shared` at the engine's time
/// `now`: a sample or a reply admitted where its chunks hold it, a side sample and a token's key
/// read in one slice. A side sample longer than [`KEPT_VIEW_BYTES`] in several chunks is not
/// walked, as no heartbeat is.
///
/// # Safety
/// As [`walk_reentered`]'s.
// Out of line: the one frame that reads a kept key or side sample in one slice.
#[inline(never)]
unsafe fn walk_kept<E: SubscriberHost>(
    shared: &Shared<E>,
    sample: &WalkedSample<'_>,
    of: KeptAs,
    now: u64,
) {
    let mut bytes = [0u8; KEPT_VIEW_BYTES];
    let view;
    let token;
    let walk = match of {
        KeptAs::Sample => Walk::Kept { sample, live: true },
        KeptAs::Reply => {
            // As a reply walked in its own turn ([`walk_entry`]).
            let base = shared.base();
            if !sample
                .keyexpr_in(&mut bytes)
                .is_some_and(|key| wz_session_core::keyexpr_match::keyexpr_intersects(base, key))
            {
                return;
            }
            Walk::Kept {
                sample,
                live: false,
            }
        }
        KeptAs::Side(side) => {
            view = match sample.flat() {
                Some(view) => view,
                None if sample.whole_len() <= bytes.len() => sample.copy_whole(&mut bytes),
                None => return,
            };
            Walk::Entry(Entry::Side(side, &view))
        }
        KeptAs::Token { kind, token_id } => {
            let Some(keyexpr) = sample.keyexpr_in(&mut bytes) else {
                return;
            };
            token = LivelinessSample {
                kind,
                keyexpr,
                token_id,
            };
            Walk::Entry(Entry::Token(&token))
        }
    };
    // SAFETY: the caller's.
    unsafe { step(shared, walk, now) };
}

/// Ask `ask`, which a walk of the machine handed its host, with the state let go of.
///
/// # Safety
/// In the column's turn, no walk holding the state; a key `ask` names was kept by the machine
/// for it, which is let go of here.
unsafe fn ask_kept<E: SubscriberHost>(shared: &Shared<E>, ask: Ask) {
    let finish = Finish::of_tag(ask.tag);
    #[cfg(feature = "link-history-gate")]
    if let Finish::Link(ticket) = finish {
        // SAFETY: the caller's.
        unsafe { links::ask_now(shared, ticket) };
        return;
    }
    let parameters = match ask.range {
        Some(range) => GetParameters::recovery(shared.contract, range.from(), range.to()),
        None => GetParameters::history(shared.contract, shared.late.0, shared.late.1),
    };
    match ask.on {
        AskOn::History => self::ask(shared, GetOn::History, &parameters, finish),
        AskOn::Source(source) => self::ask(
            shared,
            GetOn::Source(source.zid(), source.eid()),
            &parameters,
            finish,
        ),
        AskOn::Key(word) => {
            // SAFETY: the caller's: the word was made of the token the machine kept the key by,
            // and the ask that carries it is taken up once, here.
            let kept = unsafe { Kept::of_word(word) };
            let Some(mut held) = shared.held() else {
                finish_get(shared, finish);
                return;
            };
            {
                let runs = held.read(&kept);
                let sample = runs.as_ref().map(HeldRuns::sample);
                let mut bytes = [0u8; caps::MAX_KEYEXPR_BYTES];
                match sample
                    .as_ref()
                    .and_then(|sample| sample.keyexpr_in(&mut bytes))
                {
                    Some(key) => self::ask(shared, GetOn::Token(key), &parameters, finish),
                    None => finish_get(shared, finish),
                }
            }
            // The walks the get made inside its asking let go of the state, and took and gave
            // other chunks than the key's.
            held.let_go(kept);
        }
    }
}

/// The outs a walk of `shared`'s machine hands on through: the program's sample callback, the
/// miss listeners of its row, its sources' jobs, and its [`Afters`] for the gets it asks.
fn host_out<E: SubscriberHost>(shared: &Shared<E>) -> HostOut {
    // SAFETY: each out reads the part, which the engine holds while it walks the column, through a
    // shared borrow, on the walk's thread, in the column's turn.
    unsafe {
        HostOut::new(
            shared.place().cast_const().cast::<()>(),
            out_sample::<E>,
            out_miss::<E>,
            out_job::<E>,
            out_ask::<E>,
        )
    }
}

/// Hand `sample` to the program's callback.
///
/// # Safety
/// `at` is the part of a walk under way ([`host_out`]).
unsafe fn out_sample<E: SubscriberHost>(at: *const (), sample: Delivery<'_>) {
    // SAFETY: the caller's: the walks of the column are made one at a time.
    unsafe { held::<E>(at.cast_mut().cast::<c_void>()).hand_sample(sample) };
}

/// Tell `miss` to the listeners of the subscription's row, the program's and its host's alike, in
/// its host's scope.
///
/// # Safety
/// As [`out_sample`]'s.
unsafe fn out_miss<E: SubscriberHost>(at: *const (), miss: Miss) {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(at.cast_mut().cast::<c_void>()) };
    let event = MissEvent::of(miss);
    let event = core::ptr::from_ref(&event).cast::<c_void>();
    let mut tell = || {
        // SAFETY: from a walk of the column, in its turn; each listener reads the `MissEvent` it
        // is handed for its call alone.
        unsafe { shared.listeners.tell(event) };
    };
    match shared.scope {
        Some(scope) => scope(&mut tell),
        None => tell(),
    }
}

/// Start or stop the periodic job of a source of the machine: whether a start started it.
///
/// # Safety
/// As [`out_sample`]'s.
unsafe fn out_job<E: SubscriberHost>(at: *const (), job: JobOut) -> bool {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(at.cast_mut().cast::<c_void>()) };
    match job {
        JobOut::Start(word) => start_source_job(shared, word),
        JobOut::Stop(word) => {
            stop_source_job(shared, word);
            true
        }
    }
}

/// Keep `ask` in the subscriber's [`Afters`], asked once the walk let go of the state: whether
/// it was kept.
///
/// # Safety
/// As [`out_sample`]'s.
unsafe fn out_ask<E: SubscriberHost>(at: *const (), ask: Ask) -> bool {
    // SAFETY: the caller's: in the column's turn.
    unsafe {
        held::<E>(at.cast_mut().cast::<c_void>())
            .with_afters(|afters| afters.push(After::Ask(ask)).is_ok())
    }
}

/// The column of `shared`'s subscription row: its walk over the subscriber's part, named by its
/// address.
fn column_of<E: SubscriberHost>(shared: &Shared<E>) -> Column {
    // SAFETY: the part stands while the row does, which its own callback's count holds, and the
    // engine walks the column one walk at a time, in its turn, save one from inside a walk on its
    // own thread, which `walk_machine` keeps for its turn.
    unsafe { Column::new(NonNull::new_unchecked(shared.place()), walk_machine::<E>) }
}

/// Hold the machine of `shared` as the column of its subscription's row `row`: from here the part
/// is the engine's, its one owner, and the let-go its life names drops it once the engine is done
/// with the row and every reach of the part ([`wz_capi_port::SessionApi::attach_column`]). A refusal takes
/// no hold, and the part stays its declaration's.
fn attach_machine<E: SubscriberHost>(
    engine: &E,
    shared: &Shared<E>,
    row: EntityRow,
) -> Result<(), Refusal> {
    // SAFETY: the life lies in the part, which stands until its let-go runs, and is handed to this
    // one attachment, with no hold of it taken before; the column's place is the part.
    unsafe {
        engine.attach_column(
            row,
            column_of(shared),
            NonNull::new_unchecked(shared.column_life.get()),
        )
    }
}

/// Start a job of the subscriber on its engine: every `period`, `run`, one static body of the
/// job's kind, over the subscriber's part, its owner, which the engine holds for the job its
/// column owns until it lets the job go. The job takes no memory and holds nothing.
fn start_job<E: SubscriberHost>(
    engine: &E,
    shared: &Shared<E>,
    period: core::time::Duration,
    run: unsafe fn(owner: *mut c_void) -> bool,
) -> Result<TickerId, HostError> {
    let period_ms = period_ms(period);
    // SAFETY: the owner is the part, which the engine holds for the job (above); a run reads it
    // through a shared borrow, which it admits from any thread.
    let tick = unsafe { Tick::of_owner(run, shared.place()) };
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
unsafe fn sweep_job<E: SubscriberHost>(owner: *mut c_void) -> bool {
    // SAFETY: the caller's.
    unsafe { held::<E>(owner) }.walk(Entry::Tick(Job::Retention));
    true
}

/// The periodic re-ask's run, walked through the machine: each source's `_sn=last+1..` get. The
/// job goes on until it is stopped.
///
/// # Safety
/// As [`sweep_job`]'s.
unsafe fn periodic_job<E: SubscriberHost>(owner: *mut c_void) -> bool {
    // SAFETY: the caller's.
    unsafe { held::<E>(owner) }.walk(Entry::Tick(Job::Periodic));
    true
}

/// A job's period in the engine's milliseconds.
fn period_ms(period: core::time::Duration) -> u64 {
    u64::try_from(period.as_millis()).unwrap_or(u64::MAX)
}

/// Start the periodic job of the source `word` names ([`SourceTag::word`]), as its machine asked,
/// in its row's place, stopping the job a source that held the row before left there. A start
/// the engine refuses leaves the source with no job, as zenoh-pico ignores a refused spawn, and a
/// start made as the subscriber is taken down is stopped at once. Whether the job runs.
///
/// From a walk of the subscriber's column, which the engine makes one at a time.
fn start_source_job<E: SubscriberHost>(shared: &Shared<E>, word: u64) -> bool {
    let Some(job) = shared.source_jobs.get(SourceTag::of_word(word).slot()) else {
        return false;
    };
    if shared.closing.load(Ordering::SeqCst) {
        return false;
    }
    let Some(engine) = E::upgrade(&shared.engine) else {
        return false;
    };
    // SAFETY: the owner is the part, which the engine holds for the job its column owns until it
    // lets the job go; a run reads it through a shared borrow, which it admits from any thread.
    let tick = unsafe { Tick::of_owner_word(source_job::<E>, shared.place(), word) };
    let Ok(id) = engine.start_ticker(shared.period_ms, tick) else {
        return false;
    };
    if let Some(before) = job.run(word, id) {
        engine.stop_ticker(before);
    }
    // The teardown sets `closing` before it takes the jobs, so either it took this one or this
    // reads that it is closing.
    if shared.closing.load(Ordering::SeqCst) {
        if let Some(id) = job.take() {
            engine.stop_ticker(id);
        }
        return false;
    }
    true
}

/// Stop the periodic job of the source `word` names, if its row's job is still that source's: a
/// source that took the row since has a job of its own.
///
/// As [`start_source_job`]'s.
fn stop_source_job<E: SubscriberHost>(shared: &Shared<E>, word: u64) {
    let Some(job) = shared.source_jobs.get(SourceTag::of_word(word).slot()) else {
        return;
    };
    if job.tag.load(Ordering::Relaxed) != word {
        return;
    }
    if let Some(id) = job.take() {
        if let Some(engine) = E::upgrade(&shared.engine) {
            engine.stop_ticker(id);
        }
    }
}

/// Stop every source's periodic job of `shared` on `engine`, and every one a walk starts after
/// this: the subscriber is being taken down.
fn stop_source_jobs<E: SubscriberHost>(engine: &E, shared: &Shared<E>) {
    shared.closing.store(true, Ordering::SeqCst);
    for job in &shared.source_jobs {
        if let Some(id) = job.take() {
            engine.stop_ticker(id);
        }
    }
}

/// A source's periodic job's run, walked through the machine: the `_sn=last+1..` get of the source
/// `word` names. The job goes on until it is stopped.
///
/// # Safety
/// As [`sweep_job`]'s.
unsafe fn source_job<E: SubscriberHost>(owner: *mut c_void, word: u64) -> bool {
    // SAFETY: the caller's.
    unsafe { held::<E>(owner) }.walk(Entry::Tick(Job::Source(word)));
    true
}

// The gate of each link a subscriber's live samples come over.
#[cfg(feature = "link-history-gate")]
mod links;

// The scripted engine is the publisher's host's test engine too.
#[cfg(test)]
pub(crate) mod tests;
