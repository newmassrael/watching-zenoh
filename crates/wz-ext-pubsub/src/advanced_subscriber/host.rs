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
//! go as it goes, each call made with the state let go of. A walk made from inside a callback the
//! walk calls, on its thread, walks the state at once, as zenoh-pico's does. The application may drop the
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
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};

use wz_capi_port::column::{Column, ColumnLife, Entry, Job, JobOut, OwnerTurn, Side};
use wz_capi_port::{
    each_known_node, each_peer, Comers, EngineHolder, EntityRow, GetOutcome, KnownNode, LegLeft,
    LegsLeft, ListenerAsk, MadeLiveliness, MadeReply, MadeSample, NextNode, PeerIdentity, Refusal,
    Retraction, SessionApi, ShortOf, Tick, TickerId, Tickers, WireKey,
};
#[cfg(any(test, feature = "cache-heap"))]
use wz_heap::Block;
use wz_session_core::bounded::{left_empty, ZeroEmpty};
use wz_session_core::cache_arena::CacheTable;
use wz_session_core::callbacks::AbiCallbacks;
use wz_session_core::caps;
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::held_place::LateAt;
use wz_session_core::locality::Locality;
use wz_session_core::peer_target::{names_node, NodeFallback};
use wz_session_core::query_mode::{ConsolidationMode, QueryTarget};
use wz_session_core::query_parts::{QueryAsk, QueryParts};
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::sample::EntityGlobalId;
use wz_session_core::sample_kind::SampleKind;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;
use wz_session_core::text_out::FixedText;
use wz_session_core::timestamp_visibility::ExposeTimestamp;

use super::held::Held;
use super::options::{AdvancedSubscriberOptions, PeriodicJobs};
use super::plans::{
    heartbeat_number, parse_heartbeat_source, recovery_query_timeout_ms, AdvPublisherSource,
    GetParameters,
};
#[cfg(any(test, feature = "cache-heap"))]
use super::state::PendingSpan;
use super::state::{
    node_beside, ordered_by, place_of, rows_of, AskedMore, Came, CameOf, Delivery, Drain,
    EverySilent, HoldBack, HoldFrom, HoldIn, Holed, HostOut, Miss, OnSample, Owed, RecoveryRequest,
    RoomWord, Run, SampleMissListener, SourceKey, SourceTag, State, BLOCKS, NEED_BITS, OWN_ROWS,
};
use crate::advanced_cache::records::late_table;
#[cfg(any(test, feature = "cache-heap"))]
use crate::advanced_cache::records::lent_table;
use crate::advanced_contract::AdvancedContract;
use crate::prelude::*;

use super::miss_listeners::{ListenerName, MissCallback, MissListeners, Taken};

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
    /// The heap had no room for what the subscriber's callbacks and jobs share, or for the span it
    /// holds samples back in, so nothing was declared.
    NoRoom,
    /// The history of each new link was asked of a subscriber that asks no history, so nothing was
    /// declared.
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
            Self::Refused(what) => write!(f, "the session refused an advanced subscriber: {what}"),
            Self::IdsExhausted => {
                f.write_str("the session has handed out every 32-bit declaration id")
            }
            Self::HistoryBoundZero { knob } => write!(f, "history {knob} must not be zero"),
            Self::NoRoom => f.write_str("the heap has no room for an advanced subscriber"),
            Self::Declined(refused) => {
                write!(f, "the session refused an advanced subscriber: {refused}")
            }
            #[cfg(feature = "link-history-gate")]
            Self::LinkGateWithoutHistory => f.write_str(
                "each new link was to have its node's history asked, and the subscriber asks no history",
            ),
        }
    }
}

impl core::error::Error for HostError {}

/// What every callback and job of one subscriber shares.
// `repr(C)`, the part the build sizes last (the key's room): every
// field the subscriber's code reads lies at the same offset whatever their capacities (R4800). The
// words most steps read come before the machine, as its table is long ([`State`]).
#[repr(C)]
struct Shared<E: SubscriberHost> {
    /// Held weakly: the engine holds the callbacks that hold this.
    engine: E::Handle,
    /// The subscription's row, whose column the machine is: its word, 0 until it is declared.
    row: AtomicU64,
    /// The timeout of every get, in milliseconds.
    timeout_ms: u32,
    /// The destination of every get.
    dest: Locality,
    /// Which upstream's `@adv` keys the subscriber writes and reads.
    contract: AdvancedContract,
    /// Set as the subscriber is taken down, before its sources' jobs are stopped: a job a walk
    /// starts after it is stopped by that walk, so none outlives the teardown.
    closing: AtomicBool,
    /// The machine, the column of the subscription's row: walked by the engine in the column's
    /// turn, one walk at a time ([`walk_machine`]), so it keeps no lock of its own.
    state: UnsafeCell<State>,
    /// The application's sample callback, called by the column's walks, from inside one of its own
    /// calls too.
    on_sample: OnSample,
    /// The scope the walks tell the miss listeners in, its host's ([`Callbacks::scope`]).
    scope: Option<CallScope>,
    /// The bounds of a detected late publisher's history get: its depth and its age.
    late: (Option<usize>, Option<core::time::Duration>),
    /// How long a source nobody hears from is kept, which the retention sweep reads each run.
    #[cfg(feature = "advanced-retention")]
    retention: core::time::Duration,
    /// The period of each source's periodic job, in milliseconds ([`PeriodicJobs::PerSource`]).
    period_ms: u64,
    /// What lets go of the count of this part the engine holds for the subscription's column,
    /// which the engine runs once it is done with the row: written by [`attach_machine`] with
    /// that count, before the engine is handed it, and run by no one before.
    column_life: UnsafeCell<ColumnLife>,
    /// How the place goes back once the column's let-go drops the part ([`let_go_part`]).
    place_back: PlaceBack,
    /// The hold-back the machine holds samples back in, in the span beside it or in one its host
    /// lent ([`LentCore::holding_back_in`]): a record a walk hands on is read there by its token,
    /// where it lies, with the state let go of ([`hand_drain`]). Written once, with the machine.
    held: HeldAt,
    /// The periodic job of each of the first rows of the machine's table of sources, where the
    /// machine asks for one per source ([`PeriodicJobs::PerSource`]).
    source_jobs: [SourceJob; OWN_ROWS],
    /// Those of the rows past them ([`Shared::job_of`]).
    more_jobs: JobBlocks,
    /// What is known of each link the live samples come over, where the subscriber asked for their
    /// history ([`links`]): read and written in the column's turn alone.
    #[cfg(feature = "link-history-gate")]
    links: UnsafeCell<Option<links::Gates>>,
    /// The share the machine holds samples back in, which its hold-back names by its
    /// address ([`Held`]).
    share: UnsafeCell<Option<CacheTable>>,
    /// Where the share's bytes came from, and so where they go as the part goes.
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

/// Where the bytes of a subscriber's share came from ([`HoldFrom`]).
enum HoldOwner {
    /// Bytes its host lent, which go back with the core, and where the host keeps how far they are
    /// committed ([`keep_hold`]).
    Lent(LateAt),
    /// A span of the heap the part keeps, freed with it.
    #[cfg(any(test, feature = "cache-heap"))]
    Heap { _span: Block<PendingSpan> },
}

/// The hold-back a subscriber's machine holds samples back in, read by its walks with the state
/// let go of.
#[derive(Clone, Copy)]
struct HeldAt(Option<Held>);

// SAFETY: a handle, written once before any walk reads it; what is read and written through it is
// reached by the column's walks (`hand_drain`), one at a time save one from inside a walk on its
// thread, which reads records apart from the one the walk around it holds by its token.
unsafe impl Send for HeldAt {}
// SAFETY: as `Send`.
unsafe impl Sync for HeldAt {}

/// Where the jobs of each block of the rows past a part's own lie, after the block's rows, once the
/// machine took the block ([`place_jobs`]); null until then. A block stands while the part does.
struct JobBlocks([AtomicPtr<SourceJob>; BLOCKS]);

// SAFETY: the null pointer is no block.
unsafe impl ZeroEmpty for JobBlocks {}

/// The periodic job of one row of a subscriber's table of sources ([`Shared::job_of`]).
pub(crate) struct SourceJob {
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
    /// `hold_back` names, which the part keeps, and what to do once it has no room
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
        // lends is the part's alone.
        unsafe {
            addr_of_mut!((*at).engine).write(engine);
            let (share, owner) = match from {
                HoldFrom::Lent(span, late) => {
                    (late_table(span, late.read()), HoldOwner::Lent(late))
                }
                #[cfg(any(test, feature = "cache-heap"))]
                HoldFrom::Heap(mut span) => {
                    let share = lent_table(PendingSpan::at(NonNull::from(&mut *span)));
                    (share, HoldOwner::Heap { _span: span })
                }
            };
            let cell = addr_of_mut!((*at).share);
            cell.write(UnsafeCell::new(share));
            addr_of_mut!((*at).hold_owner).write(owner);
            let held = Held::over(&mut *UnsafeCell::raw_get(cell));
            let machine = &mut *addr_of_mut!((*at).state).cast::<MaybeUninit<State>>();
            state(machine, HoldIn { held, overflow }).waits_for(timeout_ms);
            addr_of_mut!((*at).held).write(HeldAt(held));
            addr_of_mut!((*at).on_sample).write(on_sample);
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
            left_empty(addr_of_mut!((*at).more_jobs));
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

    /// Take from the machine the samples it lost that no miss listener is told of, and add them to
    /// the count its host lent, where it lent one; that stops at its greatest value.
    ///
    /// # Safety
    /// As [`decide`]'s.
    // Out of line: each call of the program and each walk's end come to this one body.
    #[inline(never)]
    unsafe fn count_losses(&self) {
        // SAFETY: the caller's: the state's one borrow, for this line alone.
        let state = unsafe { &mut *self.state.get() };
        let (lost, told) = (state.take_unattributed_losses(), state.takes_back());
        if told {
            self.lost_no_more(1);
        }
        if lost == 0 {
            return;
        }
        let Some(at) = self.losses.0 else {
            return;
        };
        // SAFETY: the host keeps the count until the part is dropped (`LentCore::new`).
        let count = unsafe { at.as_ref() };
        let _ = count.try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            Some(n.saturating_add(lost))
        });
    }

    /// Take `nb` samples a listener is told of now off the count its host lent, where it lent one.
    fn lost_no_more(&self, nb: u32) {
        if let Some(at) = self.losses.0 {
            // SAFETY: as `Self::count_losses`'s.
            let count = unsafe { at.as_ref() };
            let _ = count.try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                Some(n.saturating_sub(u64::from(nb)))
            });
        }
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

    /// Whom the machine's gets are asked for: the column at the part's place, which waits on each for as
    /// long as its timeout.
    fn gets_owner(&self) -> wz_capi_port::GetsOwner {
        wz_capi_port::GetsOwner::of_column(self.place(), self.timeout_ms)
    }

    /// The life of the part as the column's place, for what the engine notes there of the column's gets.
    fn life(&self) -> &ColumnLife {
        // SAFETY: it lies in the part, and is reached through a shared borrow alone for as long as the
        // part stands: what the engine writes there lies in cells of its own.
        unsafe { &*self.column_life.get() }
    }

    /// The subscription's row, once it is declared.
    fn row(&self) -> Option<EntityRow> {
        match self.row.load(Ordering::Acquire) {
            0 => None,
            bits => Some(EntityRow::from_bits(bits)),
        }
    }

    /// What a walk of the machine goes through, read off the part before the walk: the engine and
    /// the subscription's row, none before the row stands or once the engine went ([`walk`]).
    fn walker(&self) -> Option<(E, EntityRow)> {
        let engine = E::upgrade(&self.engine);
        Some((engine?, self.row()?))
    }

    /// The periodic job of the row in `slot` of the machine's table: none past the rows it took.
    fn job_of(&self, slot: usize) -> Option<&SourceJob> {
        if slot < OWN_ROWS {
            return self.source_jobs.get(slot);
        }
        let (block, place) = place_of(slot);
        let jobs = self.more_jobs.0.get(block)?.load(Ordering::SeqCst);
        // SAFETY: `place_jobs`'s: the block holds a job for each of its rows, and stands while the
        // part does.
        (!jobs.is_null() && place < rows_of(block)).then(|| unsafe { &*jobs.add(place) })
    }

    /// The hold-back the machine holds samples back in.
    fn held(&self) -> Option<Held> {
        self.held.0
    }

    /// Hand `sample` to the application's callback, which reads what was lost before it.
    ///
    /// # Safety
    /// As [`decide`]'s: from a walk of the machine's column, inside one of its own calls too, as the
    /// callback's maker lets it be called ([`OnSample::lent`]).
    unsafe fn hand_sample(&self, sample: Delivery<'_>) {
        // SAFETY: the caller's.
        unsafe { self.count_losses() };
        self.on_sample.call(sample);
    }
}

// SAFETY: the machine and what is known of the links are reached by the engine's walks, each made by
// one thread at a time as the engine's column contract has them, save one from inside a walk on its
// thread, which reaches the state only once the walk around it let go of it; the sample callback is
// called shared, as its maker lets it be; every other field is `Send` and `Sync`.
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
    /// The get that asks a node once more for every history it holds, by the source of it the tag
    /// names.
    Again(SourceTag),
    /// The history get of the node one new link reaches, whose row the ticket names
    /// ([`links::reads`]).
    #[cfg(feature = "link-history-gate")]
    Link(wz_session_core::link_gate::GateTicket),
}

