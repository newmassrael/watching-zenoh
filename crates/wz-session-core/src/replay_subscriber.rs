// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The replay cache of a subscriber: it asks each publisher of a message for what it last sent,
//! as the publisher appears, and orders the answers against the live samples.
//!
//! # Asking
//!
//! A publisher APPEARS when its replay queryable (the message's key plus the suffix the
//! deployment states) is declared: the host hears it through the declaration watch, with the zenoh
//! id of the node that declared it, and tells [`ReplaySubscriber::appeared`]. Each appearance is
//! asked once, by one query addressed to the publisher. A publisher declared again has appeared
//! again, whether its queryable was undeclared or a link that was lost stood up again, which no
//! one tells the subscriber as a going: what it sent in between reached no one. One declared
//! again while its query is in flight, which may have gone out over the link that was lost, is
//! asked once more as that query ends. A watch that lost some of what it was to tell is told from
//! its start again ([`ReplaySubscriber::read_again`]): a publisher it tells of under the declaration
//! the table holds did not appear again, one the loss hid did, and one it does not tell of may have
//! left. At most
//! `quota` queries are in flight at once, a limit's [`Quota`] (the querier's own bound,
//! `QUERIER_MAX_PENDING_QUERIES`, or a tighter one the caller states, [`Quota::tighter`]); a
//! publisher that appears while the quota is used waits, and is asked as a query ends.
//!
//! # The round
//!
//! The queries of the publishers that appear together make a ROUND, the `replay_round` machine
//! (`sources/session/replay_round.scxml`): Idle until a publisher is asked, Asking, Answering once
//! a reply came, then Live once every query of the round has ended, or Abandoned when a deadline
//! passes first, or once every query ended where one of them ended with an error. Both deadlines are the caller's data: the PROGRESS deadline is counted again from
//! every reply, the ROUND deadline from the round's start (and, before any publisher was asked,
//! from the subscriber's creation). A reply of an abandoned round's query is LATE: it is not
//! judged. A query its asker ends at the round deadline ends the round so too
//! ([`ReplaySubscriber::timed_out`]), so a program that polls late is told the same. A publisher asked
//! once the subscriber is live starts a round of its own.
//!
//! # Live samples against the replay
//!
//! Under `replay-live-before-answer = deliver` a live sample is handed on as it arrives, and the
//! replies interleave with it: the receiving judge drops a reply that is behind what it judged
//! (wz-app-frame `replay_admission`). Under `hold-back` the live samples that arrive before the
//! first round is over are HELD, in a store the caller sizes, and released after that round's
//! last reply, in the order they arrived: when every query of the round ended, when a deadline
//! abandoned it, or when the store has no room for the next one (which abandons the round rather
//! than drop a sample). The bound of the hold is therefore the round deadline and the store, never
//! nothing. Later rounds hold nothing: the subscriber is live by then.
//!
//! # What is the host's
//!
//! The subscriber performs no I/O, judges no frame and reads no clock: time is a tick count of a
//! monotonic source in 32 bits that wraps, handed to each call as `Option<u32>` (`None` when the
//! source cannot say; a deadline counted from such a moment counts from the next poll that has a
//! clock). The table of publishers and the store of held samples are the caller's storage, which
//! the subscriber initialises and owns for its life. The table is keyed by publisher, which a
//! statechart cannot hold; it is this sans-I/O host, and the machine says when the round ends.
//! The deadline comparison is the generated `tick_elapsed` ([`crate::wrapping_ticks`]).

use sce_rust_runtime::helpers::session_id::SessionId;

use crate::duty_outbox::{Duties, DutyOutbox};
use crate::limit_binding::Quota;
use crate::replay_round::{
    ReplayRoundActions, ReplayRoundEvent, ReplayRoundMachine, ReplayRoundPolicy,
};
use crate::session_zid::ZID_MAX;
use crate::wrapping_ticks::{elapsed, MAX_TIMEOUT_TICKS};

// Where a live sample is held, or that the store cannot hold it, is an SCE `algorithm` document
// (`sources/algorithms/held_sample_cell.scxml`), generated into `out/wz-session-core/`; the
// subscriber keeps the store and the ring's head and count, and acts on its answer.
mod generated {
    pub(super) mod held_sample_cell {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../out/wz-session-core",
            "/held_sample_cell.rs"
        ));
    }
    pub(super) use held_sample_cell::held_sample_cell;
}

/// How live samples are ordered against the replay: the `replay-live-before-answer` policy.
pub use crate::policy::ReplayLiveBeforeAnswer as LiveBeforeAnswer;

/// Where the round stands.
pub use crate::replay_round::ReplayRoundState as Phase;

/// The id the round machine is built under (SCE ADR 0045: the host gives a machine its id). A
/// constant, so the generated constructor never refuses it.
const ROUND_SESSION_ID: SessionId = sce_rust_runtime::session_id!("replay-round");

/// The header of a held sample's cell: its length (u32, little-endian).
const HELD_HEADER: usize = 4;

/// One row of the table of publishers, in the caller's storage. Its layout is fixed (`repr(C)`,
/// 32 bytes) so a C caller can size the storage from its header.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PublisherSlot {
    declaration: u64,
    zid: [u8; ZID_MAX],
    zid_len: u8,
    state: u8,
    flags: u8,
    reserved: u8,
    reserved2: u32,
}

impl PublisherSlot {
    /// A row that holds no publisher.
    pub const EMPTY: Self = Self {
        declaration: 0,
        zid: [0; ZID_MAX],
        zid_len: 0,
        state: FREE,
        flags: 0,
        reserved: 0,
        reserved2: 0,
    };

    fn zid(&self) -> &[u8] {
        self.zid
            .get(..usize::from(self.zid_len))
            .unwrap_or_default()
    }
}

/// The store of held live samples that keeps `count` of up to `cell` bytes each: the `held` of a
/// [`ReplaySubscriber::new`] with that `held_cell`. `None` for one past the address space.
pub fn held_bytes(count: usize, cell: usize) -> Option<usize> {
    HELD_HEADER.checked_add(cell)?.checked_mul(count)
}

/// The row holds no publisher.
const FREE: u8 = 0;
/// The publisher appeared and waits for room in the quota.
const WAITING: u8 = 1;
/// Its query is in flight.
const ASKED: u8 = 2;
/// Its query ended.
const ANSWERED: u8 = 3;

/// Its query belongs to a round that was abandoned: its replies are late.
const ABANDONED: u8 = 1 << 0;
/// Its queryable was undeclared, so its row is free for another publisher once its query ended.
const GONE: u8 = 1 << 1;
/// It was declared again while its query was in flight: it is asked once more as that query ends.
const AGAIN: u8 = 1 << 2;
/// The watch that told of it is read again from its start, and has not told of it yet
/// ([`ReplaySubscriber::read_again`]).
const UNTOLD: u8 = 1 << 3;

/// The two deadlines of a round, in ticks, each 1 to [`MAX_TIMEOUT_TICKS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deadlines {
    /// How long a round waits for its next reply.
    pub progress: u32,
    /// How long a round lasts at most.
    pub round: u32,
}

/// Why a subscriber could not be made over the storage it was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateRefused {
    /// No row for a publisher.
    NoSlots,
    /// A deadline of 0, or past [`MAX_TIMEOUT_TICKS`].
    DeadlineOutOfRange,
    /// Under `hold-back`, a store with no room for one sample of `held_cell` bytes, or a cell of
    /// 0 bytes.
    NoHoldStore,
    /// Under `hold-back`, a cell of 2^32 bytes or more.
    HoldCellTooLarge,
}

/// Why a publisher's appearance was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppearRefused {
    /// The zenoh id is empty or longer than a zenoh id: the declaration named no node.
    NoZid,
    /// Every row holds a publisher that has not left.
    Full,
}

/// What the host does with a reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyFate {
    /// Judge it, and deliver it as a replay.
    Judge,
    /// Drop it: its query belongs to an abandoned round, or to no row in flight.
    Late,
}

