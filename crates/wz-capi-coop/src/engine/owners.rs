// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The threads that own faces (`read-team`): one pool of them for the process
//! ([`PROCESS`]), whatever the sessions, each owner waiting in a readiness set of its own,
//! registered once (`LinkWaits::ready_set`: `epoll` on Linux, the events of its sockets on
//! Windows), on the faces it was given, all of one session. It steps each face its wait found ready
//! under that session alone, as upstream runs the receive task of every link on the one receive
//! runtime of the process
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @
//! `.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`), so a message costs one wait and one
//! read, and the threads are each session's seat and the pool's owners, never sessions times CPUs
//! (docs/design/coop-fanin-message-cost.md, 4.4). Each session's seat waits on what no owner owns: the
//! ports, the links that read a port's own socket (`udp/`, `quic/`), the faces whose links are not
//! up yet or whose owner gave them back, the groups and the session's own entry and timers.
//!
//! An owner serves one session at a time (`Place::serves`), so no value of a session is behind a
//! callback of another: a thread in one's callback holds no face of the other's. A session no owner is
//! free for is read by its own seat alone, as one that has one reader is and as zenoh-pico's read task
//! reads; one that has an owner beside another gives it up to a session that has none
//! ([`OwnerPool::give`]), between two turns.
//!
//! The pool is as wide as the program named ([`OwnerPool::name`]), else as the process's runtime
//! variable names the workers of upstream's receive runtime, read at the first open
//! ([`OwnerPool::configure`]), else two, whatever the host's CPUs; never past [`MOST_OWNERS`],
//! a width past it refused where it is named. The first start of a read that gives its faces to
//! the pool lays it, as many places as the width then, and kept for the process
//! ([`OwnerPool::lay`]); a width named past those places after it is refused as well, so the
//! process's static holds the settings and a word. The owners are made by the start of a session's read
//! task that gives its faces to the pool ([`OwnerPool::open_owners`]), as many as the width and
//! none past it, and a thread the host does not give refuses that start, as zenoh-pico's start of
//! its read task is refused; no owner is made after it. An owner holding no face looks at the
//! others' turns now and then ([`IDLE_LOOK_MS`]), and the owners end once the last session that
//! started its read in the pool closed
//! ([`OwnerPool::close_owners`]).
//!
//! One record says who owns what: each session's ([`Owners`]), the owner of each of its rows and
//! the run of read tasks it was given in, which a give, a let-go and a stop write, read
//! with no lock by the owner under the row's read slot, so a row given back while its owner was in
//! a turn is not stepped by it again. A row goes from an owner to the seat and from the seat to an
//! owner, never from one owner to another. Under the pool's lock each
//! session's seat in it (`PoolSeat`, in the session's record) places the runs whose rows its
//! owners may hold, and the pool's list runs through those seats; an owner reads its rows from
//! their marks at
//! every change of its share (`OwnerPool::sync`) and holds each one's link in its own set at
//! its first turn of it.
//!
//! A session's stop takes its faces back before it returns: the owners holding them let go of them
//! after the turn each is in, and a stop on a thread of the pool lets go of its own at once. An
//! owner whose turn has run for two of the watchers' waits ([`STALL_MS`]), read on the clock of
//! its session, is stuck in a callback: an owner that looks has the faces it is in no turn of go back to
//! the session's seat (`OwnerPool::shed`), which gives them to another owner of the session or reads
//! them itself, and the stuck one is given none until its turn ends. So a callback that blocks holds its
//! own face and nothing else. The time is the clock's, not a count of looks: an owner holding faces looks
//! at every wake of its own, and two of those may come within a short turn.
//!
//! The seat makes no program call (docs/size/win-budget/win-io-structure.md, 4.6): the calls a pass of
//! it leaves owed (a get's end, a matching verdict, a lost link's tokens, a periodic job) are
//! noted in the session's record ([`Owners::owe`]) and made by an owner in a turn of the session
//! ([`OwnerPool::owe`]), so a callback that blocks there holds up no accept of the seat's. A session
//! no owner serves, or whose owners are all stuck, has its calls made by its seat.
//! The samples and queries of a link that reads a port's own socket are the exception: the seat
//! steps it, and its callbacks with it.
//!
//! A callback that knows it is about to wait marks its owner blocked ([`OwnerPool::block_here`],
//! `callback-waits`) for as long as it holds the mark: the owner's other faces go back to the seat at
//! once, with no time for the clock to judge. The seat is no owner and reads them, so every owner may
//! wait. The mark is refused to the wait that would hold the last receive buffer the session's links
//! share: what it waits for could then reach the session by no link.

use crate::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
#[cfg(any(all(test, feature = "std", wz_rows_apart), feature = "driven-reader"))]
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::num::NonZeroUsize;
use core::ptr::NonNull;
use core::time::Duration;

#[cfg(feature = "driven-reader")]
use wz_capi_port::{DriveHandle, DrivenOwner, DrivenTurn};
use wz_heap::Block;
use wz_platform::caller_span::CallerSpan;
use wz_platform::os;
use wz_runtime_coop::kept::{KeptHold, Shared};
use wz_runtime_coop::session_drive::{AnySet, WaitOn};
use wz_session_core::link::HeapRefused;

use super::direct::SeatCalls;
use super::leader_seat::LentSet;
use super::runtime_variable::{self, RuntimeVariableRefused};
#[cfg(any(test, feature = "callback-waits"))]
use super::{BlockedOwner, CallbackWait, CallbackWaitRefused};
use crate::arena::MAX_FACE_SETS;

/// The most owners a pool has: the places of its owners, which it keeps in static memory, so the
/// build states them (`caps::MOST_RECEIVE_OWNERS`). The width the pool runs at is a policy apart
/// (`OwnerPool::width`), and one past the places is refused where it is named, not narrowed.
pub(crate) const MOST_OWNERS: usize = wz_session_core::caps::MOST_RECEIVE_OWNERS;

// The width a pool runs at where nothing names one must fit its places.
const _: () = assert!(
    MOST_OWNERS >= super::READ_TEAM,
    "the pool holds the two owners it runs where nothing names a width"
);

/// The most faces one wait of an owner's set answers: one that finds more answers the rest at the
/// next, which finds them ready at once.
const OWNED_KEYS: usize = 16;

/// How long the owners not in a turn wait at most while another owner is in one: a turn seen at
/// three of these looks in a row is stuck, and its owner's other faces go back to their seat.
pub(super) const STALL_MS: u32 = 10;

/// How long an owner holding no face waits before it looks at the turns of the others again, as
/// one holding faces looks at every wait: a turn that begins after it looked and sticks is seen at
/// its next look.
const IDLE_LOOK_MS: u32 = 1_000;

/// How long a turn runs, seen by another owner, before it is stuck: one of the watchers' waits
/// past the look that first read the clock for it, which is the second look that saw it, so two
/// waits past the first.
const STUCK_US: u64 = STALL_MS as u64 * 1_000;

/// What an owner has seen of another's turns: that owner's count of turns begun and ended, and when
/// it was seen there on the clock of the session it serves, [`Self::UNREAD`] until a look read it.
#[derive(Clone, Copy, Default)]
struct Seen {
    turns: u32,
    since_us: u64,
}

impl Seen {
    /// No reading of the clock yet for the turn seen.
    const UNREAD: u64 = u64::MAX;

    /// The count `turns` seen: whether the turn it is in (an odd count) has run for [`STUCK_US`] on
    /// the session's clock, read by `now_us` (`None` where the session left the pool), since the
    /// second look that saw it; a count that moved is seen afresh. Only a turn seen before reads the
    /// clock, so a look at a short turn reads none.
    fn look(&mut self, turns: u32, now_us: impl FnOnce() -> Option<u64>) -> bool {
        if turns != self.turns {
            *self = Self {
                turns,
                since_us: Self::UNREAD,
            };
            return false;
        }
        let in_turn = turns % 2 == 1;
        if !in_turn {
            return false;
        }
        let Some(now_us) = now_us() else {
            return false;
        };
        if self.since_us == Self::UNREAD {
            self.since_us = now_us;
            return false;
        }
        now_us.saturating_sub(self.since_us) >= STUCK_US
    }
}

/// Whether an owner about to wait looks for its faces' input awake first
/// ([`OwnerPool::set_read_spin`]), learned from what its last such looks found: one that found
/// nothing makes the waits after it sleep at once, one of them, then three, seven and so on up to
/// a thousand and twenty-three, and one that found a face starts over. An owner whose faces are
/// in round trips looks awake at every wait, and one that only listens at about one in a
/// thousand.
type SpinGate = wz_runtime_coop::look_gate::LookGate<u16, 10>;

/// The mark of a row no thread owns: zero, so a table of marks nobody wrote names no owner.
const NOBODY: u32 = 0;

/// The bits of a session's record that note the calls its seat left owed (`Owners::owe`): a lost
/// link's tokens to retract, the gets that ended, the matching verdicts, the periodic jobs due.
#[cfg(feature = "liveliness")]
const OWED_TOKENS: u8 = 1;
const OWED_GETS: u8 = 2;
const OWED_MATCHING: u8 = 4;
const OWED_JOBS: u8 = 8;
/// The columns to be told of room for a get that came.
#[cfg(all(feature = "advanced", feature = "query"))]
const OWED_ROOM: u8 = 16;
/// The columns to be told that no room for a get came in time.
#[cfg(all(feature = "advanced", feature = "query"))]
const OWED_NO_ROOM: u8 = 32;

/// The bits of a row's mark that name its owner, one past the owner's place; the run it was given in
/// is above them.
const PLACE_BITS: u32 = 8;

/// How many runs a row's mark tells apart (`mark`): a run this many after another is marked as
/// it is, which every compare of a mark pairs with the run read in full (`marked_alike`).
pub(crate) const RUN_MARKS: usize = 1 << (u32::BITS - PLACE_BITS);

/// Whether the runs `a` and `b` differ and a row's mark reads them as one.
fn marked_alike(a: usize, b: usize) -> bool {
    a != b && a % RUN_MARKS == b % RUN_MARKS
}

/// The owners a row's mark may name: the pool's places, and past them the tasks of the session's
/// paths (`path_tasks`), which own rows of their own session alone.
#[cfg(feature = "link-tasks")]
const MARKED: usize = MOST_OWNERS + super::path_tasks::MOST_PATH_TASKS;
#[cfg(not(feature = "link-tasks"))]
const MARKED: usize = MOST_OWNERS;

// One past an owner's place is written in the low byte, so no owner's mark is the one of none.
const _: () = assert!(MARKED < 1 << PLACE_BITS);

/// The owner `member` of the run `run` as a row writes it: the run's low bits above one past the
/// place, as many as tell a run from the ones beside it.
fn mark(member: usize, run: usize) -> Option<u32> {
    let place = u32::try_from(member).ok().filter(|_| member < MARKED)?;
    // Only the run's low bits: the runs a row's owner is read across are next to each other.
    let run = u32::try_from(run % RUN_MARKS).ok()?;
    Some((run << PLACE_BITS) | place.saturating_add(1))
}

/// An owner of rows in the one run of its session's read tasks it takes them in: a thread of the
/// pool or a path's receive task, by its place, and that run. A row is given to this value and let
/// go of by it ([`Owners::give`], [`Owners::release`]), so one that holds its own lets go of every
/// row that was given to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RowOwner {
    member: usize,
    run: usize,
}

impl RowOwner {
    /// The owner `member` in the run `run`.
    pub(crate) const fn new(member: usize, run: usize) -> Self {
        Self { member, run }
    }

    /// The run it takes rows in.
    #[cfg(feature = "link-tasks")]
    pub(crate) const fn run(self) -> usize {
        self.run
    }

    /// What a row of its own holds ([`mark`]).
    fn mark(self) -> Option<u32> {
        mark(self.member, self.run)
    }
}

/// The place of the owner a row's mark names, `None` for [`NOBODY`]'s.
fn place(mark: u32) -> Option<usize> {
    let [low, ..] = mark.to_le_bytes();
    usize::from(low).checked_sub(1)
}

/// How many rows' marks lie in the record itself: the first faces', which is every face of a
/// session that dials, so its owner's mark is written where the open wrote already.
const FIRST_MARKS: usize = if MAX_FACE_SETS < 8 { MAX_FACE_SETS } else { 8 };

/// How many rows' marks lie past the record ([`LaterMarks`]).
const LATER_MARKS: usize = MAX_FACE_SETS - FIRST_MARKS;

/// The marks of the rows past the first ([`FIRST_MARKS`]), each [`NOBODY`]'s until an owner is given
/// its row. Where the session's block is the system's pages (`wz_rows_apart`) they lie among the
/// engine's late rows, which no open writes (`table_rows`); elsewhere the record holds them.
pub(super) struct LaterMarks {
    #[cfg(wz_rows_apart)]
    of_row: NonNull<[AtomicU32; LATER_MARKS]>,
    #[cfg(not(wz_rows_apart))]
    of_row: [AtomicU32; LATER_MARKS],
}

/// What a record's later marks are made of: the marks themselves, where the open's plan laid them out.
#[cfg(wz_rows_apart)]
pub(super) type MarkRows = LaterMarks;
/// What a record's later marks are made of: nothing, where the record holds them, so no frame of the
/// open carries them.
#[cfg(not(wz_rows_apart))]
pub(super) struct MarkRows;

// SAFETY: the marks are the record's own, as an array's are: nothing else reaches them.
#[cfg(wz_rows_apart)]
unsafe impl Send for LaterMarks {}
// SAFETY: as `Send`: each mark is an atomic word.
#[cfg(wz_rows_apart)]
unsafe impl Sync for LaterMarks {}

#[cfg(wz_rows_apart)]
impl LaterMarks {
    /// The bytes the marks take in the arena, a constant of the build.
    pub(super) const SPAN: usize = {
        const fn empty_at_zero<T: wz_session_core::bounded::ZeroEmpty>() {}
        empty_at_zero::<AtomicU32>();
        assert!(NOBODY == 0, "zeroed memory names no owner");
        let bytes = wz_session_core::bounded::Arena::table_bytes::<AtomicU32>(LATER_MARKS);
        assert!(bytes.is_some(), "the owners' marks pass the address space");
        match bytes {
            Some(bytes) => bytes,
            None => 0,
        }
    };

    /// The marks at `next` of `laid`, which is moved past them.
    pub(super) fn laid(
        laid: &wz_session_core::bounded::Laid,
        next: &mut wz_session_core::bounded::At,
    ) -> Self {
        let at = *next;
        *next = at.past(Self::SPAN);
        Self {
            of_row: laid.zeroed_span(at, Self::SPAN).cast(),
        }
    }

    /// The marks, in the order of their rows.
    pub(super) fn rows(&self) -> &[AtomicU32; LATER_MARKS] {
        // SAFETY: the span was laid out for these marks alone, on an arena's alignment and zero,
        // each a mark of nobody's; its memory is the session's block, which outlives the engine.
        unsafe { self.of_row.as_ref() }
    }

    /// The marks a record keeps of the rows lent it.
    const fn of(rows: MarkRows) -> Self {
        rows
    }

    /// Marks a test makes one record over, which stand for the rest of the test's process.
    #[cfg(all(test, feature = "std"))]
    pub(super) fn for_a_test() -> Self {
        let words = Box::leak(std::vec![0_u128; Self::SPAN / 16].into_boxed_slice());
        Self {
            of_row: NonNull::from(words).cast(),
        }
    }
}

#[cfg(wz_rows_apart)]
impl Drop for LaterMarks {
    fn drop(&mut self) {
        // The model checker's words alone have a drop, which ends them in its run.
        if core::mem::needs_drop::<AtomicU32>() {
            // SAFETY: the record owns its marks, each a value from the open on, and their memory
            // stands until the engine that holds the record has gone.
            unsafe { self.of_row.drop_in_place() };
        }
    }
}

#[cfg(not(wz_rows_apart))]
impl LaterMarks {
    /// The marks, held by the record.
    const fn of(MarkRows: MarkRows) -> Self {
        Self {
            of_row: [const { AtomicU32::new(NOBODY) }; LATER_MARKS],
        }
    }

    /// The marks, in the order of their rows.
    pub(super) const fn rows(&self) -> &[AtomicU32; LATER_MARKS] {
        &self.of_row
    }

    /// What a test makes a record over.
    #[cfg(all(test, feature = "std"))]
    pub(super) const fn for_a_test() -> MarkRows {
        MarkRows
    }
}

/// Who owns each face of one session (`owners`): the owner of each row of the face table and the
/// run of read tasks it was given in.
pub(crate) struct Owners {
    /// The owner of each of the first rows and the run it was given in (`mark`), [`NOBODY`] for
    /// none.
    first: [AtomicU32; FIRST_MARKS],
    /// The same of the rows past them.
    later: LaterMarks,
    /// One past the last row an owner was ever given: no row from it on has a mark, so a walk of
    /// the marks ends there (`Self::given_rows`).
    reached: AtomicUsize,
    /// The calls the session's seat left for an owner to make (`Self::owe`), as `OWED_*` bits.
    owed: AtomicU8,
    /// The reading, in milliseconds, the periodic jobs among them are due by.
    jobs_due_ms: AtomicU64,
    /// The session's seat in the pool's list of sessions, under the pool's lock alone
    /// (`Self::seat`).
    seat: UnsafeCell<PoolSeat>,
    /// The tracing span the session was opened in, which an owner's turns of it run in: an owner is
    /// the process's, made in whichever session's start came first, and its thread carries none of
    /// theirs.
    opener: CallerSpan,
}

impl Owners {
    /// No face owned, of a session the calling thread opens, the marks past the first rows'
    /// `later`.
    pub(super) fn new(later: MarkRows) -> Self {
        Self {
            first: [const { AtomicU32::new(NOBODY) }; FIRST_MARKS],
            later: LaterMarks::of(later),
            reached: AtomicUsize::new(0),
            owed: AtomicU8::new(0),
            jobs_due_ms: AtomicU64::new(0),
            seat: UnsafeCell::new(PoolSeat::new()),
            opener: CallerSpan::current(),
        }
    }

    /// The session's seat in the pool, read under the pool's lock, whose state `_locked` is.
    fn seat<'s>(&'s self, _locked: &'s State) -> &'s PoolSeat {
        // SAFETY: written only through `Self::seat_mut`, which asks for the pool's lock held
        // alone, so no write is under way while the lock is shared.
        unsafe { &*self.seat.get() }
    }

    /// The session's seat in the pool, written under the pool's lock held alone (`_locked`).
    #[allow(clippy::mut_from_ref)]
    fn seat_mut<'s>(&'s self, _locked: &'s mut State) -> &'s mut PoolSeat {
        // SAFETY: the pool's lock held alone, for as long as the seat is borrowed.
        unsafe { &mut *self.seat.get() }
    }

    /// Note `calls`, which a pass of the session's seat left, with those noted already, until a
    /// thread takes them to make (`Self::take_owed`). The reading of the jobs is noted before
    /// their bit, so a taker that finds the bit finds a reading at least as late.
    pub(super) fn owe(&self, calls: SeatCalls) {
        if let Some(due_ms) = calls.jobs_due_ms {
            self.jobs_due_ms.fetch_max(due_ms, Ordering::AcqRel);
        }
        let mut bits = 0;
        #[cfg(feature = "liveliness")]
        if calls.lost_tokens {
            bits |= OWED_TOKENS;
        }
        if calls.gets_ended {
            bits |= OWED_GETS;
        }
        if calls.matching {
            bits |= OWED_MATCHING;
        }
        #[cfg(all(feature = "advanced", feature = "query"))]
        if let Some(last) = calls.get_room {
            bits |= if last { OWED_NO_ROOM } else { OWED_ROOM };
        }
        if calls.jobs_due_ms.is_some() {
            bits |= OWED_JOBS;
        }
        self.owed.fetch_or(bits, Ordering::AcqRel);
    }

    /// Whether a call is noted (`Self::owe`) that no thread took yet.
    pub(super) fn owes(&self) -> bool {
        self.owed.load(Ordering::Acquire) != 0
    }

    /// The reading the periodic jobs handed on are due by, 0 for none: no job due by it bounds a wait
    /// of the seat's until a thread runs them or a stop takes them back (`Self::take_jobs`). Noted
    /// and taken under the session's lock, where what the session's due is read off changes.
    #[cfg(feature = "ticker")]
    pub(super) fn jobs_handed_ms(&self) -> u64 {
        if self.owed.load(Ordering::Acquire) & OWED_JOBS == 0 {
            return 0;
        }
        self.jobs_due_ms.load(Ordering::Acquire)
    }

    /// Take the periodic jobs handed on back, under the session's lock: the calling thread runs
    /// them, or a stop leaves them due again. Whether any were handed on.
    #[cfg(feature = "ticker")]
    pub(super) fn take_jobs(&self) -> bool {
        self.owed.fetch_and(!OWED_JOBS, Ordering::AcqRel) & OWED_JOBS != 0
    }

    /// Take every call noted (`Self::owe`), for the calling thread to make. The periodic jobs stay
    /// noted until it runs them (`Self::take_jobs`): the calls it makes before may last, and
    /// another thread finds the jobs by the note meanwhile.
    pub(super) fn take_owed(&self) -> SeatCalls {
        let bits = self.owed.fetch_and(OWED_JOBS, Ordering::AcqRel);
        SeatCalls {
            #[cfg(feature = "liveliness")]
            lost_tokens: bits & OWED_TOKENS != 0,
            gets_ended: bits & OWED_GETS != 0,
            matching: bits & OWED_MATCHING != 0,
            // Room that came is told before a wait that ended without it.
            #[cfg(all(feature = "advanced", feature = "query"))]
            get_room: if bits & OWED_ROOM != 0 {
                Some(false)
            } else {
                (bits & OWED_NO_ROOM != 0).then_some(true)
            },
            jobs_due_ms: (bits & OWED_JOBS != 0).then(|| self.jobs_due_ms.load(Ordering::Acquire)),
        }
    }

    /// The mark of row `at`, `None` past the session's rows.
    fn mark_of(&self, at: usize) -> Option<&AtomicU32> {
        match at.checked_sub(FIRST_MARKS) {
            None => self.first.get(at),
            Some(later) => self.later.rows().get(later),
        }
    }

    /// The rows that may have a mark: each an owner was ever given lies among them. A caller that
    /// was told of a give (`OwnerPool::tell`), or holds the lock it was made under, finds its row.
    pub(crate) fn given_rows(&self) -> core::ops::Range<usize> {
        0..self.reached.load(Ordering::Acquire)
    }

    /// Row `at` is `owner`'s from here on. Released before the owner is told
    /// (`OwnerPool::tell`), whose share it reads with `Acquire` before the marks, so an owner that
    /// finds its share moved finds the row marked its own, and among the rows it walks.
    pub(crate) fn give(&self, at: usize, owner: RowOwner) {
        if let (Some(row), Some(mark)) = (self.mark_of(at), owner.mark()) {
            self.reached
                .fetch_max(at.saturating_add(1), Ordering::AcqRel);
            row.store(mark, Ordering::Release);
        }
    }

    /// The place of the owner of row `at`, of whichever run, where a thread owns it.
    pub(crate) fn owner_of(&self, at: usize) -> Option<usize> {
        place(self.mark_of(at)?.load(Ordering::Acquire))
    }

    /// The place of the owner of row `at` of the run `run`, where a thread owns it in that run.
    fn marked_by(&self, at: usize, run: usize) -> Option<usize> {
        let mark = self.mark_of(at)?.load(Ordering::Acquire);
        place(mark).filter(|&member| Some(mark) == self::mark(member, run))
    }

    /// Whether row `at` is `member`'s of the run `run`.
    pub(crate) fn owns(&self, at: usize, member: usize, run: usize) -> bool {
        let row = self.mark_of(at).map(|row| row.load(Ordering::Acquire));
        row.is_some() && row == mark(member, run)
    }

    /// Row `at`, `owner`'s, is no longer owned. Whether it was `owner`'s; a row of another owner,
    /// or of another run, is left to it.
    pub(crate) fn release(&self, at: usize, owner: RowOwner) -> bool {
        let (Some(row), Some(mine)) = (self.mark_of(at), owner.mark()) else {
            return false;
        };
        row.compare_exchange(mine, NOBODY, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// Row `at`, where an owner of the run `run` holds it, is no longer owned: the run is over
    /// and every owner has let go of what it took, so the row was given to none that took it.
    /// Whether it was so; a later run's row stays its own.
    pub(crate) fn release_run(&self, at: usize, run: usize) -> bool {
        let Some(row) = self.mark_of(at) else {
            return false;
        };
        row.try_update(Ordering::AcqRel, Ordering::Acquire, |mark| {
            place(mark)
                .filter(|&member| Some(mark) == self::mark(member, run))
                .map(|_| NOBODY)
        })
        .is_ok()
    }
}

// SAFETY: the seat is read and written under the pool's lock alone (`Owners::seat`), and the
// rest of the record is atomics.
unsafe impl Sync for Owners {}

/// The places a session holds in the pool for its runs: the run that gives, and the one before it
/// while its rows are on their way back to the seat (`OwnerPool::reclaim`). A give of a third run
/// is refused, and its face stays with the seat as a give that finds no owner does.
const RUN_PLACES: usize = 2;

/// A run of a session whose rows the pool's owners may hold, placed while a row of it is marked an
/// owner's or on its way back to the seat.
#[derive(Clone, Copy)]
struct RunPlace {
    run: usize,
    /// The rows of the run its owners released whose give-back to the seat is under way: a stop
    /// waits for the run to leave its place, which it does once they are back (`given_back`).
    leaving: usize,
}

/// A session's seat in the pool, kept in the session's own record of owners (`Owners::seat`):
/// the pool's list of sessions runs through these, so the pool keeps no register of its own and
/// takes no memory for one. A session is in the list while a run of it is placed or a call of it
/// owed or being made, held by the list through `next` of the session before it (the pool's
/// `State::head` for the first).
struct PoolSeat {
    next: Option<Reach>,
    linked: bool,
    /// Its number in the list, the smallest no other session in it held as it went in: what
    /// keys its faces in an owner's set (`Self::place`).
    number: usize,
    /// The session, as it names itself to the pool.
    session: usize,
    runs: [Option<RunPlace>; RUN_PLACES],
    /// A call its seat left owed that no owner took (`OwnerPool::owe`).
    owed: bool,
    /// The owners making the calls each took, while they make them.
    making: [bool; MOST_OWNERS],
    /// Whether the session started a read that gives its faces to the pool and did not close: the
    /// owners stand while one did (`OwnerPool::open_owners`).
    opened: bool,
}

impl PoolSeat {
    const fn new() -> Self {
        Self {
            next: None,
            linked: false,
            number: 0,
            session: 0,
            runs: [None; RUN_PLACES],
            owed: false,
            making: [false; MOST_OWNERS],
            opened: false,
        }
    }

    /// Whether the session has no run placed and no call owed or being made: the list lets it go.
    fn unneeded(&self) -> bool {
        self.runs.iter().all(Option::is_none) && !self.owed && !self.making.contains(&true)
    }

    /// The place of the run in `slot`, unique among the sessions in the list: what keys its faces
    /// in an owner's set and names its run to an owner (`HeldRun::place`).
    fn place(&self, slot: usize) -> usize {
        self.number.saturating_mul(RUN_PLACES).saturating_add(slot)
    }

    /// Whether the run `run` holds the place `place` still, where the session is in the list.
    fn holds(&self, place: usize, run: usize) -> bool {
        self.linked
            && self.runs.iter().enumerate().any(|(slot, held)| {
                self.place(slot) == place && held.is_some_and(|held| held.run == run)
            })
    }

    /// The run `run` in the place `place`, where the session is in the list.
    fn run_at(&mut self, place: usize, run: usize) -> Option<&mut Option<RunPlace>> {
        let number = self.number;
        let linked = self.linked;
        self.runs.iter_mut().enumerate().find_map(|(slot, held)| {
            (linked
                && number.saturating_mul(RUN_PLACES).saturating_add(slot) == place
                && held.is_some_and(|held| held.run == run))
            .then_some(held)
        })
    }
}

/// What became of the link a set holds a face by (`PooledSession::held_link`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkInSet {
    /// It is the face's link still.
    Stands,
    /// The face let go of it, its socket open yet: a send holds it, or its row owes its parts.
    Lingers,
    /// Its socket closed, which took it out of every set: its number may be another's by now.
    Closed,
}

/// A face an owner holds, as it keeps it: its row, its link's own entry of a wait, which the
/// owner's set holds it by, whether the set waits on its room as well, and whether a turn is owed
/// it whatever the next wait finds: its first, and a group's after one that read to its bound.
#[derive(Clone, Copy)]
pub(crate) struct Owned {
    pub(crate) at: usize,
    /// `None` until the owner's set holds the link: the owner reads the entry from the face, under
    /// its read slot, at its first turn of it (`Session::own_pass`), as a group's entry may have
    /// changed since the face was given.
    pub(crate) on: Option<WaitOn>,
    /// The generation of the face's link the set holds (`FaceGate::link`), which tells its socket
    /// from the next: a socket opened once this one closed may be given its number, and a set
    /// forgets a socket as it closes.
    pub(crate) link: u16,
    pub(crate) room: bool,
    pub(crate) owed: bool,
}

impl Owned {
    /// Whether the set's hold is of the link of generation `link`, the face's now. One of a link
    /// before went as that link's socket closed, so it is none from here on, and is let go of by
    /// nobody: its number may be another socket's by now.
    pub(crate) fn is_of(&mut self, link: u16) -> bool {
        if self.link != link {
            self.on = None;
        }
        self.on.is_some()
    }