/// The bits of a get's tag its finish's kind takes, below its source's tag.
const FINISH_KIND_BITS: u32 = 2;

/// Those bits and the bits of the need the get was asked for ([`State::need_of`]).
const FINISH_BITS: u32 = FINISH_KIND_BITS + NEED_BITS;

const _: () = assert!(
    SourceTag::WORD_BITS + FINISH_BITS <= u64::BITS,
    "a finish's kind, its need and its source's tag fit one tag"
);

#[cfg(feature = "link-history-gate")]
const _: () = assert!(
    wz_session_core::link_gate::GateTicket::WORD_BITS + FINISH_BITS <= u64::BITS,
    "a finish's kind and a gate's ticket fit one tag"
);

impl Finish {
    /// Count one more get of the finish, which asks again for what one that ran out of its time did.
    fn count_again(self, state: &mut State) {
        match self {
            Self::Source(tag) => state.count_asking(tag),
            Self::Again(tag) => state.count_node_again(tag),
            _ => {}
        }
    }

    /// The step of the get's end, what it hands on handed by its host.
    fn run(self, state: &mut State) -> Run {
        match self {
            Self::History | Self::Again(_) => {
                if let Self::Again(tag) = self {
                    state.node_answered_again(tag);
                }
                state.ended_beside_others()
            }
            Self::Source(tag) => state.recovery_ended(tag),
            #[cfg(feature = "link-history-gate")]
            Self::Link(_) => state.ended_beside_others(),
        }
    }

    /// Whether it is of the get asked of the node one new link reaches.
    fn is_of_link(self) -> bool {
        #[cfg(feature = "link-history-gate")]
        return matches!(self, Self::Link(_));
        #[cfg(not(feature = "link-history-gate"))]
        false
    }

    /// The source of the finish's gets, or none for a get of every publisher's history, as the machine
    /// names whose end it is ([`State::takes_end`]).
    fn of(self) -> Option<SourceTag> {
        match self {
            Self::Source(tag) => Some(tag),
            _ => None,
        }
    }

    /// The finish of a get asked for the need `need` as the tag its row keeps and its end hands
    /// back: its kind in the low bits, the need above it, its source's tag above both, or a link's
    /// ticket. A history's own names none, and [`tag_now`] says there when it was asked.
    // Out of line: a get's ask, its end and its finish write the tag through this one body.
    #[inline(never)]
    fn tag(self, need: u8) -> u64 {
        let (kind, of) = match self {
            Self::History => (0, 0),
            Self::Source(source) => (1, source.word()),
            Self::Again(source) => (2, source.word()),
            #[cfg(feature = "link-history-gate")]
            Self::Link(ticket) => (3, ticket.word()),
        };
        kind | (u64::from(need) << FINISH_KIND_BITS) | (of << FINISH_BITS)
    }

    /// The need [`Self::tag`] made `tag` of.
    fn need_of_tag(tag: u64) -> u8 {
        (tag >> FINISH_KIND_BITS) as u8 & ((1 << NEED_BITS) - 1)
    }