/// What the host does with a live sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveFate {
    /// Hand it on, after every held sample [`ReplaySubscriber::pop_released`] still gives.
    Deliver,
    /// It is held, and given back by [`ReplaySubscriber::pop_released`] once the round is over.
    Held,
}

/// What the subscriber counts, each saturating.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Replies of an abandoned round's query.
    pub late_replies: u64,
    /// Replies of no query in flight.
    pub unknown_replies: u64,
    /// Live samples held back.
    pub held: u64,
    /// Publishers not taken because every row was in use.
    pub table_full: u64,
    /// Rounds abandoned as no reply came within the progress deadline.
    pub abandoned_no_progress: u64,
    /// Rounds abandoned as they lasted the round deadline, replies coming all the while.
    pub abandoned_round_time: u64,
    /// Rounds abandoned as the hold had no room for a live sample.
    pub abandoned_hold_full: u64,
    /// Rounds abandoned, once every query of them ended, as one failed: it was answered with an error,
    /// refused, or cut by its session's close.
    pub abandoned_query_failed: u64,
}

impl Counts {
    /// Rounds abandoned, whatever for.
    pub fn abandoned(&self) -> u64 {
        self.abandoned_no_progress
            .saturating_add(self.abandoned_round_time)
            .saturating_add(self.abandoned_hold_full)
            .saturating_add(self.abandoned_query_failed)
    }
}

struct RoundBinding {
    duties: DutyOutbox,
}

impl RoundBinding {
    const BEGIN_ROUND: u8 = 1 << 0;
    const PROGRESS: u8 = 1 << 1;
    const ABANDON: u8 = 1 << 2;
    const GO_LIVE: u8 = 1 << 3;
}

impl ReplayRoundActions for RoundBinding {
    const REALIZATION: ::sce_rust_runtime::ActionRealization =
        ::sce_rust_runtime::ActionRealization::Performs;

    fn begin_round(&mut self) {
        self.duties.record(Self::BEGIN_ROUND);
    }

    fn progress(&mut self) {
        self.duties.record(Self::PROGRESS);
    }

    fn abandon(&mut self) {
        self.duties.record(Self::ABANDON);
    }

    fn go_live(&mut self) {
        self.duties.record(Self::GO_LIVE);
    }
}

/// One deadline: where it counts from, if anywhere.
#[derive(Clone, Copy, Debug, Default)]
struct Mark {
    base: Option<u32>,
    /// It was armed at a moment the clock could not tell; the next poll with a clock dates it.
    undated: bool,
}

impl Mark {
    fn arm(&mut self, now: Option<u32>) {
        match now {
            Some(now) => {
                self.base = Some(now);
                self.undated = false;
            }
            None => {
                self.base = None;
                self.undated = true;
            }
        }
    }

    fn date(&mut self, now: u32) {
        if self.undated {
            self.base = Some(now);
            self.undated = false;
        }
    }

    /// Whether `limit` ticks have passed from the base to `now`; never when it has no base.
    fn passed(&self, now: u32, limit: u32) -> bool {
        self.overdue(now, limit).is_some()
    }

    /// How many ticks before `now` the `limit` ticks from the base had passed; `None` when they have
    /// not.
    fn overdue(&self, now: u32, limit: u32) -> Option<u32> {
        self.base
            .filter(|&base| elapsed(now, base, limit))
            .map(|base| now.wrapping_sub(base).wrapping_sub(limit))
    }
}

/// The subscriber's side of the replay cache, over the caller's storage.
pub struct ReplaySubscriber<'a> {
    slots: &'a mut [PublisherSlot],
    held: &'a mut [u8],
    /// The longest sample a held cell keeps.
    held_cell: usize,
    /// How many cells the store holds.
    held_cells: usize,
    held_head: usize,
    held_count: usize,
    deadlines: Deadlines,
    /// The queries in flight, those of an abandoned round included, and their bound.
    quota: crate::quota::Quota,
    progress: Mark,
    round: Mark,
    live: LiveBeforeAnswer,
    /// The first round is over: nothing is held any more.
    released: bool,
    /// A query of the round was answered with an error, so the round brings a part at most
    /// ([`Self::reply_failed`]).
    short: bool,
    counts: Counts,
    engine: ReplayRoundMachine<RoundBinding>,
}

impl<'a> ReplaySubscriber<'a> {
    /// A subscriber that has asked no one, over `slots` (one row per publisher it can tell) and,
    /// under [`LiveBeforeAnswer::HoldBack`], `held`, cut into cells of `held_cell` bytes plus a
    /// four-byte header (under `deliver` `held` and `held_cell` are not read, and may be empty
    /// and 0). At most `quota` queries are in flight, held in a [`crate::quota::Quota`]. The
    /// round deadline counts from `now`.
    pub fn new(
        slots: &'a mut [PublisherSlot],
        held: &'a mut [u8],
        held_cell: usize,
        deadlines: Deadlines,
        quota: Quota,
        live: LiveBeforeAnswer,
        now: Option<u32>,
    ) -> Result<Self, CreateRefused> {
        if slots.is_empty() {
            return Err(CreateRefused::NoSlots);
        }
        let in_range = |ticks: u32| (1..=MAX_TIMEOUT_TICKS).contains(&ticks);
        if !in_range(deadlines.progress) || !in_range(deadlines.round) {
            return Err(CreateRefused::DeadlineOutOfRange);
        }
        let held_cells = match live {
            LiveBeforeAnswer::Deliver => 0,
            LiveBeforeAnswer::HoldBack => {
                if u32::try_from(held_cell).is_err() {
                    return Err(CreateRefused::HoldCellTooLarge);
                }
                // A cell's header and body; one past the address space holds no sample.
                let cells = HELD_HEADER
                    .checked_add(held_cell)
                    .and_then(|stride| held.len().checked_div(stride))
                    .unwrap_or(0);
                if held_cell == 0 || cells == 0 {
                    return Err(CreateRefused::NoHoldStore);
                }
                cells
            }
        };
        slots.fill(PublisherSlot::EMPTY);
        let mut engine = ReplayRoundMachine::new(ReplayRoundPolicy::new_with_checked_session_id(
            ROUND_SESSION_ID,
            RoundBinding {
                duties: DutyOutbox::default(),
            },
        ));
        // W3C SCXML 3.3: enter the initial `Idle` leaf, which asks for nothing.
        engine.initialize().unwrap_or_else(|never| match never {});
        let _ = engine.policy().actions().duties.take();
        let mut round = Mark::default();
        round.arm(now);
        Ok(Self {
            slots,
            held,
            held_cell,
            held_cells,
            held_head: 0,
            held_count: 0,
            deadlines,
            quota: crate::quota::Quota::new(quota),
            progress: Mark::default(),
            round,
            live,
            released: false,
            short: false,
            counts: Counts::default(),
            engine,
        })
    }

    /// Drive the machine with `event` at `now`, and perform what it asked.
    fn drive(&mut self, event: ReplayRoundEvent, now: Option<u32>) {
        self.engine.process_event(event);
        let duties: Duties = self.engine.policy().actions().duties.take();
        if duties.has(RoundBinding::BEGIN_ROUND) {
            self.short = false;
            self.progress.arm(now);
            self.round.arm(now);
        }
        if duties.has(RoundBinding::PROGRESS) {
            self.progress.arm(now);
        }
        if duties.has(RoundBinding::ABANDON) {
            // Of two deadlines passed, the one that passed first, which the round would have ended at
            // had it been judged then; of two at once the progress: no reply came for all of it.
            let still = now.is_some_and(|at| {
                let progress = self.progress.overdue(at, self.deadlines.progress);
                progress.is_some() && progress >= self.round.overdue(at, self.deadlines.round)
            });
            let cause = match event {
                ReplayRoundEvent::HoldFull => &mut self.counts.abandoned_hold_full,
                ReplayRoundEvent::QueriesShort => &mut self.counts.abandoned_query_failed,
                _ if still => &mut self.counts.abandoned_no_progress,
                _ => &mut self.counts.abandoned_round_time,
            };
            *cause = cause.saturating_add(1);
            for slot in self.slots.iter_mut().filter(|slot| slot.state == ASKED) {
                slot.flags |= ABANDONED;
            }
            self.released = true;
        }
        if duties.has(RoundBinding::GO_LIVE) {
            self.released = true;
        }
    }