    /// Whether the set's hold is of the face's link still, `now` what became of the link it is of,
    /// asked as a turn of the face ends: a hold of one that turn ended is let go of here.
    pub(crate) fn still_of(&mut self, now: LinkInSet, set: &AnySet) -> bool {
        if now != LinkInSet::Stands {
            self.let_go(now, set);
        }
        self.on.is_some()
    }

    /// Have `set` hold the link no more, `now` what became of it. A send may keep an ended link's
    /// socket open for a while yet, and a set finds such a one ready at every wait: the owner, which
    /// holds the face no more, would ask again and again with nothing to turn. A closed one is not
    /// asked for: the set holds nothing of it, and may hold another of the owner's links under its
    /// number.
    pub(crate) fn let_go(&mut self, now: LinkInSet, set: &AnySet) {
        if let Some(on) = self.on.take().filter(|_| now != LinkInSet::Closed) {
            set.let_go(on);
        }
    }

    /// The face's read slot was found held by another thread, the face's link of generation `link`:
    /// the turn it was due stays owed where the wait or an earlier turn asked it (`came`), and the
    /// set lets go of the link until that turn holds it again, as it would find it ready at every
    /// wait while the holder is yet to run.
    pub(crate) fn left_to_the_holder(&mut self, link: u16, came: bool, set: &AnySet) {
        if !came {
            return;
        }
        self.owed = true;
        self.room = false;
        if let Some(on) = self.on.take().filter(|_| self.link == link) {
            set.let_go(on);
        }
    }

    /// The face is its owner's still as the owner reads its share again, `now` what became of the
    /// link its `set` holds it by: where that is the face's no more, or the row left this owner in a
    /// turn that was `shed`, which had the set let go of the link, the row came back meanwhile and is
    /// taken in as one given anew. The set holds nothing of it, so no input of it would end a wait.
    fn follow(&mut self, now: LinkInSet, shed: bool, set: Option<&AnySet>) {
        if now == LinkInSet::Stands && !shed {
            return;
        }
        if let Some(set) = set {
            self.let_go(now, set);
        }
        (self.on, self.owed) = (None, true);
    }

    /// The entry the owner's `set` holds the face's link by, that of generation `link`, the set
    /// made to hold it by `entry`, under the key `base` names its row by, where it holds it by none
    /// yet: `None` where the row has no entry or the set refused it, the face then the seat's to
    /// have back.
    pub(crate) fn held_by(
        &mut self,
        link: u16,
        entry: impl FnOnce() -> Option<WaitOn>,
        base: usize,
        set: &AnySet,
    ) -> Option<WaitOn> {
        if !self.is_of(link) {
            let on = entry()?;
            if !set.hold(on, base.wrapping_add(self.at), false) {
                return None;
            }
            (self.on, self.link, self.room) = (Some(on), link, false);
        }
        self.on
    }
}

/// The faces of one session's run an owner holds, each row once at most.
#[derive(Default)]
pub(crate) struct OwnedRun {
    pub(crate) faces: Vec<Owned>,
    /// Whether the owner counted a wait for these faces that has not ended yet.
    #[cfg(test)]
    pub(crate) waiting: bool,
}

impl OwnedRun {
    /// Take the face of row `at` in, its link to be held at its next turn, which is owed at once:
    /// one held already stands. `false`, and nothing taken, when the heap has no room for it.
    fn takes_in(&mut self, at: usize) -> bool {
        if self.faces.iter().any(|owned| owned.at == at) {
            return true;
        }
        if self.faces.try_reserve(1).is_err() {
            return false;
        }
        self.faces.push(Owned {
            at,
            on: None,
            link: 0,
            room: false,
            owed: true,
        });
        true
    }
}

/// The rows of one session's run an owner was given and the heap had no room for it to take in
/// (`OwnerPool::sync`), which go back to the session's seat.
struct NotTaken {
    of: HeldRun,
    rows: LentSet,
}

/// What one turn of an owner over one session's faces came to.
pub(crate) struct Pass {
    /// The faces that are no longer the owner's to wait on, to go back to the seat.
    pub(crate) gone: LentSet,
    /// How long the owner may wait for these faces; `None` once the session's run is over, the
    /// session closed or its read failed, which gives every face back.
    pub(crate) wait_ms: Option<u32>,
}

/// A session as the pool reaches it: what holds it while one of its faces is owned.
pub(crate) trait PooledSession: Send + Sync {
    /// The session's record of who owns its rows.
    fn owners(&self) -> &Owners;

    /// The turns of the faces of the run `run` that the owner `member` holds (`mine`), with
    /// `set` its set, those of them its wait found ready named among `came` by the key `base`
    /// plus the row.
    fn own_pass(
        &self,
        member: usize,
        run: usize,
        base: usize,
        mine: &mut OwnedRun,
        came: &[usize],
        set: &AnySet,
    ) -> Pass;

    /// Row `at`, `owner`'s, is no longer owned, let go of under the row's read slot, and `set`, its
    /// owner's, holds its link no more: `false` where the slot is held (the row is in a turn) or the
    /// row is not `owner`'s.
    fn release(&self, at: usize, owner: RowOwner, set: &AnySet) -> bool;

    /// What became of the link of generation `link` (`Owned::link`) of row `at`.
    fn held_link(&self, at: usize, link: u16) -> LinkInSet;

    /// Give `rows`, let go of by their owners, back to the session's seat.
    fn give_back(&self, rows: LentSet);

    /// Make the calls the session's seat left owed in its record (`Owners::owe`), with nothing
    /// of the session held: an owner's turn of the session (`OwnerPool::owe`).
    fn hand_owed(&self);

    /// The calls noted in the session's record are its seat's to make, no owner being left to
    /// (`OwnerPool::shed`).
    fn take_back_calls(&self);

    /// The session's clock, in microseconds, which an owner reads a turn of the session on
    /// (`OwnerPool::shed_stuck`).
    fn now_us(&self) -> u64;

    /// How many receive buffers the session's links share where they are fewer than the faces it
    /// may hold, each held by a face while its callback runs; `None` where each face has one.
    #[cfg(any(test, feature = "callback-waits", wz_replies_wait))]
    fn shared_buffers(&self) -> Option<usize>;

    /// A wait an owner counted for the session's faces (`OwnedRun::waiting`) is over with no
    /// turn of them to count it: the owner holds none of them any more.
    #[cfg(test)]
    fn wait_ended(&self);
}

/// A call of the pool on a session, which the one function of the session's type answers
/// ([`Reach`]), each answer written where the call names.
enum PoolCall<'a> {
    OwnPass {
        member: usize,
        run: usize,
        base: usize,
        mine: &'a mut OwnedRun,
        came: &'a [usize],
        set: &'a AnySet,
        pass: &'a mut Pass,
    },
    Release {
        at: usize,
        owner: RowOwner,
        set: &'a AnySet,
        released: &'a mut bool,
    },
    HeldLink {
        at: usize,
        link: u16,
        now: &'a mut LinkInSet,
    },
    GiveBack(LentSet),
    HandOwed,
    TakeBackCalls,
    NowUs(&'a mut u64),
    #[cfg(any(test, feature = "callback-waits", wz_replies_wait))]
    SharedBuffers(&'a mut Option<usize>),
    #[cfg(test)]
    WaitEnded,
}

/// The pool's calls on a session of type `S`, each its method.
///
/// # Safety
/// `session` is an `S` a [`Reach`] holds a count of for the length of the call.
unsafe fn calls<S: PooledSession>(session: NonNull<()>, call: PoolCall<'_>) {
    // SAFETY: the caller's: the session stands while the reach's count is held.
    let session = unsafe { session.cast::<S>().as_ref() };
    match call {
        PoolCall::OwnPass {
            member,
            run,
            base,
            mine,
            came,
            set,
            pass,
        } => *pass = S::own_pass(session, member, run, base, mine, came, set),
        PoolCall::Release {
            at,
            owner,
            set,
            released,
        } => *released = S::release(session, at, owner, set),
        PoolCall::HeldLink { at, link, now } => *now = S::held_link(session, at, link),
        PoolCall::GiveBack(rows) => S::give_back(session, rows),
        PoolCall::HandOwed => S::hand_owed(session),
        PoolCall::TakeBackCalls => S::take_back_calls(session),
        PoolCall::NowUs(now_us) => *now_us = S::now_us(session),
        #[cfg(any(test, feature = "callback-waits", wz_replies_wait))]
        PoolCall::SharedBuffers(shared) => *shared = S::shared_buffers(session),
        #[cfg(test)]
        PoolCall::WaitEnded => S::wait_ended(session),
    }
}

/// A session as the pool holds it while a run of it is registered or its calls are owed: a count
/// of its holders, where its record of owners lies, and the one function its type answers the
/// pool's calls by (`calls`), so a hold takes no memory and names no table of the session's type.
#[derive(Clone)]
pub(crate) struct Reach {
    session: NonNull<()>,
    owners: NonNull<Owners>,
    call: unsafe fn(NonNull<()>, PoolCall<'_>),
    // Given back when the reach goes: the last holder of the session drops it.
    _hold: KeptHold,
}

// SAFETY: made of a `PooledSession`, which is sent and shared, and a count its last holder gives
// back on any thread (`Reach::of`).
unsafe impl Send for Reach {}
// SAFETY: as for `Send`: every call through it takes the session by a shared reference.
unsafe impl Sync for Reach {}

impl Reach {
    /// The pool's hold of the session `held`, whose count it takes over.
    pub(crate) fn of<S: PooledSession>(held: Shared<S>) -> Self {
        let kept = Shared::kept(&held);
        let session = Shared::into_raw(held);
        // SAFETY: the count of `held`, handed over once by `into_raw`; an `S` is sent and shared,
        // so its last holder may run on any thread.
        let hold = unsafe { KeptHold::of(kept) };
        // SAFETY: the session stands while its count is held, here and by the reach.
        let owners = NonNull::from(unsafe { session.as_ref() }.owners());
        Self {
            session: session.cast(),
            owners,
            call: calls::<S>,
            _hold: hold,
        }
    }

    /// One call of the pool on the session.
    fn call(&self, call: PoolCall<'_>) {
        // SAFETY: `call` is `calls` of the session's type, and the reach holds a count of it.
        unsafe { (self.call)(self.session, call) }
    }

    /// [`PooledSession::owners`].
    pub(crate) fn owners(&self) -> &Owners {
        // SAFETY: the session's record, which stands while the reach holds a count of it.
        unsafe { self.owners.as_ref() }
    }

    /// [`PooledSession::own_pass`], in the span the session was opened in.
    fn own_pass(
        &self,
        member: usize,
        run: usize,
        base: usize,
        mine: &mut OwnedRun,
        came: &[usize],
        set: &AnySet,
    ) -> Pass {
        let mut pass = Pass {
            gone: LentSet::new(),
            wait_ms: None,
        };
        let opener = &self.owners().opener;
        opener.in_scope(|| {
            self.call(PoolCall::OwnPass {
                member,
                run,
                base,
                mine,
                came,
                set,
                pass: &mut pass,
            });
        });
        pass
    }

    /// [`PooledSession::release`].
    fn release(&self, at: usize, owner: RowOwner, set: &AnySet) -> bool {
        let mut released = false;
        self.call(PoolCall::Release {
            at,
            owner,
            set,
            released: &mut released,
        });
        released
    }

    /// [`PooledSession::held_link`] of what `owned` is held by.
    fn held_link(&self, owned: &Owned) -> LinkInSet {
        let mut now = LinkInSet::Closed;
        self.call(PoolCall::HeldLink {
            at: owned.at,
            link: owned.link,
            now: &mut now,
        });
        now
    }

    /// [`PooledSession::give_back`].
    fn give_back(&self, rows: LentSet) {
        self.call(PoolCall::GiveBack(rows));
    }

    /// [`PooledSession::hand_owed`], in the span the session was opened in.
    fn hand_owed(&self) {
        let opener = &self.owners().opener;
        opener.in_scope(|| self.call(PoolCall::HandOwed));
    }

    /// [`PooledSession::take_back_calls`].
    fn take_back_calls(&self) {
        self.call(PoolCall::TakeBackCalls);
    }

    /// [`PooledSession::now_us`].
    fn now_us(&self) -> u64 {
        let mut now_us = 0;
        self.call(PoolCall::NowUs(&mut now_us));
        now_us
    }

    /// [`PooledSession::shared_buffers`].
    #[cfg(any(test, feature = "callback-waits", wz_replies_wait))]
    fn shared_buffers(&self) -> Option<usize> {
        let mut shared = None;
        self.call(PoolCall::SharedBuffers(&mut shared));
        shared
    }

    /// [`PooledSession::wait_ended`].
    #[cfg(test)]
    fn wait_ended(&self) {
        self.call(PoolCall::WaitEnded);
    }
}

/// An owner's place in the pool: its thread, while it runs. The faces it holds are the rows marked
/// its own (`Owners`).
struct Slot {
    thread: Option<os::JoinHandle>,
}

impl Slot {
    const fn new() -> Self {
        Self { thread: None }
    }

    /// Hold `thread` as the owner's where the slot holds none; a slot holding one keeps it, and
    /// `thread` is let go of.
    fn run_on(&mut self, thread: os::JoinHandle) {
        // Filled where seen empty just before, so nothing held is let go of: after the spawn the
        // compiler cannot always see the slot is still empty, and an assignment kept the call
        // that lets an old thread go.
        let None = self.thread else {
            return;
        };
        self.thread = Some(thread);
    }
}

wz_session_core::thin_fn! {
    /// A hold of the session for the pool, `None` where the session is going.
    pub(crate) struct HoldSession: Fn() -> Option<Reach>;
}

wz_session_core::thin_fn! {
    /// The set of an owner made for the session, `None` where the system made none, refused where
    /// the heap had no room for it.
    pub(crate) struct MakeSet: Fn() -> Result<Option<AnySet>, HeapRefused>;
}

/// A session as the pool reaches it: the word it names itself by (`session`), its record of
/// owners, which holds its seat in the pool (`owners`), what holds it for the pool while it is in
/// the pool's list (`reach`), and what makes the set of an owner made for it (`made`).
#[derive(Clone, Copy)]
pub(crate) struct SessionReach<'a> {
    pub(crate) session: usize,
    pub(crate) owners: &'a Owners,
    pub(crate) reach: HoldSession<'a>,
    pub(crate) made: MakeSet<'a>,
}

/// What the pool's lock holds, made with the pool by its first start ([`OwnerPool::lay`]).
struct State {
    /// Each place's thread, as many places as the pool was laid with.
    slots: Block<[Slot]>,
    /// The first session in the pool's list (`PoolSeat`), held by it.
    head: Option<Reach>,
    /// How many sessions started a read in the pool and did not close (`PoolSeat::opened`).
    opened: usize,
}

/// The pool's lock held, with the pool it is of ([`OwnerPool::lock`]).
struct Locked {
    guard: os::MutexGuard<'static, State>,
    laid: &'static Laid,
}

impl Locked {
    /// Tell every thread waiting for a change of the pool (`OwnerPool::reclaim`).
    fn changed(&self) {
        self.laid.changed.get().notify_all();
    }

    /// Wait for a change of the pool, the lock let go of meanwhile.
    #[cfg(not(feature = "task-deadlines"))]
    fn wait_changed(self) -> Self {
        let Self { guard, laid } = self;
        Self {
            guard: laid.changed.get().wait(guard),
            laid,
        }
    }

    /// [`Self::wait_changed`] until `by` at the latest.
    #[cfg(feature = "task-deadlines")]
    fn wait_changed_by(self, by: &super::StopBy) -> Self {
        let Self { guard, laid } = self;
        Self {
            guard: super::wait_by(laid.changed.get(), guard, by),
            laid,
        }
    }
}

impl core::ops::Deref for Locked {
    type Target = State;

    fn deref(&self) -> &State {
        &self.guard
    }
}

impl core::ops::DerefMut for Locked {
    fn deref_mut(&mut self) -> &mut State {
        &mut self.guard
    }
}

/// What the process's runtime variable was read as ([`OwnerPool::configure`]): `Unread` a zero
/// byte, so the pool's initial value holds no other.
#[derive(Clone, Copy)]
#[repr(u8)]
enum EnvironmentRead {
    Unread = 0,
    Read(Result<(), RuntimeVariableRefused>) = 1,
}

/// A session's run as an owner names it past the pool's lock: its place (`PoolSeat::place`), its
/// number, and a hold of the session.
struct HeldRun {
    place: usize,
    run: usize,
    reach: Reach,
}

/// The faces an owner keeps of one session's run.
struct Entry {
    of: HeldRun,
    session: usize,
    base: usize,
    mine: OwnedRun,
    over: bool,
}

/// What an owner keeps across its turns (`OwnerPool::owner_turn`), whatever runs them: the
/// faces of the session it serves, what its last wait found, the share it last read, and what it saw of the
/// others' turns.
struct OwnerLoop {
    me: usize,
    entries: Vec<Entry>,
    keys: [usize; OWNED_KEYS],
    found: usize,
    share: Option<u32>,
    seen: [Seen; MOST_OWNERS],
    spin: SpinGate,
}

impl OwnerLoop {
    fn new(me: usize) -> Self {
        Self {
            me,
            entries: Vec::new(),
            keys: [0; OWNED_KEYS],
            found: 0,
            share: None,
            seen: [Seen::default(); MOST_OWNERS],
            spin: SpinGate::default(),
        }
    }
}

/// An owner of the pool turned by a driver of an executor (`OwnerPool::drive_owners`): each turn
/// is the turn its thread would make, followed by the wait on its set bounded at nothing for what
/// the driver's wait found, and names the set for the driver's next wait. Dropped before it
/// ended, it gives its faces back (`OwnerPool::abandon`).
#[cfg(feature = "driven-reader")]
struct PoolOwner {
    pool: &'static OwnerPool,
    owner: OwnerLoop,
    /// Whether a turn was made, after which each turn begins by taking what the wait found.
    turned: bool,
    ended: bool,
}

#[cfg(feature = "driven-reader")]
impl DrivenOwner for PoolOwner {
    fn turn(&mut self, waits: &mut Vec<DriveHandle>) -> DrivenTurn {
        waits.clear();
        let (pool, me) = (self.pool, self.owner.me);
        if self.ended {
            return DrivenTurn::Stopped;
        }
        let Some(set) = pool.set(me) else {
            self.ended = pool.end(me, true);
            return DrivenTurn::Stopped;
        };
        // The thread of the turn is the owner's for the turn, so a stop or a mark made by a
        // callback in it finds its owner (`OwnerPool::reclaim`, `OwnerPool::block_here`).
        let here = os::current_word();
        let word = pool.place(me).map(|place| &place.word);
        if let Some(word) = word {
            word.store(here, Ordering::Release);
        }
        if self.turned {
            self.owner.found = set.wait(&mut self.owner.keys, 0);
        }
        self.turned = true;
        let Some(ms) = pool.owner_turn(&mut self.owner, set) else {
            // Its end let go of the word and the place, which another owner may hold already.
            self.ended = true;
            return DrivenTurn::Stopped;
        };
        if let Some(word) = word {
            let _ = word.compare_exchange(here, 0, Ordering::AcqRel, Ordering::Acquire);
        }
        waits.push(
            set.handle()
                .map_or(DriveHandle::Unnamed, |handle| DriveHandle::Set { handle }),
        );
        DrivenTurn::Wait { ms }
    }
}

#[cfg(feature = "driven-reader")]
impl Drop for PoolOwner {
    fn drop(&mut self) {
        if !self.ended {
            self.pool.abandon(&mut self.owner);
        }
    }
}

// An owner lets go of a session's entry once its faces left it, given back or taken from it: a wait it
// counted for them ends there, as its next turn of them would end it.
#[cfg(test)]
impl Drop for Entry {
    fn drop(&mut self) {
        if self.mine.waiting {
            self.of.reach.wait_ended();
        }
    }
}

/// The owners of faces of the sessions that give theirs to it ([`PROCESS`] in a program; a test
/// may give a session one of its own): what a program states before any start, and the pool
/// itself, laid by the first start that gives faces to it ([`Laid`]).
pub(crate) struct OwnerPool {
    /// The pool laid by the first start (`Self::lay`), null before it: a box leaked once, never
    /// moved, and freed only as a library's image is unloaded (`Self::let_go`).
    laid: AtomicPtr<Laid>,
    /// The width the program named, `0` for none.
    named: AtomicUsize,
    /// What starts an owner where a driver of an executor turns the pool's owners
    /// (`Self::drive_owners`): a box leaked once, null while each owner is a thread of its own.
    #[cfg(feature = "driven-reader")]
    driver: AtomicPtr<OwnerStart>,
    /// The width the process's runtime variable named (`runtime_variable`), `0` for none.
    configured: AtomicUsize,
    /// How long an owner's wait looks for its faces' input awake before it sleeps, in
    /// nanoseconds (`Self::set_read_spin`), `0` for one that sleeps at once.
    read_spin_ns: AtomicU64,
    /// What the variable was read as, once for the pool: `None` until it is read.
    environment: os::StaticMutex<EnvironmentRead>,
    /// Whether the pool's threads are refused, as a host out of threads refuses them.
    #[cfg(test)]
    refuse_threads: AtomicBool,
    /// Whether the heap refuses the next row an owner takes in.
    #[cfg(test)]
    refuse_row: AtomicBool,
}

/// The pool as its first start laid it (`OwnerPool::lay`): its lock and as many places as the
/// width at that start, none past it.
struct Laid {
    state: os::StaticMutex<State>,
    /// Told when a session's run lets go of faces, which a stop waits on.
    changed: os::StaticCondvar,
    places: Block<[Place]>,
}

/// An owner's place in the pool, read with no lock.
struct Place {
    /// The owner's set, made with its first thread and kept with the pool, so a wake reaches it
    /// with no lock: a block leaked once, never moved, and freed with the pool alone.
    set: AtomicPtr<AnySet>,
    /// Whether the owner's thread runs.
    live: AtomicBool,
    /// Moved at every change of the owner's share, which the owner reads its share again at.
    share: AtomicU32,
    /// The owner's turns, odd while it is in one. Like a share's count, read only for having
    /// moved between two looks a wait apart, which no count wraps 32 bits within.
    turns: AtomicU32,
    /// The session the owner serves, whose faces alone it holds and whose calls alone it makes, `0`
    /// for none. Written under the pool's lock, never while the owner is in a turn, which begins under
    /// it too (`OwnerPool::begins`): read in a turn of the owner, it is the session of the turn.
    serves: AtomicUsize,
    /// Whether the turn the owner is in, or the last it was in, was `OwnerPool::shed`: the owner is
    /// given no face until its next turn. Written under the pool's lock.
    shed: AtomicBool,
    /// Whether a callback in the owner's turn marked it blocked (`OwnerPool::block_here`).
    #[cfg(any(test, feature = "callback-waits", wz_leaves_answers, wz_replies_wait))]
    blocked: AtomicBool,
    /// The owner's thread as a word (`os::current_word`).
    word: AtomicUsize,
    /// Whether the owner was made for the driver and not yet handed to it, which is done with the
    /// pool's lock let go of (`OwnerPool::start_made`).
    #[cfg(feature = "driven-reader")]
    made: AtomicBool,
}

impl Laid {
    /// The pool's lock.
    fn lock(&'static self) -> Locked {
        Locked {
            guard: self.state.get().lock(),
            laid: self,
        }
    }
}

impl Place {
    /// Have the owner's waits be on `set` for as long as the pool stands, or the heap's refusal of
    /// the block it is kept in, which lets it go.
    fn keep(&self, set: AnySet) -> Result<(), HeapRefused> {
        let set = Block::try_new(set).map_err(|_| HeapRefused)?;
        self.set
            .store(Block::into_raw(set).as_ptr(), Ordering::Release);
        Ok(())
    }

    /// No owner.
    const fn new() -> Self {
        Self {
            set: AtomicPtr::new(core::ptr::null_mut()),
            live: AtomicBool::new(false),
            share: AtomicU32::new(0),
            turns: AtomicU32::new(0),
            serves: AtomicUsize::new(0),
            shed: AtomicBool::new(false),
            #[cfg(any(test, feature = "callback-waits", wz_leaves_answers, wz_replies_wait))]
            blocked: AtomicBool::new(false),
            word: AtomicUsize::new(0),
            #[cfg(feature = "driven-reader")]
            made: AtomicBool::new(false),
        }
    }
}

/// What a driver of an executor starts an owner of the pool with, each owner turned by it
/// (`OwnerPool::drive_owners`).
#[cfg(feature = "driven-reader")]
pub(crate) type OwnerStart = Box<dyn Fn(Box<dyn DrivenOwner>) + Send + Sync>;

/// Who makes the calls a session's seat left owed (`OwnerPool::caller`).
enum Caller {
    /// This owner, in no turn.
    Idle(usize),
    /// An owner of the session's in a turn, once it ends.
    InTurn,
    /// The session's seat, no owner being left to.
    Seat,
}

/// What an owner began (`OwnerPool::begins`).
enum Begun {
    /// Nothing: its share moved, and is read again first.
    Moved,
    /// A turn of the calls the session held here is owed.
    Calls(Reach),
    /// A turn of the faces it holds.
    Faces,
    /// Nothing: it holds no face, and is owed no call.
    Nothing,
}

/// The process's pool, which every session gives its faces to.
pub(crate) static PROCESS: OwnerPool = OwnerPool::new();

/// What the calling thread is to a wait it is about to make (`OwnerPool::mark_here`).
#[cfg(any(test, feature = "callback-waits", wz_replies_wait))]
pub(crate) enum Marking {
    /// An owner in a turn, marked blocked for as long as the mark is held.
    Marked(Blocked),
    /// An owner a wait further up the thread's stack marked already.
    MarkedAlready,
    /// No owner in a turn.
    NoOwner,
    /// An owner that would hold the last of the receive buffers its session's links share.
    LastBuffer,
}

/// An owner's turn marked blocked by a callback (`OwnerPool::mark_here`), the mark let go of
/// with it.
#[cfg(any(test, feature = "callback-waits", wz_leaves_answers, wz_replies_wait))]
#[must_use = "the owner is marked blocked only while the mark is held"]
pub(crate) struct Blocked {
    pool: &'static OwnerPool,
    member: usize,
}

#[cfg(any(test, feature = "callback-waits", wz_leaves_answers, wz_replies_wait))]
impl Drop for Blocked {
    fn drop(&mut self) {
        if let Some(blocked) = self.pool.place(self.member).map(|place| &place.blocked) {
            blocked.store(false, Ordering::Release);
        }
    }
}

impl OwnerPool {
    /// No owner and no face.
    pub(crate) const fn new() -> Self {
        Self {
            laid: AtomicPtr::new(core::ptr::null_mut()),
            named: AtomicUsize::new(0),
            #[cfg(feature = "driven-reader")]
            driver: AtomicPtr::new(core::ptr::null_mut()),
            configured: AtomicUsize::new(0),
            read_spin_ns: AtomicU64::new(0),
            environment: os::StaticMutex::new(EnvironmentRead::Unread),
            #[cfg(test)]
            refuse_threads: AtomicBool::new(false),
            #[cfg(test)]
            refuse_row: AtomicBool::new(false),
        }
    }

    /// Have every owner made from here on turned by the driver `start` hands it to
    /// ([`DrivenOwner`]), in place of a thread of its own: a program whose executor runs the
    /// receive work, as upstream's receive runtime runs every link's receive task. Kept for the
    /// process; `false` where a driver turns the pool already, which is kept, and an owner made
    /// already stays a thread until it ends.
    #[cfg(feature = "driven-reader")]
    pub(crate) fn drive_owners(&self, start: OwnerStart) -> bool {
        let leaked = Box::into_raw(Box::new(start));
        let kept = self.driver.compare_exchange(
            core::ptr::null_mut(),
            leaked,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        if kept.is_err() {
            // SAFETY: the box made above, which no other thread has seen.
            drop(unsafe { Box::from_raw(leaked) });
        }
        kept.is_ok()
    }

    /// The driver the pool's owners are handed to, where one was installed.
    #[cfg(feature = "driven-reader")]
    fn driver_start(&self) -> Option<&OwnerStart> {
        // SAFETY: a driver placed here is a box leaked for the rest of the process
        // (`Self::drive_owners`), never freed nor moved.
        unsafe { self.driver.load(Ordering::Acquire).as_ref() }
    }

    /// Hand each owner made for the driver (`Self::spawn`) to it, the pool's lock let go of.
    #[cfg(feature = "driven-reader")]
    fn start_made(&'static self) {
        let Some(start) = self.driver_start() else {
            return;
        };
        for (member, place) in self.places().iter().enumerate() {
            if place.made.swap(false, Ordering::AcqRel) {
                start(Box::new(PoolOwner {
                    pool: self,
                    owner: OwnerLoop::new(member),
                    turned: false,
                    ended: false,
                }));
            }
        }
    }

    /// The owner `owner`, turned by a driver, goes before it ended (its executor went): given no
    /// face more, every face it holds given back to its session's seat, and its place free again.
    #[cfg(feature = "driven-reader")]
    fn abandon(&'static self, owner: &mut OwnerLoop) {
        let me = owner.me;
        {
            // Under the pool's lock, so a give either chose the owner before, and `sync` reads its
            // face, or sees it gone and chooses another.
            let _state = self.lock();
            if let Some(live) = self.place(me).map(|place| &place.live) {
                live.store(false, Ordering::Release);
            }
        }
        self.sync(me, &mut owner.entries);
        for entry in owner.entries.iter_mut() {
            self.leave(me, entry, |_| true);
        }
        owner.entries.clear();
        self.end(me, true);
    }

    /// Name how wide the pool is from here on, before what the runtime variable names, `None` to
    /// leave it to that and else to [`super::READ_TEAM`] (`Self::width`): owners made already
    /// past a narrower width are given no face more. A width past the pool's places
    /// (`Self::most`: the build's before the first start, the ones it laid after) is refused and
    /// the width named before is kept. A width that changes is told to the owners running: one
    /// holding no face waits until it is told, and once wider it watches the turns of the others
    /// again.
    pub(crate) fn name(&self, owners: Option<NonZeroUsize>) -> Result<(), super::ReadTeamRefused> {
        let named = owners.map_or(0, NonZeroUsize::get);
        let most = self.most();
        if named > most {
            return Err(super::ReadTeamRefused { named, most });
        }
        if self.named.swap(named, Ordering::Relaxed) != named {
            for member in (0..self.places().len()).filter(|&member| self.alive(member)) {
                self.tell(member);
            }
        }
        Ok(())
    }

    /// Have each owner's thread look for its faces' input awake for up to `budget` before a wait
    /// sleeps, where its last looks found some (`SpinGate`), so what a peer answers within it
    /// is read by a processor that did not go idle. Zero, which the pool begins at, has every
    /// wait sleep at once.
    pub(crate) fn set_read_spin(&self, budget: Duration) {
        let ns = u64::try_from(budget.as_nanos()).unwrap_or(u64::MAX);
        self.read_spin_ns.store(ns, Ordering::Relaxed);
    }

    /// How many owners the pool makes at most: as many as the program named; else, where a driver
    /// turns the owners (`Self::drive_owners`), the most: an owner is then a task of the driver's
    /// executor, whose workers bound how many turn at once, so each face is an owner of its own as
    /// long as there are places, as upstream's receive task of each link is a task of its own, and
    /// no two faces wait on one owner's callback; else as the runtime variable named
    /// ([`Self::configure`]); else [`super::READ_TEAM`], whatever the host's CPUs, as upstream's
    /// runtime takes the worker count its configuration names and otherwise its default
    /// (`commons/zenoh-runtime/src/lib.rs` @ `#[param(worker_threads = 2)]`). Never past the
    /// places (`Self::most`): a count past them is refused where it is named (`Self::name`,
    /// `Self::configure`), and the driver's most is the places the first start laid.
    pub(crate) fn width(&self) -> usize {
        let width = match self.named.load(Ordering::Relaxed) {
            #[cfg(feature = "driven-reader")]
            0 if self.driver_start().is_some() => MOST_OWNERS,
            0 => match self.configured.load(Ordering::Relaxed) {
                0 => super::READ_TEAM,
                configured => configured,
            },
            named => named,
        };
        width.min(self.most())
    }

    /// Read what the runtime variable names once for the pool, with `read`, and keep it: its count
    /// is the width from here on where the program names none, and its refusal is the answer to
    /// every call from here on, as upstream's runtimes, read once, panic at every use past a text
    /// they cannot read. A count past the pool's places is such a refusal
    /// ([`RuntimeVariableRefused::PastPlaces`]). `read` is not called once the variable was read.
    pub(crate) fn configure(
        &'static self,
        read: impl FnOnce() -> Result<Option<NonZeroUsize>, RuntimeVariableRefused>,
    ) -> Result<(), RuntimeVariableRefused> {
        let mut environment = self.environment.get().lock();
        if let EnvironmentRead::Read(read) = *environment {
            return read;
        }
        let read = read().and_then(|count| {
            let workers = count.map_or(0, NonZeroUsize::get);
            let most = self.most();
            if workers > most {
                return Err(RuntimeVariableRefused::PastPlaces { workers, most });
            }
            self.configured.store(workers, Ordering::Relaxed);
            Ok(())
        });
        *environment = EnvironmentRead::Read(read);
        read
    }

    /// The pool's lock, `None` before its first start laid it.
    fn lock(&self) -> Option<Locked> {
        self.laid().map(Laid::lock)
    }

    /// The pool laid by its first start, `None` before it.
    fn laid(&self) -> Option<&'static Laid> {
        // SAFETY: a pool placed here is a block leaked for the rest of the process (`Self::lay`),
        // never freed nor moved.
        unsafe { self.laid.load(Ordering::Acquire).as_ref() }
    }

    /// The places the pool was laid with, none before its first start.
    fn places(&self) -> &'static [Place] {
        match self.laid() {
            Some(laid) => &laid.places,
            None => &[],
        }
    }

    /// The place of the owner `member`, `None` past the places laid.
    fn place(&self, member: usize) -> Option<&'static Place> {
        self.places().get(member)
    }