    /// The finish [`Self::tag`] made `tag` of.
    fn of_tag(tag: u64) -> Self {
        let of = tag >> FINISH_BITS;
        match tag & ((1 << FINISH_KIND_BITS) - 1) {
            1 => Self::Source(SourceTag::of_word(of)),
            2 => Self::Again(SourceTag::of_word(of)),
            #[cfg(feature = "link-history-gate")]
            3 => wz_session_core::link_gate::GateTicket::of_word(of)
                .map_or(Self::History, Self::Link),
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
    walk(shared.walker(), Entry::Reply { tag: 0, reply });
}

/// The tag a reply to a get of a source's own is walked with, of no such get in particular: the kind
/// [`Finish::tag`] gives it. Its sample names the source.
const OWN_ANSWER: u64 = 1;

/// [`on_reply`], of a get of a source's own ([`Finish::Source`]).
///
/// # Safety
/// As [`on_reply`]'s.
unsafe fn on_own_reply<E: SubscriberHost>(owner: *mut c_void, reply: &ReplyRef<'_>) {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(owner) };
    let tag = OWN_ANSWER;
    walk(shared.walker(), Entry::Reply { tag, reply });
}

/// The get's end, its callback let go of with the tag its row kept: the finish the tag names is
/// walked through the machine. The engine lets its hold of the part go after this.
///
/// # Safety
/// As [`on_reply`]'s, called once, after the get's last call.
unsafe fn end_get<E: SubscriberHost>(
    owner: *mut c_void,
    tag: u64,
    end: GetOutcome,
    left: LegsLeft<'_>,
) {
    // SAFETY: the caller's.
    walk(
        unsafe { held::<E>(owner) }.walker(),
        Entry::GetEnd { tag, end, left },
    );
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

/// Walk the machine with `entry` through the engine, as the column of the subscription's row
/// ([`Shared::walker`]): what the walk hands on is handed with no lock of the engine held. Nothing
/// before the row stands, and nothing once it is retracted: the engine walks the column of a
/// standing row alone.
///
/// The part is read before the walk and not reached during it: the walk can end the column's last
/// hold, whose let-go drops the part ([`let_go_part`]), so no reference to the part is an argument
/// of a call that lasts across it.
// Out of line: a sample, a reply, a get's end and every tick walk the column through this one body.
#[inline(never)]
fn walk<E: SubscriberHost>(walker: Option<(E, EntityRow)>, entry: Entry<'_>) {
    if let Some((engine, row)) = walker {
        engine.walk_column(row, entry);
    }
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
    unsafe { keep_hold(&*part) };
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

/// Where a subscriber whose host lent it no memory holds samples back: a span its part keeps,
/// where the build keeps samples on the heap, taken before anything is made for the subscriber.
fn own_hold_back() -> Result<HoldBack, HostError> {
    #[cfg(any(test, feature = "cache-heap"))]
    return HoldBack::heap().ok_or(HostError::NoRoom);
    #[cfg(not(any(test, feature = "cache-heap")))]
    Err(HostError::Refused(
        "the host lends no memory to hold an advanced subscriber's samples back in",
    ))
}

/// Keep how far the bytes `shared` held samples back in are committed where their host said: the part
/// goes with the records in them, and nothing takes a block there after.
///
/// # Safety
/// In the part's let-go, before its place goes back: no walk of the column runs, nor will.
#[inline(always)]
unsafe fn keep_hold<E: SubscriberHost>(shared: &Shared<E>) {
    // One owner alone where the build keeps no span of the heap.
    #[allow(irrefutable_let_patterns)]
    if let HoldOwner::Lent(late) = &shared.hold_owner {
        // SAFETY: the caller's: the share is read here alone, and the host's word is the part's until
        // its place goes back.
        unsafe { late.keep(|| (*shared.share.get()).as_ref().map(CacheTable::late)) };
    }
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
    walk(shared.walker(), Entry::Sample(view));
}

/// A program's miss callback as a listener holds it: called by the column's walks alone
/// ([`tell_miss`]), from inside one of its own calls too, so it is `Fn`, called shared.
type MissFn = Box<dyn Fn(Miss) + Send>;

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
pub type CallScope = fn(tell: wz_session_core::thin_call::Step<'_>);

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
    callback(miss);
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
    source_jobs: Option<PartAt>,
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
    /// The watch of the session's faces that meets the links whose nodes are asked, stopped first.
    #[cfg(feature = "link-history-gate")]
    face_watch: Option<u64>,
}

/// The place of a subscriber's part as its rows keep it ([`Rows::source_jobs`]).
#[derive(Clone, Copy)]
struct PartAt(NonNull<c_void>);

// SAFETY: an address, read as the part only while the column that holds it stands, by whichever
// thread retracts the rows.
unsafe impl Send for PartAt {}
// SAFETY: as for `Send`; reading the address reads nothing of the part.
unsafe impl Sync for PartAt {}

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
            stop_source_jobs(engine, unsafe { held::<E>(part.0.as_ptr()) });
        }
        if let Some(row) = self.subscriber.take() {
            // The listeners first, while the row stands to walk them: from another thread the
            // turn waits for a walk calling one; from inside one, its call lets it go.
            let mut room = Taken::room();
            let mut taken = room.none();
            in_turn(engine, row, |shared| {
                // SAFETY: in the column's turn, which alone reads and writes the table.
                unsafe { shared.listeners.retract_all(&mut taken) };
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
    /// The memory the host lends the subscriber to hold samples back in, when it lends some.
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

    /// The core, its subscriber holding samples back in `hold_back`'s memory, with what it does
    /// with a sample it has none free for, rather than in the span the core keeps. They are read
    /// until the core is given back, as the core is ([`HoldBack::lent`], [`HoldBack::in_place`]).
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
            Self::Subscriber | Self::Heartbeat => "this build has no subscribers",
            Self::LatePublishers | Self::Token => "this build has no liveliness",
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
pub type OrderOf<E> = ListenerAsk<
    wz_capi_port::OrderCallback<<<E as core::ops::Deref>::Target as SessionApi>::Callbacks>,
>;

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
        on_sample: impl Fn(Delivery<'_>) + Send + 'static,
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
        on_sample: impl Fn(Delivery<'_>) + Send + 'static,
        on_miss: impl Fn(Miss) + Send + 'static,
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
                Some(lent) => Ok(lent),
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
        rows.gets = Some(shared.gets_owner());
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

        // The links that stand now, whose history the startup get asks; met before the subscription,
        // while nothing else reaches the part.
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
            ListenerAsk::subscriber(options.allowed_origin, own_sink(shared, on_live::<E>)),
        )?;
        rows.subscriber = Some(subscriber);
        // The machine is the column of the subscription's row: every entry of it is walked under
        // the engine's lock, and what it hands on is handed by the column with none held.
        shared.row.store(subscriber.bits(), Ordering::Release);
        attach_machine(engine, shared, subscriber)
            .map_err(HostError::of("this build holds no advanced subscriber"))?;
        *attached = true;
        // Each link that comes up from here has its node asked, but one the startup get asks
        // ([`links::every_link_asked`]), as it does one that came since the links were read above.
        #[cfg(feature = "link-history-gate")]
        if options.link_history {
            rows.face_watch = Some(links::watch(engine, subscriber).map_err(HostError::of(
                "this build tells of no link that comes up or goes, which a link's history is asked by",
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
            (Some(_), PeriodicJobs::PerSource) => {
                rows.source_jobs = Some(PartAt(NonNull::from(shared).cast::<c_void>()));
            }
            (None, _) => {}
        }

        // The startup get, after the live subscription, so a live sample that arrives during it
        // is held until the history is in.
        // Owed since the part was made, it is asked for as any owed history is.
        if history.is_some() {
            walk(shared.walker(), Entry::GetRoom { last: false });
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
                ListenerAsk::liveliness_subscriber(true, LivelinessOf::<E>::column(subscriber)),
            )?;
            rows.late_publishers = Some(row);
        }

        // The heartbeat subscription, in the place pico declares it.
        if recovery.is_some_and(|c| c.heartbeat()) {
            let keyexpr = detection.ok_or(HostError::Declined(Refusal::KeyTooLong))?;
            let row = declarer.entity(
                engine,
                keyexpr,
                EntityRole::Heartbeat,
                ListenerAsk::subscriber(
                    options.allowed_origin,
                    SampleOf::<E>::column(subscriber, Side::Heartbeat),
                ),
            )?;
            rows.heartbeat = Some(row);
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
        let Some(loan) = self.engine().entity_key_loan(row) else {
            return "";
        };
        // SAFETY: the engine lent the key in the record's words as it made the record, which
        // keeps the text at one address while the row stands, as it does while this handle does,
        // unless its session closes, when no words are answered.
        unsafe { wz_session_core::session_tables::KeyLoan::lent_text(loan) }
    }

    /// Whether the subscriber holds a heartbeat subscription, which it declares where its
    /// recovery asks for one.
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
    /// part holds: its name, or why it holds none ([`MissRefused`]). What each publisher lost while
    /// no listener stood, as the subscriber's own declaration hands a history on before one can, is
    /// told to it from inside this call, once a publisher, and counted lost no more
    /// ([`LentCore::counting_losses_in`]).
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
            let name = unsafe { shared.listeners.insert(callback) };
            let (stands, mut from) = (name.is_ok(), 0);
            declared = Some(name);
            // SAFETY: in the column's turn, no borrow of the state standing.
            while let Some(miss) = stands
                .then(|| unsafe { decide(shared, |state| state.next_untold(&mut from)) })
                .flatten()
            {
                shared.lost_no_more(miss.nb());
                // SAFETY: as above.
                unsafe {
                    if !tell_listeners(shared, miss) {
                        decide(shared, |state| state.keep_untold(miss));
                    }
                }
            }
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
        callback: impl Fn(Miss) + Send + 'static,
    ) -> SampleMissListener {
        let place: Box<MissFn> = Box::new(Box::new(callback));
        // SAFETY: the context is the boxed callback, which `call_miss` reads shared from the
        // column's walks, from inside one of its own calls too, and `drop_miss` lets go of once,
        // after the last call.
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
/// samples back in the memory `hold_back` names.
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
                let state = State::write_in(
                    cell,
                    hold,
                    host_out(place),
                    options.recovery.is_some(),
                    0,
                    history
                        .as_ref()
                        .and_then(|h| h.sample_depth)
                        .unwrap_or(usize::MAX),
                    period.is_some() && options.periodic_jobs.linked() == PeriodicJobs::PerSource,
                    options.contract,
                );
                // What is live is held back for the startup get from here on.
                if history.is_some() {
                    state.owe_history(false);
                }
                // The node of each link that comes up is asked its history as it does.
                #[cfg(feature = "link-history-gate")]
                let detects = !options.link_history;
                #[cfg(not(feature = "link-history-gate"))]
                let detects = true;
                if detects
                    && options.get_locality.allows_remote()
                    && history.is_some_and(|h| h.detect_late_publishers)
                {
                    state.stop_at_first(engine.links_moved());
                }
                state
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
// Out of line: the key's room lies on this frame alone, so the declaration's stands under none of
// it and finds its own values at the same places whatever the room's size is.
#[inline(never)]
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
        .entity(engine, ke, EntityRole::Token, ListenerAsk::token(()))
        .map(Some)
}

/// What every get of this subscriber asks: it reads each reply's timestamp (it is the
/// runtime's own query, not an entity of the application), goes where the subscriber was told to,
/// is bounded by the timeout so a get nobody answers ends, asks every queryable and not the best
/// match, takes every sample of a range and not the latest of each key, and is asked at the
/// request default QoS, as upstream's subscriber asks with the session's get
/// (`zenoh-ext/src/advanced_subscriber.rs` @ `.get(Selector::from((query_expr, seq_num_range)))`),
/// so a link with no room holds the get and the Final that ends it rather than dropping them.
fn asked<'a, E: SubscriberHost>(
    shared: &Shared<E>,
    parameters: &'a GetParameters,
    timeout_ms: u32,
) -> QueryAsk<'a> {
    QueryAsk {
        expose_timestamp: ExposeTimestamp::Chosen(true),
        allowed_destination: shared.dest,
        parts: QueryParts {
            // `_anyke`: a cached sample comes back on its own key, which a get on the `@adv`
            // namespace does not intersect; the responder accepts it only with the flag, which
            // the get writes after the parameters unless they open with it.
            parameters: parameters.as_bytes(),
            anyke: !parameters.carries_anyke(),
            timeout_ms,
            target: Some(QueryTarget::All),
            consolidation: Some(ConsolidationMode::None),
            qos: wz_session_core::sample::QosLevel::REQUEST,
            ..QueryParts::PLAIN
        }
        .composed(),
        // The subscriber's part owns each of its gets, which its teardown ends by it.
        owner: Some(shared.gets_owner()),
        ..QueryAsk::PLAIN
    }
}

/// Issue one get of `query` on `keyexpr`, feeding each reply to the machine and running `finish`
/// when the get is over. MUST be called with the state lock released.
///
/// The get's callback is called with the subscriber's part, which the engine holds for the get
/// its column owns, and carries `finish` as its tag ([`Finish::tag`]); the query names the part
/// as the get's owner ([`asked`]): the engine keeps both in its row of the get and hands the tag back at the
/// get's end, within the call for a get it refused or that reached nobody, so the subscriber keeps
/// no record of the get and the teardown finds it by the subscriber
/// ([`wz_capi_port::SessionApi::cancel_gets_of`]).
fn issue_get<E: SubscriberHost>(
    shared: &Shared<E>,
    keyexpr: &str,
    query: QueryAsk<'_>,
    finish: Finish,
) -> Asked {
    let Some(engine) = E::upgrade(&shared.engine) else {
        return Asked::Done;
    };
    let part = shared.place();
    let to_one = query.target_peer.is_some();
    let remote = query.allowed_destination.allows_remote();
    let tag = tag_now(shared, finish);
    let call = match finish {
        Finish::Source(_) => on_own_reply::<E>,
        _ => on_reply::<E>,
    };
    // SAFETY: the context is the part, which the engine holds for the get, its column owning it,
    // until the get's end has run; a call reads the part through a shared borrow, which it admits
    // from any thread, and takes no lock the engine holds as it calls.
    let callback = unsafe { ReplyOf::<E>::of_owner(call, part, tag, end_get::<E>) };
    // The get asks a queryable of the program's own within the call, which reads what was lost before.
    // SAFETY: as `tag_now`'s: in the column's turn, no borrow of the state standing.
    unsafe { shared.count_losses() };
    let asked = engine.issue_get(
        &wz_capi_port::GetOrder::plain(
            keyexpr,
            &WireKey::literal(),
            wz_capi_port::GetOf::Query(query),
        ),
        None,
        callback,
    );
    match asked {
        Err(Refusal::TableFull) if engine.tells_get_room() => Asked::NoRow,
        Ok(0) | Err(Refusal::Unavailable) if engine.tells_get_room() && remote => Asked::Nobody,
        // An engine that asks no one node by its name.
        Err(_) if to_one => Asked::Nobody,
        _ => Asked::Done,
    }
}

/// The tag of a get of `finish` asked now.
fn tag_now<E: SubscriberHost>(shared: &Shared<E>, finish: Finish) -> u64 {
    // SAFETY: a get is asked and finished in the column's turn, no borrow of the state standing.
    finish.tag(unsafe { decide(shared, |state| state.need_of(finish.of())) })
}

/// What came of asking a get ([`ask`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// It is out, or over with nothing more to ask.
    Done,
    /// The engine had no row for it, and tells the machine once there is one ([`Entry::GetRoom`]).
    NoRow,
    /// It is over with no node asked, which the engine tells the machine of once one comes: none was
    /// linked, or no link took it, as the last one's does not once it ended, before the session reads
    /// that it did.
    Nobody,
}

/// A get's finish, walked through the machine unless the subscriber is closing: at once for a get
/// that was not asked, as the engine walks the end of one it asked.
// Out of line: a get no session sends and an owed history are ended by this one body.
#[inline(never)]
fn finish_get<E: SubscriberHost>(shared: &Shared<E>, finish: Finish) {
    let (tag, end) = (tag_now(shared, finish), GetOutcome::Answered);
    let left = LegsLeft::none();
    walk(shared.walker(), Entry::GetEnd { tag, end, left });
}

/// A key written where its holder keeps it (a subscriber's own, or one get's): as long as the
/// longest key a session stores, so a key past it is one no session would send.
type FixedKey = FixedText<{ caps::MAX_KEYEXPR_BYTES }>;

// A key is written in `key`, where its holder keeps it, and never returned: a key's room is not
// copied on the way (R4800).

/// The key `on` names of a subscriber of `base`, its zids in `contract`'s text: written in `key`,
/// but for a token's own, which is lent already. An error for one longer than a session stores.
fn get_key<'k>(
    key: &'k mut FixedKey,
    contract: AdvancedContract,
    base: &str,
    on: GetOn<'k>,
) -> Result<&'k str, wz_session_core::text_out::Overflow> {
    use crate::advanced_ke::{write_history_get_ke, write_node_get_ke, write_recovery_get_ke};
    // The one source whose cache is asked, by its zid and its entity id where it has one.
    let source = match on {
        GetOn::Token(keyexpr)
        | GetOn::Of {
            token: Some(keyexpr),
            ..
        } => return Ok(keyexpr),
        GetOn::Of {
            source,
            whole: true,
            ..
        } => {
            write_node_get_ke(key, contract, base, source.node());
            return key.finish();
        }
        GetOn::Of { source, .. } => Some((source.node(), source.eid())),
        GetOn::History | GetOn::Peer(_) => None,
    };
    match source {
        Some((zid, eid)) => write_recovery_get_ke(key, contract, base, zid, eid),
        None => write_history_get_ke(key, base),
    }
    key.finish()
}

/// Where a get of the subscriber is asked, as data: the key every get's one path writes or
/// lends ([`ask`]).
#[derive(Clone, Copy)]
enum GetOn<'a> {
    /// The startup get's `<base>/@adv/**`.
    History,
    /// The token's own key expression of a late publisher that no source names, the one its cache
    /// queryable is declared on.
    Token(&'a str),
    /// The startup get's key, asked of the node a link reaches alone.
    Peer(SessionZid),
    /// One source's cache, `<base>/@adv/*/<zid>/<eid>/**`, or its `token`'s own key expression for a
    /// late publisher whose samples have no number, or every cache of its node,
    /// `<base>/@adv/*/<zid>/**`, where a get of every publisher's history ran out of time (`whole`):
    /// asked of the node alone where a link reaches it (`to`), as no other node's cache holds any of it
    /// and one may be slow to say so, and of every link where it lies behind another. Over within
    /// `within` milliseconds.
    Of {
        source: &'a SourceKey,
        token: Option<&'a str>,
        whole: bool,
        to: Option<SessionZid>,
        within: u32,
    },
}

/// Whether `on` names a source of the subscriber's own session.
fn is_of_own<E: SubscriberHost>(shared: &Shared<E>, on: GetOn<'_>) -> bool {
    E::upgrade(&shared.engine).is_some_and(|engine| {
        let own = engine.session_zid();
        match on {
            GetOn::Of { source, .. } => {
                wz_session_core::peer_target::names_node(source.node(), own.as_slice())
            }
            // A token whose node its key does not say.
            GetOn::History | GetOn::Token(_) | GetOn::Peer(_) => false,
        }
    })
}

/// Ask one get of the subscriber: on the key `on` names, with `parameters`, running `finish` when
/// it is over, within `timeout_ms`. The one path every get of the subscriber takes, the selector and
/// the key as data. A key too long to write is a get no session sends, and it is over before it
/// starts. MUST be called with the state lock released.
// Out of line: the recovery, the history and the late publishers' gets call this one body.
#[inline(never)]
fn ask<E: SubscriberHost>(
    shared: &Shared<E>,
    on: GetOn<'_>,
    parameters: &GetParameters,
    finish: Finish,
    timeout_ms: u32,
) -> Asked {
    // Written where this call keeps it, for the two keys the subscriber derives.
    let mut key = FixedKey::new();
    let Ok(keyexpr) = get_key(&mut key, shared.contract, shared.base(), on) else {
        finish_get(shared, finish);
        return Asked::Done;
    };
    let mut query = asked(shared, parameters, timeout_ms);
    if is_of_own(shared, on) {
        // No other node holds more of it, and what one is slow to say would hold it back.
        if query.allowed_destination == Locality::Any {
            query.allowed_destination = Locality::SessionLocal;
        }
    } else if let (true, GetOn::Peer(peer) | GetOn::Of { to: Some(peer), .. }) =
        (query.allowed_destination.allows_remote(), on)
    {
        // Of that node alone, over the link that reaches it, or in the groups it is a member of, whose
        // others are not waited for: one that is neither is asked nothing, and the get ends at once. An
        // engine of no group refuses one that falls back to them.
        let linked = E::upgrade(&shared.engine)
            .is_some_and(|engine| engine.reaches_node(peer.as_slice(), false));
        query.allowed_destination = Locality::Remote;
        query.target_peer = Some(peer);
        query.node_fallback = if linked {
            NodeFallback::Nothing
        } else {
            NodeFallback::Groups
        };
    }
    issue_get(shared, keyexpr, query, finish)
}

/// Ask for a history on the key `on` names, under the bounds of the subscriber's history. It is
/// owed where the engine has no row for its get ([`Asked::NoRow`], [`State::owe_history`],
/// `counted` its own).
///
/// # Safety
/// As [`decide`]'s.
// Out of line: a late publisher's, a link's and an owed history are asked for by this one body.
#[inline(never)]
unsafe fn ask_history<E: SubscriberHost>(
    shared: &Shared<E>,
    on: GetOn<'_>,
    finish: Finish,
    counted: bool,
) -> Asked {
    #[cfg(feature = "link-history-gate")]
    let link = matches!(finish, Finish::Link(_));
    #[cfg(not(feature = "link-history-gate"))]
    let link = false;
    // One more get of a node's is asked of that, whatever others said.
    let from = if matches!(finish, Finish::Again(_)) {
        super::plans::AsksFrom::default()
    } else {
        // SAFETY: the caller's.
        unsafe { decide(shared, |state| state.asks_from(finish.of(), link)) }
    };
    let parameters = GetParameters::history_from(shared.contract, shared.late, &from);
    let mut timeout_ms = match on {
        GetOn::Of { within, .. } => within,
        _ => shared.timeout_ms,
    };
    let watched = match (finish, E::upgrade(&shared.engine)) {
        (_, Some(engine)) => {
            let now = engine.now_ms();
            let at = (now, engine.silence_ms());
            let by = now.saturating_add(u64::from(timeout_ms));
            // SAFETY: the caller's.
            let by = unsafe {
                let of = match finish {
                    Finish::Source(tag) => Some(tag),
                    _ => None,
                };
                // Read for a source alone.
                let nodes = of.map_or(0, |_| engine.nodes_came());
                decide(shared, |state| state.note_asking(of, by, nodes, at))
            };
            if by != now.saturating_add(u64::from(timeout_ms)) {
                // Never the zero that names the session's own time.
                timeout_ms = by.saturating_sub(now).max(1) as u32;
            }
            // SAFETY: the caller's.
            unsafe { watch(shared, &engine, now) }
        }
        (_, None) => false,
    };
    // A node that comes between the count noted for this get and the links it chooses is asked by it.
    let every = matches!(on, GetOn::History).then(|| {
        // SAFETY: the caller's.
        let noted = unsafe { decide(shared, |state| state.nodes_at_ask()) };
        shared.life().note_nodes_asked(noted);
        noted
    });
    // SAFETY: the caller's.
    let told = unsafe { decide(shared, |state| state.tells(finish.of())) };
    let asked = ask(shared, on, &parameters, finish, timeout_ms);
    if asked != Asked::Done {
        // SAFETY: the caller's.
        unsafe { decide(shared, |state| state.asked_nobody(finish.of(), told)) };
    } else if let Some(noted) = every {
        let nodes = shared.life().nodes_asked();
        // SAFETY: the caller's.
        unsafe { decide(shared, |state| state.every_node_asked(noted, nodes)) };
        #[cfg(feature = "link-history-gate")]
        if let Some(engine) = E::upgrade(&shared.engine) {
            // SAFETY: the caller's.
            unsafe { links::every_link_asked(&engine, shared, nodes) };
        }
    }
    if watched && asked == Asked::Done {
        // SAFETY: the caller's.
        unsafe { decide(shared, |state| state.asked(finish.of())) };
    }
    // The end of a get that is not out ran within the ask, and this walk holds the column's turn, so
    // nothing went on between that end and this.
    match (asked, finish) {
        // SAFETY: the caller's.
        (Asked::NoRow, _) => unsafe { decide(shared, |state| state.owe_history(counted)) },
        // SAFETY: the caller's.
        (Asked::Nobody, Finish::History) => unsafe { await_next_node(shared, true) },
        _ => {}
    }
    asked
}

/// Have the engine tell the column by the instant the first get that is out may fall silent at
/// ([`Entry::GetRoom`]), as no walk may come otherwise: whether its answers fall silent.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn watch<E: SubscriberHost>(shared: &Shared<E>, engine: &E, now: u64) -> bool {
    // SAFETY: the caller's.
    unsafe {
        if let Some(by_ms) = decide(shared, |state| state.told_by(now)) {
            engine.tells_by(by_ms);
        }
        decide(shared, |state| state.is_watching())
    }
}

/// Note the nodes the engine came to reach so far, before a get of every publisher's history is
/// asked: a node that comes while it is asked is one that comes after.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn note_nodes<E: SubscriberHost>(shared: &Shared<E>, engine: &E) {
    let nodes = engine.nodes_came();
    // SAFETY: the caller's.
    unsafe { decide(shared, |state| state.note_nodes(nodes)) };
}

/// A get of every publisher's history says nothing of a node it had no answer of: the history is owed
/// to the next node that comes, and what the others answered is handed on now. One that came while
/// the get was out may be the node that went, back again, so it is owed at once for it too. Where the
/// node went before it answered `every` node is asked then; where the get ran out of its time a node
/// that said nothing may be linked still, so the one that comes is asked alone
/// ([`State::await_later`]).
///
/// # Safety
/// As [`decide`]'s.
#[cold]
#[inline(never)]
unsafe fn await_next_node<E: SubscriberHost>(shared: &Shared<E>, every: bool) {
    // SAFETY: the caller's.
    if !unsafe { asks_nodes(shared) } {
        #[cfg(feature = "link-history-gate")]
        // SAFETY: the caller's.
        if every && unsafe { links::gates(shared) } {
            // SAFETY: the caller's.
            unsafe { links::await_link(shared) };
        }
        return;
    }
    if !every {
        // SAFETY: the caller's.
        return unsafe {
            decide(shared, State::await_later);
            ask_opening(shared);
        };
    }
    let Some(engine) = E::upgrade(&shared.engine) else {
        return;
    };
    // SAFETY: the caller's.
    while !engine.awaits_node_after(
        unsafe { decide(shared, |state| state.nodes_at_ask()) },
        None,
    ) {
        // SAFETY: the caller's.
        unsafe {
            decide(shared, |state| state.owe_history(false));
            note_nodes(shared, &engine);
        }
    }
    // SAFETY: the caller's.
    unsafe { wait_for_node(shared, &engine) };
}

/// Wait for the next node that comes to ask it the history, and be told by when what is held back
/// for it goes on ([`State::await_node`]).
///
/// # Safety
/// As [`decide`]'s.
unsafe fn wait_for_node<E: SubscriberHost>(shared: &Shared<E>, engine: &E) {
    // SAFETY: the caller's.
    unsafe {
        if let Some(by) = decide(shared, |state| state.await_node(engine.now_ms())) {
            // A node that came since is told of already.
            let _ =
                engine.awaits_node_after(decide(shared, |state| state.nodes_at_ask()), Some(by));
        }
    }
}

/// Ask for every publisher's history if it is owed and its get may go out, or, when `last`, end
/// it as one no publisher answered: no row came in the time its get would have had. Of the two
/// counts it is taken up with, the get's is given back by the get's end and the debt's here, after
/// it, so nothing is let go of before it is known whether the get was taken.
///
/// # Safety
/// As [`decide`]'s.
// Out of line: a get's end, a late publisher with no row and the word of room come here.
#[inline(never)]
unsafe fn pay_history<E: SubscriberHost>(shared: &Shared<E>, last: bool) {
    // SAFETY: the caller's.
    if !unsafe { decide(shared, State::takes_owed_history) } {
        return;
    }
    if let Some(engine) = E::upgrade(&shared.engine) {
        // SAFETY: the caller's.
        unsafe { note_nodes(shared, &engine) };
    }
    // Asked all the same, of this session's own caches where the engine asks them.
    // SAFETY: the caller's.
    if !last && unsafe { lacks_node(shared) } {
        if let Some(engine) = E::upgrade(&shared.engine) {
            // SAFETY: the caller's.
            unsafe { wait_for_node(shared, &engine) };
        }
    }
    // SAFETY: the caller's.
    if !last
        && unsafe { ask_history(shared, GetOn::History, Finish::History, true) } == Asked::NoRow
    {
        return;
    }
    for _ in 0..1 + u8::from(last) {
        finish_get(shared, Finish::History);
    }
    // SAFETY: the caller's.
    unsafe { ask_opening(shared) };
}

/// The get of `finish` ran out of its time. One that asked for a history ([`State::out_of_time`]) is
/// told, and what may still come is asked for once more, before what is held back goes on: of a node
/// that began to answer, and of one that came by a new link since or comes next
/// ([`await_next_node`]). One that said nothing is not asked again, nor any a second time: a live
/// sample waits two gets at the most, and the one where answers fall silent, as a node that began to
/// answer was asked again by then ([`ask_silent`]). It is counted one that came short where `counts` and
/// none is asked again: a node the get names is counted by itself ([`count_silent`]).
///
/// # Safety
/// As [`decide`]'s.
#[cold]
#[inline(never)]
unsafe fn ask_again<E: SubscriberHost>(shared: &Shared<E>, finish: Finish, counts: bool) {
    let recovery = match finish {
        Finish::Source(tag) => Some(tag),
        _ => None,
    };
    // SAFETY: the caller's.
    if !unsafe { decide(shared, |state| state.out_of_time(recovery, shared.base())) } {
        return;
    }
    // SAFETY: the caller's.
    if !unsafe { asks_begun(shared, finish) } && counts {
        // SAFETY: the caller's.
        unsafe { decide(shared, State::count_unheard) };
    }
}

/// Ask once more of the nodes that began to answer what `finish`'s get, out of its time, asked for
/// ([`ask_again`]): whether any was.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn asks_begun<E: SubscriberHost>(shared: &Shared<E>, finish: Finish) -> bool {
    let recovery = match finish {
        Finish::Source(tag) => Some(tag),
        _ => None,
    };
    let mut asked = false;
    // SAFETY: the caller's.
    let watched = unsafe { decide(shared, |state| state.is_watching()) };
    if let Some(tag) = recovery.filter(|_| !watched) {
        // SAFETY: the caller's.
        unsafe {
            if let Some(source) = decide(shared, |state| state.source_to_ask_again(tag)) {
                asked = true;
                if ask_begun(shared, &source, finish, shared.timeout_ms) != Asked::NoRow {
                    decide(shared, |state| state.source_asked(tag));
                }
            }
        }
    }
    let every = !matches!(finish, Finish::Source(_) | Finish::Again(_));
    let Some(engine) = E::upgrade(&shared.engine).filter(|_| every) else {
        return asked;
    };
    // SAFETY: the caller's.
    let mut alone = unsafe { decide(shared, |state| state.ends_alone()) };
    let own = engine.session_zid();
    let mut from = 0;
    // SAFETY: the caller's.
    while let Some((tag, source)) = (!watched)
        .then(|| unsafe {
            decide(shared, |state| {
                state.node_to_ask_again(&mut from, own.as_slice())
            })
        })
        .flatten()
    {
        asked = true;
        // SAFETY: the caller's.
        unsafe {
            if ask_begun(shared, &source, Finish::Again(tag), shared.timeout_ms) == Asked::NoRow {
                // The history owed is asked of every node, and all that is held back waits for it.
                alone = false;
                break;
            }
            decide(shared, |state| state.node_asked(Some(source.node())));
        }
    }
    // SAFETY: the caller's.
    unsafe {
        await_next_node(shared, false);
        decide(shared, |state| state.waited_whole_get(alone));
    }
    asked
}