    /// Where the round stands.
    pub fn phase(&self) -> Phase {
        self.engine.get_current_state()
    }

    /// How live samples are ordered against the replay.
    pub fn live_before_answer(&self) -> LiveBeforeAnswer {
        self.live
    }

    /// What the subscriber counted.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// How many queries are in flight, those of an abandoned round included.
    pub fn in_flight(&self) -> usize {
        self.quota.live()
    }

    /// How many live samples are held.
    pub fn held(&self) -> usize {
        self.held_count
    }

    /// The zenoh id of the publisher a row holds; empty for a free row or one the table does not
    /// have.
    pub fn zid(&self, slot: usize) -> &[u8] {
        match self.slots.get(slot) {
            Some(row) if row.state != FREE => row.zid(),
            _ => &[],
        }
    }

    /// Whether live samples are held now: under `hold-back`, until the first round is over.
    pub fn holding(&self) -> bool {
        self.live == LiveBeforeAnswer::HoldBack
            && !self.released
            && matches!(self.phase(), Phase::Idle | Phase::Asking | Phase::Answering)
    }

    /// A publisher's replay queryable was declared, under `declaration`, by the node `zid`, at
    /// `now`. Gives the row to ask now, if the quota has room for one (the caller asks it and
    /// tells [`ReplaySubscriber::query_ended`] when the query ends, whatever the way); `None`
    /// when nothing is to be asked now: the publisher waits for room, or for the query it is being
    /// asked by to end.
    pub fn appeared(
        &mut self,
        zid: &[u8],
        declaration: u64,
        now: Option<u32>,
    ) -> Result<Option<usize>, AppearRefused> {
        if zid.is_empty() || zid.len() > ZID_MAX {
            return Err(AppearRefused::NoZid);
        }
        let known = self
            .slots
            .iter()
            .position(|row| row.state != FREE && row.zid() == zid);
        match known {
            Some(index) => {
                let Some(row) = self.slots.get_mut(index) else {
                    return Ok(None);
                };
                row.declaration = declaration;
                row.flags &= !(GONE | UNTOLD);
                match row.state {
                    ANSWERED => row.state = WAITING,
                    ASKED => {
                        row.flags |= AGAIN;
                        return Ok(None);
                    }
                    _ => return Ok(None),
                }
            }
            None => {
                // A free row, or the row of a publisher that was answered and has left; failing
                // those, of one that may have: answered, and not told of again yet.
                let reusable = |row: &PublisherSlot| {
                    row.state == FREE || (row.state == ANSWERED && row.flags & GONE != 0)
                };
                let doubtful =
                    |row: &PublisherSlot| row.state == ANSWERED && row.flags & UNTOLD != 0;
                let reused = self.slots.iter().position(reusable);
                let Some(index) = reused.or_else(|| self.slots.iter().position(doubtful)) else {
                    self.counts.table_full = self.counts.table_full.saturating_add(1);
                    return Err(AppearRefused::Full);
                };
                let mut row = PublisherSlot::EMPTY;
                row.declaration = declaration;
                // At most `ZID_MAX` bytes, checked above.
                if let Some(into) = row.zid.get_mut(..zid.len()) {
                    into.copy_from_slice(zid);
                }
                row.zid_len = zid.len() as u8;
                row.state = WAITING;
                if let Some(slot) = self.slots.get_mut(index) {
                    *slot = row;
                }
            }
        }
        Ok(self.next_ask(now))
    }

    /// The node `zid` undeclared, at `now`, the replay queryable it declared under `declaration`
    /// (an id is the declaring node's own, so two nodes may use one; an empty `zid`, a node the
    /// watch could not name, matches the id alone). One that waited to be asked is forgotten; one
    /// being asked, or answered, is asked again when it comes back. A declaration no row holds
    /// changes nothing.
    pub fn gone(&mut self, zid: &[u8], declaration: u64, now: Option<u32>) {
        let Some(index) = self.slots.iter().position(|row| {
            row.state != FREE
                && row.declaration == declaration
                && (zid.is_empty() || row.zid() == zid)
        }) else {
            return;
        };
        let Some(row) = self.slots.get_mut(index) else {
            return;
        };
        if row.state == WAITING {
            *row = PublisherSlot::EMPTY;
            self.check_done(now);
        } else {
            row.flags = (row.flags & !AGAIN) | GONE;
        }
    }

    /// The watch of the publishers lost some of what they declared and retracted, and is about to
    /// tell from its start what stands: each publisher it tells of so is [`Self::found`]. One it no
    /// longer tells of has left, which no event says, and as what comes meanwhile is told among the
    /// rest nothing says when all were told either: until it is told of, an answered publisher
    /// gives its row to another that has none, and one still to be asked is asked, by a query that
    /// finds no one if it left.
    pub fn read_again(&mut self) {
        for row in self.slots.iter_mut().filter(|row| row.state != FREE) {
            row.flags |= UNTOLD;
        }
    }

    /// The watch tells nothing from its start after all: the publishers stand as they did before
    /// [`Self::read_again`].
    pub fn not_read_again(&mut self) {
        for row in self.slots.iter_mut() {
            row.flags &= !UNTOLD;
        }
    }

    /// The watch told, from its start, of the replay queryable the node `zid` holds under
    /// `declaration`: [`Self::appeared`], but for a publisher the table holds under that
    /// declaration, which did not leave and is not asked again.
    pub fn found(
        &mut self,
        zid: &[u8],
        declaration: u64,
        now: Option<u32>,
    ) -> Result<Option<usize>, AppearRefused> {
        let stands = self.slots.iter_mut().find(|row| {
            row.state != FREE
                && row.flags & GONE == 0
                && row.declaration == declaration
                && row.zid() == zid
        });
        match stands {
            Some(row) => {
                row.flags &= !UNTOLD;
                Ok(None)
            }
            None => self.appeared(zid, declaration, now),
        }
    }

    /// The next row to ask, if the quota has room and a publisher waits; it is in flight from
    /// here. A publisher asked while no round is open starts one.
    pub fn next_ask(&mut self, now: Option<u32>) -> Option<usize> {
        let index = self.slots.iter().position(|row| row.state == WAITING)?;
        if self.quota.try_acquire().is_err() {
            return None;
        }
        if !matches!(self.phase(), Phase::Asking | Phase::Answering) {
            self.drive(ReplayRoundEvent::PublisherAppeared, now);
        }
        if let Some(row) = self.slots.get_mut(index) {
            row.state = ASKED;
            row.flags &= !ABANDONED;
        }
        Some(index)
    }

    /// A reply of the query of row `slot` arrived at `now`.
    pub fn reply(&mut self, slot: usize, now: Option<u32>) -> ReplyFate {
        let Some(row) = self.slots.get(slot) else {
            self.counts.unknown_replies = self.counts.unknown_replies.saturating_add(1);
            return ReplyFate::Late;
        };
        if row.state != ASKED {
            self.counts.unknown_replies = self.counts.unknown_replies.saturating_add(1);
            return ReplyFate::Late;
        }
        if row.flags & ABANDONED != 0 {
            self.counts.late_replies = self.counts.late_replies.saturating_add(1);
            return ReplyFate::Late;
        }
        self.drive(ReplayRoundEvent::ReplyArrived, now);
        ReplyFate::Judge
    }

    /// The query of row `slot` was answered with an error, or it failed some other way short of its
    /// deadline: refused, or cut by its session's close. What it brought is a part at most, so its
    /// round is abandoned once every query of it ended. Its publisher is asked again when it appears
    /// again alone. One of an abandoned round, or of no row in flight, changes nothing.
    pub fn reply_failed(&mut self, slot: usize) {
        let Some(row) = self.slots.get(slot) else {
            return;
        };
        if row.state == ASKED && row.flags & ABANDONED == 0 {
            self.short = true;
        }
    }