    /// The most owners a width may name: the build's places before the first start, the places
    /// that start laid after it.
    fn most(&self) -> usize {
        self.laid().map_or(MOST_OWNERS, |laid| laid.places.len())
    }

    /// The pool, laid where this is its first start: as many places as the width resolves to
    /// now (`Self::width`), made in one open and kept for the process, as upstream's runtime pool
    /// is a static made at its first use
    /// (`commons/zenoh-runtime/src/lib.rs` @ `pub static ref ZRUNTIME_POOL: ZRuntimePool = ZRuntimePool::new();`).
    /// A start beside it that laid one first has its own let go of, unused. `None`, with nothing
    /// laid or kept, where the heap has no room for it.
    fn lay(&self) -> Option<&'static Laid> {
        if let Some(laid) = self.laid() {
            return Some(laid);
        }
        let width = self.width();
        let made = Block::try_new(Laid {
            state: os::StaticMutex::new(State {
                slots: Block::try_from_fn(width, |_| Slot::new())?,
                head: None,
                opened: 0,
            }),
            changed: os::StaticCondvar::new(),
            places: Block::try_from_fn(width, |_| Place::new())?,
        })
        .ok()?;
        let made = Block::into_raw(made);
        Some(
            match self.laid.compare_exchange(
                core::ptr::null_mut(),
                made.as_ptr(),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                // SAFETY: the block made above, leaked from here for the rest of the process.
                Ok(_) => unsafe { made.as_ref() },
                Err(first) => {
                    // SAFETY: the block made above, which no other thread has seen.
                    drop(unsafe { Block::from_raw(made) });
                    // SAFETY: as `Self::laid`: a pool another start placed and leaked.
                    unsafe { &*first }
                }
            },
        )
    }

    /// Give back what the pool keeps for the process: the places its first start laid, with each
    /// owner's set, and the driver's start. The pool is then as no one used it, but for the widths
    /// named.
    ///
    /// # Safety
    /// No owner's thread runs and no driver holds an owner, no session gives a face to the pool,
    /// and nothing reached through the pool before is read after: the library's image is being
    /// unloaded, or the pool is a test's.
    #[cfg(any(windows, all(test, feature = "std")))]
    pub(crate) unsafe fn let_go(&self) {
        let laid = self.laid.swap(core::ptr::null_mut(), Ordering::AcqRel);
        if let Some(laid) = NonNull::new(laid) {
            // SAFETY: the block `Self::lay` leaked, dropped once: the pool names it no more, and no
            // other thread holds it (the caller's contract).
            let laid = unsafe { Block::from_raw(laid) };
            for place in laid.places.iter() {
                let set = place.set.swap(core::ptr::null_mut(), Ordering::AcqRel);
                if let Some(set) = NonNull::new(set) {
                    // SAFETY: the block `Place::keep` leaked, dropped once, as above.
                    drop(unsafe { Block::from_raw(set) });
                }
            }
        }
        #[cfg(feature = "driven-reader")]
        {
            let start = self.driver.swap(core::ptr::null_mut(), Ordering::AcqRel);
            if !start.is_null() {
                // SAFETY: the box `Self::drive_owners` leaked, dropped once, as above.
                drop(unsafe { Box::from_raw(start) });
            }
        }
    }

    /// [`Self::configure`] from the process's environment, which the first open of the process
    /// reads.
    pub(crate) fn configure_from_environment(&'static self) -> Result<(), RuntimeVariableRefused> {
        self.configure(|| {
            wz_host_sync::env_var(runtime_variable::NAME, runtime_variable::receive_workers)
        })
    }

    /// How many owners' threads run.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn owners_now(&self) -> usize {
        self.places()
            .iter()
            .filter(|place| place.live.load(Ordering::Acquire))
            .count()
    }

    /// How many owners hold a face of `session`.
    // Read by the tests of the host's threads alone (`tests::listen_host`, `tests::host_group`),
    // built where they are.
    #[cfg(all(test, any(wz_host_listen_tests, wz_host_group_path_tests)))]
    pub(crate) fn holding(&'static self, session: usize) -> usize {
        let Some(state) = self.lock() else {
            return 0;
        };
        let holding = holders(&state, |of, _| of == session);
        holding.iter().filter(|&&holds| holds).count()
    }

    /// How many sessions the owner whose turn the calling thread is in holds a face of, `None` on a
    /// thread in no owner's turn.
    // Read by the listening host's tests alone (`tests::listen_host`), built where they are.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable"
    ))]
    pub(crate) fn sessions_held_here(&'static self) -> Option<usize> {
        let me = self.turn_here()?;
        let state = self.lock()?;
        let held = seated(&state)
            .filter(|(_, seat)| holders(&state, |of, _| of == seat.session).get(me) == Some(&true));
        Some(held.count())
    }

    /// Refuse the pool's threads from here on, or give them again.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn refuse_threads(&self, refused: bool) {
        self.refuse_threads.store(refused, Ordering::Relaxed);
    }

    /// Whether the heap has room for the row an owner takes in, as a test has it.
    #[cfg(test)]
    fn row_room(&self) -> bool {
        !self.refuse_row.swap(false, Ordering::Relaxed)
    }

    /// The set of the owner `member`, once one was made.
    fn set(&self, member: usize) -> Option<&AnySet> {
        let at = self
            .place(member)
            .map(|place| &place.set)?
            .load(Ordering::Acquire);
        // SAFETY: a set placed here is a block leaked for the rest of the process (`Place::keep`),
        // never freed nor moved, and a set is reached from any thread.
        unsafe { at.as_ref() }
    }

    /// Whether the owner `member` is in a turn now.
    fn in_turn(&self, member: usize) -> bool {
        self.place(member)
            .map(|place| &place.turns)
            .is_some_and(|turns| turns.load(Ordering::Acquire) % 2 == 1)
    }

    /// Whether the owner `member`'s thread runs.
    fn alive(&self, member: usize) -> bool {
        self.place(member)
            .map(|place| &place.live)
            .is_some_and(|live| live.load(Ordering::Acquire))
    }

    /// The clock of `session`, a session whose faces the pool holds, read with the pool's lock let
    /// go of: the clock its timers read, so a pool the program's time base moves judges a turn on
    /// it. `None` for no session or one that left the pool.
    fn session_now_us(&'static self, session: usize) -> Option<u64> {
        if session == 0 {
            return None;
        }
        let reach = {
            let state = self.lock()?;
            seated(&state)
                .find(|(_, seat)| seat.session == session)
                .map(|(reach, _)| reach.clone())?
        };
        Some(reach.now_us())
    }

    /// Whether the owner `member` is in a turn that was `Self::shed`: no face is given to it, and no
    /// call waits for it.
    fn is_shed(&self, member: usize) -> bool {
        self.in_turn(member)
            && self
                .place(member)
                .is_some_and(|place| place.shed.load(Ordering::Acquire))
    }

    /// The session the owner `member` serves (`Place::serves`), `0` for none.
    fn serves(&self, member: usize) -> usize {
        self.place(member)
            .map_or(0, |place| place.serves.load(Ordering::Acquire))
    }

    /// The owner whose turn the calling thread is in.
    fn turn_here(&self) -> Option<usize> {
        let here = os::current_word();
        (0..self.places().len()).find(|&member| {
            self.alive(member)
                && self.in_turn(member)
                && self
                    .place(member)
                    .is_some_and(|place| place.word.load(Ordering::Acquire) == here)
        })
    }

    /// Mark the calling thread's owner, in a turn, blocked until the mark is let go of: its other
    /// faces go back to its session's seat at once (`Self::shed`), which gives them to another owner
    /// or reads them itself, so any owner may wait. Refused, under the pool's lock, to the wait that
    /// would hold the last of the receive buffers the links of the turn's session share, since every
    /// buffer of theirs a waiting callback was read into stays held through its wait.
    #[cfg(any(test, feature = "callback-waits", wz_replies_wait))]
    pub(crate) fn mark_here(&'static self) -> Marking {
        let Some(me) = self.turn_here() else {
            return Marking::NoOwner;
        };
        let Some(state) = self.lock() else {
            return Marking::NoOwner;
        };
        if self.blocked(me) {
            return Marking::MarkedAlready;
        }
        let session = self.serves(me);
        if let Some(buffers) = shared_by(&state, session) {
            let waiting = (0..self.places().len())
                .filter(|&member| self.blocked(member) && self.serves(member) == session)
                .count();
            if waiting >= buffers.saturating_sub(1) {
                return Marking::LastBuffer;
            }
        }
        Marking::Marked(self.marked(state, me))
    }

    /// Whether a callback in the owner `member`'s turn marked it blocked.
    #[cfg(any(test, feature = "callback-waits", wz_leaves_answers, wz_replies_wait))]
    fn blocked(&self, member: usize) -> bool {
        self.place(member)
            .is_some_and(|place| place.blocked.load(Ordering::Acquire))
    }

    /// The mark of the owner `me`, in a turn on the calling thread, which lets go of the faces it is in
    /// no turn of (`Self::shed`), under the pool's lock `state` until they are the seat's.
    #[cfg(any(test, feature = "callback-waits", wz_leaves_answers, wz_replies_wait))]
    fn marked(&'static self, state: Locked, me: usize) -> Blocked {
        if let Some(place) = self.place(me) {
            place.blocked.store(true, Ordering::Release);
        }
        self.shed(state, me);
        Blocked {
            pool: self,
            member: me,
        }
    }

    /// [`Self::mark_here`] for a callback of the program's, a refusal named with how many may wait.
    #[cfg(any(test, feature = "callback-waits"))]
    pub(crate) fn block_here(&'static self) -> CallbackWait {
        match self.mark_here() {
            Marking::Marked(held) => CallbackWait::Marked(BlockedOwner { _held: held }),
            Marking::MarkedAlready => CallbackWait::MarkedAlready,
            Marking::NoOwner => CallbackWait::NoOwner,
            Marking::LastBuffer => {
                let shared = self
                    .turn_here()
                    .zip(self.lock())
                    .and_then(|(me, state)| shared_by(&state, self.serves(me)));
                CallbackWait::Refused(CallbackWaitRefused::ReceiveBuffers {
                    waits: shared.unwrap_or_default().saturating_sub(1),
                })
            }
        }
    }

    /// Mark the calling thread's owner blocked while it makes calls that hold no link's read and no
    /// receive buffer (`Session::hand_what_waited`), so its faces go back to the seat at once. `None`
    /// where the thread is no owner in a turn or is marked already.
    #[cfg(wz_leaves_answers)]
    pub(crate) fn hand_on_here(&'static self) -> Option<Blocked> {
        let me = self.turn_here()?;
        let state = self.lock()?;
        (!self.blocked(me)).then(|| self.marked(state, me))
    }

    /// Have an owner make the calls the seat of `of`'s session left noted in its record
    /// (`Owners::owe`),
    /// in a turn of that session, as upstream's network runtime makes a get's end on a worker of
    /// its own, beside the acceptor
    /// (`zenoh/src/api/session.rs` @ `tracing::debug!("Timeout on query {}! Send error and close.", qid);`):
    /// an owner not in a turn that serves the session, or none, is woken to make them; where every owner
    /// of the session is in one, every owner is woken, the first of the session's whose turn ends makes
    /// them, and the others look at the turns until then (`Self::shed_stuck`). A session owed already and
    /// not yet taken is owed once. `of`'s `reach` holds the session until they are made. `false` where
    /// no owner is left for them (`Self::caller`): the seat makes them.
    pub(crate) fn owe(&'static self, of: SessionReach<'_>) -> bool {
        let SessionReach {
            session,
            owners,
            reach,
            ..
        } = of;
        let Some(mut state) = self.lock() else {
            return false;
        };
        let caller = self.caller(session);
        if matches!(caller, Caller::Seat) {
            return false;
        }
        if !owners.seat(&state).owed {
            if !owners.seat(&state).linked {
                let Some(reach) = reach.call() else {
                    return false;
                };
                link(&mut state, reach, session);
            }
            owners.seat_mut(&mut state).owed = true;
        }
        self.bind(&caller, session);
        drop(state);
        match caller {
            Caller::Idle(member) => self.wake(member),
            Caller::InTurn | Caller::Seat => {
                for member in (0..self.places().len()).filter(|&member| self.alive(member)) {
                    self.wake(member);
                }
            }
        }
        true
    }

    /// Who makes the calls owed of `session`, asked under the pool's lock: an owner in no turn that
    /// serves the session, or none; else one of the session's whose turn is not `Self::shed`, once it
    /// ends; else the session's seat.
    fn caller(&self, session: usize) -> Caller {
        let running = || (0..self.places().len()).filter(|&member| self.alive(member));
        let idle = running()
            .filter(|&member| !self.in_turn(member))
            .filter(|&member| matches!(self.serves(member), of if of == session || of == 0))
            // One of the session's own first: the others stay free.
            .min_by_key(|&member| self.serves(member) != session);
        if let Some(member) = idle {
            return Caller::Idle(member);
        }
        if running().any(|member| self.serves(member) == session && !self.is_shed(member)) {
            return Caller::InTurn;
        }
        Caller::Seat
    }

    /// The idle owner `caller` names serves `session` from here on, under the pool's lock.
    fn bind(&self, caller: &Caller, session: usize) {
        if let Caller::Idle(member) = *caller {
            self.serve(member, session);
        }
    }

    /// The owner `member`, in no turn, serves `session` from here on, under the pool's lock.
    fn serve(&self, member: usize, session: usize) {
        if let Some(place) = self.place(member) {
            place.serves.store(session, Ordering::Release);
        }
    }

    /// Begin a turn of the owner `me`, which read its share as `share` last, under the lock an owe, a
    /// give and a stop find an owner by: the calls its session is owed (`Self::owe`) where it `made` none
    /// in this turn of its loop, else a turn of its `faces`, where it has any. Nothing is begun where the
    /// share moved since: a give may have it serve another session (`Self::give`). Begun after the lock,
    /// an owe between the two woke this owner alone, and its call waited for whatever callback the turn
    /// went into. Calls owed again since it made some, the wake for them spent on this owner, go to
    /// another that is free. With it, whether a call is owed still.
    fn begins(&'static self, me: usize, share: u32, made: bool, faces: bool) -> (Begun, bool) {
        let (Some(mut state), Some(place)) = (self.lock(), self.place(me)) else {
            return (Begun::Nothing, false);
        };
        if place.share.load(Ordering::Acquire) != share {
            return (Begun::Moved, false);
        }
        let session = self.serves(me);
        let (mut mine, mut again, mut owed) = (None, false, false);
        for (reach, seat) in seated(&state).filter(|(_, seat)| seat.owed) {
            owed = true;
            if seat.session == session {
                again = made;
                mine = (!made).then(|| reach.clone());
            }
        }
        if let Some(reach) = mine {
            self.turn_begins(place);
            let seat = reach.owners().seat_mut(&mut state);
            seat.owed = false;
            if let Some(making) = seat.making.get_mut(me) {
                *making = true;
            }
            return (Begun::Calls(reach), owed);
        }
        if !faces {
            return (Begun::Nothing, owed);
        }
        self.turn_begins(place);
        let other = again.then(|| self.caller(session));
        if let Some(other) = &other {
            self.bind(other, session);
        }
        drop(state);
        if let Some(Caller::Idle(other)) = other {
            self.wake(other);
        }
        (Begun::Faces, owed)
    }

    /// The owner `me` made the calls of the session `reach` holds it took (`Self::begins`):
    /// a stop that waits for them told, and the session let go of by the list where it needs no
    /// place in it any more.
    fn owed_made(&'static self, me: usize, reach: &Reach) {
        if let Some(mut state) = self.lock() {
            if let Some(making) = reach.owners().seat_mut(&mut state).making.get_mut(me) {
                *making = false;
            }
            state.changed();
        }
        self.release_unneeded();
    }

    /// Let the sessions the list holds and needs no more go, one at a time with the pool's lock
    /// let go of: the last holder of a session drops its engine.
    fn release_unneeded(&'static self) {
        while let Some(gone) = self.unlink_one() {
            drop(gone);
        }
    }

    /// The first session in the list that needs no place in it, taken out of it, with the list's
    /// hold of it.
    fn unlink_one(&'static self) -> Option<Reach> {
        let mut state = self.lock()?;
        unlink_unneeded(&mut state)
    }

    /// Tell the owner `member` its share changed, and end its wait.
    fn tell(&self, member: usize) {
        self.move_share(member);
        self.wake(member);
    }

    /// The share of the owner `member` changed, which it reads at its next turn.
    fn move_share(&self, member: usize) {
        if let Some(shares) = self.place(member).map(|place| &place.share) {
            shares.fetch_add(1, Ordering::Release);
        }
    }

    /// End the wait of the owner `member`: what was armed for one of its faces from another thread
    /// is read once the wait ends.
    pub(crate) fn wake(&self, member: usize) {
        if let Some(set) = self.set(member) {
            set.wake();
        }
    }

    /// End the waits of every owner holding a face of `session`: what ends their turns (its close,
    /// its links' end) is read by each once its wait ends.
    pub(crate) fn wake_session(&'static self, session: usize) {
        let Some(state) = self.lock() else {
            return;
        };
        let holding = holders(&state, |of, _| of == session);
        for (member, _) in holding.iter().enumerate().filter(|(_, &holds)| holds) {
            self.wake(member);
        }
    }

    /// Whether the calling thread is an owner in a turn of `session`, the one it serves: a stop of that
    /// session from it would wait for its own turn.
    pub(crate) fn turns_here(&self, session: usize) -> bool {
        self.turn_here()
            .is_some_and(|me| self.serves(me) == session)
    }

    /// Whether `Self::give` may find an owner for a face of `session`, read with no lock: one that serves
    /// the session, or none, or one of two that serve another. Asked before a give's locks are taken: a
    /// session more owners serve others than are left for reads its faces in its seat at every pass.
    pub(crate) fn may_own(&self, session: usize) -> bool {
        let running = || (0..self.places().len()).filter(|&member| self.alive(member));
        running().any(|member| match self.serves(member) {
            0 => true,
            of if of == session => !self.is_shed(member),
            of => running().any(|other| other > member && self.serves(other) == of),
        })
    }

    /// Give row `at` of the run `run` of `of`'s session to an owner of those the session's start made
    /// (`Self::open_owners`): of those that serve the session, or none, the one holding the fewest faces
    /// (`Self::choose`); else, for a session no owner serves, one another session gives up
    /// (`Self::spared`). The owner serves the session from here on, the row is marked its own and its share
    /// moved, at which it gives the faces of a session it served before back to that one's seat, takes the
    /// row in (`Self::sync`) and holds its link in
    /// its set at its first turn of it. It is not woken: the caller holds the face's read slot, and
    /// wakes it once it let go of that (`Session::give_owner`). `of`'s `reach` holds the session for the pool while one of its
    /// faces is owned. `false` where there is no such owner or the session has no place for the run
    /// (`seat_run`): the face stays with the seat.
    pub(crate) fn give(&'static self, of: SessionReach<'_>, run: usize, at: usize) -> bool {
        let SessionReach {
            session,
            owners,
            reach,
            ..
        } = of;
        let Some(mut state) = self.lock() else {
            return false;
        };
        let owner = self.choose(&state, session);
        let Some(member) = owner.or_else(|| self.spared(&state, session)) else {
            return false;
        };
        if !seat_run(&mut state, session, run, reach, owners) {
            return false;
        }
        self.serve(member, session);
        owners.give(at, RowOwner::new(member, run));
        // Under the lock a turn begins under, so the owner begins none before it read its share anew.
        self.move_share(member);
        true
    }

    /// The start of a read of `of`'s session that gives its faces to the pool: the session is
    /// counted among those the owners stand for, and each place within the width with no owner
    /// running is given one, its set made by `of`'s `made` where the place has none. No owner is
    /// made past the start. Refused where the heap has no room for the pool or an owner, or the
    /// host gives no thread or no set: the owners made before it are kept, the session is not
    /// counted, and the start is refused.
    pub(crate) fn open_owners(
        &'static self,
        of: SessionReach<'_>,
    ) -> Result<(), os::ThreadRefused> {
        let opened = self.open_held(of);
        #[cfg(feature = "driven-reader")]
        self.start_made();
        opened
    }

    /// [`Self::open_owners`] under the pool's lock: an owner made for a driver is handed to it
    /// after.
    fn open_held(&'static self, of: SessionReach<'_>) -> Result<(), os::ThreadRefused> {
        let laid = self.lay().ok_or(os::ThreadRefused::NoRoom)?;
        let mut state = laid.lock();
        let missing = (0..self.width())
            .filter(|&member| !self.alive(member))
            .count();
        for _ in 0..missing {
            self.spawn(&mut state, of.made)?;
        }
        if !of.owners.seat(&state).opened {
            of.owners.seat_mut(&mut state).opened = true;
            state.opened = state.opened.saturating_add(1);
        }
        Ok(())
    }

    /// The close of the session whose record is `owners`, after its faces came back
    /// (`Self::reclaim`): counted no more where its start was (`Self::open_owners`), and where it
    /// was the last the owners are told, each ending once it holds no face and owes no call
    /// (`Self::end`). A start meanwhile, under the same lock, keeps them.
    pub(crate) fn close_owners(&'static self, owners: &Owners) {
        let Some(mut state) = self.lock() else {
            return;
        };
        if !owners.seat(&state).opened {
            return;
        }
        owners.seat_mut(&mut state).opened = false;
        state.opened = state.opened.saturating_sub(1);
        let last = state.opened == 0;
        drop(state);
        if last {
            for member in (0..self.places().len()).filter(|&member| self.alive(member)) {
                self.tell(member);
            }
        }
    }

    /// The owner a face of `session` goes to: of those running that serve it, in no turn that was
    /// `Self::shed`, and those that serve none, the one holding the fewest faces, those within the width
    /// first.
    fn choose(&self, state: &State, session: usize) -> Option<usize> {
        let width = self.width();
        // Counted from the marks at each give, which a face is given once in its run.
        let held = held_counts(state);
        let faces = |member: usize| held.get(member).copied().unwrap_or(0);
        (0..self.places().len())
            .filter(|&member| self.alive(member))
            .filter(|&member| match self.serves(member) {
                0 => true,
                of => of == session && !self.is_shed(member),
            })
            .min_by_key(|&member| (member >= width, faces(member)))
    }

    /// The owner another session gives up to `session`, which none serves: in no turn, beside another of
    /// that session's whose turn is not `Self::shed`, the one holding the fewest faces. None of a session
    /// owed calls, whose wake may have been this owner's (`Self::owe`).
    fn spared(&self, state: &State, session: usize) -> Option<usize> {
        let running = || (0..self.places().len()).filter(|&member| self.alive(member));
        if running().any(|member| self.serves(member) == session) {
            return None;
        }
        let held = held_counts(state);
        running()
            .filter(|&member| {
                let of = self.serves(member);
                !self.in_turn(member)
                    && running().any(|other| {
                        other != member && self.serves(other) == of && !self.is_shed(other)
                    })
                    && !seated(state).any(|(_, seat)| seat.session == of && seat.owed)
            })
            .min_by_key(|&member| held.get(member).copied().unwrap_or(0))
    }

    /// Make an owner in the first place with no thread, at a start (`Self::open_owners`), its set
    /// made by `made` where the place has none yet. Refused where the heap had no room for the set
    /// or the thread's record, or where every place runs, the system made no set or the host gave
    /// no thread. Where a driver turns the owners
    /// (`Self::drive_owners`) the owner is marked made and handed to the driver once the caller
    /// let go of the pool's lock (`Self::start_made`): a driver may drop it at once, which gives
    /// its faces back under that lock.
    fn spawn(&'static self, state: &mut State, made: MakeSet<'_>) -> Result<(), os::ThreadRefused> {
        #[cfg(test)]
        if self.refuse_threads.load(Ordering::Relaxed) {
            return Err(os::ThreadRefused::NoThread);
        }
        let member = (0..self.places().len()).find(|&member| {
            !self.alive(member)
                && state
                    .slots
                    .get(member)
                    .is_some_and(|slot| slot.thread.is_none())
        });
        let member = member.ok_or(os::ThreadRefused::NoThread)?;
        let place = self.place(member).ok_or(os::ThreadRefused::NoThread)?;
        if self.set(member).is_none() {
            let no_room = |HeapRefused| os::ThreadRefused::NoRoom;
            let set = made.call().map_err(no_room)?;
            place
                .keep(set.ok_or(os::ThreadRefused::NoThread)?)
                .map_err(no_room)?;
        }
        #[cfg(feature = "driven-reader")]
        if self.driver_start().is_some() {
            place.live.store(true, Ordering::Release);
            place.made.store(true, Ordering::Release);
            return Ok(());
        }
        static OWNER: os::ThreadRole = os::ThreadRole::new("zext-owner");
        let (thread, _) = os::spawn_as(&OWNER, move || self.run_owner(member))?;
        if let Some(slot) = state.slots.get_mut(member) {
            slot.run_on(thread);
        }
        place.live.store(true, Ordering::Release);
        Ok(())
    }

    /// The owner `me`'s thread: its turns ([`Self::owner_turn`]), each followed by one wait on
    /// its set bounded as the turn asked, until a turn says it ended.
    fn run_owner(&'static self, me: usize) {
        if let Some(word) = self.place(me).map(|place| &place.word) {
            word.store(os::current_word(), Ordering::Release);
        }
        let Some(set) = self.set(me) else {
            self.end(me, true);
            return;
        };
        let mut owner = OwnerLoop::new(me);
        while let Some(ms) = self.owner_turn(&mut owner, set) {
            owner.found = self.wait(&mut owner, set, ms);
        }
    }

    /// One wait of `owner`'s thread on its set `set`, of up to `ms`: awake first where the owner
    /// holds faces and its last looks found some ready (`Self::set_read_spin`), then asleep.
    /// How many faces it found ready.
    fn wait(&self, owner: &mut OwnerLoop, set: &AnySet, ms: u32) -> usize {
        let budget_ns = self.read_spin_ns.load(Ordering::Relaxed);
        if ms > 0 && budget_ns > 0 && !owner.entries.is_empty() && owner.spin.due() {
            let found = set.wait_awake(&mut owner.keys, budget_ns);
            owner.spin.looked(found.is_some_and(|found| found > 0));
            if let Some(found) = found {
                return found;
            }
        }
        set.wait(&mut owner.keys, ms)
    }

    /// One turn of the owner `owner` with its set `set`: its share read again at every change of
    /// it, the calls its session is owed, a turn of the faces it holds, a look for stuck turns. Answers
    /// how long its next wait may be: what the turn of its faces asked; holding no face, [`STALL_MS`]
    /// while another owner is in a turn and [`IDLE_LOOK_MS`] otherwise. `None` once it holds no face and
    /// the pool's last session closed, which ended it (`Self::end`).
    fn owner_turn(&'static self, owner: &mut OwnerLoop, set: &AnySet) -> Option<u32> {
        let me = owner.me;
        // The calls a seat left owed come before the faces' turns, in a turn of their own, which a
        // callback in it marks blocked (`Self::block_here`) and a watcher sees stuck as it sees a
        // face's. Once: what the calls leave owed again, as they may many times
        // (`Session::hand_what_waited`), waits for a turn of the faces.
        let mut made = false;
        let (faces, owed) = loop {
            let now = self
                .place(me)
                .map(|place| &place.share)
                .map_or(0, |shares| shares.load(Ordering::Acquire));
            if owner.share != Some(now) {
                owner.share = Some(now);
                self.sync(me, &mut owner.entries);
            }
            match self.begins(me, now, made, !owner.entries.is_empty()) {
                (Begun::Moved, _) => {}
                (Begun::Calls(reach), _) => {
                    made = true;
                    reach.hand_owed();
                    self.turn_ends(me);
                    // The session's hold is let go of with no lock held: the last one drops the engine.
                    self.owed_made(me, &reach);
                }
                (Begun::Faces, owed) => break (true, owed),
                (Begun::Nothing, owed) => break (false, owed),
            }
        };
        let mut ms = u32::MAX;
        if faces {
            let came = owner.keys.get(..owner.found).unwrap_or_default();
            // One entry for each run of the session served, as `Self::sync` left them.
            debug_assert!(owner.entries.len() <= RUN_PLACES);
            let mut gone = [const { LentSet::new() }; RUN_PLACES];
            for (entry, gone) in owner.entries.iter_mut().zip(&mut gone) {
                let pass = entry.of.reach.own_pass(
                    me,
                    entry.of.run,
                    entry.base,
                    &mut entry.mine,
                    came,
                    set,
                );
                *gone = pass.gone;
                match pass.wait_ms {
                    Some(wait) => ms = ms.min(wait),
                    None => entry.over = true,
                }
            }
            self.turn_ends(me);
            // The owner's turn is over and it holds nothing of a session: what the library's
            // log kept meanwhile is handed on here, on the owner's thread.
            wz_session_core::diag::flush();
            for (entry, gone) in owner.entries.iter_mut().zip(&gone) {
                if entry.over || !gone.none() {
                    let over = entry.over;
                    self.leave(me, entry, |at| over || gone.holds(at));
                }
            }
            owner.entries.retain(|entry| !entry.mine.faces.is_empty());
        }
        if owner.entries.is_empty() && self.end(me, false) {
            return None;
        }
        self.shed_stuck(me, &mut owner.seen, &|session| self.session_now_us(session));
        if made {
            // More may be owed, with the wake for it spent.
            return Some(0);
        }
        // An owner holding faces waits for them alone, so a stuck turn costs its waits
        // nothing; one holding none watches the turns of the others while there are any, and
        // else looks again after `IDLE_LOOK_MS`, so a turn that sticks after this look is seen. Calls
        // owed to a session whose owners are all in turns have every owner watch.
        let others = (0..self.places().len()).any(|member| member != me && self.in_turn(member));
        Some(match (owner.entries.is_empty(), others) {
            (true, false) => IDLE_LOOK_MS,
            (true, true) => STALL_MS,
            (false, true) if owed => ms.min(STALL_MS),
            (false, _) => ms,
        })
    }

    /// Read the owner `me`'s rows again into `entries` from the marks of the runs registered: a
    /// row marked its own since is taken in, its link held in its set at its first turn, which is
    /// owed at once; a row no longer marked its own (`Self::shed` while it was in
    /// a turn, or let go of by a stop on its thread) is let go of by its set. The rows of a session it
    /// serves no more (`Self::give`) go back to that session's seat, and with them a row the heap has no
    /// room to take in: those of one run at each
    /// call, and any others at the next, which is owed at once. An entry is of a row and of its
    /// link: one whose row holds another link by now is taken in anew (`Owned::follow`).
    fn sync(&'static self, me: usize, entries: &mut Vec<Entry>) {
        let set = self.set(me);
        // Read before the lock: a give after it moves the share, at which the owner reads it again.
        let serves = self.serves(me);
        for entry in entries.iter_mut().filter(|entry| entry.session != serves) {
            self.leave(me, entry, |_| true);
        }
        let Some(mut state) = self.lock() else {
            return;
        };
        let serves = self.serves(me);
        let shed = self
            .place(me)
            .is_some_and(|place| place.shed.load(Ordering::Acquire));
        unmarked(&mut state, |_, _| true);
        for entry in entries.iter_mut() {
            let (owners, run) = (entry.of.reach.owners(), entry.of.run);
            let same = owners.seat(&state).holds(entry.of.place, run);
            entry.mine.faces.retain_mut(|owned| {
                if same && owners.owns(owned.at, me, run) {
                    owned.follow(entry.of.reach.held_link(owned), shed, set);
                    return true;
                }
                if let Some(set) = set {
                    owned.let_go(entry.of.reach.held_link(owned), set);
                }
                false
            });
        }
        let mut not_taken: Option<NotTaken> = None;
        let mut more = false;
        for (reach, seat, place, held) in placed(&state) {
            let owners = reach.owners();
            for at in owners
                .given_rows()
                .filter(|&at| owners.owns(at, me, held.run))
            {
                let index = match entries.iter().position(|entry| {
                    entry.of.place == place
                        && entry.session == seat.session
                        && entry.of.run == held.run
                }) {
                    _ if seat.session != serves => None,
                    Some(index) => Some(index),
                    None if entries.try_reserve(1).is_err() => None,
                    None => {
                        entries.push(Entry {
                            of: HeldRun {
                                place,
                                run: held.run,
                                reach: reach.clone(),
                            },
                            session: seat.session,
                            base: place.saturating_mul(MAX_FACE_SETS),
                            mine: OwnedRun::default(),
                            over: false,
                        });
                        entries.len().checked_sub(1)
                    }
                };
                #[cfg(test)]
                let index = index.filter(|_| self.row_room());
                let taken = index
                    .and_then(|index| entries.get_mut(index))
                    .is_some_and(|entry| entry.mine.takes_in(at));
                if taken {
                    continue;
                }
                let back = not_taken.get_or_insert_with(|| NotTaken {
                    of: HeldRun {
                        place,
                        run: held.run,
                        reach: reach.clone(),
                    },
                    rows: LentSet::new(),
                });
                if back.of.place == place {
                    back.rows.lend(at);
                } else {
                    more = true;
                }
            }
        }
        drop(state);
        if let Some(back) = not_taken {
            self.hand_back(me, &back);
        }
        if more {
            self.tell(me);
        }
        self.release_unneeded();
        entries.retain(|entry| !entry.mine.faces.is_empty());
    }

    /// The rows `back` names, the owner `me`'s by their marks alone, are the seat's of their
    /// session again, as those an owner lets go of are ([`Self::leave`]).
    #[cold]
    fn hand_back(&'static self, me: usize, back: &NotTaken) {
        let NotTaken {
            of: HeldRun { place, run, reach },
            rows,
        } = back;
        let owners = reach.owners();
        let mut lent = LentSet::new();
        let mut released = 0usize;
        {
            let Some(mut state) = self.lock() else {
                return;
            };
            if !owners.seat(&state).holds(*place, *run) {
                return;
            }
            for at in (0..MAX_FACE_SETS).filter(|&at| rows.holds(at)) {
                if owners.release(at, RowOwner::new(me, *run)) {
                    lent.lend(at);
                    released = released.saturating_add(1);
                }
            }
            leaving(&mut state, owners, (*place, *run), released);
        }
        self.returned(reach, (*place, *run), lent, released);
    }

    /// The rows `back` of the run `of` names by its place and number, `released` of them, let go of by
    /// their owner under the pool's lock and counted on their way (`leaving`), are given back to the seat
    /// of the session `reach` holds, and counted off its run once they are there: a stop that waits for
    /// the run to leave its place (`Self::reclaim`) returns with every face back in the seat. Where none
    /// was released, the run may have no row marked left all the same.
    fn returned(&'static self, reach: &Reach, of: (usize, usize), back: LentSet, released: usize) {
        if released > 0 {
            reach.give_back(back);
        }
        if let Some(mut state) = self.lock() {
            given_back(&mut state, reach.owners(), of, released);
            state.changed();
        }
    }

    /// The faces of `entry` that `which` names, held by the owner `me`, are its no longer: each
    /// let go of by its set and its row's mark released, then given back to the session's seat,
    /// the run kept registered until they are back, so a stop that waits for its run to leave the
    /// register (`Self::reclaim`) returns with every face back in the seat.
    fn leave(&'static self, me: usize, entry: &mut Entry, which: impl Fn(usize) -> bool) {
        let mut back = LentSet::new();
        let (mut left, mut released) = (0usize, 0usize);
        let set = self.set(me);
        let (owners, run) = (entry.of.reach.owners(), entry.of.run);
        {
            // Released under the pool's lock with the run's count of rows on their way back, so a
            // run is never seen with neither a mark nor a row on its way (`given_back`).
            let Some(mut state) = self.lock() else {
                return;
            };
            // A run leaves its place once no row is marked its own, so a mark that reads as its
            // run's after that is a later run's (`marked_alike`), not this owner's to release.
            let placed = owners.seat(&state).holds(entry.of.place, run);
            entry.mine.faces.retain_mut(|owned| {
                if !which(owned.at) {
                    return true;
                }
                if let Some(set) = set {
                    owned.let_go(entry.of.reach.held_link(owned), set);
                }
                if placed && owners.release(owned.at, RowOwner::new(me, run)) {
                    back.lend(owned.at);
                    released = released.saturating_add(1);
                }
                left = left.saturating_add(1);
                false
            });
            leaving(&mut state, owners, (entry.of.place, run), released);
        }
        if left == 0 {
            return;
        }
        // A row taken back by its session rather than released here is the seat's already.
        self.returned(&entry.of.reach, (entry.of.place, run), back, released);
        self.release_unneeded();
    }

    /// The owner of `place` begins a turn, under the pool's lock: its count of turns goes odd, which the
    /// watchers read (`Self::shed_stuck`), and the turn is not `Self::shed` yet.
    fn turn_begins(&self, place: &Place) {
        place.shed.store(false, Ordering::Relaxed);
        place.turns.fetch_add(1, Ordering::AcqRel);
    }

    /// The owner `me` ends its turn.
    fn turn_ends(&self, me: usize) {
        if let Some(turns) = self.place(me).map(|place| &place.turns) {
            turns.fetch_add(1, Ordering::Release);
        }
    }

    /// Have the faces of every owner stuck in a turn by what the owner `me` has seen of it
    /// (`seen`, [`Seen::look`]), on the clock of the session it serves, read by `now_us`, go back to
    /// their seat (`Self::shed`).
    fn shed_stuck(
        &'static self,
        me: usize,
        seen: &mut [Seen; MOST_OWNERS],
        now_us: &dyn Fn(usize) -> Option<u64>,
    ) {
        for (member, (seen, place)) in seen.iter_mut().zip(self.places()).enumerate() {
            let turns = place.turns.load(Ordering::Acquire);
            if !seen.look(turns, || now_us(self.serves(member))) || member == me {
                continue;
            }
            let Some(state) = self.lock() else {
                return;
            };
            // Another turn, which begins under the lock, is not the one seen to stand.
            if self.alive(member) && place.turns.load(Ordering::Acquire) == turns {
                self.shed(state, member);
            }
        }
    }

    /// The owner `member`, in a turn a callback holds, lets go of the faces it is in no turn of, under
    /// the pool's lock `state`: each whose read slot is free is no longer marked its own nor held by its
    /// set, and is given back to its session's seat with the lock let go of. Until the turn ends the owner is
    /// given no face, and at its next turn it reads its share again. The calls its session is owed go to
    /// whoever is left for them (`Self::caller`).
    #[cold]
    #[inline(never)]
    fn shed(&'static self, mut state: Locked, member: usize) {
        let (Some(place), Some(set)) = (self.place(member), self.set(member)) else {
            return;
        };
        place.shed.store(true, Ordering::Release);
        let session = self.serves(member);
        let found = seated(&state)
            .find(|(_, seat)| seat.session == session)
            .map(|(reach, _)| reach.clone());
        let Some(reach) = found else {
            return;
        };
        let owners = reach.owners();
        let mut back = [const { None }; RUN_PLACES];
        for (slot, back) in back.iter_mut().enumerate() {
            let seat = owners.seat(&state);
            let Some(held) = seat.runs.get(slot).copied().flatten() else {
                continue;
            };
            let of = (seat.place(slot), held.run);
            let (mut rows, mut released) = (LentSet::new(), 0usize);
            for at in owners.given_rows() {
                if reach.release(at, RowOwner::new(member, held.run), set) {
                    rows.lend(at);
                    released = released.saturating_add(1);
                }
            }
            if released > 0 {
                leaving(&mut state, owners, of, released);
                *back = Some((of, rows, released));
            }
        }
        let mut caller = None;
        if owners.seat(&state).owed {
            let now = self.caller(session);
            self.bind(&now, session);
            owners.seat_mut(&mut state).owed = !matches!(now, Caller::Seat);
            caller = Some(now);
        }
        self.move_share(member);
        drop(state);
        for (of, rows, released) in back.into_iter().flatten() {
            self.returned(&reach, of, rows, released);
        }
        match caller {
            Some(Caller::Idle(other)) => self.wake(other),
            Some(Caller::Seat) => reach.take_back_calls(),
            Some(Caller::InTurn) | None => {}
        }
        self.release_unneeded();
    }

    /// End the owner `me` where no session that started a read in the pool is open
    /// (`Self::close_owners`), it holds no face and no call is owed, or where `gone` says it
    /// cannot run: its thread let go of, so the host has it back once it returns. Whether it ended. One
    /// that holds no face and whose session is owed no call serves none from here on.
    fn end(&'static self, me: usize, gone: bool) -> bool {
        let Some(mut state) = self.lock() else {
            return false;
        };
        let mine = held_counts(&state).get(me).copied().unwrap_or(0);
        // Calls owed and not yet taken may have woken this owner alone (`Self::owe`).
        let session = self.serves(me);
        let (mut owes, mut own) = (false, false);
        for (_, seat) in seated(&state).filter(|(_, seat)| seat.owed) {
            owes = true;
            own |= seat.session == session;
        }
        if gone || (mine == 0 && !own) {
            self.serve(me, 0);
        }
        if !gone && (state.opened > 0 || owes || mine > 0) {
            return false;
        }
        let Some(slot) = state.slots.get_mut(me) else {
            return false;
        };
        let thread = slot.thread.take();
        if let Some(live) = self.place(me).map(|place| &place.live) {
            live.store(false, Ordering::Release);
        }
        if let Some(word) = self.place(me).map(|place| &place.word) {
            word.store(0, Ordering::Release);
        }
        drop(state);
        drop(thread);
        true
    }

    /// Wake the owners holding faces of `session`, whose runs are over, to let go of them after the
    /// turn each is in, and whether any is still held, given back to the seat, or owed a call
    /// an owner is making: what [`Self::reclaim`] waits for, asked without waiting.
    #[cfg(feature = "held-close")]
    pub(crate) fn holds_session(&'static self, session: usize) -> bool {
        let Some(state) = self.lock() else {
            return false;
        };
        for (member, _) in holders(&state, |of, _| of == session)
            .iter()
            .enumerate()
            .filter(|(_, &holds)| holds)
        {
            self.tell(member);
        }
        seated(&state).any(|(_, seat)| {
            seat.session == session
                && (seat.runs.iter().any(Option::is_some) || seat.making.contains(&true))
        })
    }

    /// Take the faces of `session`'s runs a stop of `run` ends (`stop_ends`; of every run with
    /// `None`) back from the pool, with `owners` its rows' owners: the owners holding them woken,
    /// each letting go of them after the turn it is in, and the calling thread's own let go of here
    /// where it is an owner, since its loop is below on this stack. Returns once none is owned, the
    /// rows the calling thread let go of returned to be given back; where not `waits` (a close from
    /// inside a call of the session's) it returns once the other owners are told. With
    /// `task-deadlines` it returns once `by` passed too, with whether none is owned: a later reclaim
    /// of the run waits for the rest.
    pub(crate) fn reclaim(
        &'static self,
        session: usize,
        run: Option<usize>,
        owners: &Owners,
        waits: bool,
        #[cfg(feature = "task-deadlines")] by: &super::StopBy,
    ) -> Reclaimed {
        let of = |of: usize, held: usize| {
            of == session && run.is_none_or(|run| super::stop_ends(held, run))
        };
        let here = os::current_word();
        let me = (0..self.places().len()).find(|&member| {
            self.alive(member)
                && self
                    .place(member)
                    .map(|place| &place.word)
                    .is_some_and(|word| word.load(Ordering::Acquire) == here)
        });
        let mut back = LentSet::new();
        let Some(mut state) = self.lock() else {
            // No pool laid: no face was given to it.
            #[cfg(not(feature = "task-deadlines"))]
            return back;
            #[cfg(feature = "task-deadlines")]
            return (back, true);
        };
        if let Some(me) = me {
            // Its rows' marks released here; its set lets go of them at its next turn, whose share
            // this moves (`Self::sync`).
            let seat = owners.seat(&state);
            for held in seat
                .runs
                .iter()
                .flatten()
                .filter(|held| of(session, held.run))
            {
                for at in owners.given_rows() {
                    if owners.release(at, RowOwner::new(me, held.run)) {
                        back.lend(at);
                    }
                }
            }
            if let Some(shares) = self.place(me).map(|place| &place.share) {
                shares.fetch_add(1, Ordering::Release);
            }
        }
        // The calls the session's seat left owed and no owner took stay noted in its record
        // (`Owners::owe`), for the next thread that makes them; those an owner is making are
        // waited for, but the calling thread's own, which this stop is made from.
        owners.seat_mut(&mut state).owed = false;
        #[cfg(feature = "task-deadlines")]
        let mut ended = true;
        loop {
            unmarked(&mut state, of);
            let holding = holders(&state, of);
            let seat = owners.seat(&state);
            // A face its owner let go of is counted off its run once the seat has it back
            // (`Self::leave`): the run placed still is a give-back under way.
            let giving_back = seat.runs.iter().flatten().any(|held| of(session, held.run));
            let making = seat
                .making
                .iter()
                .enumerate()
                .any(|(by, &making)| making && Some(by) != me);
            if !holding.contains(&true) && !giving_back && !making {
                break;
            }
            for (member, _) in holding.iter().enumerate().filter(|(_, &holds)| holds) {
                self.tell(member);
            }
            if !waits {
                #[cfg(feature = "task-deadlines")]
                {
                    ended = false;
                }
                break;
            }
            #[cfg(not(feature = "task-deadlines"))]
            {
                state = state.wait_changed();
            }
            #[cfg(feature = "task-deadlines")]
            {
                if by.passed() {
                    ended = false;
                    break;
                }
                state = state.wait_changed_by(by);
            }
        }
        drop(state);
        self.release_unneeded();
        #[cfg(not(feature = "task-deadlines"))]
        {
            back
        }
        #[cfg(feature = "task-deadlines")]
        {
            (back, ended)
        }
    }
}