/// Whether `finish`'s get asked for the history of one source ordered by time.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn is_of_time<E: SubscriberHost>(shared: &Shared<E>, finish: Finish) -> bool {
    // SAFETY: the caller's.
    matches!(finish, Finish::Source(tag)
        if unsafe { decide(shared, |state| state.is_timestamped(tag)) })
}

/// Ask for the history of `source` alone, by `finish`'s get, over within `within` milliseconds: of its
/// node where a link reaches it, and by its name on every link where it lies behind another
/// ([`GetOn::Of`]). The get is counted here, and the count of its asking is the caller's to give back.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn ask_begun<E: SubscriberHost>(
    shared: &Shared<E>,
    source: &SourceKey,
    finish: Finish,
    within: u32,
) -> Asked {
    // SAFETY: the caller's.
    unsafe { ask_node_of(shared, source, None, finish, within) }
}

/// [`ask_begun`], on the key `token` where it says one.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn ask_node_of<E: SubscriberHost>(
    shared: &Shared<E>,
    source: &SourceKey,
    token: Option<&str>,
    finish: Finish,
    within: u32,
) -> Asked {
    let mut to = SessionZid::new(source.node()).ok();
    loop {
        let on = GetOn::Of {
            source,
            token,
            whole: matches!(finish, Finish::Again(_)),
            to,
            within,
        };
        // SAFETY: the caller's.
        let asked = unsafe {
            decide(shared, |state| finish.count_again(state));
            ask_history(shared, on, finish, false)
        };
        if asked != Asked::Nobody || to.take().is_none() {
            return asked;
        }
    }
}

/// Ask its history of each node the links of the session's opening came to since the last one
/// asked, of it alone, and note whether more may come: a subscriber declared before its session's
/// first dials were answered then has the history of every node an open that waited for them would
/// have had it ask, detecting late publishers or not. A node that comes once the opening is over is
/// asked by its tokens alone, as upstream asks it, unless a history ran out of its time
/// ([`State::await_later`]). Called before the entry of a walk is read, as
/// [`ask_awaited`] is.
///
/// # Safety
/// As [`decide`]'s.
#[cold]
#[inline(never)]
unsafe fn ask_opening<E: SubscriberHost>(shared: &Shared<E>) {
    // SAFETY: the caller's.
    let engine = unsafe { asks_nodes(shared) }
        .then(|| E::upgrade(&shared.engine))
        .flatten();
    // SAFETY: the caller's.
    let mut of = if unsafe { decide(shared, |state| state.awaits_later()) } {
        Comers::Later
    } else {
        Comers::Opening
    };
    let mut came = false;
    let awaited = loop {
        // SAFETY: the caller's.
        let since = unsafe { decide(shared, |state| state.nodes_at_ask()) };
        let Some(next) = engine.as_ref().map(|engine| engine.node_after(since, of)) else {
            break false;
        };
        let NextNode::Came { count, node } = next else {
            if of == Comers::Later && came {
                of = Comers::Opening;
                // SAFETY: the caller's.
                unsafe { decide(shared, State::later_asked) };
                continue;
            }
            break next == NextNode::Awaited;
        };
        came = true;
        // SAFETY: the caller's.
        unsafe {
            decide(shared, |state| {
                state.note_nodes(count);
                state.open_global_history_slot();
            });
            let asked = ask_history(
                shared,
                node.map_or(GetOn::History, GetOn::Peer),
                Finish::History,
                false,
            );
            if of == Comers::Later && asked == Asked::Done {
                let node = node.as_ref().map(SessionZid::as_slice);
                decide(shared, |state| state.node_asked(node));
            }
        }
    };
    // SAFETY: the caller's.
    unsafe { decide(shared, |state| state.await_opening(awaited)) };
}

/// Whether the subscriber asks nodes for a history that may wait for one.
///
/// # Safety
/// In the column's turn, what is known of the links borrowed for no call of this.
unsafe fn asks_nodes<E: SubscriberHost>(shared: &Shared<E>) -> bool {
    // The node of each link that comes up is asked its history as it does.
    // SAFETY: the caller's.
    #[cfg(feature = "link-history-gate")]
    if unsafe { links::gates(shared) } {
        return false;
    }
    shared.dest.allows_remote()
}

/// Whether a get of every publisher's history has no node to ask, of one the subscriber asks nodes
/// for: its engine tells the column once there is one ([`Entry::GetRoom`]).
///
/// # Safety
/// As [`asks_nodes`]'s.
unsafe fn lacks_node<E: SubscriberHost>(shared: &Shared<E>) -> bool {
    // SAFETY: the caller's.
    let asks = unsafe { asks_nodes(shared) };
    asks && E::upgrade(&shared.engine).is_some_and(|engine| engine.awaits_node())
}