    /// The query of row `slot`, which its caller asked to last the round deadline at most, came to that
    /// end at `now`: the round's time has passed, whether or not a poll came by, and the round is
    /// abandoned as [`Self::poll`] abandons it, whatever this clock says. No error a publisher
    /// answered, which is [`Self::reply_failed`]'s. One of an abandoned round, or of no row in flight,
    /// changes nothing. The caller then tells the query's end ([`Self::query_ended`]).
    pub fn timed_out(&mut self, slot: usize, now: Option<u32>) {
        let of_round = self
            .slots
            .get(slot)
            .is_some_and(|row| row.state == ASKED && row.flags & ABANDONED == 0);
        if of_round {
            self.drive(ReplayRoundEvent::DeadlinePassed, now);
        }
    }

    /// The query of row `slot` ended at `now`: its final came, it timed out, its session closed,
    /// or it was never sent. Gives the next row to ask, as [`ReplaySubscriber::next_ask`] does.
    /// A row not in flight changes nothing but may still be given a waiting publisher's room.
    pub fn query_ended(&mut self, slot: usize, now: Option<u32>) -> Option<usize> {
        if let Some(row) = self.slots.get_mut(slot) {
            if row.state == ASKED {
                let again = row.flags & AGAIN != 0;
                row.state = if again { WAITING } else { ANSWERED };
                row.flags &= !(ABANDONED | AGAIN);
                self.quota.release();
            }
        }
        let next = self.next_ask(now);
        self.check_done(now);
        next
    }

    /// The round is over when no publisher waits and no query of it is in flight.
    fn check_done(&mut self, now: Option<u32>) {
        if !matches!(self.phase(), Phase::Asking | Phase::Answering) {
            return;
        }
        let open = self
            .slots
            .iter()
            .any(|row| row.state == WAITING || (row.state == ASKED && row.flags & ABANDONED == 0));
        if !open {
            let done = if self.short {
                ReplayRoundEvent::QueriesShort
            } else {
                ReplayRoundEvent::QueriesDone
            };
            self.drive(done, now);
        }
    }

    /// A live sample arrived. Held while [`ReplaySubscriber::holding`]; one the store has no
    /// room for abandons the round instead, which releases what was held, so it is delivered after
    /// them.
    pub fn live(&mut self, sample: &[u8]) -> LiveFate {
        if !self.holding() {
            return LiveFate::Deliver;
        }
        let cell = generated::held_sample_cell(
            sample.len() as u64,
            self.held_cell as u64,
            self.held_head as u64,
            self.held_count as u64,
            self.held_cells as u64,
        )
        .and_then(|cell| usize::try_from(cell).ok());
        let Some((length, body)) = cell.and_then(|cell| self.held_cell_mut(cell)) else {
            // No room for it; a cell past the store is never named, since `new` cut the store
            // into `held_cells` whole cells.
            self.drive(ReplayRoundEvent::HoldFull, None);
            return LiveFate::Deliver;
        };
        // At most `held_cell`, which `new` holds to 32 bits.
        *length = (sample.len() as u32).to_le_bytes();
        if let Some(into) = body.get_mut(..sample.len()) {
            into.copy_from_slice(sample);
        }
        self.held_count = self.held_count.saturating_add(1);
        self.counts.held = self.counts.held.saturating_add(1);
        LiveFate::Held
    }

    /// Once the first round is over: the oldest held sample, let go of where it lies in the store, for
    /// as long as the subscriber is lent; `None` while the round holds them, and once none is left.
    pub fn pop_released(&mut self) -> Option<&[u8]> {
        if !self.released || self.held_count == 0 {
            return None;
        }
        let head = self.held_head;
        self.held_head = head
            .saturating_add(1)
            .checked_rem(self.held_cells)
            .unwrap_or(0);
        self.held_count = self.held_count.saturating_sub(1);
        // `live` wrote the cell, whose length is within it.
        let (length, body) = self.held_cell_mut(head)?;
        body.get(..u32::from_le_bytes(*length) as usize)
    }

    /// The length word and the body of held cell `cell`; `None` for a cell past the store.
    fn held_cell_mut(&mut self, cell: usize) -> Option<(&mut [u8; HELD_HEADER], &mut [u8])> {
        let stride = HELD_HEADER.saturating_add(self.held_cell);
        self.held
            .get_mut(cell.saturating_mul(stride)..)?
            .get_mut(..stride)?
            .split_first_chunk_mut::<HELD_HEADER>()
    }

    /// Look at the deadlines at `now` (`None` when the clock could not say, which judges
    /// nothing): a deadline armed without a clock counts from here, and a round whose progress or
    /// round deadline has passed is abandoned (before any publisher, the subscriber goes live).
    /// Gives whether this poll ended the round.
    pub fn poll(&mut self, now: Option<u32>) -> bool {
        let Some(at) = now else {
            return false;
        };
        self.progress.date(at);
        self.round.date(at);
        let passed = match self.phase() {
            Phase::Idle => self.round.passed(at, self.deadlines.round),
            Phase::Asking | Phase::Answering => {
                self.progress.passed(at, self.deadlines.progress)
                    || self.round.passed(at, self.deadlines.round)
            }
            Phase::Abandoned | Phase::Live => false,
        };
        if passed {
            self.drive(ReplayRoundEvent::DeadlinePassed, now);
        }
        passed
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;
    use std::vec::Vec;

    const A: &[u8] = &[0xc1, 0x0a];
    const B: &[u8] = &[0xc1, 0x0b, 0x77];
    const DEADLINES: Deadlines = Deadlines {
        progress: 50,
        round: 400,
    };

    struct Store {
        slots: Vec<PublisherSlot>,
        held: Vec<u8>,
    }

    impl Store {
        fn new(rows: usize, held_cells: usize, cell: usize) -> Self {
            Self {
                slots: vec![PublisherSlot::EMPTY; rows],
                held: vec![0; held_bytes(held_cells, cell).expect("a store of the test's")],
            }
        }

        fn subscriber(
            &mut self,
            cell: usize,
            quota: Quota,
            live: LiveBeforeAnswer,
        ) -> ReplaySubscriber<'_> {
            ReplaySubscriber::new(
                &mut self.slots,
                &mut self.held,
                cell,
                DEADLINES,
                quota,
                live,
                Some(0),
            )
            .expect("the store is made for it")
        }
    }

    fn released(sub: &mut ReplaySubscriber<'_>) -> Vec<Vec<u8>> {
        let mut got = Vec::new();
        while let Some(sample) = sub.pop_released() {
            got.push(sample.to_vec());
        }
        got
    }

    /// The C header declares the row as four `uint64_t`, so a caller's table is aligned as that
    /// type is on the target: 8 on a 64-bit host and on 32-bit Windows, 4 on 32-bit x86 Linux.
    #[test]
    fn a_publisher_row_has_the_layout_a_c_caller_sizes() {
        assert_eq!(core::mem::size_of::<PublisherSlot>(), 32);
        assert_eq!(
            core::mem::align_of::<PublisherSlot>(),
            core::mem::align_of::<u64>()
        );
    }