/// What [`OwnerPool::reclaim`] returns: the rows the calling thread let go of, and with
/// `task-deadlines` whether none of the run's faces is owned any more.
#[cfg(not(feature = "task-deadlines"))]
pub(crate) type Reclaimed = LentSet;
/// What [`OwnerPool::reclaim`] returns: the rows the calling thread let go of, and with
/// `task-deadlines` whether none of the run's faces is owned any more.
#[cfg(feature = "task-deadlines")]
pub(crate) type Reclaimed = (LentSet, bool);

/// Each session in the pool's list with its seat, in the order it went in.
struct Seated<'s> {
    next: Option<&'s Reach>,
    state: &'s State,
}

impl<'s> Iterator for Seated<'s> {
    type Item = (&'s Reach, &'s PoolSeat);

    fn next(&mut self) -> Option<Self::Item> {
        let reach = self.next?;
        let seat = reach.owners().seat(self.state);
        self.next = seat.next.as_ref();
        Some((reach, seat))
    }
}

/// The sessions in the pool's list (`PoolSeat`).
fn seated(state: &State) -> Seated<'_> {
    Seated {
        next: state.head.as_ref(),
        state,
    }
}

/// How many receive buffers the links of the session at `session` share, where they are fewer than the
/// faces it may hold.
#[cfg(any(test, feature = "callback-waits", wz_replies_wait))]
fn shared_by(state: &State, session: usize) -> Option<usize> {
    seated(state)
        .find(|(_, seat)| seat.session == session)
        .and_then(|(reach, _)| reach.shared_buffers())
}

/// Each run placed in the list: its session's hold and seat, its place and the run.
fn placed(state: &State) -> impl Iterator<Item = (&Reach, &PoolSeat, usize, RunPlace)> + '_ {
    seated(state).flat_map(|(reach, seat)| {
        seat.runs
            .iter()
            .enumerate()
            .filter_map(move |(slot, held)| held.map(|held| (reach, seat, seat.place(slot), held)))
    })
}

/// Each seat in the list, written: `each` neither takes a session out of the list nor puts one in.
fn each_seat_mut(state: &mut State, mut each: impl FnMut(&Owners, &mut PoolSeat)) {
    let mut at = state
        .head
        .as_ref()
        .map(|reach| NonNull::from(reach.owners()));
    while let Some(owners) = at {
        // SAFETY: the record of a session in the list, which holds the session while it is in it.
        let owners = unsafe { owners.as_ref() };
        let seat = owners.seat_mut(state);
        each(owners, seat);
        at = seat
            .next
            .as_ref()
            .map(|reach| NonNull::from(reach.owners()));
    }
}

/// Put the session `reach` holds, which names itself `session`, at the end of the list, which
/// keeps `reach` while it is in it, numbered the smallest number no session in it holds.
fn link(state: &mut State, reach: Reach, session: usize) {
    let mut number = 0usize;
    while seated(state).any(|(_, seat)| seat.number == number) {
        number = number.saturating_add(1);
    }
    let last = seated(state)
        .last()
        .map(|(last, _)| NonNull::from(last.owners()));
    let owners = NonNull::from(reach.owners());
    // SAFETY: the session's record, which stands while `reach` holds it, here and in the list.
    let seat = unsafe { owners.as_ref() }.seat_mut(state);
    seat.linked = true;
    seat.number = number;
    seat.session = session;
    seat.next = None;
    match last {
        None => state.head = Some(reach),
        // SAFETY: the record of a session in the list, which holds it.
        Some(last) => unsafe { last.as_ref() }.seat_mut(state).next = Some(reach),
    }
}

/// Take the first session in the list that needs no place in it (`PoolSeat::unneeded`) out of
/// it: the list's hold of it, to be let go of with the pool's lock let go of.
fn unlink_unneeded(state: &mut State) -> Option<Reach> {
    let mut before: Option<NonNull<Owners>> = None;
    let mut at = state
        .head
        .as_ref()
        .map(|reach| NonNull::from(reach.owners()));
    while let Some(owners) = at {
        // SAFETY: the record of a session in the list, which holds the session while it is in it.
        let seat = unsafe { owners.as_ref() }.seat_mut(state);
        if seat.unneeded() {
            seat.linked = false;
            let after = seat.next.take();
            let link = match before {
                None => &mut state.head,
                // SAFETY: as for `owners`: the session before it, in the list.
                Some(before) => &mut unsafe { before.as_ref() }.seat_mut(state).next,
            };
            return core::mem::replace(link, after);
        }
        before = Some(owners);
        at = seat
            .next
            .as_ref()
            .map(|reach| NonNull::from(reach.owners()));
    }
    None
}