/// Ask for the history that waits for a node, if one came since it was asked. Called before the entry of a
/// walk is read, so the first live sample of a node is held back for the history asked of it,
/// whichever of the two the engine tells the column of first.
///
/// # Safety
/// As [`decide`]'s.
#[cold]
#[inline(never)]
unsafe fn ask_awaited<E: SubscriberHost>(shared: &Shared<E>) {
    // SAFETY: the caller's.
    #[cfg(feature = "link-history-gate")]
    if !unsafe { asks_nodes(shared) } {
        // The link it comes by has it asked ([`links`]).
        return;
    }
    // SAFETY: the caller's.
    let since = unsafe { decide(shared, |state| state.nodes_at_ask()) };
    if !E::upgrade(&shared.engine).is_some_and(|engine| engine.awaits_node_after(since, None)) {
        // SAFETY: the caller's.
        unsafe { decide(shared, State::node_came) };
        // SAFETY: the caller's.
        unsafe { pay_history(shared, false) };
    }
}

/// Whether the node of `source`, ordered by time and a token of which was told gone, holds another: it is
/// reached still, and what it declares anew is told ahead of what it puts. One with numbers is a source of
/// its own, whatever else its node declares.
#[cold]
#[inline(never)]
fn declares_still<E: SubscriberHost>(shared: &Shared<E>, source: &SourceKey) -> bool {
    if !matches!(source, SourceKey::Timestamped(_)) {
        return false;
    }
    let mut key = FixedKey::new();
    let every = GetOn::Of {
        source,
        token: None,
        whole: true,
        to: None,
        within: 0,
    };
    let every = get_key(&mut key, shared.contract, shared.base(), every);
    let engine = E::upgrade(&shared.engine);
    every.is_ok_and(|key| engine.is_some_and(|engine| engine.token_stands(key)))
}

/// A late publisher's liveliness token, walked: on a `Put`, open a slot for the detected publisher
/// and ask its history get; on a `Delete`, only mark it gone. The token's key is read once, by
/// the one reader of the `@adv` key ([`parse_heartbeat_source`]), and a key it refuses asks
/// nothing; the get goes to the source's cache for a numbered publisher and to the token's own key
/// otherwise, which the walk is lent for as long as it runs. A publisher no row is left for has its
/// history asked for with every other's ([`State::owe_history`]).
///
/// One that `stood` before the subscriber heard of it, told for the asking or as its node's link came
/// up, may be in the history asked of every publisher already ([`State::joins_every`]). Any other is
/// asked at once: its cache holds little, and a node that says nothing holds up every one's.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn walk_late_publisher<E: SubscriberHost>(
    shared: &Shared<E>,
    token: &LivelinessSample<'_>,
    now: u64,
    stood: bool,
    missed: bool,
) {
    let Some(source) = parse_heartbeat_source(shared.contract, token.keyexpr) else {
        return;
    };
    let key = SourceKey::of_publisher(&source);
    let declares_still = token.kind != LivelinessSampleKind::Put
        && (key.as_ref()).is_some_and(|key| declares_still(shared, key));
    // SAFETY: the caller's.
    let links = unsafe { decide(shared, |state| state.links_at_first()) };
    let nodes = E::upgrade(&shared.engine).and_then(|engine| {
        let told = |node: &[u8]| {
            node != engine.session_zid().as_slice() && engine.may_declare(node, links)
        };
        let stands = token.kind == LivelinessSampleKind::Put
            && (stood || key.as_ref().is_some_and(|key| told(key.node())));
        stands.then(|| engine.nodes_came())
    });
    // SAFETY: the caller's.
    let finish = unsafe {
        decide(shared, |state| {
            // Its going would not be told, so it is not marked alive, and one get of every
            // publisher's history covers however many are missed until it is asked.
            if missed {
                state.owe_history(false);
                return None;
            }
            if token.kind != LivelinessSampleKind::Put {
                // A departed publisher has nothing to recover, but its retention flag is how the
                // sweep learns it is not alive any more.
                mark_alive(state, &source, false);
                if let Some(key) = &key {
                    state.token_gone(key, !declares_still);
                }
                return None;
            }
            let finish = match &key {
                Some(key) if state.is_asked_by_sample(key) => None,
                Some(key) if nodes.is_some_and(|nodes| state.joins_every(key, nodes, now)) => None,
                Some(key) => {
                    let row = state.late_source(key, now);
                    if row.is_none() {
                        state.owe_history(false);
                    }
                    row.map(Finish::Source)
                }
                None => {
                    // Counted globally, since there is no source to count it against.
                    state.open_global_history_slot();
                    Some(Finish::History)
                }
            };
            mark_alive(state, &source, true);
            finish
        })
    };
    let Some(finish) = finish else {
        // SAFETY: the caller's.
        return unsafe { pay_history(shared, false) };
    };
    // Of its node alone: another's cache holds none of it, and may be slow to say so.
    // SAFETY: the caller's.
    unsafe {
        let (Some(source), Finish::Source(tag)) = (&key, finish) else {
            ask_history(shared, GetOn::Token(token.keyexpr), finish, false);
            return;
        };
        let own_key = matches!(source, SourceKey::Timestamped(_)).then_some(token.keyexpr);
        ask_node_of(shared, source, own_key, finish, shared.timeout_ms);
        // The count of its asking is given back.
        end_asking(shared, Finish::Source(tag), now);
    }
}

/// Ask for the history of the source `tag` names, if its token waits for every publisher's to bring
/// it ([`State::joins_every`]).
///
/// # Safety
/// As [`decide`]'s.
#[cold]
#[inline(never)]
unsafe fn ask_detected<E: SubscriberHost>(shared: &Shared<E>, tag: SourceTag, now: u64) {
    // SAFETY: the caller's.
    unsafe {
        let Some((source, within)) = decide(shared, |state| state.take_detected(tag, now)) else {
            return;
        };
        ask_begun(shared, &source, Finish::Source(tag), within);
        // The count of its asking is given back.
        end_asking(shared, Finish::Source(tag), now);
    }
}

/// Admit `sample`, a live one or a get's: what its step hands on is its caller's to hand. What
/// its source held back of a life of its publisher that is over goes on first
/// ([`Run::begins_again`]).
///
/// # Safety
/// As [`decide`]'s.
// Out of line: a live sample and a reply are admitted by this one body.
#[inline(never)]
unsafe fn step_of<E: SubscriberHost>(
    shared: &Shared<E>,
    sample: Delivery<'_>,
    came: Came,
    now: u64,
) -> Run {
    loop {
        // SAFETY: the caller's.
        let mut run = unsafe { decide(shared, |state| state.admit(sample, came, now)) };
        if !run.begins_again() {
            return run;
        }
        if let Some(mut drain) = run.first() {
            // SAFETY: the caller's.
            unsafe { hand_drain(shared, &mut drain) };
        }
    }
}

/// Admit `view`, the first live sample of a source nothing was asked of, or of one whose token was told
/// gone. Where its publisher may have declared its token and its cache earlier than the sample, word of
/// which is still on its way, its history is asked for here, as its token would have it asked
/// ([`walk_late_publisher`]), and the sample is held for it. A publisher of this session told both as it
/// declared them.
///
/// # Safety
/// As [`decide`]'s.
#[cold]
#[inline(never)]
unsafe fn admit_first<E: SubscriberHost>(
    shared: &Shared<E>,
    view: &SampleRef<'_>,
    now: u64,
) -> Run {
    // SAFETY: the caller's.
    if let Some(key) = unsafe { ahead_of_its_token(shared, view) } {
        // SAFETY: the caller's.
        if let Some(tag) = unsafe { decide(shared, |state| state.first_source(&key, now)) } {
            // SAFETY: the caller's.
            unsafe {
                ask_begun(shared, &key, Finish::Source(tag), shared.timeout_ms);
                // The count of its asking is given back.
                end_asking(shared, Finish::Source(tag), now);
            }
        }
    }
    // SAFETY: the caller's.
    unsafe { decide(shared, |state| state.admit_first(Delivery::of(view), now)) }
}

/// The source whose history `view`, a live sample that stopped, waits for: a publisher's whose token may
/// still be on its way. A numbered one's whose token was told gone is back. One ordered by time shares
/// its source with every publisher of its node, so there the node itself is to have more to tell, but
/// where it is reached through another, which says nothing of it. Where another session stamped the
/// sample, the node its link reaches is the one that keeps it, and the stamper where that is no publisher
/// that came back.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn ahead_of_its_token<E: SubscriberHost>(
    shared: &Shared<E>,
    view: &SampleRef<'_>,
) -> Option<SourceKey> {
    let engine = E::upgrade(&shared.engine)?;
    let sample = Delivery::of(view);
    let (source, _) = ordered_by(&sample)?;
    // SAFETY: the caller's.
    let (back, unasked, links) = unsafe {
        decide(shared, |state| {
            let back = state.is_back(&source);
            let unasked = state.is_first_of_its_link(&source, &sample);
            (back, unasked, state.links_at_first())
        })
    };
    // Of the node that sent the sample, where it says so: what lies behind another is told by that.
    // By the sample, as of its reading: what its node says since came behind it.
    let tells = || {
        let untold = view.stated_untold_link();
        unasked
            || match view.stated_sender() {
                None => engine.may_declare(source.node(), links),
                Some(_) => {
                    untold != 0
                        && (view.stated_until_it_ends()
                            || wz_capi_port::came_after(untold, links as u32))
                }
            }
    };
    let beside = node_beside(&source, &sample);
    if beside.is_some() && tells() {
        return beside;
    }
    let asks = !names_node(source.node(), engine.session_zid().as_slice())
        && match &source {
            SourceKey::Timestamped(_) if beside.is_some() => back,
            SourceKey::Timestamped(_) if view.stated_link_peer().is_some() => tells(),
            // A group's member is at the far end of no link, and never says that it told all.
            _ => back || tells(),
        };
    asks.then_some(source)
}

/// Mark the publisher `source` alive or gone, as its liveliness token says, for the sweep that
/// spares a live source. A build without the sweep (`advanced-retention`) reads no such word.
fn mark_alive(state: &mut State, source: &AdvPublisherSource, alive: bool) {
    #[cfg(feature = "advanced-retention")]
    match source {
        AdvPublisherSource::Sequenced { zid, eid } => {
            state.set_source_alive(zid, Some(*eid), alive);
        }
        AdvPublisherSource::Timestamped { zid } => state.set_source_alive(zid, None, alive),
        AdvPublisherSource::Unidentified => {}
    }
    #[cfg(not(feature = "advanced-retention"))]
    let _ = (state, source, alive);
}

/// Ask the recovery get `request` names of its publisher's node ([`GetOn::Of`]), over within
/// `timeout_ms` of `now`, with the state let go of. One the engine has no row for is owed until then ([`State::owe_recovery`]), which is the
/// answer, and one that finds no node to ask waits as long for one ([`State::owe_to_node`]). Any
/// other refused, or that reaches nobody, ends within its asking, which takes its mark back, gives up
/// the hole it was asked for and asks for the next one nobody was asked for.
///
/// # Safety
/// As [`decide`]'s.
// Out of line: a live sample's gap, a heartbeat's, each periodic get and an owed one ask through
// this one body.
#[inline(never)]
unsafe fn ask_recovery<E: SubscriberHost>(
    shared: &Shared<E>,
    mut request: RecoveryRequest,
    now: u64,
    mut timeout_ms: u32,
) -> bool {
    let tag = request.tag;
    let engine = E::upgrade(&shared.engine);
    loop {
        #[cfg_attr(not(feature = "advanced-history"), expect(unused_mut))]
        let mut parameters =
            GetParameters::recovery(shared.contract, request.from_sn, request.to_sn);
        // What is before a source's first sample is of its history, whose bound by an age says that what
        // is older is not asked for. Past a sample that went on, all that is missing is.
        #[cfg(feature = "advanced-history")]
        if request.from_sn.is_none() {
            parameters.within(shared.contract, shared.late.1);
        }
        let by = now.saturating_add(u64::from(timeout_ms));
        let (nodes, silence) =
            (engine.as_ref()).map_or((0, 0), |engine| (engine.nodes_came(), engine.silence_ms()));
        // SAFETY: the caller's.
        let by = unsafe {
            decide(shared, |state| {
                let by = state.first_by(tag, by);
                state.count_asking(tag);
                state.note_asking(Some(tag), by, nodes, (now, silence))
            })
        };
        if let Some(engine) = &engine {
            // SAFETY: the caller's.
            unsafe { watch(shared, engine, now) };
        }
        // No later than `now + timeout_ms`, and never the zero that names the session's own time.
        let left = by.saturating_sub(now).max(1) as u32;
        let source = SourceKey::Sequenced(request.source);
        let mut to = SessionZid::new(source.node()).ok();
        let asked = loop {
            let on = GetOn::Of {
                source: &source,
                token: None,
                whole: false,
                to,
                within: left,
            };
            let asked = ask(shared, on, &parameters, Finish::Source(tag), left);
            if asked != Asked::Nobody || to.take().is_none() {
                break asked;
            }
            // The one no link reached the node for is over, and its count given back.
            // SAFETY: the caller's.
            unsafe { decide(shared, |state| state.count_asking(tag)) };
        };
        let refused = asked == Asked::NoRow;
        // The refused get's end ran within the ask, and this walk holds the column's turn, so
        // nothing went on between that end and this.
        // SAFETY: the caller's.
        if refused && unsafe { decide(shared, |state| state.owe_recovery(tag, by)) } {
            return true;
        }
        // Its own cache may have answered with no node linked; none holds more of a source of this
        // session's own.
        // SAFETY: the caller's.
        let short = unsafe { decide(shared, |state| state.ended_short(tag)) };
        if let Some(engine) = engine.as_ref().filter(|engine| {
            short
                && shared.dest.allows_remote()
                && engine.session_zid() != request.source.zid()
                && (asked == Asked::Nobody || engine.awaits_node())
        }) {
            // SAFETY: the caller's.
            if unsafe { decide(shared, |state| state.owe_to_node(tag, now)) } {
                if engine.awaits_node_after(nodes, Some(by)) {
                    return refused;
                }
                // SAFETY: the caller's.
                if let Some(again) = unsafe { decide(shared, |state| state.take_owed(tag)) } {
                    request = again;
                    continue;
                }
            }
        }
        // The count of its asking is given back, and what the source holds back goes on where no
        // other get of it is out.
        // SAFETY: the caller's.
        let next = unsafe {
            let mut run = decide(shared, |state| state.recovery_ended(tag));
            hand_rest(shared, &mut run)
        };
        match next {
            Some(next) => (request, timeout_ms) = (next, shared.timeout_ms),
            None => return refused,
        }
    }
}