    #[test]
    fn a_subscriber_is_refused_by_name_for_each_bad_store() {
        let mut slots = [PublisherSlot::EMPTY; 2];
        let mut held = [0u8; 16];
        let make = |slots: &mut [PublisherSlot],
                    held: &mut [u8],
                    cell: usize,
                    deadlines: Deadlines,
                    quota: Quota,
                    live: LiveBeforeAnswer| {
            ReplaySubscriber::new(slots, held, cell, deadlines, quota, live, None).err()
        };
        let deliver = LiveBeforeAnswer::Deliver;
        let hold = LiveBeforeAnswer::HoldBack;
        assert_eq!(
            make(&mut [], &mut held, 0, DEADLINES, Quota::at_most(1), deliver),
            Some(CreateRefused::NoSlots)
        );
        assert_eq!(
            make(
                &mut slots,
                &mut held,
                0,
                DEADLINES,
                Quota::UNBOUNDED,
                deliver
            ),
            None,
            "no bound is a quota too"
        );
        let zero = Deadlines {
            progress: 0,
            round: 1,
        };
        assert_eq!(
            make(&mut slots, &mut held, 0, zero, Quota::at_most(1), deliver),
            Some(CreateRefused::DeadlineOutOfRange)
        );
        let past = Deadlines {
            progress: 1,
            round: MAX_TIMEOUT_TICKS + 1,
        };
        assert_eq!(
            make(&mut slots, &mut held, 0, past, Quota::at_most(1), deliver),
            Some(CreateRefused::DeadlineOutOfRange)
        );
        assert_eq!(
            make(&mut slots, &mut held, 0, DEADLINES, Quota::at_most(1), hold),
            Some(CreateRefused::NoHoldStore),
            "a cell of 0 bytes"
        );
        assert_eq!(
            make(
                &mut slots,
                &mut held,
                13,
                DEADLINES,
                Quota::at_most(1),
                hold
            ),
            Some(CreateRefused::NoHoldStore),
            "16 bytes hold no cell of 4 + 13"
        );
        assert_eq!(
            make(
                &mut slots,
                &mut held,
                12,
                DEADLINES,
                Quota::at_most(1),
                hold
            ),
            None
        );
        assert_eq!(
            make(
                &mut slots,
                &mut [],
                0,
                DEADLINES,
                Quota::at_most(1),
                deliver
            ),
            None,
            "deliver reads no store"
        );
    }

    #[test]
    fn each_publisher_is_asked_and_a_round_ends_when_every_query_ended() {
        let mut store = Store::new(4, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(4), LiveBeforeAnswer::Deliver);
        assert_eq!(sub.phase(), Phase::Idle);
        assert_eq!(sub.appeared(A, 10, Some(5)), Ok(Some(0)));
        assert_eq!(sub.phase(), Phase::Asking);
        assert_eq!(sub.zid(0), A);
        assert_eq!(sub.reply(0, Some(7)), ReplyFate::Judge);
        assert_eq!(sub.phase(), Phase::Answering);
        assert_eq!(sub.query_ended(0, Some(8)), None);
        assert_eq!(sub.phase(), Phase::Live);
        assert_eq!(sub.in_flight(), 0);
        assert_eq!(sub.reply(0, Some(9)), ReplyFate::Late, "no query in flight");
        assert_eq!(sub.counts().unknown_replies, 1);
    }

    /// Two publishers appearing at different times: the second, once the first round is over,
    /// starts a round of its own; one that left and came back is asked again.
    #[test]
    fn a_publisher_that_appears_later_starts_its_own_round_and_one_that_returns_is_asked_again() {
        let mut store = Store::new(2, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(2), LiveBeforeAnswer::Deliver);
        assert_eq!(sub.appeared(A, 1, Some(0)), Ok(Some(0)));
        sub.query_ended(0, Some(1));
        assert_eq!(sub.phase(), Phase::Live);
        assert_eq!(sub.appeared(B, 2, Some(100)), Ok(Some(1)));
        assert_eq!(sub.phase(), Phase::Asking);
        assert_eq!(sub.zid(1), B);
        sub.query_ended(1, Some(101));
        assert_eq!(sub.phase(), Phase::Live);

        sub.gone(B, 1, Some(102));
        assert_eq!(
            sub.appeared(&[0xc1, 0x0c], 9, Some(102)),
            Err(AppearRefused::Full),
            "the id is the declaring node's own: B's undeclaration of 1 left A's row held"
        );
        sub.gone(A, 1, Some(102));
        assert_eq!(sub.appeared(A, 3, Some(103)), Ok(Some(0)), "A came back");
        assert_eq!(sub.phase(), Phase::Asking);
        sub.query_ended(0, Some(104));
        assert_eq!(sub.appeared(&[], 5, None), Err(AppearRefused::NoZid));
        assert_eq!(sub.appeared(&[1; 17], 5, None), Err(AppearRefused::NoZid));
    }

    /// A publisher declared again without having left stands on a link that came up after the one
    /// that was lost, whose going the watch tells no one: what it sent in between reached no one,
    /// so it is asked again. Turned red by an appearance of an answered publisher that changes
    /// nothing until its queryable is undeclared.
    #[test]
    fn an_answered_publisher_declared_again_is_asked_again() {
        let mut store = Store::new(2, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(2), LiveBeforeAnswer::Deliver);
        assert_eq!(sub.appeared(A, 1, Some(0)), Ok(Some(0)));
        assert_eq!(sub.query_ended(0, Some(1)), None);
        assert_eq!(sub.phase(), Phase::Live);
        assert_eq!(
            sub.appeared(A, 1, Some(100)),
            Ok(Some(0)),
            "under the id it had, as a declaration told to a new link is"
        );
        assert_eq!(sub.phase(), Phase::Asking, "a round of its own");
        assert_eq!(sub.in_flight(), 1);
        assert_eq!(sub.query_ended(0, Some(101)), None);
        assert_eq!(sub.phase(), Phase::Live);
    }

    /// A publisher declared again while its query is in flight is asked once more as that query
    /// ends, which may have been sent over the link that was lost; however often it was declared,
    /// once. Turned red by an appearance that a row in flight does not keep, and by one kept past
    /// the query it asks.
    #[test]
    fn a_publisher_declared_again_while_it_is_asked_is_asked_once_more_as_its_query_ends() {
        let mut store = Store::new(2, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(1), LiveBeforeAnswer::Deliver);
        assert_eq!(sub.appeared(A, 1, Some(0)), Ok(Some(0)));
        assert_eq!(sub.appeared(A, 1, Some(1)), Ok(None), "its query is asked");
        assert_eq!(sub.appeared(A, 1, Some(2)), Ok(None));
        assert_eq!(sub.in_flight(), 1);
        assert_eq!(sub.reply(0, Some(3)), ReplyFate::Judge);
        assert_eq!(sub.query_ended(0, Some(4)), Some(0), "asked once more");
        assert_eq!(sub.phase(), Phase::Answering, "in the round it appeared in");
        assert_eq!(sub.in_flight(), 1);
        assert_eq!(sub.query_ended(0, Some(5)), None, "and no more");
        assert_eq!(sub.phase(), Phase::Live);
        assert_eq!(sub.in_flight(), 0);
    }

    /// The same of a query whose round was abandoned: the second is judged, in a round of its own.
    #[test]
    fn a_publisher_declared_again_while_its_abandoned_query_runs_is_asked_in_a_new_round() {
        let mut store = Store::new(1, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(1), LiveBeforeAnswer::Deliver);
        assert_eq!(sub.appeared(A, 1, Some(0)), Ok(Some(0)));
        assert!(sub.poll(Some(50)), "no reply within the progress deadline");
        assert_eq!(sub.appeared(A, 1, Some(60)), Ok(None));
        assert_eq!(sub.reply(0, Some(61)), ReplyFate::Late);
        assert_eq!(sub.query_ended(0, Some(62)), Some(0));
        assert_eq!(sub.phase(), Phase::Asking);
        assert_eq!(sub.reply(0, Some(63)), ReplyFate::Judge);
    }

    /// A publisher that waits for the quota is asked once however often it is declared, and one
    /// that left while it was asked is asked again only when it comes back. Turned red by a
    /// second ask kept for a row that waits, or by one its going does not take back.
    #[test]
    fn a_second_ask_is_kept_for_a_publisher_in_flight_that_has_not_left() {
        let mut store = Store::new(2, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(1), LiveBeforeAnswer::Deliver);
        assert_eq!(sub.appeared(A, 1, Some(0)), Ok(Some(0)));
        assert_eq!(sub.appeared(B, 2, Some(0)), Ok(None));
        assert_eq!(sub.appeared(B, 2, Some(0)), Ok(None), "it waits already");
        assert_eq!(sub.appeared(A, 1, Some(1)), Ok(None));
        sub.gone(A, 1, Some(2));
        assert_eq!(sub.query_ended(0, Some(3)), Some(1), "B's turn, not A's");
        assert_eq!(sub.query_ended(1, Some(4)), None);
        assert_eq!(sub.phase(), Phase::Live);
        assert_eq!(sub.appeared(A, 1, Some(5)), Ok(Some(0)), "A came back");
        sub.gone(A, 1, Some(6));
        assert_eq!(sub.appeared(A, 1, Some(7)), Ok(None), "back while asked");
        assert_eq!(sub.query_ended(0, Some(8)), Some(0), "asked as it is back");
        assert_eq!(sub.query_ended(0, Some(9)), None);
    }