/// Place the run `run` of the session `session` whose record is `owners`, putting the session in
/// the list held by `reach` where it is not: whether the run is placed, `false` where the
/// session's run places hold two other runs, or a run the marks read as this one
/// (`marked_alike`: under the pool's lock a placed run's rows are read by their marks alone), or
/// where `reach` holds nothing.
fn seat_run(
    state: &mut State,
    session: usize,
    run: usize,
    reach: HoldSession<'_>,
    owners: &Owners,
) -> bool {
    let seat = owners.seat(state);
    if seat.runs.iter().flatten().any(|held| held.run == run) {
        return true;
    }
    if seat
        .runs
        .iter()
        .flatten()
        .any(|held| marked_alike(held.run, run))
    {
        return false;
    }
    let Some(slot) = seat.runs.iter().position(Option::is_none) else {
        return false;
    };
    if !seat.linked {
        let Some(reach) = reach.call() else {
            return false;
        };
        link(state, reach, session);
    }
    if let Some(place) = owners.seat_mut(state).runs.get_mut(slot) {
        *place = Some(RunPlace { run, leaving: 0 });
    }
    true
}

/// How many faces each owner holds: the rows of the runs placed marked its own.
fn held_counts(state: &State) -> [usize; MOST_OWNERS] {
    let mut held = [0usize; MOST_OWNERS];
    for (reach, _, _, run) in placed(state) {
        let owners = reach.owners();
        for at in owners.given_rows() {
            if let Some(faces) = owners
                .marked_by(at, run.run)
                .and_then(|member| held.get_mut(member))
            {
                *faces = faces.saturating_add(1);
            }
        }
    }
    held
}

/// Which owners hold a face of a run `of` names by its session and run: one read of those runs'
/// marks.
fn holders(state: &State, of: impl Fn(usize, usize) -> bool) -> [bool; MOST_OWNERS] {
    let mut holders = [false; MOST_OWNERS];
    for (reach, _, _, run) in placed(state).filter(|(_, seat, _, run)| of(seat.session, run.run)) {
        let owners = reach.owners();
        for at in owners.given_rows() {
            if let Some(holds) = owners
                .marked_by(at, run.run)
                .and_then(|member| holders.get_mut(member))
            {
                *holds = true;
            }
        }
    }
    holders
}

/// Whether a row of the run `run` of the session whose record is `owners` is marked an owner of
/// the pool's.
fn marked(owners: &Owners, run: usize) -> bool {
    owners.given_rows().any(|at| {
        owners
            .marked_by(at, run)
            .is_some_and(|member| member < MOST_OWNERS)
    })
}

/// `released` rows of the run `run` in the place `place` of the session whose record is `owners`, no
/// longer marked an owner's, are on their way back to the seat (`given_back`): counted under the hold of
/// the pool's lock they are released under, so a run is never seen with neither a mark nor a row on
/// its way.
fn leaving(state: &mut State, owners: &Owners, (place, run): (usize, usize), released: usize) {
    let held = owners.seat_mut(state).run_at(place, run);
    if let Some(held) = held.and_then(Option::as_mut) {
        held.leaving = held.leaving.saturating_add(released);
    }
}

/// `released` rows of the run `run` in the place `place` of the session whose record is `owners`
/// are back in the seat: the run taken out of its place once no row of it is on its way back nor
/// marked an owner's. The list lets the session go once it needs no place
/// (`OwnerPool::release_unneeded`).
fn given_back(state: &mut State, owners: &Owners, (place, run): (usize, usize), released: usize) {
    let Some(slot) = owners.seat_mut(state).run_at(place, run) else {
        return;
    };
    if let Some(held) = slot.as_mut() {
        held.leaving = held.leaving.saturating_sub(released);
        if held.leaving == 0 && !marked(owners, run) {
            *slot = None;
        }
    }
}

/// Take the runs `of` names by their session and run that no owner holds a row of, none on its
/// way back, out of their places: a session that took its rows back itself, or a stop that
/// released them on an owner's thread, leaves such a run, which nothing else counts off.
fn unmarked(state: &mut State, of: impl Fn(usize, usize) -> bool) {
    each_seat_mut(state, |owners, seat| {
        let session = seat.session;
        for slot in &mut seat.runs {
            if slot.is_some_and(|held| {
                of(session, held.run) && held.leaving == 0 && !marked(owners, held.run)
            }) {
                *slot = None;
            }
        }
    });
}

#[cfg(all(test, feature = "std"))]
mod tests {
    extern crate std;