/// Whether the engine tells the column of a node it comes to reach.
fn tells_nodes<E: SubscriberHost>(shared: &Shared<E>) -> bool {
    E::upgrade(&shared.engine).is_some_and(|engine| engine.tells_get_room())
}

/// Ask again, over within `timeout_ms` of `now`, the get the source `tag` names was owed, a node having
/// come for it: for what follows its last sample, or, of a source nothing of which was handed on,
/// for its history under the subscriber's bounds. Whether the engine had no row for it.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn ask_node<E: SubscriberHost>(
    shared: &Shared<E>,
    tag: SourceTag,
    now: u64,
    timeout_ms: u32,
) -> bool {
    // SAFETY: the caller's.
    let Some(request) = (unsafe { decide(shared, |state| state.take_owed(tag)) }) else {
        return false;
    };
    if request.from_sn.is_some() {
        // SAFETY: the caller's.
        return unsafe { ask_recovery(shared, request, now, timeout_ms) };
    }
    let source = SourceKey::Sequenced(request.source);
    // SAFETY: the caller's.
    unsafe {
        let asked = ask_begun(shared, &source, Finish::Source(tag), shared.timeout_ms);
        let refused = asked == Asked::NoRow;
        if !refused {
            decide(shared, |state| state.source_asked(tag));
        }
        // The count of its asking is given back.
        end_asking(shared, Finish::Source(tag), now);
        refused
    }
}

/// Take up the gets the sources are owed: where `room` came ask each that found no row in the
/// engine's table of gets until one is refused again, ask each that waits for a node once one came,
/// give up those whose time is come, whose holes are told, and let go on what waited as long as it may.
/// Each is asked with the state let go of, so a sample that comes meanwhile is walked as any other.
///
/// # Safety
/// As [`decide`]'s.
// Out of line: every walk ends here.
#[inline(never)]
unsafe fn pay_recoveries<E: SubscriberHost>(shared: &Shared<E>, now: u64, mut room: RoomWord) {
    // SAFETY: the caller's.
    if !unsafe { decide(shared, |state| state.takes_owed_recoveries(now, room)) } {
        return;
    }
    let (mut from, told) = (0, room);
    // SAFETY: the caller's.
    while let Some(owed) = unsafe { decide(shared, |state| state.next_owed(&mut from, now, room)) }
    {
        match owed {
            // SAFETY: the caller's.
            Owed::Ask(request, left) => {
                if unsafe { ask_recovery(shared, request, now, left) } {
                    room = RoomWord::None;
                }
            }
            Owed::Node(tag, nodes, left) => {
                let by = now.saturating_add(u64::from(left));
                let waits = E::upgrade(&shared.engine)
                    .is_none_or(|engine| engine.awaits_node_after(nodes, Some(by)));
                // SAFETY: the caller's.
                if !waits && unsafe { ask_node(shared, tag, now, left) } {
                    room = RoomWord::None;
                }
            }
            Owed::Over(tag) | Owed::Unanswered(tag) => {
                let answered = matches!(owed, Owed::Over(_));
                // SAFETY: the caller's.
                let run = unsafe { decide(shared, |state| state.get_over(tag, answered)) };
                // SAFETY: the caller's.
                unsafe { hand_run(shared, run, None, now) };
            }
            // SAFETY: the caller's.
            Owed::Silent(tag, left) => unsafe { ask_silent(shared, tag, now, left) },
        }
    }
    // SAFETY: the caller's.
    match unsafe { decide(shared, |state| state.silent_every(now)) } {
        // SAFETY: the caller's.
        Some(EverySilent::Ask) => unsafe {
            ask_history(shared, GetOn::History, Finish::History, false);
            // The count of its asking is given back.
            end_asking(shared, Finish::History, now);
        },
        Some(EverySilent::Over) => {
            let engine = E::upgrade(&shared.engine);
            let mut owing = engine.as_ref().map(|engine| owing(shared, engine));
            let mut left = || owing.as_mut().and_then(|owing| owing());
            // SAFETY: the caller's.
            unsafe {
                get_ended(
                    shared,
                    Finish::History,
                    GetOutcome::TIMED_OUT,
                    LegsLeft::new(&mut left),
                    now,
                )
            };
        }
        None => {}
    }
    if let Some(engine) = E::upgrade(&shared.engine) {
        // SAFETY: the caller's.
        unsafe {
            if decide(shared, |state| state.cut_ends(now, told)) {
                count_gone(shared);
            }
            if let Some(by) = decide(shared, |state| state.wait_ends(now)) {
                // A node that came meanwhile is told of already.
                let _ = engine.awaits_node_after(engine.nodes_came(), Some(by));
            }
        }
    }
    from = 0;
    // SAFETY: the caller's.
    while let Some(run) = unsafe { decide(shared, |state| state.next_waited_out(&mut from, now)) } {
        // SAFETY: the caller's.
        unsafe { hand_run(shared, run, None, now) };
    }
    if let Some(engine) = E::upgrade(&shared.engine) {
        // SAFETY: the caller's.
        unsafe { watch(shared, &engine, now) };
    }
}

/// Ask once more for what the source `tag` names waits for, whose answer fell silent `left`
/// milliseconds before its time: what followed its last sample by its number, or its history where
/// nothing of it was handed on ([`State::asked_more`]). The gets before it stay out, so an answer that is late and
/// not lost is handed on in its place, and ends the wait.
///
/// # Safety
/// As [`decide`]'s.
#[cold]
#[inline(never)]
unsafe fn ask_silent<E: SubscriberHost>(shared: &Shared<E>, tag: SourceTag, now: u64, left: u32) {
    // SAFETY: the caller's.
    unsafe {
        match decide(shared, |state| state.asks_silent(tag, is_bounded(shared))) {
            Some(AskedMore::Hole(request)) => {
                ask_recovery(shared, request, now, left);
                return;
            }
            Some(AskedMore::History(source)) => {
                ask_begun(shared, &source, Finish::Source(tag), shared.timeout_ms);
            }
            Some(AskedMore::Nothing) => {}
            None => return,
        }
        // The count of its asking is given back.
        end_asking(shared, Finish::Source(tag), now);
    }
}

/// Whether the subscriber's history is bounded by a count or an age, so an answer of it leaves older
/// samples out.
fn is_bounded<E: SubscriberHost>(shared: &Shared<E>) -> bool {
    shared.late != (None, None)
}

/// The get of `finish`, one source's or one node's again, ended with a node its link took no request for
/// ([`GetOutcome::UNASKED`]): what it was asked for is asked once more, so nothing it held back goes
/// on before that is answered. Whether it was asked over by a get whose asking made this one's step.
///
/// # Safety
/// As [`decide`]'s.
#[cold]
#[inline(never)]
unsafe fn ask_unasked<E: SubscriberHost>(shared: &Shared<E>, finish: Finish, now: u64) -> bool {
    match finish {
        // SAFETY: the caller's.
        Finish::Again(tag) => return unsafe { ask_node_unasked(shared, tag, now) },
        // SAFETY: the caller's.
        Finish::Source(tag) => match unsafe { decide(shared, |state| state.asks_unasked(tag)) } {
            Some(AskedMore::Hole(request)) => {
                // SAFETY: the caller's.
                unsafe { ask_recovery(shared, request, now, shared.timeout_ms) };
                return true;
            }
            Some(AskedMore::History(source)) => {
                // SAFETY: the caller's.
                unsafe { ask_begun(shared, &source, finish, shared.timeout_ms) };
            }
            Some(AskedMore::Nothing) | None => {}
        },
        _ => {}
    }
    false
}

/// [`ask_unasked`], of the get that asked the node of the source `tag` names again: that node alone.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn ask_node_unasked<E: SubscriberHost>(
    shared: &Shared<E>,
    tag: SourceTag,
    now: u64,
) -> bool {
    // SAFETY: the caller's.
    unsafe {
        let Some(source) = decide(shared, |state| state.node_unasked(tag)) else {
            return false;
        };
        let finish = Finish::Again(tag);
        if ask_begun(shared, &source, finish, shared.timeout_ms) != Asked::NoRow {
            decide(shared, |state| state.node_asked(Some(source.node())));
        }
        // The count of the get that is over is given back, the new one's standing.
        end_asking(shared, Finish::History, now);
    }
    true
}

/// What the legs a get of nodes ended with leave to its end ([`read_left`]).
#[derive(Default)]
struct Left {
    /// The engine told one.
    told: bool,
    /// A node's link had no room for the get to its end.
    full: bool,
    /// A node whose link had no room for the get, and has some since, is asked by another or is to be.
    unasked: bool,
    /// A node is reached no more, so the next that comes is asked.
    gone: bool,
    /// One that names no node, or none that is waited for, was not heard to the end.
    unnamed: bool,
}

/// Read the legs `left` of the get of `finish`, one of nodes, each once: a node of every publisher's
/// history whose link had no room is asked by itself, with what its answer holds back waiting for it, and
/// one that said nothing to the end is counted ([`count_silent`]). One node's own get, its link's or its
/// second, is asked no more past its time.
///
/// # Safety
/// As [`decide`]'s.
#[cold]
#[inline(never)]
unsafe fn read_left<E: SubscriberHost>(
    shared: &Shared<E>,
    finish: Finish,
    timed_out: bool,
    mut left: LegsLeft<'_>,
) -> Left {
    let every = matches!(finish, Finish::History);
    let mut read = Left::default();
    while let Some(leg) = left.call() {
        read.told = true;
        read.full |= matches!(leg, LegLeft::Full(_));
        match leg {
            // Where no node is named one get asks them all.
            LegLeft::Unasked(None) if every && read.unasked => {}
            LegLeft::Unasked(node) if every => {
                read.unasked = true;
                // SAFETY: the caller's.
                unsafe {
                    decide(shared, State::open_global_history_slot);
                    let on = node.map_or(GetOn::History, GetOn::Peer);
                    read.gone |= ask_history(shared, on, finish, false) == Asked::Nobody;
                }
            }
            LegLeft::Unasked(_) if !timed_out => read.unasked = true,
            LegLeft::Unasked(Some(node))
            | LegLeft::Full(Some(node))
            | LegLeft::Silent(Some(node)) => {
                // SAFETY: the caller's.
                unsafe { count_silent(shared, finish, node) };
            }
            LegLeft::Gone if !timed_out => read.gone = true,
            // SAFETY: the caller's.
            LegLeft::Gone => unsafe { count_gone(shared) },
            _ => read.unnamed = true,
        }
    }
    read
}

/// The legs the gets of `shared` that are out wait for, one a call, as the end of each would say them
/// (`Entry::GetEnd`): the nodes `engine` reaches, and its own, that owe one its answer, or where none
/// does the one that is reached no more.
fn owing<'a, E: SubscriberHost>(
    shared: &'a Shared<E>,
    engine: &'a E,
) -> impl FnMut() -> Option<LegLeft> + 'a {
    let (mut peers, mut member) = (Some(0), None);
    let (mut own, mut over) = (Some(engine.session_zid()), false);
    move || loop {
        let peer = peers.and_then(|from| engine.next_peer(from));
        peers = peer.and_then(|(key, _)| key.checked_add(1));
        let node = peer.map(|(_, peer)| peer.zid).or_else(|| {
            member = Some(engine.next_group_member(member)?);
            member
        });
        let Some(node) = node.or_else(|| own.take()) else {
            return (!core::mem::replace(&mut over, true)).then_some(LegLeft::Gone);
        };
        if !engine.node_answered(shared.gets_owner(), node.as_slice(), None) {
            over = true;
            return Some(LegLeft::Silent(Some(node)));
        }
    }
}

/// The get of `finish` ran out of its time with nothing heard to the end of `node`: its history is
/// counted one that came short, unless the node is asked once more ([`asks_begun`]). What came of the
/// nodes behind a router, which no link of their own reaches, came of it.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn count_silent<E: SubscriberHost>(shared: &Shared<E>, finish: Finish, node: SessionZid) {
    /// The role of a router, in the wire form a peer's is told in.
    const ROUTER: u8 = 0;
    let Some(engine) = E::upgrade(&shared.engine) else {
        return;
    };
    // SAFETY: the caller's.
    let asks = !matches!(finish, Finish::Again(_))
        && !unsafe { decide(shared, |state| state.is_watching()) };
    let mut routes = false;
    each_peer(&*engine, |peer| {
        routes |= peer.whatami == ROUTER && peer.zid == node;
    });
    // SAFETY: the caller's.
    unsafe { count_of(shared, &engine, asks, Some((node, routes))) };
}