    #[test]
    fn a_full_table_refuses_a_new_publisher_and_reuses_the_row_of_one_that_left() {
        let mut store = Store::new(1, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(1), LiveBeforeAnswer::Deliver);
        assert_eq!(sub.appeared(A, 1, Some(0)), Ok(Some(0)));
        assert_eq!(sub.appeared(B, 2, Some(0)), Err(AppearRefused::Full));
        assert_eq!(sub.counts().table_full, 1);
        sub.query_ended(0, Some(1));
        sub.gone(&[], 1, Some(2));
        assert_eq!(
            sub.appeared(B, 3, Some(3)),
            Ok(Some(0)),
            "an unnamed node's undeclaration matches the id alone"
        );
        assert_eq!(sub.zid(0), B);
    }

    /// A watch that lost declarations and tells of the publishers from its start again: one asked
    /// under the declaration told is not asked again, whether its query runs or ended, one the loss
    /// hid is asked, and one declared anew under another id is asked again. Turned red by a publisher
    /// found that is asked as one that appeared.
    #[test]
    fn a_watch_read_again_asks_whom_it_missed_and_no_other() {
        let mut store = Store::new(2, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(2), LiveBeforeAnswer::Deliver);
        assert_eq!(sub.found(A, 1, Some(0)), Ok(Some(0)), "told of at first");
        sub.read_again();
        assert_eq!(sub.found(A, 1, Some(1)), Ok(None), "while it is asked");
        assert_eq!(sub.query_ended(0, Some(2)), None, "and not once more");

        sub.read_again();
        assert_eq!(sub.found(A, 1, Some(3)), Ok(None));
        assert_eq!(sub.found(B, 7, Some(3)), Ok(Some(1)), "the loss hid it");
        assert_eq!(sub.query_ended(1, Some(4)), None);
        assert_eq!(sub.phase(), Phase::Live);

        sub.read_again();
        assert_eq!(sub.found(B, 8, Some(5)), Ok(Some(1)), "declared anew");
        assert_eq!(sub.query_ended(1, Some(6)), None);
        sub.gone(A, 1, Some(7));
        assert_eq!(sub.found(A, 1, Some(8)), Ok(Some(0)), "it left between");
    }

    /// While the watch is read again a publisher that has no free row takes that of an answered one not
    /// told of yet, never of one that was told of nor of one that is asked, and once the watch is not
    /// read after all none gives its row. Turned red by a publisher refused for the row one that left
    /// unheard holds, or by one that stands losing its row.
    #[test]
    fn a_publisher_found_takes_the_row_of_one_not_told_of_yet() {
        const C: &[u8] = &[0xc1, 0x0c];
        const E: &[u8] = &[0xc1, 0x0e];
        let mut store = Store::new(2, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(1), LiveBeforeAnswer::Deliver);
        assert_eq!(sub.found(A, 1, Some(0)), Ok(Some(0)));
        assert_eq!(sub.query_ended(0, Some(1)), None);
        assert_eq!(sub.found(B, 2, Some(1)), Ok(Some(1)));
        sub.read_again();
        assert_eq!(sub.query_ended(1, Some(2)), None);
        sub.not_read_again();
        assert_eq!(sub.found(C, 3, Some(3)), Err(AppearRefused::Full));

        sub.read_again();
        assert_eq!(sub.found(A, 1, Some(4)), Ok(None));
        assert_eq!(sub.appeared(C, 3, Some(4)), Ok(Some(1)), "B's row, not A's");
        assert_eq!(sub.query_ended(1, Some(5)), None);
        assert_eq!(sub.found(C, 3, Some(5)), Ok(None), "it appeared since");
        assert_eq!(
            sub.found(E, 4, Some(6)),
            Err(AppearRefused::Full),
            "both were told of"
        );
        assert_eq!(sub.counts().table_full, 2);
    }

    #[test]
    fn the_quota_bounds_the_queries_in_flight_and_a_waiting_publisher_is_asked_as_one_ends() {
        let mut store = Store::new(3, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(1), LiveBeforeAnswer::Deliver);
        assert_eq!(sub.appeared(A, 1, Some(0)), Ok(Some(0)));
        assert_eq!(sub.appeared(B, 2, Some(0)), Ok(None), "the quota is used");
        assert_eq!(sub.in_flight(), 1);
        assert_eq!(sub.query_ended(0, Some(1)), Some(1), "B's turn");
        assert_eq!(sub.phase(), Phase::Asking, "the round waits for B");
        assert_eq!(sub.query_ended(1, Some(2)), None);
        assert_eq!(sub.phase(), Phase::Live);
    }

    #[test]
    fn an_unbounded_quota_asks_every_publisher_at_once() {
        let mut store = Store::new(3, 0, 0);
        let mut sub = store.subscriber(0, Quota::UNBOUNDED, LiveBeforeAnswer::Deliver);
        assert_eq!(sub.appeared(A, 1, Some(0)), Ok(Some(0)));
        assert_eq!(
            sub.appeared(B, 2, Some(0)),
            Ok(Some(1)),
            "no bound to wait for"
        );
        assert_eq!(sub.in_flight(), 2);
        assert_eq!(sub.query_ended(0, Some(1)), None);
        assert_eq!(sub.query_ended(1, Some(2)), None);
        assert_eq!(sub.in_flight(), 0);
        assert_eq!(sub.phase(), Phase::Live);
    }

    #[test]
    fn a_publisher_that_leaves_before_it_is_asked_is_forgotten() {
        let mut store = Store::new(2, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(1), LiveBeforeAnswer::Deliver);
        sub.appeared(A, 1, Some(0)).unwrap();
        assert_eq!(sub.appeared(B, 2, Some(0)), Ok(None));
        sub.gone(B, 2, Some(1));
        assert_eq!(sub.zid(1), &[] as &[u8]);
        assert_eq!(sub.query_ended(0, Some(2)), None);
        assert_eq!(sub.phase(), Phase::Live);
    }

    /// The progress deadline is counted again from each reply; when it passes, the round is
    /// abandoned, its query's later replies are late, and the subscriber is live.
    #[test]
    fn a_round_whose_replies_stop_is_abandoned_at_the_progress_deadline() {
        let mut store = Store::new(2, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(2), LiveBeforeAnswer::Deliver);
        sub.appeared(A, 1, Some(100)).unwrap();
        assert!(!sub.poll(Some(149)), "49 ticks: not yet");
        assert_eq!(sub.reply(0, Some(140)), ReplyFate::Judge);
        assert!(!sub.poll(Some(189)), "counted again from the reply at 140");
        assert!(sub.poll(Some(190)), "50 ticks after the last reply");
        assert_eq!(sub.phase(), Phase::Abandoned);
        assert_eq!(sub.reply(0, Some(191)), ReplyFate::Late);
        assert_eq!(sub.counts().late_replies, 1);
        assert_eq!(sub.counts().abandoned(), 1);
        assert_eq!(sub.query_ended(0, Some(192)), None);
        assert_eq!(sub.in_flight(), 0);
        assert_eq!(sub.phase(), Phase::Abandoned);
    }