    use std::boxed::Box;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};
    use std::vec::Vec;

    use core::num::NonZeroUsize;
    use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

    use wz_runtime_coop::session_drive::{AnySet, ReadySet, WaitOn};

    use wz_runtime_coop::kept::Shared;

    #[cfg(feature = "driven-reader")]
    use super::CallerSpan;
    use super::{
        CallbackWait, CallbackWaitRefused, Entry, HeldRun, HoldSession, LaterMarks, LentSet,
        LinkInSet, MakeSet, OwnedRun, OwnerLoop, OwnerPool, Owners, Pass, Place, PooledSession,
        Reach, RowOwner, RuntimeVariableRefused, Seen, SessionReach, SpinGate, MOST_OWNERS,
        STUCK_US,
    };
    use crate::arena::MAX_FACE_SETS;

    /// The run of read tasks the faces are given in.
    const RUN: usize = 3;

    /// How long a test waits for what the pool's threads do.
    const STALL: Duration = Duration::from_secs(10);

    /// No row in a turn.
    const NONE: usize = usize::MAX;

    /// Wait until `done`, failing with `what` past [`STALL`].
    fn until(what: &str, done: impl Fn() -> bool) {
        let stalled = Instant::now() + STALL;
        while !done() {
            assert!(Instant::now() < stalled, "STALL: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// A pool of zero bytes is a pool no one used: none laid, so no lock and no place, and its
    /// runtime variable read by its first configuration, once, before the first start lays it as
    /// wide as the variable named. So the process's pool, whose initial value is that, lies in
    /// `.bss`. CONTROL: the first start lays it, empty. The order is the contract's: the variable
    /// is read at the first open, and the start lays the pool by it. Turned red by a
    /// pool or a reading of the variable that zero bytes do not hold as not yet made.
    #[test]
    fn a_pool_of_zero_bytes_is_one_no_one_used() {
        // SAFETY: each field of a pool is valid all zero: its atomics, its lock, a pool not yet
        // laid and a variable not yet read.
        let zero = unsafe { core::mem::MaybeUninit::<OwnerPool>::zeroed().assume_init() };
        let pool: &'static OwnerPool = Box::leak(Box::new(zero));
        assert!(pool.lock().is_none(), "no pool laid");
        assert!(pool.places().is_empty(), "no place");
        let reads = AtomicUsize::new(0);
        for _ in 0..2 {
            let read = pool.configure(|| {
                reads.fetch_add(1, Ordering::SeqCst);
                Ok(NonZeroUsize::new(MOST_OWNERS))
            });
            assert_eq!(read, Ok(()));
        }
        assert_eq!(reads.load(Ordering::SeqCst), 1, "the variable is read once");
        assert_eq!(pool.configured.load(Ordering::Relaxed), MOST_OWNERS);
        let state = pool.lay().expect("the heap has room").lock();
        assert!(state.slots.iter().all(|slot| slot.thread.is_none()));
        assert!(state.head.is_none(), "CONTROL: laid empty");
        assert_eq!(
            pool.places().len(),
            MOST_OWNERS,
            "as wide as the variable named"
        );
    }

    /// An owner's count of turns and of changes to its share is a word of 32 bits: each is read
    /// only for having moved since a look a wait before (`Seen::look`, `OwnerLoop`'s share).
    /// Turned red by a wider count.
    #[test]
    fn an_owners_counts_are_words_of_32_bits() {
        let place = Place::new();
        assert_eq!(core::mem::size_of_val(&place.turns), 4);
        assert_eq!(core::mem::size_of_val(&place.share), 4);
    }

    /// The first start lays the pool with as many places as the width it resolves, in each place
    /// and in its state's slots, none past it; before it the build's places
    /// (`caps::MOST_RECEIVE_OWNERS`) bound the width a program names. CONTROL: a width past the
    /// build's is refused before the start. Turned red by a pool laid at the build's places
    /// whatever the width, or a count of its own beside the build's.
    #[test]
    fn the_pool_is_laid_with_a_place_for_each_owner_of_its_width() {
        assert_eq!(MOST_OWNERS, wz_session_core::caps::MOST_RECEIVE_OWNERS);
        let pool: &'static OwnerPool = Box::leak(Box::new(OwnerPool::new()));
        assert_eq!(
            pool.name(NonZeroUsize::new(MOST_OWNERS + 1)),
            Err(super::super::ReadTeamRefused {
                named: MOST_OWNERS + 1,
                most: MOST_OWNERS,
            }),
            "CONTROL: past the build's places"
        );
        let width = MOST_OWNERS.min(2);
        pool.name(NonZeroUsize::new(width))
            .expect("the build holds that many owners");
        let laid = pool.lay().expect("the heap has room");
        assert_eq!(
            laid.places.len(),
            width,
            "a place for each owner of the width"
        );
        assert_eq!(laid.lock().slots.len(), width, "and a slot");
        assert!(
            core::ptr::eq(pool.lay().expect("the heap has room"), laid),
            "laid once"
        );
    }

    /// A pool let go of gives back its places and each owner's set, and is a pool no start was made
    /// of: the next lays places of its own. CONTROL: the set stands until then. Turned red by a pool
    /// that keeps its places, or an owner's set not dropped with them.
    #[test]
    fn a_pool_let_go_of_gives_back_its_places_and_their_sets() {
        /// A set that counts its drops.
        struct Counting(Arc<AtomicUsize>);
        impl ReadySet for Counting {
            fn hold(&self, _: WaitOn, _: usize, _: bool) -> bool {
                false
            }
            fn let_go(&self, _: WaitOn) {}
            fn wake(&self) {}
            fn wait(&self, _: &mut [usize], _: u32) -> usize {
                0
            }
        }
        impl Drop for Counting {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let pool = pool(1);
        let dropped = Arc::new(AtomicUsize::new(0));
        let set = AnySet::try_new(Counting(dropped.clone())).expect("the heap has room");
        pool.lay()
            .expect("the heap has room")
            .places
            .first()
            .expect("a place for the one owner")
            .keep(set)
            .expect("the heap has room");
        assert_eq!(dropped.load(Ordering::SeqCst), 0, "CONTROL: the set stands");
        // SAFETY: no owner was started, and nothing reached through the pool is read after.
        unsafe { pool.let_go() };
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        assert!(pool.laid().is_none(), "no places are laid");
        assert_eq!(
            pool.lay().expect("the heap has room").places.len(),
            1,
            "laid anew"
        );
        // SAFETY: as above.
        unsafe { pool.let_go() };
    }

    /// A width named once the pool is laid is held to the places laid: one past them is refused,
    /// naming them as the most, and the width named before is kept; one within them is taken.
    /// CONTROL: the same width is taken before the start. Turned red by a name that reads the
    /// build's places after the start (`OwnerPool::most`), whose owners past the places laid no
    /// start could make.
    #[test]
    fn a_width_named_past_the_places_laid_is_refused() {
        let wide = MOST_OWNERS.min(3);
        let pool: &'static OwnerPool = Box::leak(Box::new(OwnerPool::new()));
        pool.name(NonZeroUsize::new(wide))
            .expect("CONTROL: the build holds that many owners");
        pool.name(NonZeroUsize::new(1)).expect("narrower");
        let _ = pool.lay().expect("the heap has room");
        assert_eq!(
            pool.name(NonZeroUsize::new(wide)),
            Err(super::super::ReadTeamRefused {
                named: wide,
                most: 1,
            }),
            "past the place laid"
        );
        assert_eq!(pool.width(), 1, "the width named before is kept");
        assert_eq!(pool.name(NonZeroUsize::new(1)), Ok(()), "within the places");
    }

    /// A count of turns that wraps past 32 bits moved: the turn it was in (an odd count) ended,
    /// and the turn after it is seen afresh. Turned red by a look that reads a count smaller than
    /// the one it saw as no move, or as an older turn.
    #[test]
    fn a_count_of_turns_that_wraps_moved() {
        let mut seen = Seen::default();
        assert!(!seen.look(u32::MAX, unread), "CONTROL: a turn first seen");
        assert!(
            !seen.look(u32::MAX, at(0)),
            "CONTROL: its second look reads the clock"
        );
        assert!(
            seen.look(u32::MAX, at(STUCK_US)),
            "CONTROL: the same turn seen for STUCK_US is stuck"
        );
        assert!(!seen.look(0, unread), "the wrapped count is between turns");
        assert!(!seen.look(1, unread), "the turn after it is seen afresh");
    }

    /// The clock of the session a turn is in, read as `us`.
    fn at(us: u64) -> impl FnOnce() -> Option<u64> {
        move || Some(us)
    }

    /// A clock a look must not read.
    fn unread() -> Option<u64> {
        panic!("a look that judges nothing by the clock read it")
    }

    /// A pool of the test's own, as wide as `width`.
    fn pool(width: usize) -> &'static OwnerPool {
        let pool = Box::leak(Box::new(OwnerPool::new()));
        pool.name(NonZeroUsize::new(width))
            .expect("the build holds that many owners");
        pool
    }

    /// A set that holds what it is given and finds nothing ready: its owner turns every face it
    /// holds at each wait's end.
    #[derive(Default)]
    struct FakeSet {
        held: Mutex<Vec<WaitOn>>,
        woken: Mutex<bool>,
        told: Condvar,
        /// What each wait kept awake finds, the first first; nothing once they are used up.
        awake: Mutex<Vec<Option<usize>>>,
        /// The waits kept awake and the ones that slept.
        looks: AtomicUsize,
        sleeps: AtomicUsize,
    }

    impl FakeSet {
        /// A set of an owner's, for the rest of the process as an owner's is.
        fn kept() -> &'static Self {
            Box::leak(Box::default())
        }

        fn owned() -> AnySet {
            AnySet::try_new(Self::kept()).expect("the heap has room")
        }
    }

    impl ReadySet for &'static FakeSet {
        fn hold(&self, on: WaitOn, _key: usize, _room: bool) -> bool {
            let mut held = self.held.lock().unwrap();
            if !held.contains(&on) {
                held.push(on);
            }
            true
        }

        fn let_go(&self, on: WaitOn) {
            self.held.lock().unwrap().retain(|held| *held != on);
        }

        fn wake(&self) {
            *self.woken.lock().unwrap() = true;
            self.told.notify_all();
        }

        fn wait_awake(&self, _keys: &mut [usize], budget_ns: u64) -> Option<usize> {
            assert!(budget_ns > 0, "a look is given the pool's budget");
            self.looks.fetch_add(1, Ordering::SeqCst);
            let mut awake = self.awake.lock().unwrap();
            if awake.is_empty() {
                return None;
            }
            awake.remove(0)
        }

        fn wait(&self, _keys: &mut [usize], timeout_ms: u32) -> usize {
            self.sleeps.fetch_add(1, Ordering::SeqCst);
            let woken = self.woken.lock().unwrap();
            let (mut woken, _) = self
                .told
                .wait_timeout_while(woken, Duration::from_millis(timeout_ms.into()), |woken| {
                    !*woken
                })
                .unwrap();
            *woken = false;
            0
        }
    }

    /// A session as the pool reaches it, whose turns are counted with the threads they ran on.
    struct Fake {
        owners: Owners,
        /// The runs before this one are over.
        stopped: AtomicUsize,
        /// The row whose turn blocks while `block` is set, as a callback that blocks does.
        block_at: AtomicUsize,
        block: AtomicBool,
        /// The row in a turn, whose read slot is held.
        in_turn: AtomicUsize,
        passes: AtomicUsize,
        /// The waits its owners counted for its faces, and those of them ended.
        waits: AtomicUsize,
        waits_ended: AtomicUsize,
        threads: Mutex<Vec<usize>>,
        given_back: AtomicUsize,
        /// What the next turn does first, once.
        first: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// The turns its seat's owed calls were made in, and the thread of each.
        owed_made: AtomicUsize,
        owed_threads: Mutex<Vec<usize>>,
        /// Its clock, in microseconds; [`Fake::HOST`] for the host's, which moves as the owners'
        /// threads run.
        clock_us: AtomicU64,
        /// The span each of its turns and each making of its owed calls ran in.
        spans: wz_host_sync::Mutex<Vec<Option<tracing::span::Id>>>,
        /// The receive buffers its links share, fewer than its faces; `0` where each has one.
        shared_buffers: AtomicUsize,
        /// How often the calls it owes were left to its seat (`PooledSession::take_back_calls`).
        calls_taken_back: AtomicUsize,
    }

    impl Fake {
        const HOST: u64 = u64::MAX;

        fn new() -> Shared<Self> {
            let fake = Self {
                owners: Owners::new(LaterMarks::for_a_test()),
                stopped: AtomicUsize::new(0),
                block_at: AtomicUsize::new(NONE),
                block: AtomicBool::new(false),
                in_turn: AtomicUsize::new(NONE),
                passes: AtomicUsize::new(0),
                waits: AtomicUsize::new(0),
                waits_ended: AtomicUsize::new(0),
                threads: Mutex::new(Vec::new()),
                given_back: AtomicUsize::new(0),
                first: Mutex::new(None),
                owed_made: AtomicUsize::new(0),
                owed_threads: Mutex::new(Vec::new()),
                clock_us: AtomicU64::new(Self::HOST),
                spans: wz_host_sync::Mutex::new(Vec::new()),
                calls_taken_back: AtomicUsize::new(0),
                shared_buffers: AtomicUsize::new(0),
            };
            Shared::try_boxed(fake).unwrap_or_else(|_| panic!("the heap holds a session"))
        }

        /// The threads its turns ran on, each once.
        fn threads(&self) -> Vec<usize> {
            let mut threads = self.threads.lock().unwrap().clone();
            threads.sort_unstable();
            threads.dedup();
            threads
        }
    }

    /// A session of the tests as the pool reaches it: held by a count, as an engine is.
    trait HeldFake {
        /// Start a read of the session's in `pool` (`OwnerPool::open_owners`), once: a session's
        /// faces and calls go to the pool after its start.
        fn open(&self, pool: &'static OwnerPool) -> bool;
        /// Owe `pool` a call of its seat's (`OwnerPool::owe`), after its start.
        fn owe(&self, pool: &'static OwnerPool) -> bool;
        /// Where the session lies, as it names itself to the pool.
        fn at(&self) -> usize;
        /// Give its row `at` to `pool` in the run `run`, a socket of the row's number, after its
        /// start.
        fn give(&self, pool: &'static OwnerPool, at: usize, run: usize) -> bool;
    }

    impl HeldFake for Shared<Fake> {
        fn open(&self, pool: &'static OwnerPool) -> bool {
            pool.open_owners(SessionReach {
                session: self.at(),
                owners: &self.owners,
                reach: HoldSession::new(&|| Some(Reach::of(self.clone()))),
                made: MakeSet::new(&|| Ok(Some(FakeSet::owned()))),
            })
            .is_ok()
        }

        fn owe(&self, pool: &'static OwnerPool) -> bool {
            self.open(pool)
                && pool.owe(SessionReach {
                    session: self.at(),
                    owners: &self.owners,
                    reach: HoldSession::new(&|| Some(Reach::of(self.clone()))),
                    made: MakeSet::new(&|| Ok(Some(FakeSet::owned()))),
                })
        }

        fn at(&self) -> usize {
            Shared::as_ptr(self).as_ptr() as usize
        }

        fn give(&self, pool: &'static OwnerPool, at: usize, run: usize) -> bool {
            self.open(pool)
                && pool.give(
                    SessionReach {
                        session: self.at(),
                        owners: &self.owners,
                        reach: HoldSession::new(&|| Some(Reach::of(self.clone()))),
                        made: MakeSet::new(&|| Ok(Some(FakeSet::owned()))),
                    },
                    run,
                    at,
                )
                && {
                    // As the seat does once it let go of the face's slot.
                    if let Some(member) = self.owners.owner_of(at) {
                        pool.wake(member);
                    }
                    true
                }
        }
    }

    impl PooledSession for Fake {
        fn owners(&self) -> &Owners {
            &self.owners
        }

        fn own_pass(
            &self,
            member: usize,
            run: usize,
            base: usize,
            mine: &mut OwnedRun,
            _came: &[usize],
            set: &AnySet,
        ) -> Pass {
            if let Some(first) = self.first.lock().unwrap().take() {
                first();
            }
            self.spans.lock().push(tracing::Span::current().id());
            // Held at its first turn, as a session's own pass holds its link (`Owned::on`).
            for owned in &mut mine.faces {
                let on = WaitOn::Socket(owned.at);
                let _ = owned.held_by(0, || Some(on), base, set);
            }
            if core::mem::take(&mut mine.waiting) {
                self.waits_ended.fetch_add(1, Ordering::SeqCst);
            }
            self.passes.fetch_add(1, Ordering::SeqCst);
            self.threads
                .lock()
                .unwrap()
                .push(wz_platform::os::current_word());
            if run < self.stopped.load(Ordering::SeqCst) {
                return Pass {
                    gone: LentSet::new(),
                    wait_ms: None,
                };
            }
            let blocked = self.block_at.load(Ordering::SeqCst);
            for owned in &mine.faces {
                if owned.at == blocked && self.owners.owns(owned.at, member, run) {
                    self.in_turn.store(owned.at, Ordering::SeqCst);
                    while self.block.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    self.in_turn.store(NONE, Ordering::SeqCst);
                }
            }
            self.waits.fetch_add(1, Ordering::SeqCst);
            mine.waiting = true;
            Pass {
                gone: LentSet::new(),
                wait_ms: Some(5),
            }
        }

        fn release(&self, at: usize, owner: RowOwner, set: &AnySet) -> bool {
            let released =
                self.in_turn.load(Ordering::SeqCst) != at && self.owners.release(at, owner);
            if released {
                set.let_go(WaitOn::Socket(at));
            }
            released
        }

        fn held_link(&self, _at: usize, _link: u16) -> LinkInSet {
            LinkInSet::Stands
        }

        fn give_back(&self, rows: LentSet) {
            let back = (0..MAX_FACE_SETS).filter(|&at| rows.holds(at)).count();
            self.given_back.fetch_add(back, Ordering::SeqCst);
        }

        fn shared_buffers(&self) -> Option<usize> {
            let buffers = self.shared_buffers.load(Ordering::SeqCst);
            (buffers != 0).then_some(buffers)
        }

        fn take_back_calls(&self) {
            self.calls_taken_back.fetch_add(1, Ordering::SeqCst);
        }

        fn wait_ended(&self) {
            self.waits_ended.fetch_add(1, Ordering::SeqCst);
        }

        fn now_us(&self) -> u64 {
            match self.clock_us.load(Ordering::SeqCst) {
                Self::HOST => wz_host_sync::monotonic_ns() / 1_000,
                set => set,
            }
        }

        fn hand_owed(&self) {
            self.spans.lock().push(tracing::Span::current().id());
            self.owed_threads
                .lock()
                .unwrap()
                .push(wz_platform::os::current_word());
            self.owed_made.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Stop every run of `fakes`, take their faces back and close them, so the test's owners end
    /// with the last close.
    fn stop_all(pool: &'static OwnerPool, fakes: &[&Shared<Fake>]) {
        for fake in fakes {
            fake.stopped.store(usize::MAX, Ordering::SeqCst);
            let _ = reclaim_whole(pool, fake.at(), None, &fake.owners);
            pool.close_owners(&fake.owners);
        }
    }

    /// [`OwnerPool::reclaim`] with no deadline, in a build with `task-deadlines` or without.
    fn reclaim_whole(
        pool: &'static OwnerPool,
        session: usize,
        run: Option<usize>,
        owners: &Owners,
    ) -> LentSet {
        reclaim_as(pool, session, run, owners, true)
    }

    /// [`reclaim_whole`], waiting for the owners in a turn of the session where `waits`.
    fn reclaim_as(
        pool: &'static OwnerPool,
        session: usize,
        run: Option<usize>,
        owners: &Owners,
        waits: bool,
    ) -> LentSet {
        #[cfg(not(feature = "task-deadlines"))]
        {
            pool.reclaim(session, run, owners, waits)
        }
        #[cfg(feature = "task-deadlines")]
        {
            pool.reclaim(
                session,
                run,
                owners,
                waits,
                &super::super::StopBy::within_ms(0),
            )
            .0
        }
    }

    /// The pool's hold of a session counts as one of its holders while it and each copy of it
    /// stand, reaches the session's own record of owners, and makes each call by the session's own
    /// method. Turned red by a reach that takes no count of its own (`Reach::of`), or a call that
    /// reaches another method or another session (`calls`).
    #[test]
    fn a_reach_holds_its_session_and_calls_its_own_methods() {
        let fake = Fake::new();
        let other = Fake::new();
        assert_eq!(Shared::holders(&fake), 1, "CONTROL: the test's hold alone");
        let reach = Reach::of(fake.clone());
        assert_eq!(Shared::holders(&fake), 2, "the reach holds the session");
        let copy = reach.clone();
        assert_eq!(Shared::holders(&fake), 3, "and so does each copy");
        assert!(core::ptr::eq(reach.owners(), &fake.owners));
        fake.clock_us.store(1_234, Ordering::SeqCst);
        other.clock_us.store(9, Ordering::SeqCst);
        assert_eq!(copy.now_us(), 1_234, "the session's own clock");
        copy.hand_owed();
        assert_eq!(fake.owed_made.load(Ordering::SeqCst), 1);
        assert_eq!(
            other.owed_made.load(Ordering::SeqCst),
            0,
            "no other session's"
        );
        fake.owners.give(2, RowOwner::new(0, RUN));
        assert!(
            reach.release(2, RowOwner::new(0, RUN), &FakeSet::owned()),
            "let go of by the session's own release"
        );
        assert_eq!(fake.owners.owner_of(2), None);
        copy.take_back_calls();
        assert_eq!(fake.calls_taken_back.load(Ordering::SeqCst), 1);
        let mut back = LentSet::new();
        back.lend(2);
        reach.give_back(back);
        assert_eq!(fake.given_back.load(Ordering::SeqCst), 1);
        drop(reach);
        drop(copy);
        assert_eq!(Shared::holders(&fake), 1, "each hold given back as it goes");
    }

    /// A call a seat owes is made by an owner of the pool, one its start made, on the owner's
    /// thread and not the seat's. CONTROL: no owner before the start. Turned red by an owner that
    /// leaves the calls owed untaken (`OwnerPool::owner_turn`).
    #[test]
    fn a_call_a_seat_owes_is_made_by_an_owner_on_its_own_thread() {
        let pool = pool(2);
        let seat = Fake::new();
        assert_eq!(pool.owners_now(), 0, "CONTROL: no owner before the start");
        assert!(seat.owe(pool), "owed to an owner the start made");
        until("the owed call made", || {
            seat.owed_made.load(Ordering::SeqCst) == 1
        });
        let threads = seat.owed_threads.lock().unwrap().clone();
        assert_eq!(threads.len(), 1, "made once");
        assert_ne!(
            threads[0],
            wz_platform::os::current_word(),
            "made on the owner's thread, not the one that owed it"
        );
        stop_all(pool, &[&seat]);
    }

    /// A call owed while an owner is in a turn that blocks is made by the other owner the start
    /// made, no owner made for it: a callback that blocks holds up none of a seat's calls.
    /// CONTROL: the start made the width's owners, one of them in the blocking turn of its face
    /// as the call is owed. Turned red by an owe that waits for the owner it woke first
    /// (`OwnerPool::owe`), whose call then waits for the blocked turn, or one that makes an owner.
    #[test]
    fn a_call_owed_while_every_owner_is_in_a_turn_is_made_by_another() {
        let pool = pool(2);
        let (face, seat) = (Fake::new(), Fake::new());
        face.block_at.store(0, Ordering::SeqCst);
        face.block.store(true, Ordering::SeqCst);
        assert!(face.give(pool, 0, RUN));
        until("the owner in the face's blocking turn", || {
            face.in_turn.load(Ordering::SeqCst) == 0
        });
        assert_eq!(
            pool.owners_now(),
            2,
            "CONTROL: the start made the width's owners"
        );
        assert!(seat.owe(pool), "owed");
        until("the owed call made", || {
            seat.owed_made.load(Ordering::SeqCst) == 1
        });
        assert_eq!(
            face.in_turn.load(Ordering::SeqCst),
            0,
            "made while the face's turn still blocks"
        );
        assert_eq!(pool.owners_now(), 2, "by the other owner, none made for it");
        face.block.store(false, Ordering::SeqCst);
        stop_all(pool, &[&face, &seat]);
    }

    /// A start the host gives no thread is refused, and so is an owe where no owner runs, so the
    /// seat makes its calls itself. CONTROL: the same start and owe are taken, and the call made,
    /// once the host gives threads. Turned red by a start that answers a refused thread as
    /// started (`OwnerPool::open_owners`), or an owe that answers owed with no owner to make it,
    /// whose calls no thread would make.
    #[test]
    fn an_owe_with_no_owner_to_be_had_is_refused() {
        let pool = pool(1);
        let seat = Fake::new();
        pool.refuse_threads(true);
        assert!(!seat.open(pool), "no thread, no start");
        assert!(
            !pool.owe(SessionReach {
                session: seat.at(),
                owners: &seat.owners,
                reach: HoldSession::new(&|| Some(Reach::of(seat.clone()))),
                made: MakeSet::new(&|| Ok(None)),
            }),
            "no owner, no owe"
        );
        pool.refuse_threads(false);
        assert!(
            seat.owe(pool),
            "CONTROL: owed once the start made its owner"
        );
        until("the owed call made", || {
            seat.owed_made.load(Ordering::SeqCst) == 1
        });
        stop_all(pool, &[&seat]);
    }

    /// A stop takes back a call owed that no owner took yet, while the one owner blocks in a turn of the
    /// session, and that owner, back from its turn, makes nothing of it: the
    /// call stays noted in the session's record for the thread that makes its calls next. The stop is one
    /// from inside a call of the session's, which waits for no owner. CONTROL: the owner's turn still
    /// blocks as the stop returned. Turned red by a stop that
    /// leaves the owe in the pool (`OwnerPool::reclaim`), made once the turn ends.
    #[test]
    fn a_stop_takes_back_a_call_no_owner_took() {
        let pool = pool(1);
        let face = Fake::new();
        face.block_at.store(0, Ordering::SeqCst);
        face.block.store(true, Ordering::SeqCst);
        assert!(face.give(pool, 0, RUN));
        until("the owner in the face's blocking turn", || {
            face.in_turn.load(Ordering::SeqCst) == 0
        });
        assert!(face.owe(pool), "owed to the owner running");
        let _ = reclaim_as(pool, face.at(), None, &face.owners, false);
        assert_eq!(
            face.in_turn.load(Ordering::SeqCst),
            0,
            "CONTROL: the stop returned while the owner's turn blocked"
        );
        let passes = face.passes.load(Ordering::SeqCst);
        face.block.store(false, Ordering::SeqCst);
        until("the owner turns again", || {
            face.passes.load(Ordering::SeqCst) > passes
        });
        assert_eq!(
            face.owed_made.load(Ordering::SeqCst),
            0,
            "a call taken back is made by no owner"
        );
        stop_all(pool, &[&face]);
    }

    /// The start of a session's read makes the pool's owners, as many as the width named and no
    /// more; faces of many sessions given after it make none, each session that has faces past the width
    /// left with its seat, and the owners end with the last
    /// close. CONTROL: no owner before the start. Turned red by an owner made at a give or past
    /// the width (`OwnerPool::open_owners`), an owner given a session beside its own
    /// (`OwnerPool::choose`), or owners that outlive the last close.
    #[test]
    fn owners_are_made_as_faces_come_and_never_past_the_width() {
        // Three where the build holds them, its places where it holds fewer.
        let wide = MOST_OWNERS.min(3);
        let pool = pool(wide);
        assert_eq!(pool.owners_now(), 0, "CONTROL: no start, no owner");
        let fakes: Vec<_> = (0..4).map(|_| Fake::new()).collect();
        assert!(fakes[0].open(pool));
        assert_eq!(pool.owners_now(), wide, "the width's owners at the start");
        let (served, left) = fakes.split_at(wide);
        for fake in served {
            assert!(fake.give(pool, 1, RUN), "to an owner that serves none");
        }
        for fake in served {
            assert!(fake.give(pool, 2, RUN), "to the session's own owner");
            assert_eq!(fake.owners.owner_of(2), fake.owners.owner_of(1));
        }
        for fake in left {
            assert!(!fake.give(pool, 1, RUN), "past the width: its seat's");
        }
        assert_eq!(pool.owners_now(), wide, "as wide as named, for 4 sessions");
        for fake in served {
            until("each session's faces turned", || {
                fake.passes.load(Ordering::SeqCst) > 0
            });
        }
        stop_all(pool, &fakes.iter().collect::<Vec<_>>());
        until("the owners ended with the last close", || {
            pool.owners_now() == 0
        });
    }

    /// A thread the host refuses at the start refuses the start, and its faces stay with their
    /// seat; past the start no thread is asked for, so a host that refuses threads then refuses
    /// no face. CONTROL: with threads, the start makes the width's owners. Turned red by a start
    /// that answers the refusal as started, a give that asks the host for a thread, or one that
    /// loses the face it could not give.
    #[test]
    fn a_thread_the_host_refuses_leaves_the_face_with_an_owner_or_its_seat() {
        let refused = pool(2);
        refused.refuse_threads(true);
        let fake = Fake::new();
        assert!(!fake.open(refused), "no thread, no start");
        assert!(
            !fake.give(refused, 0, RUN),
            "no owner runs: the seat keeps it"
        );
        assert_eq!(fake.owners.owner_of(0), None, "nobody owns the face");
        assert_eq!(refused.owners_now(), 0);

        let pool = pool(2);
        assert!(
            fake.give(pool, 1, RUN),
            "CONTROL: the start made its owners"
        );
        assert_eq!(pool.owners_now(), 2);
        pool.refuse_threads(true);
        assert!(
            fake.give(pool, 2, RUN),
            "refused threads: an owner the start made takes it"
        );
        assert_eq!(pool.owners_now(), 2, "no thread more");
        assert!(fake.owners.owner_of(2).is_some_and(|owner| owner < 2));
        stop_all(pool, &[&fake]);
    }

    /// A start whose owner's set the heap has no room for is refused as the heap's, and one of a
    /// stack that gives no set as a start with no thread, with no owner made by either. CONTROL:
    /// the start given a set makes its owner. Turned red by a start that answers one refusal for
    /// the other, or that leaves an owner behind it.
    #[test]
    fn a_start_refused_its_set_says_whether_the_heap_refused_it() {
        use wz_platform::os;
        use wz_session_core::link::HeapRefused;

        let pool = pool(1);
        let fake = Fake::new();
        let start = |made: &dyn Fn() -> Result<Option<AnySet>, HeapRefused>| {
            pool.open_owners(SessionReach {
                session: fake.at(),
                owners: &fake.owners,
                reach: HoldSession::new(&|| Some(Reach::of(fake.clone()))),
                made: MakeSet::new(&|| made()),
            })
        };
        assert_eq!(
            start(&|| Err(HeapRefused)),
            Err(os::ThreadRefused::NoRoom),
            "the heap's"
        );
        assert_eq!(
            start(&|| Ok(None)),
            Err(os::ThreadRefused::NoThread),
            "the stack's"
        );
        assert_eq!(pool.owners_now(), 0, "neither start made an owner");
        assert_eq!(start(&|| Ok(Some(FakeSet::owned()))), Ok(()), "CONTROL");
        assert_eq!(pool.owners_now(), 1);
        stop_all(pool, &[&fake]);
    }

    /// A face its owner has no room of the heap for goes back to its session's seat, which reads
    /// it, and is the owner's again once given with room. Turned red by an owner that drops the
    /// row it could not take in, or that keeps its mark.
    #[test]
    fn a_face_its_owner_has_no_room_for_goes_back_to_its_seat() {
        let pool = pool(1);
        let fake = Fake::new();
        assert!(fake.open(pool), "the start makes its owner");
        pool.refuse_row.store(true, Ordering::Relaxed);
        assert!(fake.give(pool, 0, RUN), "an owner is told of it");
        until("the face given back to the seat", || {
            fake.given_back.load(Ordering::SeqCst) == 1
        });
        assert_eq!(fake.owners.owner_of(0), None, "nobody owns the face");
        assert!(fake.give(pool, 0, RUN), "CONTROL: given again");
        until("a turn of the face", || {
            fake.passes.load(Ordering::SeqCst) > 0
        });
        assert_eq!(fake.owners.owner_of(0), Some(0));
        stop_all(pool, &[&fake]);
    }

    /// A stop takes its session's faces of the stopped run back before it returns: each let go of
    /// by its owner and given back to the seat, while another session's faces and the same
    /// session's later run stay owned. CONTROL: before the stop the faces are owned. Turned red by
    /// a stop that returns with a face still owned, or one that takes another run's or session's.
    #[test]
    fn a_stop_takes_back_its_runs_faces_and_leaves_the_others() {
        let pool = pool(2);
        let (stopped, other) = (Fake::new(), Fake::new());
        assert!(other.give(pool, 0, RUN));
        for at in 0..2 {
            assert!(stopped.give(pool, at, RUN));
        }
        assert!(stopped.give(pool, 5, RUN + 1));
        assert!(
            (0..2).all(|at| stopped.owners.owner_of(at).is_some()),
            "CONTROL: owned before the stop"
        );
        stopped.stopped.store(RUN + 1, Ordering::SeqCst);
        let back = reclaim_whole(pool, stopped.at(), Some(RUN), &stopped.owners);
        assert!(
            !back.holds(0),
            "the test's thread is no owner: nothing let go of here"
        );
        assert!(
            (0..2).all(|at| stopped.owners.owner_of(at).is_none()),
            "the stopped run's faces are owned no more"
        );
        assert_eq!(
            stopped.given_back.load(Ordering::SeqCst),
            2,
            "both back to the seat"
        );
        assert!(
            stopped.owners.owner_of(5).is_some(),
            "the later run's face stays"
        );
        assert!(
            other.owners.owner_of(0).is_some(),
            "the other session's face stays"
        );
        stop_all(pool, &[&stopped, &other]);
    }

    /// A stop made on an owner's thread, from its turn of the session, lets go of that owner's
    /// faces of the stopped run itself: it does not wait for its own turn. CONTROL: the
    /// stopped run's faces are owned by the owner the stop runs on. Turned red by a stop that
    /// waits for every owner, the calling one among them, which never returns.
    #[test]
    fn a_stop_on_an_owners_thread_lets_go_of_its_own_faces_itself() {
        let pool = pool(1);
        let stopped = Fake::new();
        for at in 0..2 {
            assert!(stopped.give(pool, at, RUN));
            assert_eq!(stopped.owners.owner_of(at), Some(0), "CONTROL: one owner");
        }
        assert!(stopped.give(pool, 5, RUN + 1), "a later run's face");
        let returned = Arc::new(Mutex::new(None));
        let into = returned.clone();
        let stopping = stopped.clone();
        *stopped.first.lock().unwrap() = Some(Box::new(move || {
            stopping.stopped.store(RUN + 1, Ordering::SeqCst);
            let back = reclaim_whole(pool, stopping.at(), Some(RUN), &stopping.owners);
            *into.lock().unwrap() = Some((back.holds(0), back.holds(1), back.holds(5)));
        }));
        until("the stop on the owner returned", || {
            returned.lock().unwrap().is_some()
        });
        assert_eq!(
            *returned.lock().unwrap(),
            Some((true, true, false)),
            "the run's let go of by the stop itself"
        );
        assert!((0..2).all(|at| stopped.owners.owner_of(at).is_none()));
        assert!(
            stopped.owners.owner_of(5).is_some(),
            "the later run's face stays"
        );
        stop_all(pool, &[&stopped]);
    }

    /// Two faces of a session opened in `pool`, two wide, both the first owner's, the second owner left
    /// with none; turned once.
    fn two_faces_of_the_first_owner(pool: &'static OwnerPool) -> Shared<Fake> {
        let session = Fake::new();
        // The start lays two places and makes both owners; one wide, the faces go to the first.
        assert!(session.open(pool));
        pool.name(NonZeroUsize::new(1)).expect("within the places");
        for at in 0..2 {
            assert!(session.give(pool, at, RUN));
            assert_eq!(session.owners.owner_of(at), Some(0));
        }
        until("turned", || session.passes.load(Ordering::SeqCst) > 0);
        session
    }

    /// A turn stuck in a callback holds its own face and no other: the face its owner is in no turn of
    /// goes back to the session's seat, which gives it to an owner not in a turn, whose turns of it go on
    /// while the callback blocks. CONTROL: before the block one thread turns both. Turned red by a
    /// pool that leaves a stuck owner's faces where they are, lets go of the face in its turn, or gives
    /// the stuck owner a face (`OwnerPool::choose`).
    #[test]
    fn a_turn_stuck_in_a_callback_holds_its_own_face_and_no_other() {
        let pool = pool(2);
        let session = two_faces_of_the_first_owner(pool);
        assert_eq!(session.threads().len(), 1, "CONTROL: one thread turns both");
        session.block_at.store(0, Ordering::SeqCst);
        session.block.store(true, Ordering::SeqCst);
        until("the callback blocks", || {
            session.in_turn.load(Ordering::SeqCst) == 0
        });
        // Two wide again: the second owner, idle since the start, is told and watches the turn.
        pool.name(NonZeroUsize::new(2)).expect("within the places");
        until("the other face is the seat's", || {
            session.given_back.load(Ordering::SeqCst) == 1
        });
        assert_eq!(session.owners.owner_of(1), None);
        assert_eq!(
            session.owners.owner_of(0),
            Some(0),
            "the face in its turn stays"
        );
        assert!(session.give(pool, 1, RUN), "as its seat gives it");
        assert_eq!(session.owners.owner_of(1), Some(1), "not to the stuck one");
        let before = session.passes.load(Ordering::SeqCst);
        until("its turns go on", || {
            session.passes.load(Ordering::SeqCst) > before + 2
        });
        assert_eq!(session.threads().len(), 2, "on the other owner's thread");
        assert_eq!(session.in_turn.load(Ordering::SeqCst), 0, "CONTROL: stuck");
        session.block.store(false, Ordering::SeqCst);
        stop_all(pool, &[&session]);
    }

    /// An owner that came to hold no face looks at the turns of the others again within
    /// [`IDLE_LOOK_MS`]: a turn that sticks after it went idle has the faces it is in no turn of back at
    /// their seat. CONTROL: the faces are on one owner, the other's session gone, before
    /// the block. Turned red by an idle owner that waits until it is told, which no stuck turn
    /// tells.
    #[test]
    fn an_owner_that_came_to_hold_no_face_takes_from_a_turn_that_sticks_later() {
        let pool = pool(2);
        let session = two_faces_of_the_first_owner(pool);
        pool.name(NonZeroUsize::new(2)).expect("within the places");
        let gone = Fake::new();
        assert!(gone.give(pool, 0, RUN));
        assert_eq!(gone.owners.owner_of(0), Some(1), "CONTROL: the other owner");
        until("turned", || gone.passes.load(Ordering::SeqCst) > 0);
        stop_all(pool, &[&gone]);
        assert_eq!(gone.owners.owner_of(0), None);
        session.block_at.store(0, Ordering::SeqCst);
        session.block.store(true, Ordering::SeqCst);
        until("the callback blocks", || {
            session.in_turn.load(Ordering::SeqCst) == 0
        });
        until("the other face is the seat's", || {
            session.owners.owner_of(1).is_none()
        });
        assert_eq!(session.owners.owner_of(0), Some(0));
        session.block.store(false, Ordering::SeqCst);
        stop_all(pool, &[&session]);
    }

    /// A turn is stuck once it has been seen at one count for two of the watchers' waits, on the
    /// clock and not by how many looks saw it: an owner holding faces looks at every wake of its
    /// own, and two such looks within a short turn judge nothing. A count that moved is seen
    /// afresh, and a count between turns (even) is never stuck.
    /// CONTROL: the same turn seen past the bound is stuck. Turned red by a judgement by looks
    /// (two at one count), or by a bound read from the first look of an earlier count (`Seen::look`).
    #[test]
    fn a_turn_is_stuck_by_the_time_it_was_seen_not_the_looks_that_saw_it() {
        let mut seen = Seen::default();
        assert!(
            !seen.look(3, unread),
            "a turn first seen is not stuck, and reads no clock"
        );
        assert!(
            !seen.look(3, at(1_000)),
            "its second look reads the clock and judges nothing"
        );
        assert!(
            !seen.look(3, at(1_000 + STUCK_US / 4)),
            "two looks within a short turn judge nothing"
        );
        assert!(
            seen.look(3, at(1_000 + STUCK_US)),
            "CONTROL: the same turn seen for the bound is stuck"
        );
        assert!(
            !seen.look(3, || None),
            "a session that left the pool judges nothing"
        );
        assert!(!seen.look(5, unread), "a count that moved is seen afresh");
        assert!(
            !seen.look(5, at(20 * STUCK_US)),
            "its bound is counted from when it was read"
        );
        assert!(!seen.look(6, unread), "a count between turns");
        assert!(
            !seen.look(6, unread),
            "an owner between turns is never stuck"
        );
    }

    /// An owner judges another's turn on the clock of the session it serves, read through
    /// the pool's register (`OwnerPool::session_now_us`): the turn is stuck once that clock passed
    /// its bound, whatever the host's clock did meanwhile, and its face goes back to the seat. The pool's
    /// two owners are made by hand with no thread, the first in a turn of the session holding its face.
    /// CONTROL: the turn is not stuck while the session's clock stands within the bound. Turned
    /// red by a look on any other clock (the host's monotonic one moves microseconds here), or one
    /// that reads the session's clock at its first look.
    #[test]
    fn a_turn_is_judged_on_the_clock_of_its_session() {
        let pool = owners_by_hand(2);
        let other = Fake::new();
        assert!(other.give(pool, 0, RUN));
        in_a_turn(pool, 0);
        let mut seen = [Seen::default(); MOST_OWNERS];
        let clock = |session: usize| pool.session_now_us(session);
        let mut look = || pool.shed_stuck(1, &mut seen, &clock);
        other.clock_us.store(5_000, Ordering::SeqCst);
        look();
        look();
        other.clock_us.store(5_000 + STUCK_US - 1, Ordering::SeqCst);
        look();
        assert_eq!(
            other.owners.owner_of(0),
            Some(0),
            "CONTROL: its face stays within the bound on the session's clock"
        );
        other.clock_us.store(5_000 + STUCK_US, Ordering::SeqCst);
        look();
        assert_eq!(other.owners.owner_of(0), None, "the bound passed");
        assert_eq!(other.given_back.load(Ordering::SeqCst), 1, "the seat's");
        assert_eq!(pool.session_now_us(0), None, "no session, no clock");
    }

    /// A callback that marks its owner blocked has the owner's other faces back at their seat as the mark
    /// is made, while the face in its turn stays, with no
    /// time for the clock to judge and no other owner asked. The mark is the calling owner's
    /// alone and held once: a thread that is no owner is told so, a wait inside a marked one that
    /// it is marked already; and it is let go of with its guard. The owner is given no face until its turn
    /// ends, the mark let go of or not. CONTROL: before the mark the owner
    /// holds both faces. Turned red by a mark that leaves the other face to the clock's bound
    /// (`OwnerPool::marked`), or an owner given a face again as the wait is over and the callback goes on.
    #[test]
    fn a_callback_that_marks_its_owner_blocked_has_its_other_faces_taken_at_once() {
        let pool = owners_by_hand(1);
        let session = Fake::new();
        for at in 0..2 {
            assert!(session.give(pool, at, RUN));
            assert_eq!(session.owners.owner_of(at), Some(0), "CONTROL");
        }
        assert!(
            matches!(pool.block_here(), CallbackWait::NoOwner),
            "the test's thread is in no owner's turn"
        );
        assert!(
            matches!(crate::mark_wait_in_callback(), CallbackWait::NoOwner),
            "nor one of the process's pool, by the door a receive asks"
        );
        session.in_turn.store(0, Ordering::SeqCst);
        let guard = marks(pool, 0, &session);
        assert!(matches!(guard, CallbackWait::Marked(_)) && pool.blocked(0));
        assert_eq!(session.owners.owner_of(1), None, "the other face went");
        assert_eq!(session.given_back.load(Ordering::SeqCst), 1);
        assert_eq!(
            session.owners.owner_of(0),
            Some(0),
            "the face in the turn stays"
        );
        assert!(
            matches!(marks(pool, 0, &session), CallbackWait::MarkedAlready),
            "a mark the turn holds is not taken again"
        );
        drop(guard);
        assert!(!pool.blocked(0), "the mark is let go of with its guard");
        assert!(!session.give(pool, 1, RUN), "its turn goes on");
        pool.turn_ends(0);
        assert!(session.give(pool, 1, RUN), "CONTROL: the turn ended");
    }

    /// The face an owner shed in a turn and was given again after it is held by its set again: the set let
    /// go of the link as the face went to the seat, whose wait it is on meanwhile. CONTROL: held before the
    /// turn, and by no set while it is the seat's. Turned red by an owner that keeps the face as one it
    /// never let go of (`Owned::follow` not asking whether the turn was shed), which no input of the link
    /// would wake.
    #[test]
    fn a_face_shed_and_given_again_is_held_by_its_owners_set_again() {
        let set = FakeSet::kept();
        let pool = pool(1);
        let place = &pool.lay().expect("the heap has room").places[0];
        place
            .keep(AnySet::try_new(set).expect("the heap has room"))
            .expect("the heap has room");
        place.live.store(true, Ordering::Release);
        let held = |at: usize| set.held.lock().unwrap().contains(&WaitOn::Socket(at));
        let session = Fake::new();
        let mut owner = OwnerLoop::new(0);
        let mut turn = || {
            let asked = pool.set(0).expect("kept above");
            let _ = pool.owner_turn(&mut owner, asked);
        };
        for at in 0..2 {
            assert!(session.give(pool, at, RUN));
        }
        turn();
        assert!(held(0) && held(1), "CONTROL: held before the turn");
        let marking = session.clone();
        *session.first.lock().unwrap() = Some(Box::new(move || {
            marking.in_turn.store(0, Ordering::SeqCst);
            drop(marks_here(pool, 0));
            marking.in_turn.store(NONE, Ordering::SeqCst);
        }));
        turn();
        assert_eq!(session.owners.owner_of(1), None, "CONTROL: shed");
        assert!(!held(1), "the set let go of the link with it");
        assert!(session.give(pool, 1, RUN), "given again after the turn");
        turn();
        assert!(held(1), "held again");
        assert!(held(0));
    }

    /// An owner serves one session at a time: a session none is left for is given one that another
    /// session has beside another, in no turn, which gives that session's faces back to its seat before it
    /// turns any face again; a session's one owner is taken from it by none. Each value of the first
    /// session's is then behind no callback of the second's. The owners are turned by the test. CONTROL:
    /// the first session's faces are on both owners. Turned red by a face given to an owner of another
    /// session (`OwnerPool::choose`), one taken in the middle of its turn or from a session that has no other
    /// (`OwnerPool::spared`), or an owner that turns faces of the session it left (`OwnerPool::sync`).
    #[test]
    fn an_owner_serves_one_session_at_a_time() {
        let pool = owners_by_hand(2);
        let [first, second, third] = [(); 3].map(|()| Fake::new());
        let mut owners = [OwnerLoop::new(0), OwnerLoop::new(1)];
        for at in 0..3 {
            assert!(first.give(pool, at, RUN));
        }
        assert_eq!(
            [0, 1, 2].map(|at| first.owners.owner_of(at)),
            [Some(0), Some(1), Some(0)],
            "CONTROL: on both owners"
        );
        for owner in &mut owners {
            let _ = pool.owner_turn(owner, pool.set(owner.me).expect("made by hand"));
        }
        in_a_turn(pool, 1);
        assert!(pool.may_own(second.at()), "the first session has two");
        assert!(second.give(pool, 0, RUN), "from the owner in no turn");
        assert_eq!(second.owners.owner_of(0), Some(0));
        assert!(!third.give(pool, 0, RUN), "each has one");
        assert!(!pool.may_own(third.at()) && pool.may_own(second.at()));
        pool.turn_ends(1);
        assert!(!third.give(pool, 0, RUN), "whatever turn it is in");
        let passes = first.passes.load(Ordering::SeqCst);
        let _ = pool.owner_turn(&mut owners[0], pool.set(0).expect("made by hand"));
        assert!(owners[0]
            .entries
            .iter()
            .all(|entry| entry.session == second.at()));
        assert_eq!(
            first.passes.load(Ordering::SeqCst),
            passes,
            "the owner turns no face of the session it left"
        );
        assert_eq!(second.passes.load(Ordering::SeqCst), 1);
        assert_eq!(first.given_back.load(Ordering::SeqCst), 2, "to its seat");
        assert!(first.give(pool, 0, RUN), "which gives it to the owner left");
        assert_eq!(first.owners.owner_of(0), Some(1));
        // Its faces gone, the owner is free for the third.
        second.stopped.store(usize::MAX, Ordering::SeqCst);
        let _ = pool.owner_turn(&mut owners[0], pool.set(0).expect("made by hand"));
        assert!(third.give(pool, 0, RUN));
        assert_eq!(third.owners.owner_of(0), Some(0));
    }

    /// The calls a session's seat leaves owed are an owner's to make while one that serves the session, or
    /// none, may come to them, and the seat's own once every owner of the session is stuck in a callback,
    /// as where another session has them all: such a callback may wait for that very call. CONTROL: owed while
    /// the session's owner is in a turn not judged yet. Turned red by calls left to a turn that does not
    /// end (`OwnerPool::shed`), or owed to an owner of another session (`OwnerPool::caller`).
    #[test]
    fn calls_whose_owners_are_all_stuck_are_the_seats_to_make() {
        let pool = owners_by_hand(1);
        let (session, other) = (Fake::new(), Fake::new());
        let owe = |of: &Shared<Fake>| {
            pool.owe(SessionReach {
                session: of.at(),
                owners: &of.owners,
                reach: HoldSession::new(&|| Some(Reach::of(of.clone()))),
                made: MakeSet::new(&|| Ok(None)),
            })
        };
        assert!(session.give(pool, 0, RUN));
        assert!(!owe(&other), "its one owner is another session's");
        in_a_turn(pool, 0);
        assert!(owe(&session), "CONTROL: owed to the turn's end");
        session.in_turn.store(0, Ordering::SeqCst);
        let mark = marks(pool, 0, &session);
        assert!(matches!(mark, CallbackWait::Marked(_)));
        assert_eq!(
            session.calls_taken_back.load(Ordering::SeqCst),
            1,
            "the calls owed are the seat's"
        );
        assert!(!owe(&session), "and those left after them");
        drop(mark);
        pool.turn_ends(0);
        assert!(owe(&session), "CONTROL: the turn ended");
        assert_eq!(session.calls_taken_back.load(Ordering::SeqCst), 1);
    }

    /// `owners` owners of a pool of that width, made by hand with no thread, none in a turn.
    fn owners_by_hand(owners: usize) -> &'static OwnerPool {
        let pool = pool(owners);
        for place in &pool.lay().expect("the heap has room").places[..owners] {
            let set = FakeSet::owned();
            place.keep(set).expect("the heap has room");
            place.live.store(true, Ordering::Release);
        }
        pool
    }

    /// The owner `member` of `pool` in a turn, as one begins it, unless it is in one.
    fn in_a_turn(pool: &'static OwnerPool, member: usize) {
        let state = pool.lock().expect("laid");
        if !pool.in_turn(member) {
            pool.turn_begins(pool.place(member).expect("laid"));
        }
        drop(state);
    }

    /// The answer to a mark asked in a turn of `session` by the owner `member`, whose thread the
    /// test's is for the ask alone.
    fn marks(pool: &'static OwnerPool, member: usize, session: &Shared<Fake>) -> CallbackWait {
        pool.serve(member, session.at());
        in_a_turn(pool, member);
        marks_here(pool, member)
    }

    /// The answer to a mark asked in the turn the owner `member` is in, whose thread the test's is for the
    /// ask alone.
    fn marks_here(pool: &'static OwnerPool, member: usize) -> CallbackWait {
        let place = &pool.lay().expect("the heap has room").places[member];
        place
            .word
            .store(wz_platform::os::current_word(), Ordering::Release);
        let answer = pool.block_here();
        place.word.store(0, Ordering::Release);
        answer
    }

    /// Every owner of a pool may wait in a callback at once, whatever its width, one owner wide too: the
    /// seat of each session is no owner, and reads what the waits wait for. CONTROL: an owner marked
    /// already is told so. Turned red by a mark that keeps an owner back to read
    /// (`OwnerPool::mark_here`).
    #[test]
    fn every_owner_of_a_pool_may_wait_at_once() {
        let session = Fake::new();
        for width in [1, 3] {
            let pool = owners_by_hand(width);
            let held: Vec<_> = (0..width)
                .map(|member| marks(pool, member, &session))
                .collect();
            assert!(
                held.iter()
                    .all(|mark| matches!(mark, CallbackWait::Marked(_))),
                "{width} wide"
            );
            assert!(
                matches!(marks(pool, 0, &session), CallbackWait::MarkedAlready),
                "CONTROL: {width} wide"
            );
        }
    }

    /// The wait that would hold the last of the receive buffers a session's links share is refused,
    /// told how many of the session's waits they leave room for, while a turn of another session,
    /// whose links share others, is marked. CONTROL: a session each of whose faces has a buffer of
    /// its own is refused none for its buffers. Turned red by a mark that does not count the
    /// session's waits against its buffers, or counts another session's (`OwnerPool::block_here`).
    #[test]
    fn a_wait_for_the_last_shared_receive_buffer_is_refused() {
        use super::seat_run;

        let pool = owners_by_hand(6);
        let [sharing, other, own] = [2, 2, 0].map(|buffers| {
            let session = Fake::new();
            session.shared_buffers.store(buffers, Ordering::SeqCst);
            let reach = || Some(Reach::of(session.clone()));
            assert!(seat_run(
                &mut pool.lay().expect("the heap has room").lock(),
                session.at(),
                RUN,
                HoldSession::new(&reach),
                &session.owners
            ));
            session
        });
        let first = marks(pool, 0, &sharing);
        assert!(matches!(first, CallbackWait::Marked(_)));
        assert!(matches!(
            marks(pool, 1, &sharing),
            CallbackWait::Refused(CallbackWaitRefused::ReceiveBuffers { waits: 1 })
        ));
        let apart = marks(pool, 2, &other);
        assert!(
            matches!(apart, CallbackWait::Marked(_)),
            "another session's links share other buffers"
        );
        let owned = [3, 4].map(|member| marks(pool, member, &own));
        assert!(
            owned
                .iter()
                .all(|mark| matches!(mark, CallbackWait::Marked(_))),
            "CONTROL: faces with a buffer each"
        );
        drop(first);
        assert!(matches!(marks(pool, 1, &sharing), CallbackWait::Marked(_)));
    }

    /// A wait an owner counted for a session's faces ends once they left it for the seat,
    /// with no turn of them by the owner that counted it: a test reads the owners waiting on a
    /// session's faces from those counts. The faces go as the owner is given up to another session.
    /// CONTROL: the owner counted a wait for them. Turned red by an owner that lets go of the session's entry with
    /// its wait counted begun and never ended (`Entry`'s drop).
    #[test]
    fn a_wait_counted_for_faces_that_moved_ends_with_the_move() {
        let pool = owners_by_hand(2);
        let (session, other) = (Fake::new(), Fake::new());
        let mut owner = OwnerLoop::new(0);
        let mut turn = || {
            let _ = pool.owner_turn(&mut owner, pool.set(0).expect("made by hand"));
        };
        for at in 0..2 {
            assert!(session.give(pool, at, RUN));
        }
        let counted = || {
            let waits = session.waits.load(Ordering::SeqCst);
            (waits, session.waits_ended.load(Ordering::SeqCst))
        };
        turn();
        assert_eq!(counted(), (1, 0), "CONTROL: a wait counted");
        assert!(other.give(pool, 0, RUN));
        assert_eq!(other.owners.owner_of(0), Some(0), "from the first owner");
        turn();
        assert_eq!(counted(), (1, 1));
        assert_eq!(session.owners.owner_of(0), None, "CONTROL: the face went");
    }

    /// An owner's wait looks awake for the pool's budget before it sleeps, one that found a face
    /// looks again at the next wait, and one that found none makes the next waits sleep at once,
    /// one, then three; a wake ends the wait as a face does but counts as none found. CONTROL: a
    /// pool with no budget sleeps at once. Turned red by a look made with no budget, by a wait
    /// bounded at nothing or an owner of no face, by a wake the owner sleeps past, or by looks
    /// that find nothing and go on at every wait.
    #[test]
    fn an_owner_looks_awake_while_its_looks_find_its_faces() {
        let pool = pool(1);
        let fake = Fake::new();
        let set = FakeSet::kept();
        let asked = AnySet::try_new(set).expect("the heap has room");
        let mut owner = OwnerLoop::new(0);
        owner.entries.push(Entry {
            of: HeldRun {
                place: 0,
                run: RUN,
                reach: Reach::of(fake.clone()),
            },
            session: fake.at(),
            base: 0,
            mine: OwnedRun::default(),
            over: false,
        });
        let made = || {
            (
                set.looks.load(Ordering::SeqCst),
                set.sleeps.load(Ordering::SeqCst),
            )
        };
        assert_eq!(pool.wait(&mut owner, &asked, 1), 0);
        assert_eq!(made(), (0, 1), "CONTROL: no budget, no look");
        pool.set_read_spin(Duration::from_micros(50));
        *set.awake.lock().unwrap() = vec![Some(2), Some(0), None, Some(1), Some(1)];
        assert_eq!(pool.wait(&mut owner, &asked, 1), 2, "what the look found");
        assert_eq!(made(), (1, 1), "found awake: no sleep");
        pool.wait(&mut owner, &asked, 0);
        assert_eq!(made(), (1, 2), "a wait bounded at nothing looks once");
        assert_eq!(pool.wait(&mut owner, &asked, 1), 0, "a wake");
        assert_eq!(made(), (2, 2), "which ends the wait");
        pool.wait(&mut owner, &asked, 1);
        assert_eq!(made(), (2, 3), "one look found no face: one wait skips");
        pool.wait(&mut owner, &asked, 1);
        assert_eq!(
            made(),
            (3, 4),
            "the next looks, and sleeps for finding nothing"
        );
        for _ in 0..3 {
            pool.wait(&mut owner, &asked, 1);
        }
        assert_eq!(made(), (3, 7), "two in a row: three waits skip");
        assert_eq!(pool.wait(&mut owner, &asked, 1), 1);
        assert_eq!(pool.wait(&mut owner, &asked, 1), 1);
        assert_eq!(made(), (5, 7), "a face found starts over");
        owner.entries.clear();
        pool.wait(&mut owner, &asked, 1);
        assert_eq!(made(), (5, 8), "an owner of no face sleeps");
    }

    /// The looks that find nothing thin out to one wait in a thousand and twenty-four, whatever
    /// their number. Turned red by a skip that overflows or grows on past it.
    #[test]
    fn looks_that_find_nothing_thin_out_to_one_in_a_thousand() {
        let mut gate = SpinGate::default();
        for _ in 0..40 {
            while !gate.due() {}
            gate.looked(false);
        }
        let skipped = (0..).take_while(|_| !gate.due()).count();
        assert_eq!(skipped, 1023);
        gate.looked(true);
        assert!(gate.due(), "a face found looks at the next wait");
    }

    /// The pool is two wide where nothing names a width, whatever the host's CPUs, as upstream's
    /// receive runtime has two workers unless its variable names more, and as named wherever a
    /// count is, one among them. CONTROL: unnamed, two. Turned red by a width read from the host's
    /// CPUs, or a name the width does not read.
    #[test]
    fn the_pool_is_two_wide_where_nothing_names_a_width_whatever_the_cpus() {
        let pool = Box::leak(Box::new(OwnerPool::new()));
        assert_eq!(
            crate::engine::READ_TEAM,
            2,
            "upstream's two receive workers"
        );
        assert_eq!(pool.width(), 2, "CONTROL: unnamed");
        assert_eq!(pool.name(NonZeroUsize::new(1)), Ok(()));
        assert_eq!(pool.width(), 1, "a count named below the default");
        assert_eq!(pool.name(NonZeroUsize::new(MOST_OWNERS)), Ok(()));
        assert_eq!(pool.width(), MOST_OWNERS, "as many as the places");
        assert_eq!(pool.name(None), Ok(()));
        assert_eq!(pool.width(), 2, "two again once the name is let go");
    }

    /// A width named past the pool's places is refused, not narrowed to them, and the width named
    /// before is kept: before the start the build's places are the most, after it the places it
    /// laid. The library's door is the process pool's (`tests/read_team_door.rs`, a process of
    /// its own). CONTROL: the places themselves are named. Turned red by a width clamped to the
    /// places, or a refused name that is kept.
    #[test]
    fn a_width_named_past_the_places_is_refused_not_narrowed() {
        let pool = Box::leak(Box::new(OwnerPool::new()));
        assert_eq!(pool.name(NonZeroUsize::new(MOST_OWNERS)), Ok(()), "CONTROL");
        let past = crate::engine::ReadTeamRefused {
            named: MOST_OWNERS + 1,
            most: MOST_OWNERS,
        };
        assert_eq!(pool.name(NonZeroUsize::new(MOST_OWNERS + 1)), Err(past));
        assert_eq!(pool.width(), MOST_OWNERS, "the width named before is kept");
    }

    /// Run each owner `pool` hands its driver on a thread of the test's: its turns, each followed by
    /// a look a millisecond on (the test's sets name no handle). Counts the owners handed over.
    #[cfg(feature = "driven-reader")]
    fn driven_by_the_test(pool: &'static OwnerPool) -> Arc<AtomicUsize> {
        let started = Arc::new(AtomicUsize::new(0));
        let count = started.clone();
        assert!(pool.drive_owners(Box::new(
            move |mut owner: Box<dyn wz_capi_port::DrivenOwner>| {
                count.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    let mut waits = Vec::new();
                    while let wz_capi_port::DrivenTurn::Wait { ms } = owner.turn(&mut waits) {
                        assert_eq!(waits, [wz_capi_port::DriveHandle::Unnamed]);
                        std::thread::sleep(Duration::from_millis(u64::from(ms.min(1))));
                    }
                });
            }
        )));
        started
    }

    /// Where a driver turns the pool's owners, the start makes as many as the width and hands each
    /// to it, no thread of the pool's, and they turn the faces given after; a stop takes the faces
    /// back from the driven owners as from threads; unnamed, the pool is as wide as its places (the
    /// build's before the start, the ones the start laid after). A
    /// second driver is refused and the first kept. CONTROL: no owner before the start. Turned
    /// red by an owner made as a thread where a driver is installed, an owner made and never
    /// handed over, a driven owner whose turns never step its faces, or a driven pool as narrow
    /// as the CPUs.
    #[cfg(feature = "driven-reader")]
    #[test]
    fn a_driven_pools_owners_are_its_drivers_and_turn_their_faces() {
        let pool = pool(2);
        let started = driven_by_the_test(pool);
        assert!(
            !pool.drive_owners(Box::new(|_owner: Box<dyn wz_capi_port::DrivenOwner>| {})),
            "a second driver is refused"
        );
        assert_eq!(pool.owners_now(), 0, "CONTROL: no start, no owner");
        pool.name(None).expect("no width named is past the places");
        assert_eq!(
            pool.width(),
            MOST_OWNERS,
            "unnamed before the start, an owner a face up to the build's places"
        );
        pool.name(NonZeroUsize::new(2))
            .expect("the build holds that many owners");
        let fakes = [Fake::new(), Fake::new()];
        assert!(fakes[0].open(pool));
        assert_eq!(
            started.load(Ordering::SeqCst),
            2,
            "as many handed over at the start as the width"
        );
        for fake in &fakes {
            assert!(fake.give(pool, 0, RUN), "every face goes to an owner");
        }
        assert_eq!(
            started.load(Ordering::SeqCst),
            2,
            "none made after the start"
        );
        assert_eq!(pool.owners_now(), 2);
        assert!(
            pool.lay()
                .expect("the heap has room")
                .lock()
                .slots
                .iter()
                .all(|slot| slot.thread.is_none()),
            "no owner is a thread of the pool's"
        );
        for fake in &fakes {
            until("each session's face turned by a driven owner", || {
                fake.passes.load(Ordering::SeqCst) > 0
            });
        }
        stop_all(pool, &fakes.iter().collect::<Vec<_>>());
        for fake in &fakes {
            assert_eq!(fake.owners.owner_of(0), None, "the stop took the face back");
        }
        pool.name(None).expect("no width named is past the places");
        // The contract's `ReadTeamRefused::most`: once laid, the most is the places laid.
        assert_eq!(
            pool.width(),
            2,
            "unnamed after the start, the places it laid"
        );
    }

    /// One owner that serves one session after another, opened in different spans, one of them in none,
    /// turns each session's faces and makes its owed calls in the span that session was opened in, where
    /// the build carries spans (`wz-platform`'s `tracing-instrument`, without which the carrier is
    /// of no size), and in none where it does not. The owner is turned by the test itself, in no
    /// span. CONTROL: the owner made at the first session's start serves every session. Turned red by a
    /// turn or an owed call made outside its session's span (`Reach::own_pass`,
    /// `Reach::hand_owed`), or in the one the owner was made in.
    #[cfg(feature = "driven-reader")]
    #[test]
    fn an_owner_of_many_sessions_faces_turns_each_in_the_span_it_was_opened_in() {
        let dispatch = tracing::Dispatch::new(tracing_subscriber::registry());
        tracing::dispatcher::with_default(&dispatch, || {
            let pool = pool(1);
            let handed = Arc::new(wz_host_sync::Mutex::new(Vec::new()));
            let into = handed.clone();
            assert!(pool.drive_owners(Box::new(move |owner| into.lock().push(owner))));
            let (one, other) = (tracing::info_span!("one"), tracing::info_span!("other"));
            assert!(one.id().is_some(), "the subscriber gives spans ids");
            let fakes = [
                (one.in_scope(Fake::new), one.id()),
                (other.in_scope(Fake::new), other.id()),
                (Fake::new(), None),
            ];
            let mut owner = None;
            let carries = core::mem::size_of::<CallerSpan>() > 0;
            for (fake, opened_in) in &fakes {
                assert!(fake.give(pool, 0, RUN), "the one owner takes the face");
                assert_eq!(fake.owners.owner_of(0), Some(0), "CONTROL: one owner");
                assert!(fake.owe(pool), "and is owed the session's calls");
                let owner =
                    owner.get_or_insert_with(|| handed.lock().pop().expect("handed at the start"));
                assert!(handed.lock().is_empty(), "CONTROL: one owner");
                let mut turn = || {
                    let mut waits = Vec::new();
                    assert!(matches!(
                        owner.turn(&mut waits),
                        wz_capi_port::DrivenTurn::Wait { .. }
                    ));
                };
                turn();
                let opened_in = opened_in.clone().filter(|_| carries);
                assert_eq!(
                    *fake.spans.lock(),
                    [opened_in.clone(), opened_in],
                    "its owed calls and its face's turn, in its opener's span alone"
                );
                // Its run over, the owner lets go of its face and is free for the next.
                fake.stopped.store(usize::MAX, Ordering::SeqCst);
                turn();
                assert_eq!(fake.owners.owner_of(0), None);
            }
            drop(owner);
            stop_all(pool, &fakes.each_ref().map(|(fake, _)| fake));
        });
    }

    /// An owner its driver drops before it ended, as an executor that went drops its tasks, frees
    /// its place: the start handed the width's owners and the driver dropped each, so no owner
    /// runs, a face given after stays with its seat, and a stop of the session returns at once.
    /// CONTROL: the start handed the owners over. Turned red by a dropped owner whose place stays
    /// taken, a face given to it that nobody turns, which the stop would wait for.
    #[cfg(feature = "driven-reader")]
    #[test]
    fn an_owner_its_driver_drops_gives_its_faces_back() {
        let pool = pool(2);
        let started = Arc::new(AtomicUsize::new(0));
        let count = started.clone();
        // Each owner is dropped as the start returns.
        assert!(pool.drive_owners(Box::new(
            move |_owner: Box<dyn wz_capi_port::DrivenOwner>| {
                count.fetch_add(1, Ordering::SeqCst);
            }
        )));
        let fake = Fake::new();
        assert!(fake.open(pool));
        assert_eq!(started.load(Ordering::SeqCst), 2, "CONTROL: handed over");
        assert_eq!(pool.owners_now(), 0, "each place is free again");
        assert!(!fake.give(pool, 4, RUN), "no owner runs: the seat keeps it");
        assert_eq!(fake.owners.owner_of(4), None, "nobody owns it");
        let began = Instant::now();
        let _ = reclaim_whole(pool, fake.at(), None, &fake.owners);
        assert!(
            began.elapsed() < Duration::from_secs(1),
            "the stop waited for nothing"
        );
        pool.close_owners(&fake.owners);
    }

    /// The runtime variable is read once for the pool: its count is the width where the program
    /// names none, a name of the program's comes first and, let go of, gives the width back to the
    /// variable's count, and a variable that names no count leaves two. CONTROL: two before the
    /// variable is read. Turned red by a width that does not read the variable's count, a variable
    /// read again, or a program's name that does not come first.
    #[test]
    fn the_runtime_variable_names_the_width_once_where_the_program_names_none() {
        let pool = Box::leak(Box::new(OwnerPool::new()));
        assert_eq!(pool.width(), 2, "CONTROL: unnamed");
        assert_eq!(
            pool.configure(|| Ok(NonZeroUsize::new(MOST_OWNERS))),
            Ok(())
        );
        assert_eq!(pool.width(), MOST_OWNERS, "the variable's count");
        assert_eq!(
            pool.configure(|| panic!("the variable is read once")),
            Ok(())
        );
        assert_eq!(pool.width(), MOST_OWNERS, "kept");
        assert_eq!(pool.name(NonZeroUsize::new(1)), Ok(()));
        assert_eq!(pool.width(), 1, "the program's name comes first");
        assert_eq!(pool.name(None), Ok(()));
        assert_eq!(
            pool.width(),
            MOST_OWNERS,
            "the variable's count once the name is let go"
        );

        let none = Box::leak(Box::new(OwnerPool::new()));
        assert_eq!(none.configure(|| Ok(None)), Ok(()));
        assert_eq!(none.width(), 2, "a variable that names no count");
    }

    /// A variable that names more receive workers than the pool has places refuses the open from
    /// its first reading on, as any variable the build cannot run, and is not narrowed to them;
    /// the width stays two. CONTROL: as many workers as places are taken. Turned red by a count
    /// clamped to the places, or a refusal not kept.
    #[test]
    fn a_runtime_variable_past_the_places_is_refused_not_narrowed() {
        let fits = Box::leak(Box::new(OwnerPool::new()));
        assert_eq!(
            fits.configure(|| Ok(NonZeroUsize::new(MOST_OWNERS))),
            Ok(()),
            "CONTROL"
        );
        let pool = Box::leak(Box::new(OwnerPool::new()));
        let past = RuntimeVariableRefused::PastPlaces {
            workers: MOST_OWNERS + 1,
            most: MOST_OWNERS,
        };
        assert_eq!(
            pool.configure(|| Ok(NonZeroUsize::new(MOST_OWNERS + 1))),
            Err(past)
        );
        assert_eq!(
            pool.configure(|| Ok(NonZeroUsize::new(1))),
            Err(past),
            "read once"
        );
        assert_eq!(pool.width(), 2, "no count was taken");
    }

    /// A variable that is no configuration of the runtimes refuses from its first reading on and
    /// is not read again, as upstream's runtimes panic at every use past such a text; the width
    /// stays two. Turned red by a refusal not kept, or a variable read again past it.
    #[test]
    fn a_runtime_variable_refused_is_the_answer_to_every_call_after_it() {
        let pool = Box::leak(Box::new(OwnerPool::new()));
        let refused = RuntimeVariableRefused::NoThreads { at: 22 };
        assert_eq!(pool.configure(|| Err(refused)), Err(refused));
        assert_eq!(
            pool.configure(|| Ok(NonZeroUsize::new(1))),
            Err(refused),
            "read once"
        );
        assert_eq!(pool.width(), 2, "no count was named");
    }

    /// A record nobody wrote a mark in names no owner of any row, the first owner's mark of the
    /// first run names it, and a walk of the marks reaches every row given, in the record and past
    /// it, and none past the last. Turned red by a mark of an owner that is zero bytes, or by a
    /// give that leaves its row out of the walk.
    #[test]
    fn a_walk_of_the_marks_ends_past_the_last_row_given() {
        let owners = Owners::new(LaterMarks::for_a_test());
        assert!((0..MAX_FACE_SETS).all(|at| owners.owner_of(at).is_none()));
        assert_eq!(owners.given_rows(), 0..0, "no row was given");
        owners.give(0, RowOwner::new(0, 0));
        assert_eq!(owners.owner_of(0), Some(0), "the first owner of run 0");
        assert_eq!(owners.given_rows(), 0..1);
        let last = MAX_FACE_SETS - 1;
        owners.give(last, RowOwner::new(1, RUN));
        assert_eq!(owners.owner_of(last), Some(1));
        assert_eq!(owners.given_rows(), 0..MAX_FACE_SETS);
        assert!(owners.release(last, RowOwner::new(1, RUN)));
        assert_eq!(owners.owner_of(last), None);
        assert!(owners.owns(0, 0, 0), "CONTROL: the other row is its own");
        owners.give(MAX_FACE_SETS, RowOwner::new(0, RUN));
        assert_eq!(
            owners.given_rows(),
            0..MAX_FACE_SETS,
            "a row past the table"
        );
    }

    /// The word of room for a get is taken as it was owed, once: that it came, that it did not come
    /// in time, or neither. Both owed before a thread takes them are taken as room that came, which
    /// is told first. Turned red by one bit for the two words, or by the late one read first.
    #[cfg(all(
        feature = "advanced",
        feature = "query",
        any(feature = "listen", feature = "group")
    ))]
    #[test]
    fn the_word_of_room_for_a_get_is_taken_as_it_was_owed() {
        let owners = Owners::new(LaterMarks::for_a_test());
        let owe = |get_room| {
            owners.owe(super::SeatCalls {
                get_room,
                ..Default::default()
            });
        };
        for word in [None, Some(false), Some(true)] {
            owe(word);
            assert_eq!(owners.owes(), word.is_some(), "{word:?}");
            assert_eq!(owners.take_owed().get_room, word);
            assert!(!owners.owes(), "{word:?}: taken once");
        }
        owe(Some(true));
        owe(Some(false));
        assert_eq!(owners.take_owed().get_room, Some(false), "both owed");
    }

    /// The periodic jobs noted stay noted as a thread takes the calls, each taker told of them, until
    /// one takes them to run, and the other calls are taken once. CONTROL: none is handed on before.
    /// Turned red by a take of the calls that takes the jobs' note (`Owners::take_owed`), at which the
    /// seat would find them due again while the taker makes the calls before them.
    #[cfg(feature = "ticker")]
    #[test]
    fn the_jobs_noted_stay_noted_until_a_thread_runs_them() {
        let owners = Owners::new(LaterMarks::for_a_test());
        assert_eq!(owners.jobs_handed_ms(), 0, "CONTROL");
        owners.owe(super::SeatCalls {
            matching: true,
            jobs_due_ms: Some(7),
            ..Default::default()
        });
        let first = owners.take_owed();
        assert_eq!((first.matching, first.jobs_due_ms), (true, Some(7)));
        assert_eq!(owners.jobs_handed_ms(), 7, "handed on until they run");
        let second = owners.take_owed();
        assert_eq!((second.matching, second.jobs_due_ms), (false, Some(7)));
        assert!(owners.take_jobs());
        assert_eq!(owners.jobs_handed_ms(), 0);
        assert!(!owners.take_jobs() && !owners.owes(), "taken once");
    }

    /// A row is its owner's of the run it was given in alone: released only by that
    /// owner's mark, so a run that is over is told from a later one, and a row given to another
    /// owner since is not released by the first. CONTROL: a row given is its owner's. Turned red by a
    /// mark that names the place alone, or a release that reads no owner.
    #[test]
    fn a_row_is_its_owners_of_its_run_alone() {
        let owners = Owners::new(LaterMarks::for_a_test());
        assert_eq!(owners.owner_of(2), None);
        owners.give(2, RowOwner::new(0, RUN));
        assert!(owners.owns(2, 0, RUN), "CONTROL: the owner's row");
        assert!(!owners.owns(2, 0, RUN + 1), "not the later run's");
        assert!(!owners.owns(2, 1, RUN), "not another owner's");
        assert!(owners.release(2, RowOwner::new(0, RUN)));
        owners.give(2, RowOwner::new(1, RUN));
        assert!(
            !owners.release(2, RowOwner::new(0, RUN)),
            "the first releases it no more"
        );
        assert!(owners.owns(2, 1, RUN));
        assert!(
            !owners.release_run(2, RUN + 1),
            "a later run's sweep leaves it"
        );
        assert!(owners.release_run(2, RUN), "its own run's sweep takes it");
        assert_eq!(owners.owner_of(2), None);
        owners.give(MAX_FACE_SETS, RowOwner::new(0, RUN));
        owners.give(3, RowOwner::new(super::MARKED, RUN));
        assert_eq!(owners.owner_of(3), None, "no owner past the bound");
        assert!(
            !owners.release(MAX_FACE_SETS, RowOwner::new(0, RUN)),
            "no row past the table"
        );
        let wrapped = RUN + super::RUN_MARKS;
        owners.give(7, RowOwner::new(1, wrapped));
        assert!(
            owners.release(7, RowOwner::new(1, RUN)),
            "a run past the bits wraps"
        );
    }

    /// A run of a session whose mark reads as a placed run's of that session (`RUN_MARKS` runs
    /// apart) is given no row, its row left with the seat: under the pool's lock a placed run's
    /// rows are read by their marks alone. A run of other bits, and another session's run of the
    /// same bits, are given theirs. CONTROL: the placed run's row is given. Turned red by a place
    /// given to a run by its full value alone (`marked_alike` not asked in `seat_run`).
    #[test]
    fn a_run_marked_as_a_placed_runs_of_its_session_is_given_no_row() {
        let pool = pool(2);
        let (session, other) = (Fake::new(), Fake::new());
        assert!(
            other.give(pool, 1, RUN + super::RUN_MARKS),
            "another session's run of the same bits"
        );
        assert!(
            session.give(pool, 0, RUN),
            "CONTROL: the run's row is given"
        );
        assert!(
            !session.give(pool, 1, RUN + super::RUN_MARKS),
            "a run the marks read as the placed one"
        );
        assert_eq!(session.owners.owner_of(1), None, "its row stays the seat's");
        assert!(session.give(pool, 2, RUN + 1), "a run of other bits");
        stop_all(pool, &[&session, &other]);
    }

    /// An owner lets go of a row of its run where that run holds its place still: a run leaves its
    /// place once no row is marked its own, so a row marked as its run's after that is a later
    /// run's of the same bits, which stays that run's. CONTROL: the mark alone reads the later run's
    /// row as the earlier run's, and the later run's owner releases it. Turned red by a leave that
    /// reads the mark alone (`OwnerPool::leave` not asking `PoolSeat::holds`).
    #[test]
    fn an_owner_releases_no_row_of_a_later_run_its_mark_reads_as_its_own() {
        use super::{seat_run, seated};

        let pool = pool(1);
        let session = Fake::new();
        let later = RUN + super::RUN_MARKS;
        let place = {
            let mut state = pool.lay().expect("the heap has room").lock();
            let reach = || Some(Reach::of(session.clone()));
            assert!(seat_run(
                &mut state,
                session.at(),
                later,
                HoldSession::new(&reach),
                &session.owners
            ));
            let place = seated(&state).next().map(|(_, seat)| seat.place(0));
            place.expect("the later run's place")
        };
        session.owners.give(1, RowOwner::new(0, later));
        assert!(
            session.owners.owns(1, 0, RUN),
            "CONTROL: the mark alone reads it as the earlier run's"
        );
        let entry = |run: usize| Entry {
            of: HeldRun {
                place,
                run,
                reach: Reach::of(session.clone()),
            },
            session: session.at(),
            base: 0,
            mine: OwnedRun {
                faces: std::vec![super::Owned {
                    at: 1,
                    on: None,
                    link: 0,
                    room: false,
                    owed: false,
                }],
                ..OwnedRun::default()
            },
            over: true,
        };
        pool.leave(0, &mut entry(RUN), |_| true);
        assert_eq!(
            session.owners.owner_of(1),
            Some(0),
            "the later run's row stays"
        );
        assert_eq!(session.given_back.load(Ordering::SeqCst), 0);
        pool.leave(0, &mut entry(later), |_| true);
        assert_eq!(
            session.owners.owner_of(1),
            None,
            "CONTROL: the later run's owner releases it"
        );
        assert_eq!(session.given_back.load(Ordering::SeqCst), 1);
    }

    /// A session goes into the pool's list at the smallest number no session in it holds, at its
    /// end, held by it; a third run of a session finds no place; a session that needs no place
    /// leaves the list, its hold given back, and its number goes to the next. Turned red by a
    /// number another session in the list holds (`link`), a run placed past a session's two
    /// places (`seat_run`), or a session the list keeps once it needs no place
    /// (`unlink_unneeded`).
    #[test]
    fn a_session_is_listed_at_a_free_number_and_let_go_once_unneeded() {
        use super::{placed, seat_run, seated, unlink_unneeded, unmarked};

        let pool = pool(1);
        let (first, second, third, fourth) = (Fake::new(), Fake::new(), Fake::new(), Fake::new());
        let mut state = pool.lay().expect("the heap has room").lock();
        for fake in [&first, &second, &third] {
            let reach = || Some(Reach::of(fake.clone()));
            assert!(seat_run(
                &mut state,
                fake.at(),
                RUN,
                HoldSession::new(&reach),
                &fake.owners
            ));
        }
        let numbers = |state: &super::State| -> Vec<(usize, usize)> {
            seated(state)
                .map(|(_, seat)| (seat.session, seat.number))
                .collect()
        };
        assert_eq!(
            numbers(&state),
            [(first.at(), 0), (second.at(), 1), (third.at(), 2)],
            "in the order they went in"
        );
        assert_eq!(Shared::holders(&second), 2, "the list holds each session");
        assert!(
            unlink_unneeded(&mut state).is_none(),
            "CONTROL: each has a run placed"
        );

        let reach = || Some(Reach::of(first.clone()));
        assert!(seat_run(
            &mut state,
            first.at(),
            RUN + 1,
            HoldSession::new(&reach),
            &first.owners
        ));
        assert!(
            !seat_run(
                &mut state,
                first.at(),
                RUN + 2,
                HoldSession::new(&reach),
                &first.owners
            ),
            "no third run"
        );
        assert_eq!(placed(&state).count(), 4);
        assert_eq!(
            Shared::holders(&first),
            2,
            "one hold of the list's for both runs"
        );

        unmarked(&mut state, |session, _| session == second.at());
        let gone = unlink_unneeded(&mut state).expect("the session with no run leaves");
        assert_eq!(
            Shared::holders(&second),
            2,
            "CONTROL: the list's hold, handed out"
        );
        drop(gone);
        assert_eq!(Shared::holders(&second), 1, "given back");
        let reach = || Some(Reach::of(fourth.clone()));
        assert!(seat_run(
            &mut state,
            fourth.at(),
            RUN,
            HoldSession::new(&reach),
            &fourth.owners
        ));
        assert_eq!(
            numbers(&state),
            [(first.at(), 0), (third.at(), 2), (fourth.at(), 1)],
            "the number let go of, at the end"
        );
    }

    /// A slot runs on the thread it is handed where it holds none, and a slot holding its owner's
    /// thread keeps it when handed another. Turned red by a slot that assigns over the thread it
    /// holds.
    #[test]
    fn a_slot_holding_a_thread_keeps_it() {
        use super::{os, Slot};

        let released = Arc::new(AtomicBool::new(false));
        let release = Arc::clone(&released);
        let (held, _) = os::spawn(move || {
            while !release.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
        })
        .expect("the host gives a thread");
        let (other, _) = os::spawn(|| {}).expect("the host gives a thread");
        until("the other thread ends", || other.is_finished());
        let mut slot = Slot::new();
        slot.run_on(held);
        slot.run_on(other);
        let kept = slot.thread.take().expect("a thread is held");
        assert!(!kept.is_finished(), "the thread held first is kept");
        released.store(true, Ordering::Release);
        kept.join();
    }

    /// The pool's one record of who owns a row, its marks, searched by the model checker under
    /// the schedules of a give, a shed and a stop beside the owners' turns.
    #[cfg(feature = "model")]
    mod searched {
        use std::boxed::Box;
        use std::sync::atomic::AtomicUsize as Counted;
        use std::vec::Vec;

        use core::num::NonZeroUsize;

        use wz_host_sync::model::{check_with, scope, Sampled, Search};
        use wz_platform::os;
        use wz_runtime_coop::kept::Shared;
        use wz_runtime_coop::session_drive::{AnySet, ReadySet, WaitOn};

        use super::super::{
            LaterMarks, LentSet, LinkInSet, OwnedRun, OwnerLoop, OwnerPool, Owners, Pass,
            PooledSession, RowOwner,
        };
        use super::{reclaim_whole, RUN};
        use crate::atomic::{AtomicBool, AtomicUsize, Ordering};

        /// The rows given: the first owner is given two, the second one, as the pool chooses by
        /// the faces each holds.
        const ROWS: usize = 3;

        /// The row whose turn a callback blocks in, which marks its owner blocked.
        const SLOW: usize = 0;

        /// The rows a blocked owner shed in the runs of the search.
        static SHED: Counted = Counted::new(0);

        /// A set of the search's: what it holds, behind a lock of the host's that no thread holds
        /// across a point of the model, so it adds none to the search. No owner waits on it: each
        /// test turns its owners itself.
        #[derive(Default)]
        struct ModelSet {
            held: std::sync::Mutex<Vec<WaitOn>>,
            /// A wake no wait took yet.
            woken: AtomicBool,
        }

        impl ModelSet {
            fn holds(&self, on: WaitOn) -> bool {
                self.held.lock().unwrap().contains(&on)
            }

            fn none(&self) -> bool {
                self.held.lock().unwrap().is_empty()
            }
        }

        impl ReadySet for &'static ModelSet {
            fn hold(&self, on: WaitOn, _key: usize, _room: bool) -> bool {
                let mut held = self.held.lock().unwrap();
                if !held.contains(&on) {
                    held.push(on);
                }
                true
            }

            fn let_go(&self, on: WaitOn) {
                self.held.lock().unwrap().retain(|held| *held != on);
            }

            fn wake(&self) {
                self.woken.store(true, Ordering::Release);
            }

            fn wait(&self, _keys: &mut [usize], _timeout_ms: u32) -> usize {
                unreachable!("each test turns its owners itself")
            }
        }

        /// A session of the search: each row's read slot, held for its turn and for a release, and
        /// how many times each row went back to the seat.
        struct Searched {
            owners: Owners,
            pool: &'static OwnerPool,
            sets: [&'static ModelSet; 2],
            slots: [AtomicBool; ROWS],
            stopped: AtomicBool,
            back: [AtomicUsize; ROWS],
            /// The turns the calls owed were made in.
            made: AtomicUsize,
            /// What a turn of the slow row waits in, as a callback that lasts does.
            lasts: Option<fn(&Searched)>,
            /// The receive buffers its links share, where they are fewer than its faces.
            buffers: Option<usize>,
        }

        impl Searched {
            fn at(&self) -> usize {
                core::ptr::from_ref(self) as usize
            }

            /// Take row `at`'s read slot: `false` where another thread holds it.
            fn take_slot(&self, at: usize) -> bool {
                self.slots.get(at).is_some_and(|slot| {
                    slot.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                })
            }

            fn let_slot_go(&self, at: usize) {
                if let Some(slot) = self.slots.get(at) {
                    slot.store(false, Ordering::Release);
                }
            }
        }

        impl PooledSession for Searched {
            fn owners(&self) -> &Owners {
                &self.owners
            }

            fn own_pass(
                &self,
                member: usize,
                run: usize,
                base: usize,
                mine: &mut OwnedRun,
                _came: &[usize],
                set: &AnySet,
            ) -> Pass {
                let mut gone = LentSet::new();
                assert!(
                    self.pool.turns_here(self.at()),
                    "a turn of the session's is its owner's, which serves it"
                );
                if self.stopped.load(Ordering::Acquire) {
                    return Pass {
                        gone,
                        wait_ms: None,
                    };
                }
                for owned in &mut mine.faces {
                    let at = owned.at;
                    if !self.take_slot(at) {
                        continue;
                    }
                    if self.owners.owns(at, member, run) {
                        match owned.held_by(0, || Some(WaitOn::Socket(at)), base, set) {
                            Some(on) => {
                                assert!(
                                    self.sets[member].holds(on),
                                    "a row its owner turns is held by the owner's set"
                                );
                                if at == SLOW {
                                    match self.lasts {
                                        Some(lasts) => lasts(self),
                                        None if self.made.load(Ordering::Acquire) == 0 => {
                                            drop(self.pool.block_here());
                                        }
                                        None => {}
                                    }
                                }
                            }
                            None => gone.lend(at),
                        }
                    }
                    self.let_slot_go(at);
                }
                Pass {
                    gone,
                    wait_ms: Some(5),
                }
            }

            fn release(&self, at: usize, owner: RowOwner, set: &AnySet) -> bool {
                if !self.take_slot(at) {
                    return false;
                }
                let released = self.owners.release(at, owner);
                if released {
                    set.let_go(WaitOn::Socket(at));
                    SHED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                self.let_slot_go(at);
                released
            }

            fn held_link(&self, _at: usize, _link: u16) -> LinkInSet {
                LinkInSet::Stands
            }

            fn give_back(&self, rows: LentSet) {
                for (at, back) in self.back.iter().enumerate() {
                    if rows.holds(at) {
                        back.fetch_add(1, Ordering::AcqRel);
                    }
                }
            }

            fn hand_owed(&self) {
                self.made.fetch_add(1, Ordering::AcqRel);
            }

            fn take_back_calls(&self) {}

            // The searches mark an owner blocked, whatever the clock reads.
            fn now_us(&self) -> u64 {
                0
            }

            fn shared_buffers(&self) -> Option<usize> {
                self.buffers
            }

            fn wait_ended(&self) {}
        }

        /// The search every test of the pool's record runs under: every schedule within one
        /// preemption, then sampled ones, as the engine's own searches (`tests::sim::every_schedule`).
        fn search() -> Search {
            Search {
                preemptions: 1,
                sampled: Some(Sampled {
                    seed: 0x6f77_6e65_7273,
                    runs: 256,
                    depth: 3,
                }),
                ..Search::default()
            }
        }

        /// A pool of two owners made by hand, the first `running` of them running, with no thread of
        /// their own, each waiting on a set of the search's, and a session of the search over it.
        fn owners_made(
            running: usize,
        ) -> (&'static OwnerPool, [&'static ModelSet; 2], Shared<Searched>) {
            owners_whose_slow_row(running, None)
        }

        /// [`owners_made`] over a session whose slow row's turn waits in `lasts`, where one is given.
        fn owners_whose_slow_row(
            running: usize,
            lasts: Option<fn(&Searched)>,
        ) -> (&'static OwnerPool, [&'static ModelSet; 2], Shared<Searched>) {
            let pool: &'static OwnerPool = Box::leak(Box::new(OwnerPool::new()));
            pool.name(NonZeroUsize::new(2))
                .expect("the build holds that many owners");
            pool.refuse_threads(true);
            let sets: [&'static ModelSet; 2] =
                [Box::leak(Box::default()), Box::leak(Box::default())];
            // A session's start counted, as `OwnerPool::open_owners` counts it: the owners end only
            // once the last session that started its read closed (`OwnerPool::end`).
            pool.lay().expect("the heap has room").lock().opened = 1;
            for (member, set) in sets.iter().enumerate() {
                let set = AnySet::try_new(*set).expect("the heap has room");
                pool.lay().expect("the heap has room").places[member]
                    .keep(set)
                    .expect("the heap has room");
                pool.lay().expect("the heap has room").places[member]
                    .live
                    .store(member < running, Ordering::Release);
            }
            let session = searched(pool, sets, lasts, None);
            (pool, sets, session)
        }

        /// A session of the search over `pool`, whose owners wait on `sets`.
        fn searched(
            pool: &'static OwnerPool,
            sets: [&'static ModelSet; 2],
            lasts: Option<fn(&Searched)>,
            buffers: Option<usize>,
        ) -> Shared<Searched> {
            Shared::try_boxed(Searched {
                owners: Owners::new(LaterMarks::for_a_test()),
                pool,
                sets,
                slots: [const { AtomicBool::new(false) }; ROWS],
                stopped: AtomicBool::new(false),
                back: [const { AtomicUsize::new(0) }; ROWS],
                made: AtomicUsize::new(0),
                lasts,
                buffers,
            })
            .unwrap_or_else(|_| panic!("the heap holds the session"))
        }

        /// Give row `at` of `session` to `pool`, as its seat does.
        fn give(pool: &'static OwnerPool, session: &Shared<Searched>, at: usize) -> bool {
            pool.give(
                super::super::SessionReach {
                    session: session.at(),
                    owners: &session.owners,
                    reach: super::super::HoldSession::new(&|| {
                        Some(super::super::Reach::of(session.clone()))
                    }),
                    made: super::super::MakeSet::new(&|| Ok(None)),
                },
                RUN,
                at,
            )
        }

        /// One turn of `owner` on the calling thread, which it names as the owner's.
        fn turn(pool: &'static OwnerPool, owner: &mut OwnerLoop) {
            let member = owner.me;
            pool.lay().expect("the heap has room").places[member]
                .word
                .store(os::current_word(), Ordering::Release);
            let set = pool.set(member).expect("made by the test");
            let _ = pool.owner_turn(owner, set);
        }

        /// Whether row `at` is among `owner`'s entries, held by its set.
        fn holds(owner: &OwnerLoop, at: usize) -> bool {
            owner
                .entries
                .iter()
                .flat_map(|entry| &entry.mine.faces)
                .any(|owned| owned.at == at && owned.on.is_some())
        }

        /// A row given beside its owner's turn: the turn that reads the owner's share moved by the
        /// give takes the row in and holds it in its set, and one that reads it unmoved takes
        /// nothing in. CONTROL: the turn after both holds the row. Turned red by a mark stored
        /// after the owner is told (`Owners::give`, `OwnerPool::give_held`), or by marks read
        /// before the share is (`OwnerPool::owner_turn`), at which a turn told reads no row its own.
        #[test]
        fn a_row_given_beside_its_owners_turn_is_held_by_the_turn_told_of_it() {
            check_with(search(), || {
                let (pool, sets, session) = owners_made(1);
                let mut owner = OwnerLoop::new(0);
                turn(pool, &mut owner);
                scope(|threads| {
                    let seat = threads.spawn(|| {
                        assert!(give(pool, &session, 1), "an owner runs for the row");
                    });
                    let turning = threads.spawn(|| turn(pool, &mut owner));
                    seat.join();
                    turning.join();
                });
                let told = owner.share
                    == Some(
                        pool.lay().expect("the heap has room").places[0]
                            .share
                            .load(Ordering::Acquire),
                    );
                assert_eq!(
                    holds(&owner, 1),
                    told,
                    "the turn that read its share moved holds the row, and no other"
                );
                turn(pool, &mut owner);
                assert!(
                    holds(&owner, 1) && sets[0].holds(WaitOn::Socket(1)),
                    "CONTROL: the turn after the give holds the row"
                );
            });
        }

        /// A row given under its read slot, its owner woken once the slot is let go of, as the seat
        /// gives it (`Session::give_owner`), beside an owner that turned before the wake and one that
        /// took the wake for its turn: the owner holds the row, or a wake is left that ends its next
        /// wait, whose turn holds it. Turned red by a wake made before the slot is let
        /// go of: in some schedule the turn the wake asked for finds the slot held and none is left.
        #[test]
        fn an_owner_given_a_row_under_its_slot_holds_it_or_is_yet_to_be_woken() {
            check_with(search(), || {
                let (pool, sets, session) = owners_made(1);
                let mut owner = OwnerLoop::new(0);
                turn(pool, &mut owner);
                let took = || sets[0].woken.swap(false, Ordering::AcqRel);
                scope(|threads| {
                    let seat = threads.spawn(|| {
                        assert!(session.take_slot(1), "CONTROL: the row is no owner's yet");
                        assert!(give(pool, &session, 1), "an owner runs for the row");
                        session.let_slot_go(1);
                        pool.wake(0);
                    });
                    let turning = threads.spawn(|| {
                        took();
                        turn(pool, &mut owner);
                    });
                    seat.join();
                    turning.join();
                });
                if took() {
                    turn(pool, &mut owner);
                }
                assert!(
                    holds(&owner, 1),
                    "the owner waits with no wake to come for a row it does not hold"
                );
            });
        }

        /// Each row of `rows`, one of `session`'s an owner holds, is held by the set of the owner its mark
        /// names and by no other, and is an entry of that owner alone.
        fn each_row_is_its_owners_alone(
            session: &Shared<Searched>,
            rows: core::ops::Range<usize>,
            sets: [&'static ModelSet; 2],
            owners: &[OwnerLoop; 2],
        ) {
            for at in rows {
                let marked = session.owners.owner_of(at).expect("every row is owned");
                for (member, owner) in owners.iter().enumerate() {
                    let theirs = member == marked;
                    assert_eq!(
                        sets[member].holds(WaitOn::Socket(at)),
                        theirs,
                        "row {at}: held by the set of the owner its mark names alone"
                    );
                    assert_eq!(
                        holds(owner, at),
                        theirs,
                        "row {at}: an entry of the owner its mark names alone"
                    );
                }
            }
        }

        /// A row shed by an owner a callback marked blocked (`OwnerPool::shed`) and given again by the seat
        /// beside the blocked owner's turn, or after it: once both owners turned
        /// again, each row is held by the set of the owner its mark names and by no
        /// other, and is an entry of that owner alone. CONTROL: some run shed a row. Turned red by
        /// a shed that leaves the row in the blocked owner's set, an owner given its row again that does not
        /// hold it anew (`Owned::follow`), or a shed of the row in the blocked turn
        /// (`PooledSession::release` under the row's read slot).
        #[test]
        fn a_row_moved_off_a_blocked_owner_follows_its_mark_into_the_takers_set() {
            check_with(search(), || {
                let (pool, sets, session) = owners_made(2);
                for at in 0..ROWS {
                    assert!(give(pool, &session, at), "an owner runs for every row");
                }
                let mut owners = [OwnerLoop::new(0), OwnerLoop::new(1)];
                turn(pool, &mut owners[1]);
                assert_eq!(
                    session.owners.owner_of(2),
                    Some(0),
                    "CONTROL: the first owner holds two rows"
                );
                let give_again = || {
                    for at in 0..ROWS {
                        if session.back[at].swap(0, Ordering::AcqRel) > 0 {
                            assert!(give(pool, &session, at), "an owner runs for every row");
                        }
                    }
                };
                let [first, second] = &mut owners;
                scope(|threads| {
                    let blocking = threads.spawn(|| turn(pool, first));
                    let seat = threads.spawn(|| {
                        give_again();
                        turn(pool, second);
                    });
                    blocking.join();
                    seat.join();
                });
                // The first owner's later turns block, and shed, no more.
                session.made.store(1, Ordering::Release);
                give_again();
                for owner in &mut owners {
                    turn(pool, owner);
                }
                each_row_is_its_owners_alone(&session, 0..ROWS, sets, &owners);
            });
            assert!(
                SHED.load(std::sync::atomic::Ordering::Relaxed) > 0,
                "CONTROL: some run shed a row of the blocked owner"
            );
        }

        /// An owner another session is given beside its turn of the first: the give takes the owner in no
        /// turn or none, so the session a turn is of is the one its owner serves in every schedule
        /// (`Searched`'s own pass asks), and once both owners turned again each session's rows are held by the
        /// set of the owner their marks name alone. CONTROL: some schedule gave the owner up. Turned red by a
        /// turn begun on a share read before the give (`OwnerPool::begins`), or an owner taken in its turn
        /// (`OwnerPool::spared`).
        #[test]
        fn an_owner_given_up_beside_its_turn_turns_the_session_it_serves() {
            static GIVEN: Counted = Counted::new(0);

            check_with(search(), || {
                let (pool, sets, session) = owners_whose_slow_row(2, Some(|_| {}));
                let other = searched(pool, sets, Some(|_| {}), None);
                for at in 0..2 {
                    assert!(give(pool, &session, at), "an owner runs for each row");
                }
                let mut owners = [OwnerLoop::new(0), OwnerLoop::new(1)];
                for owner in &mut owners {
                    turn(pool, owner);
                }
                let [first, _] = &mut owners;
                let given = scope(|threads| {
                    let turning = threads.spawn(|| turn(pool, first));
                    let giving = threads.spawn(|| give(pool, &other, 2));
                    turning.join();
                    giving.join()
                });
                assert!(given, "the second owner is in no turn");
                if other.owners.owner_of(2) == Some(0) {
                    GIVEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                for owner in &mut owners {
                    turn(pool, owner);
                }
                for at in 0..2 {
                    if session.back[at].swap(0, Ordering::AcqRel) > 0 {
                        assert!(give(pool, &session, at), "to the owner left");
                    }
                }
                for owner in &mut owners {
                    turn(pool, owner);
                }
                each_row_is_its_owners_alone(&session, 0..2, sets, &owners);
                each_row_is_its_owners_alone(&other, 2..3, sets, &owners);
                assert_ne!(session.owners.owner_of(0), other.owners.owner_of(2));
            });
            assert!(
                GIVEN.load(std::sync::atomic::Ordering::Relaxed) > 0,
                "CONTROL: some schedule gave the first owner up"
            );
        }

        /// Two owners that ask their marks at once in turns of a session whose links share two receive
        /// buffers: in every schedule one is
        /// marked and the other refused, so a buffer is left to read what the first waits for into.
        /// Turned red by a mark judged before the pool's lock is taken, or set after it is let go of
        /// (`OwnerPool::mark_here`): some schedule marks both.
        #[test]
        fn of_two_waits_for_the_last_shared_buffer_at_once_one_is_refused() {
            use super::super::{CallbackWait, CallbackWaitRefused};

            check_with(search(), || {
                let (pool, sets, _) = owners_made(2);
                let session = searched(pool, sets, None, Some(2));
                for at in 0..2 {
                    assert!(give(pool, &session, at), "an owner for each row");
                }
                let mark = |member: usize| {
                    let place = &pool.lay().expect("the heap has room").places[member];
                    let state = pool.lock();
                    pool.turn_begins(place);
                    drop(state);
                    place.word.store(os::current_word(), Ordering::Release);
                    pool.block_here()
                };
                let answers = scope(|threads| {
                    let one = threads.spawn(|| mark(0));
                    let other = threads.spawn(|| mark(1));
                    [one.join(), other.join()]
                });
                let marked = |answer: &CallbackWait| matches!(answer, CallbackWait::Marked(_));
                let refused = |answer: &CallbackWait| {
                    matches!(
                        answer,
                        CallbackWait::Refused(CallbackWaitRefused::ReceiveBuffers { waits: 1 })
                    )
                };
                assert_eq!(answers.iter().filter(|&answer| marked(answer)).count(), 1);
                assert_eq!(answers.iter().filter(|&answer| refused(answer)).count(), 1);
            });
        }

        /// A call owed as an owner begins a turn whose callback lasts until that call is made is made
        /// in every schedule, by that owner before its faces' turn or by the other one, woken for it.
        /// CONTROL: the slow row's turn waited for the call in some schedule. Turned red by an owner
        /// whose turn begins once it let the pool's lock go (`OwnerPool::begins`): an owe between
        /// the two wakes that owner alone, and the search ends on a callback nothing ends.
        #[test]
        fn a_call_owed_as_an_owner_goes_into_a_long_turn_is_made_beside_it() {
            static WAITED: Counted = Counted::new(0);

            check_with(search(), || {
                let (pool, sets, session) = owners_whose_slow_row(
                    2,
                    Some(|session| {
                        if session.made.load(Ordering::Acquire) == 0 {
                            WAITED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                        while session.made.load(Ordering::Acquire) == 0 {
                            wz_host_sync::yield_now();
                        }
                    }),
                );
                assert!(give(pool, &session, SLOW), "an owner runs for the row");
                let mut owners = [OwnerLoop::new(0), OwnerLoop::new(1)];
                // The first turn takes the row in, with the call it would wait for made.
                session.made.store(1, Ordering::Release);
                turn(pool, &mut owners[0]);
                assert!(holds(&owners[0], SLOW), "CONTROL: the slow row is held");
                session.made.store(0, Ordering::Release);
                for set in sets {
                    set.woken.store(false, Ordering::Release);
                }
                let [slow, free] = &mut owners;
                scope(|threads| {
                    let turned = threads.spawn(|| turn(pool, slow));
                    assert!(
                        pool.owe(super::super::SessionReach {
                            session: session.at(),
                            owners: &session.owners,
                            reach: super::super::HoldSession::new(&|| {
                                Some(super::super::Reach::of(session.clone()))
                            }),
                            made: super::super::MakeSet::new(&|| Ok(None)),
                        }),
                        "owed to an owner"
                    );
                    if sets[1].woken.swap(false, Ordering::AcqRel) {
                        turn(pool, free);
                    }
                    turned.join();
                });
                // Woken for a call owed past its look, the slow owner makes it at its next turn.
                if session.made.load(Ordering::Acquire) == 0 {
                    assert!(
                        sets[0].woken.load(Ordering::Acquire),
                        "an owner is woken for the call"
                    );
                }
            });
            assert!(
                WAITED.load(std::sync::atomic::Ordering::Relaxed) > 0,
                "CONTROL: the slow turn waited in some schedule"
            );
        }

        /// A stop of the run beside its owner's leave of it, as the owner's turn leaves a run it
        /// finds over (`OwnerPool::leave`): the stop returns once the row is not marked and not on
        /// its way back, the row given back to the seat once, and once the owner turned again its
        /// set holds nothing and its entries are empty. CONTROL: the row is held before the stop.
        /// Turned red by a stop that returns with the row marked or its give-back under way
        /// (`OwnerPool::reclaim`, `RunPlace::leaving`), a row given back twice
        /// (`OwnerPool::leave`), or a set left holding a row of the stopped run (`OwnerPool::sync`).
        #[test]
        fn a_stop_beside_its_owners_leave_returns_with_every_row_back_once() {
            check_with(search(), || {
                let (pool, sets, session) = owners_made(1);
                assert!(give(pool, &session, 1), "an owner runs for the row");
                let mut owner = OwnerLoop::new(0);
                turn(pool, &mut owner);
                assert!(
                    sets[0].holds(WaitOn::Socket(1)),
                    "CONTROL: the row is held before the stop"
                );
                session.stopped.store(true, Ordering::Release);
                scope(|threads| {
                    let seat = threads.spawn(|| {
                        let back = reclaim_whole(pool, session.at(), Some(RUN), &session.owners);
                        assert!(!back.holds(1), "the seat's thread is no owner");
                        assert_eq!(
                            session.owners.owner_of(1),
                            None,
                            "the stop returns with the row not marked"
                        );
                        assert!(
                            super::super::placed(&pool.lay().expect("the heap has room").lock())
                                .next()
                                .is_none(),
                            "and no run placed"
                        );
                        assert_eq!(
                            session.back[1].load(Ordering::Acquire),
                            1,
                            "the row given back to the seat once"
                        );
                    });
                    let leaving = threads.spawn(|| {
                        for entry in &mut owner.entries {
                            pool.leave(0, entry, |_| true);
                        }
                    });
                    seat.join();
                    leaving.join();
                });
                turn(pool, &mut owner);
                assert!(
                    sets[0].none(),
                    "the owner's set holds nothing of the stopped run"
                );
                assert!(owner.entries.is_empty(), "and its entries are empty");
            });
        }
    }
}