/// The history is counted one that came short of a node, by what came of it alone
/// ([`State::count_owed`]), and not where one that came is asked for again and that `waits`: of the node
/// `of` names, with every node behind it where it `routes`, which no link of its own reaches, or with
/// none named, of each that is reached no more, by a link or in a group.
///
/// # Safety
/// As [`decide`]'s.
#[cold]
#[inline(never)]
unsafe fn count_of<E: SubscriberHost>(
    shared: &Shared<E>,
    engine: &E,
    waits: bool,
    of: Option<(SessionZid, bool)>,
) {
    let own = engine.session_zid();
    let reached = |source: &SourceKey| {
        let mut reached = names_node(source.node(), own.as_slice());
        each_known_node(&**engine, |node| {
            let zid = match node {
                KnownNode::Peer(PeerIdentity { zid, .. }) => zid,
                KnownNode::GroupMember(zid) if of.is_none() => zid,
                KnownNode::GroupMember(_) => return,
            };
            reached |= names_node(source.node(), zid.as_slice());
        });
        reached
    };
    let (mut from, mut came) = (0, CameOf::Nothing);
    // SAFETY: the caller's.
    while let Some((tag, source, again)) =
        unsafe { decide(shared, |state| state.next_come(&mut from, own.as_slice())) }
    {
        let named = of.is_some_and(|(node, _)| names_node(source.node(), node.as_slice()));
        if named || of.is_none_or(|(_, routes)| routes) && !reached(&source) {
            if again && waits {
                return;
            }
            // SAFETY: the caller's.
            came = came.max(unsafe { decide(shared, |state| state.came_of(tag)) });
        }
    }
    // SAFETY: the caller's.
    unsafe { decide(shared, |state| state.count_owed(came)) };
}

/// The history of a node that went before it was heard to the end is counted one that came short: of a
/// node nothing came of, but where something came of one that is reached no more, which it may be and whose
/// numbers tell once it is back ([`count_of`]).
///
/// # Safety
/// As [`decide`]'s.
#[cold]
unsafe fn count_gone<E: SubscriberHost>(shared: &Shared<E>) {
    let Some(engine) = E::upgrade(&shared.engine) else {
        return;
    };
    // SAFETY: the caller's.
    unsafe { count_of(shared, &engine, false, None) };
}

/// The get of `finish` ended with its answer whole but for a message of it that may be lost
/// ([`GetOutcome::HOLED`]): the history it asked for is asked for once more, before what is held back
/// goes on ([`State::asks_holed`]), of every node where it was. One that asked a node again is its
/// second already, and is counted as one that came short. Whether the need stands with no get out,
/// asked for once more as it falls silent ([`Holed::Stands`]).
///
/// # Safety
/// As [`decide`]'s.
#[cold]
#[inline(never)]
unsafe fn ask_holed<E: SubscriberHost>(shared: &Shared<E>, finish: Finish, now: u64) -> bool {
    if let Finish::Again(tag) = finish {
        // SAFETY: the caller's.
        unsafe { decide(shared, |state| state.node_answered_holed(tag)) };
        return false;
    }
    #[cfg(feature = "link-history-gate")]
    if let Finish::Link(ticket) = finish {
        // SAFETY: the caller's.
        unsafe { links::ask_holed(shared, ticket) };
        return false;
    }
    // SAFETY: the caller's.
    match unsafe { decide(shared, |state| state.asks_holed(finish.of(), now)) } {
        Holed::Over => return false,
        Holed::Stands => return true,
        Holed::Ask => {}
    }
    let Some(tag) = finish.of() else {
        // SAFETY: the caller's.
        unsafe { ask_history(shared, GetOn::History, Finish::History, false) };
        return false;
    };
    // SAFETY: the caller's.
    match unsafe { decide(shared, |state| state.asked_more(tag, is_bounded(shared))) } {
        Some(AskedMore::History(source)) => {
            // SAFETY: the caller's.
            unsafe { ask_begun(shared, &source, finish, shared.timeout_ms) };
        }
        Some(AskedMore::Hole(request)) => {
            // SAFETY: the caller's.
            unsafe {
                decide(shared, |state| state.count_asking(tag));
                ask_recovery(shared, request, now, shared.timeout_ms);
            }
        }
        Some(AskedMore::Nothing) | None => {}
    }
    false
}

/// A get of `finish` ended as `end` says: its step, what it hands on, and what is asked next, for each
/// thing its answer came short of: one node cut tells nothing of another that is to be asked.
/// Whether it is owed to the next node, below where one came. `legs` are those it ended with.
///
/// # Safety
/// As [`decide`]'s.
// Out of line: a get's end and the silence of every publisher's history come here.
#[inline(never)]
unsafe fn get_ended<E: SubscriberHost>(
    shared: &Shared<E>,
    finish: Finish,
    end: GetOutcome,
    legs: LegsLeft<'_>,
    now: u64,
) -> bool {
    let of_every = !matches!(finish, Finish::Source(_));
    // What is left of a link's own is asked for already.
    let left = !finish.is_of_link();
    let short = end.short();
    let (mut cut, unasked) = (short.has(ShortOf::CUT), short.has(ShortOf::UNASKED));
    // One of a history whose answer came on is asked for what it left, which is for its legs to say once
    // that one is over.
    // SAFETY: the caller's.
    let goes_on = short.has(ShortOf::TIMED_OUT)
        && !matches!(finish, Finish::Again(_))
        && unsafe {
            decide(shared, |state| {
                state.goes_on_past_its_time(finish.of(), now)
            })
        };
    let timed_out = short.has(ShortOf::TIMED_OUT) && !goes_on;
    let read = if of_every && !goes_on {
        // SAFETY: the caller's.
        unsafe { read_left(shared, finish, timed_out, legs) }
    } else {
        Left {
            unasked,
            ..Left::default()
        }
    };
    // A link that refused the request for more than its room has the get end as one that was cut, but one
    // out of its time, which waited long enough for a node to come.
    let refused = unasked && !read.unasked && !read.full;
    cut |= read.gone || refused && !timed_out;
    // SAFETY: the caller's.
    if read.unasked && !timed_out && unsafe { ask_unasked(shared, finish, now) } {
        return false;
    }
    // What a get out of its time left is asked for by its second, and what a link's own did with the
    // rest of it. Before a node is waited for: the counts of the gets given up for the one asked now
    // hold none of that wait's yet.
    let holed = goes_on || short.has(ShortOf::HOLED) && !timed_out && (left || !cut && !unasked);
    // SAFETY: the caller's.
    if holed && unsafe { ask_holed(shared, finish, now) } && !cut {
        return false;
    }
    // SAFETY: the caller's.
    if cut && (of_every || unsafe { is_of_time(shared, finish) }) {
        // SAFETY: the caller's.
        unsafe {
            if left {
                await_next_node(shared, true);
            }
            if let Some(by) = decide(shared, |state| state.history_cut(now)) {
                if let Some(engine) = E::upgrade(&shared.engine) {
                    // A node that came meanwhile is told of already.
                    let _ = engine.awaits_node_after(engine.nodes_came(), Some(by));
                }
            }
        }
    }
    if timed_out {
        let counts = !read.told || read.unnamed;
        // SAFETY: the caller's.
        unsafe {
            if refused && of_every {
                decide(shared, State::count_unheard);
            }
            ask_again(shared, finish, counts);
        }
    }
    // One whose node went before it answered is asked of the next, below where one came.
    let owed = match finish {
        Finish::Source(tag) if cut => {
            let tells = tells_nodes(shared);
            // SAFETY: the caller's.
            unsafe { decide(shared, |state| state.own_cut(tag, tells, now)) }
        }
        _ => false,
    };
    if !owed {
        // SAFETY: the caller's.
        unsafe { end_asking(shared, finish, now) };
    }
    if of_every {
        let mut from = 0;
        // SAFETY: the caller's.
        while let Some(tag) = unsafe { decide(shared, |state| state.next_detected(&mut from)) } {
            // SAFETY: the caller's.
            unsafe { ask_detected(shared, tag, now) };
        }
        from = 0;
        // SAFETY: the caller's.
        while let Some(request) = unsafe { decide(shared, |state| state.next_hole(&mut from)) } {
            // SAFETY: the caller's.
            unsafe { ask_recovery(shared, request, now, shared.timeout_ms) };
        }
    }
    owed
}

/// The heartbeat `view` carries, walked: a publisher's last sequence number, which asks for what
/// the subscriber has not seen of it.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn walk_heartbeat<E: SubscriberHost>(shared: &Shared<E>, view: &SampleRef<'_>, now: u64) {
    if view.kind != SampleKind::Put {
        return;
    }
    // Sequenced only: a heartbeat's payload IS a sequence number.
    let Some(AdvPublisherSource::Sequenced { zid, eid }) =
        parse_heartbeat_source(shared.contract, view.keyexpr)
    else {
        return;
    };
    let Some(last_sn) = heartbeat_number(view.payload) else {
        return;
    };
    let Some(source) = zid.entity(eid) else {
        return;
    };
    // SAFETY: the caller's.
    if let Some(request) = unsafe { decide(shared, |state| state.beacon_of(source, last_sn, now)) }
    {
        // SAFETY: the caller's.
        unsafe { ask_recovery(shared, request, now, shared.timeout_ms) };
    }
}

/// The column's walk: `entry` through the machine at the engine's time `now`. The machine decides
/// each thing with its state borrowed for that alone ([`decide`]), and what it lets go on is
/// handed, and the gets it asks are asked, with the state let go of, so a walk made from inside
/// one of those calls, on its thread, walks the state at once, as zenoh-pico's does
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `static inline void __unsafe_ze_advanced_subscriber_deliver_and_flush(`). What it lost that no
/// listener is told of is counted by its end, and before each of those calls.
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
        Entry::Turn(mut turn) => {
            turn.call(at);
            // SAFETY: the caller's; the turn's borrows ended with its call.
            return unsafe { held::<E>(at).count_losses() };
        }
        entry => entry,
    };
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(at) };
    #[cfg(not(feature = "link-history-gate"))]
    let live = Came::Live;
    // A sample over a new link has its node's history asked before it is walked.
    // SAFETY: the caller's: in the column's turn.
    #[cfg(feature = "link-history-gate")]
    let (live, entry) = {
        let mut entry = entry;
        (unsafe { links::reads(shared, &mut entry) }, entry)
    };
    // SAFETY: as above.
    if unsafe { decide(shared, |state| state.awaits_node()) } {
        // SAFETY: as above.
        unsafe { ask_awaited(shared) };
    }
    // SAFETY: as above.
    if unsafe { decide(shared, |state| state.awaits_opening()) } {
        // SAFETY: as above.
        unsafe { ask_opening(shared) };
    }
    let mut room = match entry {
        Entry::GetRoom { last: false } => RoomWord::Came,
        Entry::GetRoom { last: true } => RoomWord::Over,
        _ => RoomWord::None,
    };
    // The node a reply is of is still to say that it was its last.
    let replies = matches!(entry, Entry::Reply { .. });
    // SAFETY (each arm): the caller's: in the column's turn, no borrow of the state standing, as
    // none stands across a call the machine's host makes.
    match entry {
        Entry::Sample(view) => {
            // SAFETY: as above.
            let mut run = unsafe { step_of(shared, Delivery::of(view), live, now) };
            if run.stopped_at_first() {
                // SAFETY: as above.
                run = unsafe { admit_first(shared, view, now) };
            }
            // SAFETY: as above.
            unsafe { hand_run(shared, run, Some(Delivery::of(view)), now) };
        }
        // SAFETY: as above.
        Entry::Side(Side::Heartbeat, view) => unsafe { walk_heartbeat(shared, view, now) },
        Entry::Side(Side::LatePublishers, _) => {}
        // SAFETY: as above.
        Entry::Token(token, stood) => unsafe {
            walk_late_publisher(shared, token, now, stood, false);
        },
        // SAFETY: as above.
        Entry::TokenMissed(token) => unsafe {
            walk_late_publisher(shared, token, now, true, true);
        },
        Entry::Reply { tag, reply } => {
            // Of an error its answerer has more to give than it did.
            let error = reply.kind == wz_session_core::reply_sink::ReplyKind::Err;
            let (own, lost) = (tag == OWN_ANSWER, reply.after_loss);
            // SAFETY: as above.
            unsafe { decide(shared, |state| state.note_answer(own, lost, error)) };
            // `_anyke` opts out of the responder's reply-keyexpr guard, and this is the local half
            // upstream pairs it with.
            if wz_session_core::keyexpr_match::keyexpr_intersects(shared.base(), reply.keyexpr) {
                // SAFETY: as above.
                unsafe { walk_reply(shared, reply, now) };
            }
        }
        Entry::GetEnd { tag, end, left } => {
            let (finish, need) = (Finish::of_tag(tag), Finish::need_of_tag(tag));
            // SAFETY: as above.
            let taken =
                unsafe { decide(shared, |state| state.takes_end(finish.of(), need, end, now)) };
            if let Some(end) = taken {
                // SAFETY: as above.
                if unsafe { get_ended(shared, finish, end, left, now) } {
                    room = RoomWord::Came;
                }
            }
            // One owed while this get of every history was out is asked at this end.
            // SAFETY: as above.
            unsafe { pay_history(shared, false) };
        }
        // SAFETY: as above.
        Entry::GetRoom { last } => unsafe { pay_history(shared, last) },
        Entry::Tick(job @ (Job::Periodic | Job::Source(_))) => {
            let mut from = 0;
            // Each get is asked with the state let go of, and the next read after it.
            // SAFETY: as above.
            while let Some(request) =
                unsafe { decide(shared, |state| state.periodic_next(job, &mut from)) }
            {
                // SAFETY: as above.
                unsafe { ask_recovery(shared, request, now, shared.timeout_ms) };
            }
        }
        #[cfg(feature = "advanced-retention")]
        Entry::Tick(Job::Retention) => {
            // SAFETY: as above.
            unsafe {
                decide(shared, |state| {
                    state.reclaim_expired_sources(now, shared.retention);
                })
            };
        }
        #[cfg(not(feature = "advanced-retention"))]
        Entry::Tick(Job::Retention) => {}
        // Taken up above, before the links.
        Entry::Turn(_) => {}
    }
    // SAFETY: as above.
    unsafe {
        if !replies {
            hear_nodes(shared, now);
        }
        pay_recoveries(shared, now, room);
        ask_rests(shared, now);
        shared.count_losses();
    }
}