    /// A round one of whose queries was answered with an error is abandoned, once and as its last query
    /// ends: until then the other publishers' replies are judged and the live samples held. The next
    /// round is its own. The CONTROL is that next round, whole. Turned red by an error read as the end
    /// of a whole answer, by one that ends the round over the others' heads, or by one the next round
    /// remembers.
    #[test]
    fn a_round_with_an_error_is_abandoned_once_its_last_query_ended() {
        let mut store = Store::new(2, 2, 4);
        let mut sub = store.subscriber(4, Quota::at_most(2), LiveBeforeAnswer::HoldBack);
        assert_eq!(sub.appeared(A, 1, Some(0)), Ok(Some(0)));
        assert_eq!(sub.appeared(B, 2, Some(0)), Ok(Some(1)));
        assert_eq!(sub.reply(0, Some(1)), ReplyFate::Judge);
        sub.reply_failed(0);
        assert_eq!(
            sub.query_ended(0, Some(2)),
            None,
            "not asked again by itself"
        );
        assert_eq!(sub.phase(), Phase::Answering, "B answers yet");
        assert_eq!(sub.live(b"live"), LiveFate::Held);
        assert_eq!(sub.reply(1, Some(3)), ReplyFate::Judge);
        assert_eq!(sub.query_ended(1, Some(4)), None);
        assert_eq!(sub.phase(), Phase::Abandoned);
        assert_eq!(sub.counts().abandoned(), 1);
        assert_eq!(released(&mut sub), [b"live"]);
        assert_eq!(sub.appeared(A, 1, Some(5)), Ok(Some(0)), "A came back");
        assert_eq!(sub.reply(0, Some(6)), ReplyFate::Judge);
        assert_eq!(sub.query_ended(0, Some(7)), None);
        assert_eq!(sub.phase(), Phase::Live, "CONTROL: whole");
        assert_eq!(sub.counts().abandoned(), 1);
    }

    /// An error of a query whose round was abandoned already, or of no query in flight, is counted by
    /// neither round. Turned red by a late error that abandons the round after it.
    #[test]
    fn a_late_error_abandons_no_other_round() {
        let mut store = Store::new(2, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(2), LiveBeforeAnswer::Deliver);
        assert_eq!(sub.appeared(A, 1, Some(0)), Ok(Some(0)));
        assert!(sub.poll(Some(50)), "no reply within the progress deadline");
        assert_eq!(sub.appeared(B, 2, Some(60)), Ok(Some(1)));
        sub.reply_failed(0);
        sub.reply_failed(7);
        assert_eq!(sub.query_ended(0, Some(61)), None);
        assert_eq!(sub.query_ended(1, Some(62)), None);
        assert_eq!(sub.phase(), Phase::Live);
        assert_eq!(sub.counts().abandoned(), 1, "the deadline's alone");
    }

    /// A query that came to the end its caller gave it ends its round by the round's time, also where
    /// this clock tells less, and before an error said of it is read; its hold is released then, and the
    /// round's other query is late. One of an abandoned round, or of no query in flight, ends nothing.
    /// Turned red by such an end read as a publisher's error, or counted a second time.
    #[test]
    fn a_query_that_timed_out_ends_its_round_by_the_rounds_time() {
        let mut store = Store::new(2, 2, 4);
        let mut sub = store.subscriber(4, Quota::at_most(2), LiveBeforeAnswer::HoldBack);
        assert_eq!(sub.appeared(A, 1, Some(0)), Ok(Some(0)));
        assert_eq!(sub.appeared(B, 2, Some(1)), Ok(Some(1)));
        assert_eq!(sub.live(b"live"), LiveFate::Held);
        for at in (40..=360).step_by(40) {
            assert_eq!(sub.reply(0, Some(at)), ReplyFate::Judge);
        }
        sub.reply_failed(0);
        sub.timed_out(0, Some(399));
        assert_eq!(sub.phase(), Phase::Abandoned);
        assert_eq!(released(&mut sub), [b"live"]);
        assert_eq!(sub.query_ended(0, Some(399)), None);
        assert_eq!(sub.reply(1, Some(400)), ReplyFate::Late);
        sub.timed_out(1, Some(401));
        sub.timed_out(7, Some(401));
        assert_eq!(sub.query_ended(1, Some(401)), None);
        let counts = sub.counts();
        assert_eq!((counts.abandoned(), counts.abandoned_round_time), (1, 1));

        assert_eq!(sub.appeared(A, 1, Some(500)), Ok(Some(0)));
        sub.timed_out(0, Some(900));
        assert_eq!(sub.query_ended(0, Some(900)), None);
        assert_eq!(sub.counts().abandoned_no_progress, 1, "no reply came");

        assert_eq!(sub.appeared(A, 1, Some(1000)), Ok(Some(0)));
        sub.timed_out(0, None);
        assert_eq!(sub.query_ended(0, None), None);
        assert_eq!(sub.counts().abandoned_round_time, 2, "with no clock");
        assert_eq!(sub.counts().abandoned(), 3);
    }

    /// Each abandoned round is counted under what ended it, and under nothing else; a round that ended
    /// whole, and a subscriber that went live before anyone was asked, are counted under none. Of two
    /// deadlines passed by one poll the one that passed first is said. Turned red by a cause counted as another, or
    /// by a round counted twice.
    #[test]
    fn an_abandoned_round_is_counted_under_what_ended_it() {
        let by = |sub: &ReplaySubscriber<'_>| {
            let counts = sub.counts();
            assert_eq!(
                counts.abandoned(),
                counts.abandoned_no_progress
                    + counts.abandoned_round_time
                    + counts.abandoned_hold_full
                    + counts.abandoned_query_failed
            );
            [
                counts.abandoned_no_progress,
                counts.abandoned_round_time,
                counts.abandoned_hold_full,
                counts.abandoned_query_failed,
            ]
        };
        let mut store = Store::new(1, 1, 4);
        let mut sub = store.subscriber(4, Quota::at_most(1), LiveBeforeAnswer::HoldBack);
        sub.appeared(A, 1, Some(0)).unwrap();
        assert_eq!(sub.live(b"a"), LiveFate::Held);
        assert_eq!(sub.live(b"b"), LiveFate::Deliver, "no room");
        assert_eq!(by(&sub), [0, 0, 1, 0]);
        assert!(!sub.poll(Some(900)), "it ended already");
        sub.query_ended(0, Some(900));
        assert_eq!(by(&sub), [0, 0, 1, 0]);

        sub.appeared(A, 1, Some(1000)).unwrap();
        assert!(sub.poll(Some(1050)));
        sub.query_ended(0, Some(1051));
        assert_eq!(by(&sub), [1, 0, 1, 0]);

        sub.appeared(A, 1, Some(2000)).unwrap();
        for at in (2040..2400).step_by(40) {
            assert_eq!(sub.reply(0, Some(at)), ReplyFate::Judge);
        }
        assert!(sub.poll(Some(2400)), "40 since the last reply, 400 in all");
        sub.query_ended(0, Some(2401));
        assert_eq!(by(&sub), [1, 1, 1, 0]);

        sub.appeared(A, 1, Some(3000)).unwrap();
        assert!(sub.poll(Some(3400)), "both deadlines");
        sub.query_ended(0, Some(3401));
        assert_eq!(by(&sub), [2, 1, 1, 0]);

        // A poll that comes late says which of the two passed first.
        for (last, counted) in [(3860, [2, 2, 1, 0]), (3500, [3, 2, 1, 0])] {
            sub.appeared(A, 1, Some(3500)).unwrap();
            for at in (3500..=last).step_by(40) {
                assert_eq!(sub.reply(0, Some(at)), ReplyFate::Judge);
            }
            assert!(sub.poll(Some(3990)), "90 past the round's time");
            sub.query_ended(0, Some(3991));
            assert_eq!(by(&sub), counted);
        }

        sub.appeared(A, 1, Some(4000)).unwrap();
        sub.reply_failed(0);
        sub.query_ended(0, Some(4001));
        assert_eq!(by(&sub), [3, 2, 1, 1]);

        sub.appeared(A, 1, Some(5000)).unwrap();
        sub.query_ended(0, Some(5001));
        assert_eq!(sub.phase(), Phase::Live);
        assert_eq!(by(&sub), [3, 2, 1, 1], "CONTROL: whole");