/// Hand on what each source holds back whose node gave all of its answer to every history it was asked,
/// while another node is still to give its own ([`State::next_unheard`]): what a node that says nothing
/// holds back is its own publishers' alone.
///
/// # Safety
/// As [`decide`]'s.
// Out of line: every walk but a reply's ends here, and hardly any finds a history out.
#[inline(never)]
unsafe fn hear_nodes<E: SubscriberHost>(shared: &Shared<E>, now: u64) {
    let mut from = 0;
    // SAFETY: the caller's.
    while let Some((tag, source, nodes)) =
        unsafe { decide(shared, |state| state.next_unheard(&mut from)) }
    {
        let Some(engine) = E::upgrade(&shared.engine) else {
            return;
        };
        if engine.node_answered(shared.gets_owner(), source.node(), Some(nodes)) {
            // SAFETY: the caller's.
            unsafe {
                let run = decide(shared, |state| state.node_answered(tag));
                hand_run(shared, run, None, now);
                // What it did not bring of one whose token stood is asked for by itself.
                ask_detected(shared, tag, now);
            }
        }
    }
}

/// Ask once more for the history of each source ordered by time that let go of samples for the room
/// while it waited, now that it handed on all that came before them ([`State::next_rest`]): again and
/// again, as each get brings what the hold-back has room for, until an answer brings none of them
/// back, which are lost. What is live meanwhile waits for it as for the first.
///
/// # Safety
/// As [`decide`]'s.
// Out of line: every walk ends here, and hardly any finds one.
#[inline(never)]
unsafe fn ask_rests<E: SubscriberHost>(shared: &Shared<E>, now: u64) {
    // SAFETY: the caller's.
    while let Some((tag, source)) = unsafe { decide(shared, |state| state.next_rest(true)) } {
        // SAFETY: the caller's.
        unsafe {
            if let Some(source) = source {
                ask_begun(shared, &source, Finish::Source(tag), shared.timeout_ms);
            }
            // The count of its asking is given back.
            end_asking(shared, Finish::Source(tag), now);
        }
    }
}

/// A reply of a get, walked: a recovered sample, read where its answerer lent it
/// ([`super::plans::recovered_record`]). Recovered, not live: the get that produced it is the one in flight, so a gap here
/// asks no other. An error reply recovers nothing.
///
/// # Safety
/// As [`decide`]'s.
// Out of line: the one frame that reads a reply's record.
#[inline(never)]
unsafe fn walk_reply<E: SubscriberHost>(shared: &Shared<E>, reply: &ReplyRef<'_>, now: u64) {
    let Some(sample) = super::plans::recovered_record(reply) else {
        return;
    };
    #[cfg(feature = "advanced-history")]
    let by = reply.responder.map_or(0, super::held::answerer_of_notes);
    #[cfg(not(feature = "advanced-history"))]
    let by = 0;
    // SAFETY: the caller's.
    let run = unsafe { step_of(shared, Delivery::of(&sample), Came::Answer(by), now) };
    #[cfg(feature = "advanced-history")]
    if let Some(tag) = run.begins() {
        // SAFETY: the caller's.
        unsafe { read_caches(shared, tag) };
    }
    // SAFETY: the caller's.
    unsafe { hand_run(shared, run, Some(Delivery::of(&sample)), now) };
}

/// Read whether the node of the source `tag` names has one cache alone to answer the history with, as
/// the first sample of its answer came ([`State::note_alone`]).
///
/// # Safety
/// As [`decide`]'s.
#[cfg(feature = "advanced-history")]
#[cold]
#[inline(never)]
unsafe fn read_caches<E: SubscriberHost>(shared: &Shared<E>, tag: SourceTag) {
    let mut key = FixedKey::new();
    // SAFETY: the caller's.
    let source = unsafe { decide(shared, |state| state.source_at(tag)) };
    let alone = source.is_some_and(|source| {
        let every = get_key(&mut key, shared.contract, shared.base(), GetOn::History);
        let engine = E::upgrade(&shared.engine);
        every.is_ok_and(|key| engine.is_some_and(|engine| engine.one_answers(source.node(), key)))
    });
    // SAFETY: the caller's.
    unsafe { decide(shared, |state| state.note_alone(tag, alone)) };
}

/// `step` with the machine of `shared` borrowed for it alone: no call the program runs is made inside
/// it. The samples it lost that no listener is told of are counted before the next call of the program
/// and at the walk's end ([`Shared::count_losses`]).
///
/// # Safety
/// In the column's turn, no borrow of the state standing: a walk made from inside a call its host
/// made finds none, as each ends before a call.
unsafe fn decide<E: SubscriberHost, R>(
    shared: &Shared<E>,
    step: impl FnOnce(&mut State) -> R,
) -> R {
    // SAFETY: the caller's: this is the state's one borrow, for the step alone.
    step(unsafe { &mut *shared.state.get() })
}

/// Give back the count one get of `finish` was asked with, over or never out, and hand on what the
/// source, or each source, holds back for no other ([`Finish::run`]).
///
/// # Safety
/// As [`decide`]'s.
// Out of line: a get's end and each asker of a history end by this one body, which alone holds the run.
#[inline(never)]
unsafe fn end_asking<E: SubscriberHost>(shared: &Shared<E>, finish: Finish, now: u64) {
    // SAFETY: the caller's.
    unsafe {
        let run = decide(shared, |state| finish.run(state));
        hand_run(shared, run, None, now);
    }
}

/// Hand on what a step decided ([`Run`]), in order: the records it holds back that go first,
/// `lent`, the sample the step was handed, when it goes, or word of it when it is lost, the records
/// that follow, and then the recovery its source asks for, the state let go of before each call.
///
/// # Safety
/// As [`decide`]'s.
// Out of line: a live sample's step, a reply's and a get's end hand on through this one body.
#[inline(never)]
unsafe fn hand_run<E: SubscriberHost>(
    shared: &Shared<E>,
    mut run: Run,
    lent: Option<Delivery<'_>>,
    now: u64,
) {
    if let Some(mut drain) = run.first() {
        // SAFETY: the caller's.
        unsafe { hand_drain(shared, &mut drain) };
    }
    if let Some(sample) = lent {
        // SAFETY: the caller's.
        let (miss, goes) = unsafe { decide(shared, |state| state.lent_goes(&run)) };
        if let Some(miss) = miss {
            // SAFETY: the caller's.
            unsafe { tell_miss(shared, miss) };
        }
        if goes {
            // SAFETY: the caller's.
            unsafe { shared.hand_sample(sample) };
        }
    }
    // SAFETY: the caller's.
    if let Some(request) = unsafe { hand_rest(shared, &mut run) } {
        // SAFETY: the caller's.
        unsafe { ask_recovery(shared, request, now, shared.timeout_ms) };
    }
}

/// Hand on the records `run` lets go last, and answer the recovery its source is owed then.
///
/// # Safety
/// As [`decide`]'s.
// Out of line: a step's hand-on and a recovery that ended as it was asked end by this one body.
#[inline(never)]
unsafe fn hand_rest<E: SubscriberHost>(
    shared: &Shared<E>,
    run: &mut Run,
) -> Option<RecoveryRequest> {
    if let Some(mut drain) = run.then() {
        // SAFETY: the caller's.
        unsafe { hand_drain(shared, &mut drain) };
    }
    let tag = run.ask_after()?;
    // SAFETY: the caller's.
    unsafe { decide(shared, |state| state.recovery_after(tag)) }
}

/// Hand on each record `drain` takes out of its source's chain, the hole before it told first:
/// read where it lies by its token, which keeps its block apart from every chain while the
/// program's callback runs, and let go of after.
///
/// # Safety
/// As [`decide`]'s.
// Out of line: every drain of a step hands its records on through this one body.
#[inline(never)]
unsafe fn hand_drain<E: SubscriberHost>(shared: &Shared<E>, drain: &mut Drain) {
    // SAFETY: the caller's.
    while let Some(out) = unsafe { decide(shared, |state| state.next_out(drain)) } {
        if let Some(miss) = out.miss {
            // SAFETY: the caller's.
            unsafe { tell_miss(shared, miss) };
        }
        let Some(mut held) = shared.held() else {
            return;
        };
        // SAFETY: the caller's.
        unsafe { shared.hand_sample(Delivery::of(&held.read(&out.kept))) };
        held.let_go(out.kept);
    }
}

/// The job outlet of the machine of the part `at`: its sources' periodic jobs.
fn host_out<E: SubscriberHost>(at: NonNull<Shared<E>>) -> HostOut {
    // SAFETY: the out reads the part, which the engine holds while it walks the column, through a
    // shared borrow, from a step of a walk.
    unsafe {
        HostOut::new(
            at.as_ptr().cast_const().cast::<()>(),
            out_job::<E>,
            place_jobs::<E>,
        )
    }
}

/// The machine took `block` of its rows, whose jobs lie at `jobs`, each running none.
///
/// # Safety
/// `at` is the part of a walk under way ([`host_out`]), and the jobs, [`rows_of`] of the block,
/// stand while it does.
// Out of line: only the first source of a block comes here.
#[cold]
unsafe fn place_jobs<E: SubscriberHost>(at: *const (), block: usize, jobs: NonNull<SourceJob>) {
    // SAFETY: the caller's.
    let shared = unsafe { held::<E>(at.cast_mut().cast::<c_void>()) };
    if let Some(place) = shared.more_jobs.0.get(block) {
        place.store(jobs.as_ptr(), Ordering::SeqCst);
    }
}

/// Tell the listeners of `miss`, a hole found now, which says what a history that came short left out
/// ([`State::numbers_tell`]). While none stands it is kept for the next one declared, and counted
/// lost.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn tell_miss<E: SubscriberHost>(shared: &Shared<E>, miss: Miss) {
    // SAFETY: the caller's.
    unsafe {
        let told = tell_listeners(shared, miss);
        decide(shared, |state| {
            if !told {
                state.keep_untold(miss);
            }
            state.numbers_tell(&SourceKey::Sequenced(miss.source()));
        });
    }
}

/// Tell `miss` to the listeners of the subscription's row, the program's and its host's alike, in
/// its host's scope: whether one stands.
///
/// # Safety
/// As [`decide`]'s.
unsafe fn tell_listeners<E: SubscriberHost>(shared: &Shared<E>, miss: Miss) -> bool {
    let event = MissEvent::of(miss);
    let event = core::ptr::from_ref(&event).cast::<c_void>();
    let mut told = false;
    // A listener reads what was lost before the hole it is told of.
    // SAFETY: the caller's.
    unsafe { shared.count_losses() };
    let mut tell = || {
        // SAFETY: the caller's; each listener reads the `MissEvent` it is handed for its call alone.
        told = unsafe { shared.listeners.tell(event) };
    };
    match shared.scope {
        Some(scope) => scope(wz_session_core::thin_call::Step::new(&mut tell)),
        None => tell(),
    }
    told
}

/// Start or stop the periodic job of a source of the machine: whether a start started it.
///
/// # Safety
/// `at` is the part of a walk under way ([`host_out`]).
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
        .map_err(HostError::of("this build runs no periodic jobs"))
}

/// The retention sweep's run, walked through the machine: the sources nobody heard from for the
/// retention period are let go of. The job goes on until it is stopped.
///
/// # Safety
/// `owner` is the subscriber's part, which the engine holds for the job ([`start_job`]).
#[cfg(feature = "advanced-retention")]
unsafe fn sweep_job<E: SubscriberHost>(owner: *mut c_void) -> bool {
    // SAFETY: the caller's.
    walk(
        unsafe { held::<E>(owner) }.walker(),
        Entry::Tick(Job::Retention),
    );
    true
}

/// The periodic re-ask's run, walked through the machine: each source's `_sn=last+1..` get. The
/// job goes on until it is stopped.
///
/// # Safety
/// As [`sweep_job`]'s.
unsafe fn periodic_job<E: SubscriberHost>(owner: *mut c_void) -> bool {
    // SAFETY: the caller's.
    walk(
        unsafe { held::<E>(owner) }.walker(),
        Entry::Tick(Job::Periodic),
    );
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
    let Some(job) = shared.job_of(SourceTag::of_word(word).slot()) else {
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
    let Some(job) = shared.job_of(SourceTag::of_word(word).slot()) else {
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
    // A block a walk takes after this starts no job that stands: its start reads that it is closing.
    for slot in 0..caps::MAX_ADVANCED_SOURCES {
        let Some(job) = shared.job_of(slot) else {
            return;
        };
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
    walk(
        unsafe { held::<E>(owner) }.walker(),
        Entry::Tick(Job::Source(word)),
    );
    true
}

// The history of the node each new link reaches.
#[cfg(feature = "link-history-gate")]
mod links;

// The scripted engine is the publisher's host's test engine too.
#[cfg(test)]
pub(crate) mod tests;