        let mut store = Store::new(1, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(1), LiveBeforeAnswer::Deliver);
        assert!(!sub.poll(Some(0)));
        assert!(sub.poll(Some(400)), "nobody appeared");
        assert_eq!(sub.phase(), Phase::Live);
        assert_eq!(by(&sub), [0; 4], "CONTROL: nobody was asked");
    }

    #[test]
    fn a_round_that_keeps_answering_is_abandoned_at_the_round_deadline() {
        let mut store = Store::new(1, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(1), LiveBeforeAnswer::Deliver);
        sub.appeared(A, 1, Some(1000)).unwrap();
        let mut now = 1000;
        while now < 1399 {
            now += 40;
            assert_eq!(sub.reply(0, Some(now)), ReplyFate::Judge);
            if now < 1400 {
                assert!(
                    !sub.poll(Some(now)),
                    "at {now} the round has not lasted 400"
                );
            }
        }
        assert!(sub.poll(Some(1400)), "400 ticks after the round began");
        assert_eq!(sub.phase(), Phase::Abandoned);
    }

    #[test]
    fn a_deadline_armed_without_a_clock_counts_from_the_next_poll_that_has_one() {
        let mut store = Store::new(1, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(1), LiveBeforeAnswer::Deliver);
        sub.appeared(A, 1, None).unwrap();
        assert!(!sub.poll(None), "a poll without a clock judges nothing");
        assert!(!sub.poll(Some(5000)), "dated here");
        assert!(!sub.poll(Some(5049)));
        assert!(sub.poll(Some(5050)));
    }

    /// A deadline across the wrap of the 32-bit tick counter is the ordinary case.
    #[test]
    fn a_deadline_runs_across_the_wrap_of_the_tick_counter() {
        let mut store = Store::new(1, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(1), LiveBeforeAnswer::Deliver);
        sub.appeared(A, 1, Some(u32::MAX - 10)).unwrap();
        assert!(!sub.poll(Some(38)), "49 ticks across the wrap");
        assert!(sub.poll(Some(39)));
    }

    #[test]
    fn under_deliver_a_live_sample_is_never_held() {
        let mut store = Store::new(1, 0, 0);
        let mut sub = store.subscriber(0, Quota::at_most(1), LiveBeforeAnswer::Deliver);
        assert_eq!(sub.live(b"x"), LiveFate::Deliver);
        sub.appeared(A, 1, Some(0)).unwrap();
        assert_eq!(sub.live(b"y"), LiveFate::Deliver);
        assert_eq!(sub.held(), 0);
    }

    /// Under hold-back the live samples wait for the first round and are released after its last
    /// reply, in the order they came; a later round holds nothing.
    #[test]
    fn under_hold_back_live_samples_wait_for_the_first_round_and_come_out_in_order() {
        let mut store = Store::new(2, 4, 8);
        let mut sub = store.subscriber(8, Quota::at_most(2), LiveBeforeAnswer::HoldBack);
        assert_eq!(
            sub.live(b"l0"),
            LiveFate::Held,
            "held before anyone is asked"
        );
        sub.appeared(A, 1, Some(1)).unwrap();
        assert_eq!(sub.live(b"l1"), LiveFate::Held);
        assert_eq!(sub.reply(0, Some(2)), ReplyFate::Judge);
        assert_eq!(sub.live(b"l2"), LiveFate::Held);
        assert_eq!(sub.pop_released(), None, "the round still holds them");
        sub.query_ended(0, Some(3));
        assert_eq!(sub.phase(), Phase::Live);
        assert!(!sub.holding());
        assert_eq!(
            released(&mut sub),
            vec![b"l0".to_vec(), b"l1".to_vec(), b"l2".to_vec()]
        );
        assert_eq!(sub.live(b"l3"), LiveFate::Deliver);
        sub.appeared(B, 2, Some(4)).unwrap();
        assert_eq!(sub.phase(), Phase::Asking);
        assert_eq!(
            sub.live(b"l4"),
            LiveFate::Deliver,
            "a later round holds nothing"
        );
        assert_eq!(sub.counts().held, 3);
    }

    #[test]
    fn under_hold_back_a_full_store_abandons_the_round_rather_than_drop_a_sample() {
        let mut store = Store::new(1, 2, 4);
        let mut sub = store.subscriber(4, Quota::at_most(1), LiveBeforeAnswer::HoldBack);
        sub.appeared(A, 1, Some(0)).unwrap();
        assert_eq!(sub.live(b"a"), LiveFate::Held);
        assert_eq!(sub.live(b"b"), LiveFate::Held);
        assert_eq!(sub.live(b"c"), LiveFate::Deliver, "no room: the round ends");
        assert_eq!(sub.phase(), Phase::Abandoned);
        assert_eq!(released(&mut sub), vec![b"a".to_vec(), b"b".to_vec()]);
        assert_eq!(sub.reply(0, Some(1)), ReplyFate::Late);
    }

    #[test]
    fn under_hold_back_a_sample_longer_than_a_cell_ends_the_round_too() {
        let mut store = Store::new(1, 2, 4);
        let mut sub = store.subscriber(4, Quota::at_most(1), LiveBeforeAnswer::HoldBack);
        assert_eq!(sub.live(b"ok"), LiveFate::Held);
        assert_eq!(sub.live(b"toolong"), LiveFate::Deliver);
        assert_eq!(sub.phase(), Phase::Live, "no one was asked: live");
        assert_eq!(released(&mut sub), vec![b"ok".to_vec()]);
    }

    /// The generated placement: a sample exactly a cell long is held, each in the cell after the
    /// last, and the last cell's sample comes out last.
    #[test]
    fn under_hold_back_a_sample_as_long_as_a_cell_is_held_in_the_next_cell() {
        let mut store = Store::new(1, 3, 4);
        let mut sub = store.subscriber(4, Quota::at_most(1), LiveBeforeAnswer::HoldBack);
        sub.appeared(A, 1, Some(0)).unwrap();
        assert_eq!(sub.live(b"abcd"), LiveFate::Held, "as long as a cell");
        assert_eq!(sub.live(b"e"), LiveFate::Held);
        assert_eq!(sub.live(b"fghi"), LiveFate::Held, "the last cell");
        assert_eq!(sub.held(), 3);
        sub.query_ended(0, Some(1));
        assert_eq!(
            released(&mut sub),
            vec![b"abcd".to_vec(), b"e".to_vec(), b"fghi".to_vec()]
        );
    }

    /// A released sample is handed on from its cell of the store, the ring's first cell after its last,
    /// with no copy made. Turned red by one copied out of the store, which takes a cell's room beside it.
    #[test]
    fn a_released_sample_is_lent_where_it_lies() {
        let mut store = Store::new(1, 2, 4);
        let within = store.held.as_ptr_range();
        let mut sub = store.subscriber(4, Quota::at_most(1), LiveBeforeAnswer::HoldBack);
        assert_eq!(sub.live(b"ab"), LiveFate::Held);
        assert_eq!(sub.live(b"cd"), LiveFate::Held);
        assert!(sub.poll(Some(400)));
        for (cell, sample) in [b"ab", b"cd"].into_iter().enumerate() {
            let lent = sub.pop_released().expect("a sample is held");
            assert_eq!(lent, sample);
            assert_eq!(lent.as_ptr(), within.start.wrapping_add(cell * 8 + 4));
        }
        assert_eq!(sub.pop_released(), None);
    }

    /// The hold is bounded by the round deadline even when no publisher ever appears.
    #[test]
    fn under_hold_back_no_publisher_at_all_releases_at_the_round_deadline() {
        let mut store = Store::new(1, 2, 4);
        let mut sub = store.subscriber(4, Quota::at_most(1), LiveBeforeAnswer::HoldBack);
        assert_eq!(sub.live(b"x"), LiveFate::Held);
        assert!(!sub.poll(Some(399)));
        assert!(sub.poll(Some(400)));
        assert_eq!(sub.phase(), Phase::Live);
        assert_eq!(released(&mut sub), vec![b"x".to_vec()]);
    }
}
