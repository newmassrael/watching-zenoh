// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of the queries a session answers, one for each query from its Request's arrival
//! until its Final leaves, held by the dispatch the Request arrived by, by the calls of the
//! queryables it reached and by the keeps of programs. A table of them is the session's one
//! reservation for its queries, `MAX_PENDING_FINALS` rows of the policy its engine names: no
//! allocator is needed, so an engine without one keeps the same rows as one with a heap. Where
//! a row's answer goes is the engine's (the query plane, `query_plane`, where it has one).

use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};

use crate::bounded::{BoundedVec, Lent, SeqsGrow, Static, Storage};
use crate::caps;
use crate::limits::MaxPendingFinalsHeld;
use crate::reply_acceptance::ReplyKeyExpr;
use crate::reply_stage::{ReplyKey, ReplyPrint, RequestFinals};
use crate::sample::QosLevel;
use crate::session_tables::{AbsentTable, Presence, Present};
use crate::wire_dialect::WireDialect;
use crate::wire_id::RequestId;

/// Which query a row or a Final is of: the link its Request came on, by the low bits of the link's
/// generation ([`generation_key`]), and the request id it has there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LinkQuery {
    generation: u32,
    rid: RequestId,
}

impl LinkQuery {
    const fn of(generation: u64, rid: RequestId) -> Self {
        Self {
            generation: generation_key(generation),
            rid,
        }
    }

    /// Whether `other` is the same query.
    const fn is(&self, other: &Self) -> bool {
        self.generation == other.generation && self.rid == other.rid
    }
}

/// One query the session answers, from its Request's arrival until its Final leaves: held by the
/// dispatch it arrived by, by each queryable's call and by each keep of a program, owing its Final
/// once its dispatch says so, which leaves when the last of them lets go. What each reply to the query is
/// built from lies in it, so a reply finds it by the query's own id from whichever thread makes it
/// ([`FinalHolds::answer_of`]).
pub struct FinalHold {
    /// The row's own query, the first of those it stands for.
    query: LinkQuery,
    /// Where the query's replies and Final go, as its engine resolved it when the Request arrived:
    /// the place of the face or of the group it came by ([`FinalHolds::place_of`]). The
    /// generation names the session of that place the Request came on, which its answer is for.
    at: u16,
    /// What holds the query: the dispatch it arrived by, each call of a queryable and each keep
    /// of a program, one each.
    holds: u16,
    /// How many of `holds` are keeps of programs, at most the most a byte counts: what tells a
    /// keep's hold from a call's, so a keep given back twice lets go of no call's hold. Of a row
    /// nothing holds, one byte of what it says of the queries past its own ([`Self::past`]).
    keeps: u8,
    /// The query's QoS, which each reply to it takes, written as its queryables are about to be
    /// asked ([`FinalHolds::answering`]). Of a row nothing holds, the other byte of [`Self::past`].
    qos: QosLevel,
    /// The QoS of the Final the query owes, where `marks` says it owes one.
    due: QosLevel,
    /// What else the row tells of its query, a bit each.
    marks: Marks,
}

/// The replies of one query refused for want of room and not made again yet, apart from its row, which
/// every reply reads: written only once one was refused, and let go of with the last of them or with the
/// row.
pub struct RefusedReplies {
    /// Each by its print, [`ReplyPrint::NONE`] for none.
    prints: [ReplyPrint; REFUSED_KEPT],
    /// Where the query's row lies among the table's, which moves down as one before it goes.
    row: u16,
    /// Which of `prints` no link counts lost yet ([`FinalHolds::say_refused`]), a bit each
    /// ([`refused_bit`]), or, with [`COUNTED`], how many replies of the queries whose Finals the row
    /// joined ([`FinalHolds::join_ends`]).
    #[cfg(feature = "link-loss-count")]
    unsaid: u16,
}

/// The bit of `RefusedReplies::unsaid` that says the others are a count.
#[cfg(feature = "link-loss-count")]
const COUNTED: u16 = 1 << 15;

/// The replies refused for want of room a query knows as they are made again: as many as the queryables
/// that answer it may each be refused one of at once. One more ends its answer with an Err though each
/// goes after all, which says too much and loses nothing. Fewer where memory is a target's own.
pub(crate) const REFUSED_KEPT: usize = if cfg!(target_os = "none") { 2 } else { 4 };

/// The bit of `RefusedReplies::unsaid` that is of the place `at` of `RefusedReplies::prints`.
#[cfg(feature = "link-loss-count")]
const fn refused_bit(at: usize) -> u16 {
    1u16.wrapping_shl(at as u32)
}

impl RefusedReplies {
    /// The place that keeps `print`, or for [`ReplyPrint::NONE`] the first empty one.
    // Out of line: a reply refused, one said lost and one that went find theirs by this one body.
    #[inline(never)]
    fn place_of(&self, print: &ReplyPrint) -> Option<usize> {
        self.prints.iter().position(|kept| kept == print)
    }

    /// The reply at the place `at` is not to be counted lost: it went, or its link counted it.
    const fn settle(&mut self, at: usize) {
        #[cfg(feature = "link-loss-count")]
        {
            self.unsaid &= !refused_bit(at);
        }
        #[cfg(not(feature = "link-loss-count"))]
        let _ = at;
    }

    /// How many replies no link counts lost yet.
    #[cfg(feature = "link-loss-count")]
    const fn unsaid(&self) -> u32 {
        if self.unsaid & COUNTED != 0 {
            (self.unsaid & !COUNTED) as u32
        } else {
            self.unsaid.count_ones()
        }
    }
}

impl FinalHold {
    /// Whether the query still answers to its id: its Final has not begun to leave. A row nothing
    /// holds stands for the Final it owes alone, until its link took it
    /// (`FinalHolds::keeping_finals`), which the engine sends and then lets go of
    /// (`FinalHolds::final_left`).
    const fn is_live(&self) -> bool {
        self.holds > 0
    }

    /// What a row nothing holds says of the queries numbered past its own that owe their Finals by it
    /// too, none of a held one, in the two bytes only a held one needs: how many of those numbered next
    /// end as its own does, or, of a row with a map ([`Marks::MAPPED`]), how each of the next [`MAP`]
    /// ends, two bits each from the lowest ([`Went::in_map`]), none of which it does not stand for.
    const fn past(&self) -> u16 {
        if self.is_live() {
            0
        } else {
            u16::from_le_bytes([self.keeps, self.qos.raw])
        }
    }

    /// Say `past` of a row nothing holds ([`Self::past`]), a map or not.
    fn set_past(&mut self, past: u16, map: bool) {
        let [keeps, raw] = past.to_le_bytes();
        self.keeps = keeps;
        self.qos = QosLevel { raw };
        self.marks.set(Marks::MAPPED, map);
    }

    /// Whether the row says of each query past its own how it ends.
    const fn has_map(&self) -> bool {
        !self.is_live() && self.marks.has(Marks::MAPPED)
    }

    /// Whether the row says how each of the queries of the row before it ends that are numbered past
    /// what that one says itself, and holds nothing of its own ([`Self::numbers`]).
    const fn is_more(&self) -> bool {
        !self.is_live() && self.marks.has(Marks::MORE)
    }

    /// A row more ([`Self::is_more`]) of the query `rid` and those near it, which says of none yet.
    fn more(rid: RequestId) -> Self {
        let mut marks = Marks::default();
        marks.set(Marks::MORE, true);
        let [low, ..] = rid.to_le_bytes();
        Self {
            query: LinkQuery {
                generation: 0,
                rid: 0,
            },
            at: 0,
            holds: 0,
            keeps: 0,
            qos: QosLevel { raw: 0 },
            due: QosLevel {
                raw: low.wrapping_sub(BEFORE),
            },
            marks,
        }
    }

    /// The numbers a row nothing holds says each of, two bits each ([`Went::in_map`]) from the lowest: of
    /// a row more every one of [`NUMBERS`], from the one whose low byte `due` holds, and of a row with a
    /// map the last [`MAP`], those next to its own. The rows more of one row lie less than that byte
    /// counts past its own, so the byte names each whichever of them left.
    const fn numbers(&self) -> [u32; 3] {
        let [low, high] = self.at.to_le_bytes();
        [
            self.query.generation,
            self.query.rid,
            u32::from_le_bytes([low, high, self.keeps, self.qos.raw]),
        ]
    }

    fn put_numbers(&mut self, [generation, rid, last]: [u32; 3]) {
        let [low, high, keeps, raw] = last.to_le_bytes();
        self.query = LinkQuery { generation, rid };
        self.at = u16::from_le_bytes([low, high]);
        self.keeps = keeps;
        self.qos = QosLevel { raw };
    }

    /// Where among [`Self::numbers`] the query `rid` is: `None` for one the row does not reach.
    fn place_of_number(&self, rid: RequestId) -> Option<(usize, u32)> {
        let nth = if self.is_more() {
            let [low, ..] = rid.to_le_bytes();
            u32::from(low.wrapping_sub(self.due.raw))
        } else {
            let past = rid.wrapping_sub(self.query.rid).wrapping_sub(1);
            past.saturating_add(NUMBERS.wrapping_sub(MAP))
        };
        (nth < NUMBERS).then(|| {
            let word = if nth < 16 {
                0
            } else if nth < 32 {
                1
            } else {
                2
            };
            (word, (nth & 0b1111).wrapping_mul(2))
        })
    }

    /// How the query `rid` ends, of a row more or one with a map: `None` for one it does not stand for.
    #[inline(never)]
    fn number(&self, rid: RequestId) -> Option<Went> {
        let (word, bits) = self.place_of_number(rid)?;
        Went::of_map(self.numbers().get(word)?.wrapping_shr(bits) & 0b11)
    }

    /// Say `went`, in the bits of a map, of the query `rid` in a row more or one with a map, or, with 0,
    /// that it left: whether the row reaches it and says nothing of it yet.
    #[inline(never)]
    fn set_number(&mut self, rid: RequestId, went: u32) -> bool {
        let Some((word, bits)) = self.place_of_number(rid) else {
            return false;
        };
        let mut numbers = self.numbers();
        let Some(word) = numbers.get_mut(word) else {
            return false;
        };
        let (every, went) = (0b11u32.wrapping_shl(bits), went.wrapping_shl(bits));
        if went != 0 && *word & every != 0 {
            return false;
        }
        *word = (*word & !every) | went;
        self.put_numbers(numbers);
        true
    }

    /// The answer of the query `rid`, one of the numbers the row says, was cut, if it was whole.
    fn cut_number(&mut self, rid: RequestId) {
        if self.number(rid) == Some(Went::Whole) {
            self.set_number(rid, 0);
            self.set_number(rid, Went::CUT);
        }
    }

    /// The last number past its own a row nothing holds may say of.
    fn last(&self) -> u32 {
        if self.has_map() {
            MAP
        } else {
            u32::from(self.past())
        }
    }

    /// Say here how the queries of `next` end too, from the `from`th past its own on: the first that has no
    /// place here, past [`Self::last`] of `next` where each has.
    #[inline(never)]
    fn takes(&mut self, next: &Self, from: u32) -> u32 {
        let mut nth = from;
        while nth <= next.last() {
            if let Some(went) = next.went_at(nth) {
                let rid = next.query.rid.wrapping_add(nth);
                if !went.in_map().is_some_and(|went| self.set_number(rid, went)) {
                    break;
                }
            }
            nth = nth.saturating_add(1);
        }
        nth
    }

    /// How the answer of the query `past` numbers after the row's own went: `None` for one the row does
    /// not stand for.
    fn went_at(&self, past: u32) -> Option<Went> {
        let went = self.marks.went();
        if past == 0 {
            return Some(if self.first_told() { Went::Told } else { went });
        }
        if !self.has_map() {
            return (past <= u32::from(self.past())).then_some(went);
        }
        self.number(self.query.rid.wrapping_add(past))
    }

    /// Whether the row is of `query`, its Final left or not.
    fn stands_for(&self, query: LinkQuery) -> bool {
        !self.is_more()
            && self.query.generation == query.generation
            && self
                .went_at(query.rid.wrapping_sub(self.query.rid))
                .is_some()
    }

    /// Whether the row is of the query `of` names, its Final left or not.
    fn answers(&self, of: &UnsentFinal) -> bool {
        self.stands_for(of.query)
    }

    /// Whether the row names a query, or several, whose Final alone is owed.
    const fn owes(&self) -> bool {
        !self.is_live() && !self.is_more()
    }

    /// Whether both rows stand for Finals owed alone, of the same link.
    const fn owes_beside(&self, other: &Self) -> bool {
        self.owes()
            && other.owes()
            && self.query.generation == other.query.generation
            && self.at == other.at
    }

    /// The Finals of `self` and `other` owed by one row, each as its own query ends: `None` where a row
    /// has no way to say so, and where a reply of either waits in a held frame, which only its own Final
    /// is told of.
    fn joined(&self, other: &Self) -> Option<Self> {
        if !self.may_join(other) {
            return None;
        }
        self.run_with(other).or_else(|| self.map_with(other))
    }

    /// Whether the Finals of `self` and `other` leave alike, over one link, with no held reply of either.
    fn may_join(&self, other: &Self) -> bool {
        self.owes_beside(other)
            && self.owed() == other.owed()
            && !self.marks.waits_held()
            && !other.marks.waits_held()
    }

    /// Whether the rows more behind the row may say of the query `rid`, and of the `last` numbers past it.
    const fn reaches(&self, rid: RequestId, last: u32) -> bool {
        let past = rid.wrapping_sub(self.query.rid);
        past > 0 && past.saturating_add(last) <= REACH
    }

    /// [`Self::joined`] of Finals that are the same but for their numbers, which follow one another,
    /// and for the Err of the very first, which may have left: `None` where they are not, or are more
    /// than a row counts.
    fn run_with(&self, other: &Self) -> Option<Self> {
        if self.has_map() || other.has_map() {
            return None;
        }
        let next_rid = |row: &Self| {
            let last = row.query.rid.wrapping_add(u32::from(row.past()));
            last.wrapping_add(1)
        };
        let (first, next) = if next_rid(self) == other.query.rid {
            (self, other)
        } else if next_rid(other) == self.query.rid {
            (other, self)
        } else {
            return None;
        };
        let (went, behind) = (first.marks.went(), next.marks.went());
        // A link takes an Err and not the Final behind it, so the ends past it are owed theirs still.
        let told = went == Went::Told
            && first.past() == 0
            && matches!(behind.ends_as(), Went::Cut | Went::Unasked);
        if next.first_told() || !(told || went.ends_as() == behind.ends_as()) {
            return None;
        }
        let past = first.past().checked_add(next.past())?.checked_add(1)?;
        let mut one = Self { ..*first };
        if told {
            one.marks.set_went(behind);
        }
        one.marks.set(Marks::FIRST_TOLD, told || first.first_told());
        one.set_past(past, false);
        Some(one)
    }

    /// [`Self::joined`] of Finals numbered within a map of one another, however each ends:
    /// `None` where they lie further apart, where the Err of any but the very first left, and where
    /// two of them have one number.
    fn map_with(&self, other: &Self) -> Option<Self> {
        let past = other.query.rid.wrapping_sub(self.query.rid);
        let (first, next, past) = if past <= MAP {
            (self, other, past)
        } else {
            (other, self, self.query.rid.wrapping_sub(other.query.rid))
        };
        if past == 0 || past > MAP {
            return None;
        }
        let mut one = first.mapped()?;
        (one.takes(next, 0) > next.last()).then_some(one)
    }

    /// The row with what it says of the queries past its own as a map: `None` where they are more than one
    /// holds, and where their Errs left.
    fn mapped(&self) -> Option<Self> {
        let mut one = Self { ..*self };
        if self.has_map() {
            return Some(one);
        }
        one.set_past(0, true);
        if self.first_told() {
            one.marks.set_went(Went::Told);
        }
        one.marks.set(Marks::FIRST_TOLD, false);
        for past in 1..=u32::from(self.past()) {
            let rid = self.query.rid.wrapping_add(past);
            if !one.set_number(rid, self.marks.went().in_map()?) {
                return None;
            }
        }
        Some(one)
    }

    /// The Final of the row's own query left: the row's own is from here the next it owes, `by` numbers on,
    /// which ends as `went` says.
    fn goes_on(&mut self, by: u32, went: Went) {
        let (past, map) = (self.past(), self.has_map());
        let left = if map {
            past.checked_shr(by.wrapping_mul(2)).unwrap_or(0)
        } else {
            past.saturating_sub(1)
        };
        self.query.rid = self.query.rid.wrapping_add(by);
        self.marks.set_went(went);
        self.set_past(left, map && left != 0);
        self.marks.set(Marks::FIRST_TOLD, false);
    }

    /// Whether the Err of the first query of several the row stands for left.
    const fn first_told(&self) -> bool {
        self.past() > 0 && self.marks.has(Marks::FIRST_TOLD)
    }

    /// The Final the row owes, of the first query it stands for.
    fn unsent(&self) -> UnsentFinal {
        UnsentFinal {
            query: self.query,
            at: self.at,
            qos: self.owed().unwrap_or(QosLevel::DEFAULT),
            behind: if self.marks.went() == Went::Unasked && !self.first_told() {
                ErrFirst::Refusal
            } else {
                ErrFirst::Nothing
            },
        }
    }

    /// The QoS of the Final the query owes, once it owes one.
    fn owed(&self) -> Option<QosLevel> {
        self.marks.has(Marks::OWES).then_some(self.due)
    }

    /// The query owes its Final, of `due`, or, with `None`, owes none.
    fn owe(&mut self, due: Option<QosLevel>) {
        self.due = due.unwrap_or(QosLevel::DEFAULT);
        self.marks.set(Marks::OWES, due.is_some());
    }
}

/// How many of the numbers past its own query's a row says each of in a map ([`FinalHold::past`]).
const MAP: u32 = 8;

/// How many numbers a row more says each of ([`FinalHold::numbers`]).
const NUMBERS: u32 = 48;

/// How many of them lie before the one it is made for, whose queries may end after it.
const BEFORE: u8 = 4;

/// How far past the own number of the row before them the rows more say of one: as far as the byte counts
/// they know a number by.
const REACH: u32 = u8::MAX as u32;

/// The bits a row keeps beside its counts and its QoS, in one byte of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Marks(u8);

impl Marks {
    /// The query owes its Final, of the row's `due`.
    const OWES: u8 = 1;
    /// The query's parameters accept a reply on any key ([`ReplyKeyExpr::Any`]).
    const ANY_KEY: u8 = 1 << 1;
    /// Of a row that stands for the Finals of several queries, whose replies are all made: the Err of
    /// the first left ([`FinalHolds::cut_told`]).
    const FIRST_TOLD: u8 = Self::ANY_KEY;
    /// A reply made while a call of the query ran raised the hold on its link's replies, which the
    /// end of that call lets go of ([`FinalHolds::take_raised`]). Set only with [`Self::CALLING`].
    const RAISED: u8 = 1 << 2;
    /// Of a row nothing holds, no call of which runs: it says of each query past its own how it ends
    /// ([`FinalHold::past`]).
    const MAPPED: u8 = Self::RAISED;
    /// A call of a queryable runs on the query now ([`FinalHolds::calling`]), up to its end
    /// ([`FinalHolds::take_raised`]): the end that lets go of a hold a reply marks
    /// ([`FinalHolds::raise`]).
    const CALLING: u8 = 1 << 3;
    /// Of a row nothing holds: it is one more of the row before it ([`FinalHold::is_more`]).
    const MORE: u8 = Self::CALLING;
    /// A reply of the query told as sent waits in its link's open frame
    /// ([`FinalHolds::joined_held`]).
    #[cfg(feature = "query-replies-with-final")]
    const HELD: u8 = 1 << 4;
    /// Where the bits of [`Went`] begin.
    const WENT: u32 = 5;

    const fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }

    fn set(&mut self, bit: u8, on: bool) {
        if on {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
    }

    /// Whether a reply told as sent waits in its link's open frame.
    const fn waits_held(self) -> bool {
        #[cfg(feature = "query-replies-with-final")]
        return self.has(Self::HELD);
        #[cfg(not(feature = "query-replies-with-final"))]
        false
    }

    const fn went(self) -> Went {
        match self.0 >> Self::WENT {
            0 => Went::Whole,
            1 => Went::Refused,
            2 => Went::Cut,
            3 => Went::Short,
            4 => Went::Told,
            _ => Went::Unasked,
        }
    }

    fn set_went(&mut self, went: Went) {
        self.0 = (self.0 & !(u8::MAX << Self::WENT)) | ((went as u8) << Self::WENT);
    }
}

/// Whether the replies made to a query went, as far as its program was told. Past [`Self::Whole`] its
/// Final leaves behind an Err that says the answer was cut, so its requester does not take what came
/// for the whole, and a build that writes no Err ends it with no Final.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Went {
    /// Each went.
    Whole,
    /// Those the table keeps the prints of ([`RefusedReplies`]) were refused for want of room, which
    /// their makers may make again ([`FinalHolds::reply_went`]).
    Refused,
    /// More than are kept were, or one was that no room lets go.
    Cut,
    /// One told as sent was in a frame its link let go of ([`FinalHolds::end_held`],
    /// [`FinalHolds::fall_short`]), or its program gave its answer up: the query takes no other.
    Short,
    /// The Err left ([`FinalHolds::cut_told`]): the Final alone is owed.
    Told,
    /// No queryable was asked, for want of a row ([`FinalHolds::keep_end`]).
    Unasked,
}

impl Went {
    /// What a map says of an answer that was cut.
    const CUT: u32 = 2;

    /// What leaves before the Final once nothing holds the query: the same Err however the answer
    /// was cut.
    const fn ends_as(self) -> Self {
        match self {
            Self::Refused | Self::Short => Self::Cut,
            other => other,
        }
    }

    /// The two bits a map says it by ([`FinalHold::past`]): `None` for one whose Err left, which only a
    /// row's own query is said of.
    const fn in_map(self) -> Option<u32> {
        match self.ends_as() {
            Self::Whole => Some(1),
            Self::Unasked => Some(3),
            Self::Told => None,
            Self::Refused | Self::Short | Self::Cut => Some(Self::CUT),
        }
    }

    /// What two bits of a map say: `None` of a number the row does not stand for.
    const fn of_map(bits: u32) -> Option<Self> {
        match bits {
            1 => Some(Self::Whole),
            Self::CUT => Some(Self::Cut),
            3 => Some(Self::Unasked),
            _ => None,
        }
    }
}

/// What a reply to a query is built from, read where its row keeps it ([`FinalHolds::answer_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowAnswer {
    /// The replies the query's parameters accept.
    pub accept: ReplyKeyExpr,
    /// The query's QoS, which its replies take.
    pub qos: QosLevel,
    /// The place of the engine the query came by, which its replies go to
    /// ([`FinalHolds::place_of`]).
    pub at: usize,
    /// Whether a call of a queryable or the dispatch the query arrived by holds it: a reply then
    /// joins the turn of the call that runs, whose end lets go of a hold the reply raised on its
    /// link's replies ([`FinalHolds::raise`]), or, with none running, lets go of it itself. A
    /// reply made under a keep alone is a turn of its own.
    pub in_call: bool,
    /// Whether a reply of the call that runs raised the hold on the link's replies already.
    pub raised: bool,
    /// Whether a reply of the query told as sent was lost ([`FinalHolds::end_held`],
    /// [`FinalHolds::fall_short`]): the query takes no other.
    pub short: bool,
    /// Whether one reply of the query was refused for want of room and not made again yet: one that
    /// goes now may be it ([`FinalHolds::reply_went`]).
    pub refused: bool,
}

/// A Final kept in its row for its link to take ([`FinalHolds::owed_at`]): the query it ends, where
/// it goes and its QoS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnsentFinal {
    query: LinkQuery,
    at: u16,
    qos: QosLevel,
    /// The Err that leaves before it.
    behind: ErrFirst,
}

/// The Err a Final no row holds leaves behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ErrFirst {
    /// None.
    Nothing,
    /// Why the query was refused ([`UnsentFinal::refusal`]).
    Refusal,
    /// That its answer was cut ([`UnsentFinal::cut`]).
    Cut,
}

impl UnsentFinal {
    /// The Final of the query `rid` of link `generation`, of `qos`, owed to place `at` of the
    /// engine and held by no row: what an engine keeps of the Final it answers a refused Request
    /// with, and the address of a reply it holds for its link's room.
    pub fn of(generation: u64, rid: RequestId, at: usize, qos: QosLevel) -> Self {
        Self {
            query: LinkQuery::of(generation, rid),
            at: u16::try_from(at).unwrap_or(u16::MAX),
            qos,
            behind: ErrFirst::Nothing,
        }
    }

    /// This Final, of a query a reply of which did not go ([`FinalHolds::is_cut`]), whose row went
    /// with the Final taken out of it: its engine sends an Err first
    /// ([`crate::reply_stage::ReplyParts::cut`]).
    #[must_use]
    pub const fn cut(self) -> Self {
        Self {
            behind: ErrFirst::Cut,
            ..self
        }
    }

    /// Whether it leaves behind the Err of a cut answer ([`Self::cut`]).
    pub const fn is_cut(&self) -> bool {
        matches!(self.behind, ErrFirst::Cut)
    }

    /// This Final, of a query refused that its engine answers with an Err first
    /// ([`crate::reply_stage::ReplyParts::refusal`]).
    #[must_use]
    pub const fn refusal(self) -> Self {
        Self {
            behind: ErrFirst::Refusal,
            ..self
        }
    }

    /// Whether the Err of a refused query is still to leave before this Final.
    pub const fn is_refusal(&self) -> bool {
        matches!(self.behind, ErrFirst::Refusal)
    }

    /// The Err left: the Final alone is owed.
    pub const fn refusal_told(&mut self) {
        self.behind = ErrFirst::Nothing;
    }

    /// Whether `other` ends or answers the same query: the same link, request id and place.
    pub const fn same_query(&self, other: &Self) -> bool {
        self.query.is(&other.query) && self.at == other.at
    }

    /// Whether `other` goes over the same link as this: the same place and link generation.
    pub const fn same_link(&self, other: &Self) -> bool {
        self.query.generation == other.query.generation && self.at == other.at
    }

    /// The request id of the query the Final ends.
    pub const fn rid(&self) -> RequestId {
        self.query.rid
    }

    /// The QoS of the Final.
    pub const fn qos(&self) -> QosLevel {
        self.qos
    }

    /// The place of the engine the query came by ([`FinalHolds::place_of`]).
    pub fn place(&self) -> usize {
        usize::from(self.at)
    }

    /// Whether the query came on the link of `generation`, as far as a row tells it
    /// (`generation_key`): a place that holds a link of another generation never asked it.
    pub const fn is_of(&self, generation: u64) -> bool {
        self.query.generation == generation_key(generation)
    }
}

/// A Final kept in its row ([`FinalHolds::owed_at`]) and what of its query's answer it leaves behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowFinal {
    /// The Final.
    pub of: UnsentFinal,
    /// Whether a reply of the query did not go ([`FinalHolds::is_short`],
    /// [`FinalHolds::refuse_reply`]).
    pub short: bool,
    /// Whether the Err that says so is still to leave before the Final ([`FinalHolds::cut_told`]).
    pub untold: bool,
    /// How many replies refused are still to be counted lost, as their makers make them no more
    /// ([`FinalHolds::say_refused`]).
    #[cfg(feature = "link-loss-count")]
    pub unsaid: u32,
}

impl RowFinal {
    /// `of`, of a query whose every reply went.
    pub const fn whole(of: UnsentFinal) -> Self {
        Self {
            of,
            short: false,
            untold: false,
            #[cfg(feature = "link-loss-count")]
            unsaid: 0,
        }
    }
}

/// How a turn of an answer ended ([`FinalHolds::end_turn`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FinalTurn {
    /// The place the query came by, `None` for a query that holds no row.
    pub at: Option<usize>,
    /// The QoS of the Final that leaves, where this was the last of what held the query.
    pub due: Option<QosLevel>,
    /// Whether the query fell short of a reply, which an Err before the Final says
    /// ([`crate::reply_stage::ReplyParts::cut`]).
    pub short: bool,
}

/// The bits of a link generation a row keeps: the low half, as a link's generations count up from
/// one by one, so two sessions whose queries could share a row's key are four billion links apart.
const fn generation_key(generation: u64) -> u32 {
    generation as u32
}

/// The queries the session answers, one row each, by the link generation and request id they
/// came with, as many as it was lent: the value of `MAX_PENDING_FINALS` the session's open
/// resolved under the build's (the deploy `limits` key `pending_finals`). A Request takes its row
/// as it arrives, before any queryable is asked ([`Self::arrive`]); one that finds none is REFUSED
/// and counted: no callback runs for it. What its requester hears is its engine's to say
/// ([`RequestFinals::refused`]): the engine that answers it sends an Err where a queryable of the
/// session's would have been asked, and the Final.
/// The row is the one record that the query owes its Final: its dispatch, each queryable's call
/// and each keep hold it, and the last to let go hands back the Final it owes. The table is of the
/// policy `P`: lent from the session's arena at its open, or placed in its region, and let go of
/// before the arena is given back (`QueryPlane::let_go`); or taking its rows at its first value.
pub struct FinalHolds<P: Storage> {
    holds: HeldFinals<P>,
    /// The replies refused of the queries that were refused one, none of a query that was not.
    refused_replies: RefusedTable<P>,
    /// The Requests refused as they arrived, for want of a row, up to the most a count holds:
    /// with the next count, one word of the table.
    refused: u16,
    /// The Requests whose dispatch neither owed their Final nor closed them: a defect of the
    /// dispatch, each one owed a Final of its own ([`Self::forget`]), up to the most a count
    /// holds.
    forgotten: u16,
    /// The most queries the table answers at once (`MAX_PENDING_FINALS`), as the session's
    /// creator resolved it ([`Self::limit_to`]): what bounds a table whose storage grows, and a
    /// lowered limit on one whose rows are fixed. Held in no byte where the build fixes it.
    quota: MaxPendingFinalsHeld,
    /// Whether a Final that leaves keeps its row until its sender says the link took it, for the
    /// length of a call of [`Self::keeping_finals`].
    keeps: bool,
    /// The dialect each Final the table owes is written in, which decides whether it carries its
    /// query's QoS ([`WireDialect::final_qos`]): as the session's creator states it
    /// ([`Self::write_finals_in`]), zenoh's until then.
    dialect: WireDialect,
    /// What the prints of the replies refused are taken under ([`Self::print_under`]).
    reply_key: <P::RefusedReplies as Presence>::Table<ReplyKey>,
}

impl<P: Storage> Default for FinalHolds<P> {
    fn default() -> Self {
        Self::over(
            BoundedVec::default(),
            <P::RefusedReplies as Presence>::empty::<RefusedRows<P>>(),
        )
    }
}

// SAFETY: the rows and the replies refused are each a sequence of a policy whose sequences are empty at
// all zero bytes (`ZeroSeqs`), or of no bytes where the policy keeps none; no refusal is a zero count; the quota is `Limited` (`ZeroEmpty`), a
// quota of nothing until the session states it (`FinalHolds::limit_to`); no Final is kept leaving; the
// dialect is zenoh's, the zero discriminant, until the session states it; the key of the reply prints is
// `ReplyKey::NONE`, a zero, until then.
unsafe impl<P: crate::bounded::ZeroSeqs> crate::bounded::ZeroEmpty for FinalHolds<P> {}

/// The rows the queries answered lie in, of the policy `P`.
pub type HeldFinals<P> = BoundedVec<FinalHold, { caps::MAX_PENDING_FINALS }, P>;

/// Where the replies refused of the queries answered lie, of the policy `P`: as many as the queries, so
/// each may be refused some.
pub type RefusedRows<P> = BoundedVec<RefusedReplies, { caps::MAX_PENDING_FINALS }, P>;

/// [`RefusedRows`] where the policy `P` keeps them ([`Storage::RefusedReplies`]), and no byte elsewhere.
pub type RefusedTable<P> = <<P as Storage>::RefusedReplies as Presence>::Table<RefusedRows<P>>;

/// Room for the rows of both tables of a session's queries, each at the build's bound, which an owner
/// that lays its session's region out reserves there: none of it is written as the tables are made.
#[repr(C)]
pub struct FinalRoom {
    holds: [MaybeUninit<FinalHold>; caps::MAX_PENDING_FINALS],
    refused_replies: [MaybeUninit<RefusedReplies>; caps::MAX_PENDING_FINALS],
}

impl FinalRoom {
    /// The two tables over the room at `at`, each of `queries` rows, at most the build's bound, as
    /// [`FinalHolds::over`] takes them.
    ///
    /// # Safety
    /// `at` is aligned and valid for reads and writes, holds no value, and is reached by nothing but
    /// the two tables for as long as either lives.
    pub unsafe fn tables(
        at: NonNull<Self>,
        queries: usize,
    ) -> (HeldFinals<Lent>, RefusedRows<Lent>) {
        let at = at.as_ptr();
        // SAFETY: the caller's contract, for the two fields apart; a field of a value at a pointer
        // that is not null is not null either.
        unsafe {
            (
                BoundedVec::placed_over(NonNull::new_unchecked(addr_of_mut!((*at).holds)), queries),
                BoundedVec::placed_over(
                    NonNull::new_unchecked(addr_of_mut!((*at).refused_replies)),
                    queries,
                ),
            )
        }
    }
}

impl<P: Storage> FinalHolds<P> {
    /// No query answered, in `holds`, as many rows as the queries it answers at once: rows the
    /// session's arena lent or its region placed, or a count of them the table takes at its first
    /// value. A program's keeps of a query are counted in its row ([`Self::keep`]). `refused_replies` is
    /// of as many rows as `holds`, where the policy keeps them.
    pub fn over(holds: HeldFinals<P>, refused_replies: RefusedTable<P>) -> Self {
        Self {
            holds,
            refused_replies,
            refused: 0,
            forgotten: 0,
            quota: MaxPendingFinalsHeld::build_default(),
            keeps: false,
            dialect: WireDialect::Zenoh,
            reply_key: <P::RefusedReplies as Presence>::empty::<ReplyKey>(),
        }
    }

    /// Let go of every row; the count of refusals and the quota are kept.
    pub fn clear(&mut self) {
        self.holds.clear();
        if let Some(rows) = self.refused_rows_mut() {
            rows.clear();
        }
    }
}

impl FinalHolds<Static> {
    /// An empty table of the static policy held to the build's quota. `const`, so a session
    /// slot that holds one can be a `static` whatever the build's profile is.
    pub const fn new_static() -> Self {
        Self::static_held_to(MaxPendingFinalsHeld::build_default())
    }

    /// [`Self::new_static`] held to no quota until its creator states the session's
    /// ([`Self::limit_to`]): all zero bytes.
    pub const fn unstated_static() -> Self {
        Self::static_held_to(MaxPendingFinalsHeld::UNSTATED)
    }

    const fn static_held_to(quota: MaxPendingFinalsHeld) -> Self {
        Self {
            holds: BoundedVec::new_static(),
            refused_replies: AbsentTable::new(),
            refused: 0,
            forgotten: 0,
            quota,
            keeps: false,
            dialect: WireDialect::Zenoh,
            reply_key: AbsentTable::new(),
        }
    }
}

impl<P: crate::bounded::LaidOut> FinalHolds<P> {
    /// The line of a description that lends this table, at `at`, its rows: a plan lends the queries
    /// a peer's session answers (`RowCount::Finals`). A table is written as [`Default`] makes it
    /// before it is placed or lent, and held to the session's quota after ([`Self::limit_to`]).
    pub const fn place(at: usize) -> crate::bounded::SeqPlace {
        crate::bounded::SeqPlace::of_room::<FinalHold, { caps::MAX_PENDING_FINALS }>(
            at.wrapping_add(core::mem::offset_of!(Self, holds)),
        )
        .counted(crate::bounded::RowCount::Finals)
    }

    /// The line that lends the table at `at` the rows of the replies refused, as many
    /// ([`Self::place`]).
    pub const fn refused_place(at: usize) -> crate::bounded::SeqPlace
    where
        P: Storage<RefusedReplies = Present>,
    {
        crate::bounded::SeqPlace::of_room::<RefusedReplies, { caps::MAX_PENDING_FINALS }>(
            at.wrapping_add(core::mem::offset_of!(Self, refused_replies)),
        )
        .counted(crate::bounded::RowCount::Finals)
    }
}

impl<P: Storage> FinalHolds<P> {
    /// Hold the table to the `MAX_PENDING_FINALS` its creator resolved: a Request that would
    /// leave more queries answered than `quota` admits is refused and counted, and the queries
    /// already held are kept, as a lowered soft limit keeps what it holds.
    pub fn limit_to(&mut self, quota: MaxPendingFinalsHeld) {
        self.quota = quota;
    }

    /// Owe each Final from here on in `dialect`, as the session's creator states it: zenoh-pico's
    /// writes none with its query's QoS ([`WireDialect::final_qos`]).
    pub fn write_finals_in(&mut self, dialect: WireDialect) {
        self.dialect = dialect;
    }

    /// The most queries the table answers at once, as its creator stated it.
    pub const fn quota(&self) -> crate::limit_binding::Quota {
        self.quota.get()
    }

    /// Whether a row is free: a Request that arrives with none takes one where the Finals owed, joined
    /// (`Self::join_ends`), leave one.
    pub fn has_room(&self) -> bool {
        self.has_rooms(1)
    }

    /// Whether `rows` are free.
    fn has_rooms(&self, rows: usize) -> bool {
        self.holds.free_slots() >= rows
            && self
                .quota
                .admits_in::<P>(self.holds.len().saturating_add(rows))
    }

    /// Whether a query may take a row: the last one free is left, while a Final is owed, to the Finals of
    /// the queries refused from here on, which share it as they follow one another. A link whose peer
    /// reads nothing is read on so, and two sessions that owe each other more than their rows hold do
    /// not wait each for the other's read.
    fn admits_query(&mut self) -> bool {
        self.has_rooms(2) || self.admits_last_query()
    }

    #[cold]
    #[inline(never)]
    fn admits_last_query(&mut self) -> bool {
        if !self.has_unsent() {
            return true;
        }
        self.join_ends();
        self.has_rooms(2)
    }

    /// Whether the row at `at` has rows more behind it ([`FinalHold::is_more`]).
    fn has_more(&self, at: usize) -> bool {
        self.holds
            .get(at.saturating_add(1))
            .is_some_and(FinalHold::is_more)
    }

    /// The rows more behind the one at `at`, and where each lies.
    fn more_of(&self, at: usize) -> impl Iterator<Item = (usize, &FinalHold)> {
        self.holds
            .iter()
            .enumerate()
            .skip(at.saturating_add(1))
            .take_while(|(_, row)| row.is_more())
    }

    /// How the query `past` numbers after the own of the row at `at` ends, and which of the rows more
    /// behind it says so, `None` for the row itself.
    fn went_past(&self, at: usize, past: u32) -> Option<(Went, Option<usize>)> {
        let row = self.holds.get(at)?;
        if let Some(went) = row.went_at(past) {
            return Some((went, None));
        }
        let rid = row.query.rid.wrapping_add(past);
        self.more_of(at)
            .filter(|_| row.reaches(rid, 0))
            .find_map(|(more, row)| Some((row.number(rid)?, Some(more))))
    }

    /// Where the row more lies that says of `query`.
    fn more_with(&self, query: LinkQuery) -> Option<usize> {
        let mut heads = self
            .holds
            .iter()
            .enumerate()
            .filter(|(_, row)| row.owes() && row.query.generation == query.generation);
        heads.find_map(|(at, row)| {
            let past = query.rid.wrapping_sub(row.query.rid);
            self.went_past(at, past)?.1
        })
    }

    /// The queries of link `generation` that come by place `at` of the engine, as a dispatch that
    /// holds the table tells of their Finals ([`RequestFinals`]): what a dispatch whose queries
    /// all end in it is handed: each query it leaves owing ends there, its Final kept in its row
    /// until the dispatch's caller, its replies sent, takes it ([`Self::take_owed`]).
    pub fn of_link(&mut self, generation: u64, at: usize) -> LinkRows<'_, P> {
        LinkRows {
            rows: self,
            generation,
            at,
        }
    }

    /// How many Requests were refused as they arrived, for want of a row ([`Self::arrive`]).
    pub fn refused(&self) -> u32 {
        u32::from(self.refused)
    }

    /// A Request refused as it arrived arrives again, as its owned projection does: the refusal is
    /// counted by the arrival that ends it, if it is one.
    pub fn arrives_again(&mut self) {
        self.refused = self.refused.saturating_sub(1);
    }

    /// Where the row of `rid` on link `generation` lies, while its Final has not begun to leave.
    fn at(&self, generation: u64, rid: RequestId) -> Option<usize> {
        self.holds
            .iter()
            .position(|h| h.is_live() && h.query.is(&LinkQuery::of(generation, rid)))
    }

    /// The row of `rid` on link `generation`, while its Final has not begun to leave.
    fn row(&mut self, generation: u64, rid: RequestId) -> Option<&mut FinalHold> {
        self.holds
            .iter_mut()
            .find(|h| h.is_live() && h.query.is(&LinkQuery::of(generation, rid)))
    }

    /// The Request `rid` of link `generation` arrives at place `at` of its engine, before any
    /// queryable is asked: whether it holds its row, held by its dispatch, `false`, counted
    /// ([`Self::refused`]), when every row is taken. A Request that arrives again (its owned
    /// projection dispatched after its lent form was refused) holds the row it holds already, and
    /// nothing more.
    pub fn arrive(&mut self, generation: u64, rid: RequestId, at: usize) -> bool {
        self.arrive_answering(generation, rid, at, None, QosLevel::DEFAULT)
    }

    /// [`Self::arrive`] for a Request of `qos`, a query's with the replies its parameters accept
    /// (`accept`, none for a publication): what each reply to it is built from is written as its
    /// row is ([`Self::answering`]).
    pub fn arrive_answering(
        &mut self,
        generation: u64,
        rid: RequestId,
        at: usize,
        accept: Option<ReplyKeyExpr>,
        qos: QosLevel,
    ) -> bool {
        let any_key = matches!(accept, Some(ReplyKeyExpr::Any));
        if let Some(row) = self.row(generation, rid) {
            if accept.is_some() {
                row.qos = qos;
                row.marks.set(Marks::ANY_KEY, any_key);
            }
            return true;
        }
        let mut marks = Marks::default();
        marks.set(Marks::ANY_KEY, any_key);
        // Where the policy's tables hold no values (the region policy's, whose tables keep no
        // stage of a peer's) no row is taken, as where every row is.
        let taken = self.admits_query()
            && self.put(FinalHold {
                query: LinkQuery::of(generation, rid),
                at: u16::try_from(at).unwrap_or(u16::MAX),
                holds: 1,
                keeps: 0,
                qos,
                due: QosLevel::DEFAULT,
                marks,
            });
        if !taken {
            self.refused = self.refused.saturating_add(1);
        }
        taken
    }

    /// Put `row` in the table, where a row is free or the Finals owed leave one ([`Self::join_ends`]):
    /// whether it did.
    fn put(&mut self, row: FinalHold) -> bool {
        (self.has_room() || self.join_ends()) && self.push(row)
    }

    /// Put `row` last in the table: whether its storage took it.
    fn push(&mut self, row: FinalHold) -> bool {
        matches!(
            P::when_grows(Put {
                rows: &mut self.holds,
                row,
            }),
            Ok(true)
        )
    }

    /// Owe the Finals of queries numbered near one another by one row, where a row can say how each ends
    /// ([`FinalHold::joined`]): a peer that asks on and reads nothing is owed many, and each needs a row
    /// of its own only while its query is answered. Whether a row is free then.
    #[cold]
    #[inline(never)]
    fn join_ends(&mut self) -> bool {
        let mut at = 1usize;
        while let Some(row) = self.holds.get(at) {
            // The Finals of a link are looked at in the order its queries came, so the one before is
            // the one whose number a row's follows.
            let before = self
                .holds
                .iter()
                .take(at)
                .rposition(|before| before.owes_beside(row));
            let one = before
                .filter(|_| !self.has_more(at))
                .and_then(|to| Some((to, self.joins(to, row)?)));
            match one {
                Some((to, one)) => self.join(to, at, one),
                None => at = at.saturating_add(1),
            }
        }
        if !self.has_rooms(2) {
            at = 1;
            while at < self.holds.len() {
                at = self.fold(at).unwrap_or(at.saturating_add(1));
            }
        }
        self.has_room()
    }

    /// The row at `to` with the Finals `of` owes joined to it ([`FinalHold::joined`]): `None` too where
    /// it has rows more behind it, which are numbered from its own, and its own would be another.
    fn joins(&self, to: usize, of: &FinalHold) -> Option<FinalHold> {
        let row = self.holds.get(to)?;
        row.joined(of)
            .filter(|one| one.query.rid == row.query.rid || !self.has_more(to))
    }

    /// Say of the Finals the row at `at` owes in the rows more behind an earlier one of its link, a row
    /// for [`NUMBERS`] however each ends, the row at `at` going or being one of those from here: where the
    /// next row to look at lies, `None` with nothing done where no earlier row reaches them, and for the
    /// last row of the link, which those that end alike behind it still join, however many.
    fn fold(&mut self, at: usize) -> Option<usize> {
        let row = FinalHold {
            ..*self.holds.get(at)?
        };
        let after = at.saturating_add(1);
        let last = row.last();
        let folds = last < NUMBERS.wrapping_sub(u32::from(BEFORE))
            && row.went_at(0).and_then(Went::in_map).is_some()
            && !self.has_more(at)
            && self.holds.iter().skip(after).any(|r| r.owes_beside(&row));
        if !folds {
            return None;
        }
        let to = self
            .holds
            .iter()
            .take(at)
            .rposition(|to| to.may_join(&row) && to.reaches(row.query.rid, last))?;
        let from = self.say_in_more(to, &row);
        self.unsaid_joins(to, at);
        let _ = self.drop_row(at);
        if from > last {
            return Some(at);
        }
        let mut more = FinalHold::more(row.query.rid.wrapping_add(from));
        more.takes(&row, from);
        // Behind the row it is of, those after it moved to the place that came free.
        let behind = to.saturating_add(1);
        for row in self.holds.iter_mut().skip(behind) {
            core::mem::swap(row, &mut more);
        }
        let _ = self.push(more);
        self.refused_rows_move(behind, 1);
        Some(after)
    }

    /// Say in the rows more behind the one at `to` how the queries of `row` end, up to the first they do not
    /// reach: which of `row` that is ([`FinalHold::takes`]).
    fn say_in_more(&mut self, to: usize, row: &FinalHold) -> u32 {
        let behind = self.holds.iter_mut().skip(to.saturating_add(1));
        behind
            .take_while(|more| more.is_more())
            .fold(0, |from, more| more.takes(row, from))
    }

    /// The row at `to` stands for the Finals of the one at `at` too, as `one`, which goes: what of
    /// the replies refused of either is still to be counted lost is the first's to say.
    fn join(&mut self, to: usize, at: usize, one: FinalHold) {
        self.unsaid_joins(to, at);
        if let Some(row) = self.holds.get_mut(to) {
            *row = one;
        }
        let _ = self.drop_row(at);
    }

    /// Of the replies refused of the queries of the row at `at`, which goes, those still to be counted lost
    /// are the row's at `to` to say.
    fn unsaid_joins(&mut self, to: usize, at: usize) {
        #[cfg(not(feature = "link-loss-count"))]
        let _ = (to, at);
        #[cfg(feature = "link-loss-count")]
        {
            let unsaid = self.unsaid_of(to).saturating_add(self.unsaid_of(at));
            if unsaid > 0 {
                let of = self.refused_of(to).or_else(|| self.refused_of(at));
                let (kept, row) = (
                    self.refused_rows_mut().and_then(|rows| rows.get_mut(of?)),
                    u16::try_from(to),
                );
                if let (Some(refused), Ok(row)) = (kept, row) {
                    refused.row = row;
                    // As many as the count holds, past which it says too few.
                    let unsaid = u16::try_from(unsaid).unwrap_or(u16::MAX);
                    refused.unsaid = unsaid.min(!COUNTED) | COUNTED;
                }
            }
        }
    }

    /// Owe the Final `of`, of a query no row holds, as the Final a row keeps is
    /// ([`Self::row_final_at`]): whether there is a place for it, in a row of its own or in one of a
    /// Final near it in number.
    pub fn keep_end(&mut self, of: &UnsentFinal) -> bool {
        let mut marks = Marks::default();
        marks.set(Marks::OWES, true);
        marks.set_went(match of.behind {
            // The Final alone is owed.
            ErrFirst::Nothing => Went::Told,
            ErrFirst::Refusal => Went::Unasked,
            ErrFirst::Cut => Went::Cut,
        });
        let end = FinalHold {
            query: of.query,
            at: of.at,
            holds: 0,
            keeps: 0,
            qos: QosLevel { raw: 0 },
            due: of.qos,
            marks,
        };
        let joins = (0..self.holds.len()).find_map(|at| Some((at, self.joins(at, &end)?)));
        if let Some((at, one)) = joins {
            if let Some(row) = self.holds.get_mut(at) {
                *row = one;
            }
            return true;
        }
        let last = FinalHold { ..end };
        self.put(end) || self.keep_in_more(&last)
    }

    /// Owe the Final `end` owes in a row more of its link's: whether one has a place for it.
    #[cold]
    #[inline(never)]
    fn keep_in_more(&mut self, end: &FinalHold) -> bool {
        (0..self.holds.len()).any(|at| {
            let reached = |row: &FinalHold| row.may_join(end) && row.reaches(end.query.rid, 0);
            self.holds.get(at).is_some_and(reached) && self.say_in_more(at, end) > 0
        })
    }

    /// The place of the engine the query of `rid` on link `generation` came by, which its replies
    /// and its Final go to while that place holds the session of `generation`: `None` for a query
    /// that holds no row.
    pub fn place_of(&self, generation: u64, rid: RequestId) -> Option<usize> {
        let at = self.at(generation, rid)?;
        self.holds.get(at).map(|row| usize::from(row.at))
    }

    /// The query of `rid` on link `generation` is about to be asked of its queryables: what each
    /// reply to it is built from, the replies its parameters accept (`accept`) and its QoS, is
    /// kept in its row for every thread that answers it ([`Self::answer_of`]). The place it came
    /// by, as [`Self::place_of`] reads it: `None` for a query that holds no row.
    pub fn answering(
        &mut self,
        generation: u64,
        rid: RequestId,
        accept: ReplyKeyExpr,
        qos: QosLevel,
    ) -> Option<usize> {
        let row = self.row(generation, rid)?;
        row.qos = qos;
        row.marks
            .set(Marks::ANY_KEY, matches!(accept, ReplyKeyExpr::Any));
        Some(usize::from(row.at))
    }

    /// What a reply to the query of `rid` on link `generation` is built from, as its row keeps it
    /// ([`Self::answering`]), and the turn the reply joins: read the same by every thread, as
    /// zenoh's query and zenoh-pico's answer from wherever they are held. A row is held while
    /// anything holds its query (its dispatch, a call, a keep), so `None`, for a query that holds
    /// no row, names one whose Final began to leave, or a link generation or request id the session
    /// never answered: a row left from an earlier session of the link, or made up.
    pub fn answer_of(&self, generation: u64, rid: RequestId) -> Option<RowAnswer> {
        let at = self.at(generation, rid)?;
        let row = self.holds.get(at)?;
        Some(RowAnswer {
            accept: if row.marks.has(Marks::ANY_KEY) {
                ReplyKeyExpr::Any
            } else {
                ReplyKeyExpr::MatchingQuery
            },
            qos: row.qos,
            at: usize::from(row.at),
            in_call: self.in_call(at),
            raised: row.marks.has(Marks::RAISED),
            short: row.marks.went() >= Went::Short,
            refused: row.marks.went() == Went::Refused || self.unsaid_of(at) != 0,
        })
    }
}

/// What an engine says of the replies it refused: of a table that keeps them alone
/// ([`Storage::RefusedReplies`]), so an engine over another policy that says so is a type error.
impl<P: Storage<RefusedReplies = Present>> FinalHolds<P> {
    /// Take the prints of replies under `key`, the session's own, drawn at its open.
    pub fn print_under(&mut self, key: ReplyKey) {
        self.reply_key = key;
    }

    /// The key a reply's print is taken under for [`Self::refuse_reply`], [`Self::say_refused`] and
    /// [`Self::reply_went`].
    pub const fn reply_key(&self) -> ReplyKey {
        self.reply_key
    }

    /// A reply to the query of `rid` on link `generation` was refused to its maker: with its print
    /// (`print`, [`crate::reply_stage::ReplyParts::print`]) where its link had no room for it, and
    /// with none where no room lets it go. The query's Final leaves behind an Err, though it takes
    /// others, unless each reply refused goes as it is made again ([`Self::reply_went`]): refused
    /// again meanwhile, it is one still. One the row has no place for leaves the query short for good. A
    /// query that holds no row is left as it is.
    pub fn refuse_reply(&mut self, generation: u64, rid: RequestId, print: Option<ReplyPrint>) {
        let Some(at) = self.at(generation, rid) else {
            return;
        };
        let Some(before) = self.holds.get(at).map(|row| row.marks.went()) else {
            return;
        };
        let print = print.filter(|_| before <= Went::Refused);
        let kept = print.is_some_and(|print| self.keep_print(at, &print).is_some());
        let went = if kept { Went::Refused } else { Went::Cut };
        if let Some(row) = self.holds.get_mut(at) {
            row.marks.set_went(before.max(went));
        }
    }

    /// Keep `print` of a reply refused of the query of the row at `at`, once: what it is kept in and
    /// its place there. `None` where the query has as many already, or the table has no room for its
    /// first.
    fn keep_print(
        &mut self,
        at: usize,
        print: &ReplyPrint,
    ) -> Option<(&mut RefusedReplies, usize)> {
        let of = match self.refused_of(at) {
            Some(of) => of,
            None => {
                let put = P::when_grows(Put {
                    rows: &mut self.refused_replies,
                    row: RefusedReplies {
                        prints: [ReplyPrint::NONE; REFUSED_KEPT],
                        row: u16::try_from(at).ok()?,
                        #[cfg(feature = "link-loss-count")]
                        unsaid: 0,
                    },
                });
                if !matches!(put, Ok(true)) {
                    return None;
                }
                self.refused_replies.len().checked_sub(1)?
            }
        };
        let refused = self.refused_replies.get_mut(of)?;
        let place = refused
            .place_of(print)
            .or_else(|| refused.place_of(&ReplyPrint::NONE))?;
        *refused.prints.get_mut(place)? = *print;
        Some((refused, place))
    }

    /// Of the reply of print `print` its maker is refused for want of room, asked before the row says
    /// so ([`Self::refuse_reply`]), whether its link counts it lost nowhere (`unsaid`). It is lost
    /// only where its maker does not make it again ([`Self::reply_went`]), which the query's Final
    /// says for each the row keeps ([`RowFinal::unsaid`]). What is answered is whether it is to be
    /// counted now: one the row has no place for, or whose query's Final reads none.
    #[cfg(feature = "link-loss-count")]
    pub fn say_refused(
        &mut self,
        generation: u64,
        rid: RequestId,
        print: ReplyPrint,
        unsaid: bool,
    ) -> bool {
        let at = self
            .at(generation, rid)
            .filter(|_| cfg!(feature = "query-reply-err"));
        let Some(at) = at else {
            return unsaid;
        };
        let of = self.refused_of(at);
        if let Some(refused) = of.and_then(|of| self.refused_replies.get_mut(of)) {
            if let Some(place) = refused.place_of(&print) {
                // Counted by its link now or before, it is counted once.
                if !unsaid {
                    refused.settle(place);
                }
                return false;
            }
        }
        if !unsaid {
            return false;
        }
        match self.keep_print(at, &print) {
            Some((refused, place)) => {
                refused.unsaid |= refused_bit(place);
                false
            }
            None => true,
        }
    }

    /// The replies refused of the query `of` names were counted lost ([`RowFinal::unsaid`]).
    #[cfg(feature = "link-loss-count")]
    pub fn refused_said(&mut self, of: &UnsentFinal) {
        let of = self
            .holds
            .iter()
            .position(|row| row.answers(of))
            .and_then(|at| self.refused_of(at));
        if let Some(refused) = of.and_then(|of| self.refused_replies.get_mut(of)) {
            refused.unsaid = 0;
        }
    }

    /// Of the replies refused of the queries of link `generation`, which ended, those no link counted
    /// lost: none can be made again, whether its query's Final left or its program keeps it still, so
    /// each is said here, once ([`Self::refused_said`]).
    #[cfg(feature = "link-loss-count")]
    pub fn refused_lost_with(&mut self, generation: u64) -> u32 {
        let mut lost = 0u32;
        for refused in self.refused_replies.iter_mut() {
            let row = self.holds.get(usize::from(refused.row));
            if row.is_some_and(|row| row.query.generation == generation_key(generation)) {
                lost = lost.saturating_add(refused.unsaid());
                refused.unsaid = 0;
            }
        }
        lost
    }

    /// A reply to the query of `rid` on link `generation`, of print `print`, went: where it is one
    /// refused before ([`Self::refuse_reply`]), it is missing no more, and the query is whole again
    /// once none is. Another leaves the query as it is, each refused one still to be made.
    pub fn reply_went(&mut self, generation: u64, rid: RequestId, print: ReplyPrint) {
        let Some(at) = self.at(generation, rid) else {
            return;
        };
        if let Some(of) = self.refused_of(at) {
            let Some(refused) = self.refused_replies.get_mut(of) else {
                return;
            };
            if let Some(place) = refused.place_of(&print) {
                if let Some(kept) = refused.prints.get_mut(place) {
                    *kept = ReplyPrint::NONE;
                }
                refused.settle(place);
            }
            if refused.prints != [ReplyPrint::NONE; REFUSED_KEPT] {
                return;
            }
            let _ = self.refused_replies.take(of);
        }
        if let Some(row) = self.holds.get_mut(at) {
            if row.marks.went() == Went::Refused {
                row.marks.set_went(Went::Whole);
            }
        }
    }
}

impl<P: Storage> FinalHolds<P> {
    /// The replies refused of the queries, where the table keeps them.
    #[inline(always)]
    fn refused_rows(&self) -> Option<&RefusedRows<P>> {
        <P::RefusedReplies as Presence>::get::<RefusedRows<P>>(&self.refused_replies)
    }

    /// [`Self::refused_rows`], to write.
    #[inline(always)]
    fn refused_rows_mut(&mut self) -> Option<&mut RefusedRows<P>> {
        <P::RefusedReplies as Presence>::get_mut::<RefusedRows<P>>(&mut self.refused_replies)
    }

    /// Where the replies refused of the query of the row at `at` lie, `None` with none refused.
    fn refused_of(&self, at: usize) -> Option<usize> {
        self.refused_rows()?
            .iter()
            .position(|refused| usize::from(refused.row) == at)
    }

    /// How many of the replies refused of the query of the row at `at` and not made again are counted
    /// lost nowhere: none, read of no row, while no query was refused one.
    #[cfg(feature = "link-loss-count")]
    fn unsaid_of(&self, at: usize) -> u32 {
        let Some(rows) = self.refused_rows().filter(|rows| !rows.is_empty()) else {
            return 0;
        };
        self.refused_of(at)
            .and_then(|of| rows.get(of))
            .map_or(0, RefusedReplies::unsaid)
    }

    /// No link of the build counts a lost reply.
    #[cfg(not(feature = "link-loss-count"))]
    const fn unsaid_of(&self, _at: usize) -> u32 {
        0
    }

    /// Let go of the row at `at`, the replies refused of its query with it: whether there was one.
    fn drop_row(&mut self, at: usize) -> bool {
        if self.refused_rows().is_some_and(|rows| !rows.is_empty()) {
            self.row_goes(at);
        }
        self.holds.take(at).is_some()
    }

    /// The row at `at` goes and those after it move down, where some query was refused a reply.
    #[cold]
    #[inline(never)]
    fn row_goes(&mut self, at: usize) {
        if let Some(rows) = self.refused_rows_mut() {
            rows.retain(|refused| usize::from(refused.row) != at);
        }
        self.refused_rows_move(at, -1);
    }

    /// The rows from the one at `from` on moved `by`, the replies refused of their queries with them.
    fn refused_rows_move(&mut self, from: usize, by: i16) {
        let rows = self.refused_rows_mut().into_iter();
        for refused in rows.flat_map(|rows| rows.iter_mut()) {
            if usize::from(refused.row) >= from {
                refused.row = refused.row.wrapping_add_signed(by);
            }
        }
    }

    /// A reply of the query `of` names, told as sent, was lost: the query takes no other reply and its
    /// Final leaves behind an Err ([`Self::is_short`]), its row kept or let go of as before. Those owed
    /// by one row with it end as they did, but where they are more than a map holds and no rows are free
    /// to part them: they leave behind an Err too, which says too much of them and loses nothing.
    // Out of line: inlined, its walk of the rows would stand under every answer its caller sends.
    #[cold]
    #[inline(never)]
    pub fn fall_short(&mut self, of: &UnsentFinal) {
        let Some(at) = self.holds.iter().position(|row| row.answers(of)) else {
            let more = self.more_with(of.query);
            if let Some(row) = more.and_then(|more| self.holds.get_mut(more)) {
                row.cut_number(of.query.rid);
            }
            return;
        };
        let parts = self.has_rooms(2);
        let Some(row) = self.holds.get_mut(at) else {
            return;
        };
        let past = of.query.rid.wrapping_sub(row.query.rid);
        let own = row.marks.went();
        if row.past() > 0 && (row.has_map() || own == Went::Whole) {
            if let Some(map) = row.mapped() {
                *row = map;
                if past > 0 {
                    row.cut_number(of.query.rid);
                    return;
                }
            } else if parts {
                let run = |rid: RequestId, past: u32| {
                    let past = u16::try_from(past.checked_sub(1)?).ok()?;
                    let mut run = FinalHold {
                        query: LinkQuery { rid, ..row.query },
                        ..*row
                    };
                    run.set_past(past, false);
                    Some(run)
                };
                let left = u32::from(row.past()).saturating_sub(past);
                let runs = [
                    run(row.query.rid, past),
                    run(of.query.rid.wrapping_add(1), left),
                ];
                row.query.rid = of.query.rid;
                row.set_past(0, false);
                row.marks.set_went(Went::Short);
                for run in runs.into_iter().flatten() {
                    let _ = self.put(run);
                }
                return;
            }
        }
        row.marks.set_went(own.max(Went::Short));
    }

    /// The program gave up the answer to the query of `rid` on link `generation` before its end: as
    /// after a reply lost (`Self::fall_short`), the query takes no other reply and its Final leaves
    /// behind an Err. A query that holds no row is left as it is.
    #[cfg(feature = "replay-cache")]
    pub fn give_up(&mut self, generation: u64, rid: RequestId) {
        if let Some(row) = self.row(generation, rid) {
            row.marks.set_went(Went::Short);
        }
    }

    /// The Err of the query `of` names, short of a reply, left ([`RowFinal::untold`]): its Final alone
    /// is owed.
    pub fn cut_told(&mut self, of: &UnsentFinal) {
        let mut owed = self.holds.iter_mut().filter(|row| row.owes());
        if let Some(row) = owed.find(|row| row.answers(of)) {
            if row.past() > 0 && !row.has_map() {
                row.marks.set(Marks::FIRST_TOLD, true);
            } else {
                row.marks.set_went(Went::Told);
            }
        }
    }

    /// Whether the query `of` names lost a reply its program was told went (`Self::fall_short`).
    pub fn is_short(&self, of: &UnsentFinal) -> bool {
        self.holds.iter().any(|row| {
            let past = of.query.rid.wrapping_sub(row.query.rid);
            row.answers(of) && row.went_at(past).is_some_and(|went| went >= Went::Short)
        })
    }

    /// Whether a reply of the query of `rid` on link `generation` did not go, refused or lost, so its
    /// Final leaves behind an Err: what an engine that takes the Final out of its row reads before it
    /// does ([`UnsentFinal::cut`]).
    pub fn is_cut(&self, generation: u64, rid: RequestId) -> bool {
        self.at(generation, rid)
            .and_then(|at| self.holds.get(at))
            .is_some_and(|row| row.marks.went() != Went::Whole)
    }

    /// A reply to the query of `rid` on link `generation`, told as sent, joined the frame its link's
    /// replies are held in (`SessionLinkActions::hold_replies`).
    #[cfg(feature = "query-replies-with-final")]
    pub fn joined_held(&mut self, generation: u64, rid: RequestId) {
        if let Some(row) = self.row(generation, rid) {
            row.marks.set(Marks::HELD, true);
        }
    }

    /// Whether a reply of the query of `rid` on link `generation` waits in a held frame
    /// ([`Self::joined_held`]).
    #[cfg(feature = "query-replies-with-final")]
    pub fn has_held(&self, generation: u64, rid: RequestId) -> bool {
        self.at(generation, rid)
            .and_then(|at| self.holds.get(at))
            .is_some_and(|row| row.marks.has(Marks::HELD))
    }

    /// The hold of the replies of link `generation` ended, `lost` where the link let go of a frame of
    /// it: each query with a reply in the hold is then short of one told as sent, so it takes no
    /// other ([`RowAnswer::short`]) and its Final leaves behind an Err.
    #[cfg(feature = "query-replies-with-final")]
    pub fn end_held(&mut self, generation: u64, lost: bool) {
        for row in self
            .holds
            .iter_mut()
            .filter(|row| row.query.generation == generation_key(generation))
        {
            if lost && row.marks.has(Marks::HELD) {
                row.marks.set_went(row.marks.went().max(Went::Short));
            }
            row.marks.set(Marks::HELD, false);
        }
    }

    /// Whether the query of the row at `at` is held by more than the keeps of programs: by the
    /// dispatch it arrived by, which holds it through the calls of a link's query, or by a call,
    /// which holds the session's own get's. Its callbacks may run while it is.
    fn in_call(&self, at: usize) -> bool {
        self.holds
            .get(at)
            .is_some_and(|row| row.holds > u16::from(row.keeps))
    }

    /// A call of a queryable begins on the query of `rid` on link `generation`, which its
    /// dispatch holds: a reply made until the call ends joins it ([`Self::raise`]).
    pub fn calling(&mut self, generation: u64, rid: RequestId) {
        if let Some(row) = self.row(generation, rid) {
            row.marks.set(Marks::CALLING, true);
        }
    }

    /// A reply to the query of `rid` on link `generation` raised the hold on its link's replies:
    /// `true` when a call of the query runs ([`Self::calling`]), whose end lets the hold go
    /// ([`Self::take_raised`]), so the call's replies and its Final leave in one send. `false`,
    /// marking nothing, when none runs, as after the call whose row the reply was made by returned
    /// or past the last call: no end is left to let the hold go, so its reply lets go of it. Read
    /// and marked under one lock, so a call that ends between the reply's read of its row and its
    /// raise leaves no mark behind it.
    pub fn raise(&mut self, generation: u64, rid: RequestId) -> bool {
        self.row(generation, rid).is_some_and(|row| {
            let calling = row.marks.has(Marks::CALLING);
            row.marks.set(Marks::RAISED, calling);
            calling
        })
    }

    /// The call of a queryable on the query of `rid` on link `generation` ends
    /// ([`Self::calling`]): whether a reply made while it ran raised the hold on the replies of
    /// the query's link ([`Self::raise`]), which its caller lets go of. Read and cleared with the
    /// call's mark, so the hold is let go of once and a reply made after the end marks nothing.
    pub fn take_raised(&mut self, generation: u64, rid: RequestId) -> bool {
        self.row(generation, rid).is_some_and(|row| {
            let raised = row.marks.has(Marks::RAISED);
            row.marks.set(Marks::RAISED, false);
            row.marks.set(Marks::CALLING, false);
            raised
        })
    }

    /// Whether the query of `rid` on link `generation` still holds a row, a Final owed in it and
    /// not yet taken by its link among them ([`Self::final_left`]): its answer is over once it
    /// holds none.
    pub fn has_row(&self, generation: u64, rid: RequestId) -> bool {
        let query = LinkQuery::of(generation, rid);
        self.holds.iter().any(|h| h.stands_for(query)) || self.more_with(query).is_some()
    }

    /// The query of `rid` on link `generation` owes its Final, of `qos`: it leaves when the last
    /// hold lets go. A query that holds no row owes nothing here.
    pub fn owe(&mut self, generation: u64, rid: RequestId, qos: QosLevel) {
        let qos = self.dialect.final_qos(qos);
        if let Some(row) = self.row(generation, rid) {
            row.owe(Some(qos));
        }
    }

    /// The query of `rid` on link `generation` owes no Final after all: its dispatch lets go of it,
    /// and its row with it when nothing else holds it.
    pub fn close(&mut self, generation: u64, rid: RequestId) {
        let Some(at) = self.at(generation, rid) else {
            return;
        };
        if let Some(row) = self.holds.get_mut(at) {
            row.owe(None);
        }
        let _ = self.release_at(at);
    }

    /// One hold more on the query of `rid` on link `generation`, which a queryable's call or a
    /// program's keep takes:
    /// `false`, holding nothing, when no row holds the query or its holds are as many as a count
    /// holds.
    pub fn admit(&mut self, generation: u64, rid: RequestId) -> bool {
        let Some(row) = self.row(generation, rid) else {
            return false;
        };
        let Some(holds) = row.holds.checked_add(1) else {
            return false;
        };
        row.holds = holds;
        true
    }

    /// A program keeps the query of `rid` on link `generation` while its callbacks may run
    /// ([`RowAnswer::in_call`]), from whichever thread, so the keep is taken before the Final can
    /// leave: one hold more of the row, `Some(true)`. `Some(false)`, keeping nothing, for a query
    /// that holds no row or that only keeps hold, whose callbacks all returned, as a keep taken
    /// then could come after the Final it was meant to hold; `None`, the row unchanged, when its
    /// holds are as many as a count holds or its keeps as many as its row counts.
    pub fn keep(&mut self, generation: u64, rid: RequestId) -> Option<bool> {
        let Some(at) = self.at(generation, rid) else {
            return Some(false);
        };
        if !self.in_call(at) {
            return Some(false);
        }
        let row = self.holds.get_mut(at)?;
        let (Some(holds), Some(keeps)) = (row.holds.checked_add(1), row.keeps.checked_add(1))
        else {
            return None;
        };
        row.holds = holds;
        row.keeps = keeps;
        Some(true)
    }

    /// Whether a program keeps the query of `rid` on link `generation`.
    pub fn is_kept(&self, generation: u64, rid: RequestId) -> bool {
        self.at(generation, rid)
            .and_then(|at| self.holds.get(at))
            .is_some_and(|row| row.keeps > 0)
    }

    /// Whether a program keeps one of the queries past its callback.
    pub fn keeps_a_query(&self) -> bool {
        self.holds.iter().any(|row| row.is_live() && row.keeps > 0)
    }

    /// Let go of one keep of the query of `rid` on link `generation`, which a program keeps: as
    /// [`Self::release`]. A query not kept lets go of nothing, so a keep given back twice takes no
    /// hold of its callback's.
    pub fn release_kept(&mut self, generation: u64, rid: RequestId) -> Option<QosLevel> {
        let at = self.at(generation, rid)?;
        self.let_go(at, true, false)
    }

    /// The end of a turn of an answer to the query of `rid` on link `generation`, the one body an
    /// engine ends one by whichever it lets go of: with `kept`, one hold of the query, and one keep
    /// of it where that is set ([`Self::release_kept`], else as [`Self::release`]), and nothing
    /// without it. The place the query came by ([`Self::place_of`]) and whether it fell short, read
    /// before the row may go, and the Final that leaves, kept in its row, owed, where `keep_finals`
    /// ([`Self::keeping_finals`]).
    pub fn end_turn(
        &mut self,
        generation: u64,
        rid: RequestId,
        kept: Option<bool>,
        keep_finals: bool,
    ) -> FinalTurn {
        let found = self.at(generation, rid);
        let Some((at, row)) = found.and_then(|at| Some((at, self.holds.get(at)?))) else {
            return FinalTurn::default();
        };
        FinalTurn {
            at: Some(usize::from(row.at)),
            short: row.marks.went() != Went::Whole,
            due: kept.and_then(|kept| self.let_go(at, kept, keep_finals)),
        }
    }

    /// Let go of one hold of the query of the row at `at`, and of one keep of it where `kept`.
    fn let_go(&mut self, at: usize, kept: bool, keep_finals: bool) -> Option<QosLevel> {
        if kept {
            let row = self.holds.get_mut(at).filter(|row| row.keeps > 0)?;
            row.keeps = row.keeps.saturating_sub(1);
        }
        let keeps = self.keeps;
        self.keeps = keeps || keep_finals;
        let due = self.release_at(at);
        self.keeps = keeps;
        due
    }

    /// Let go of one hold of a queryable's call or a program's keep: the Final the query owes when
    /// this was the last of what holds it.
    pub fn release(&mut self, generation: u64, rid: RequestId) -> Option<QosLevel> {
        let at = self.at(generation, rid)?;
        self.release_at(at)
    }

    /// [`Self::release`] of the row at `at`.
    fn release_at(&mut self, at: usize) -> Option<QosLevel> {
        let hold = self.holds.get_mut(at)?;
        hold.holds = hold.holds.saturating_sub(1);
        self.settle(at)
    }

    /// The dispatch that walked the query of `rid` on link `generation` to its queryables owes its
    /// Final, of `qos`, and lets go of it: the Final when nothing else holds it, at once for a
    /// query that holds no row.
    pub fn end_owing(
        &mut self,
        generation: u64,
        rid: RequestId,
        qos: QosLevel,
    ) -> Option<QosLevel> {
        let qos = self.dialect.final_qos(qos);
        let Some(at) = self.at(generation, rid) else {
            return Some(qos);
        };
        self.holds.get_mut(at)?.owe(Some(qos));
        self.release_at(at)
    }

    /// Hand each Final owed to link `generation` and kept in its row ([`Self::keeping_finals`]) to
    /// `send`, in the order the rows lie, each row let go of: what a dispatch whose queries all end
    /// in it does once the replies it staged are sent, so a Final never leaves ahead of them.
    pub fn take_owed(&mut self, generation: u64, mut send: impl FnMut(RequestId, QosLevel)) {
        while let Some(at) = self
            .holds
            .iter()
            .position(|h| h.owes() && h.query.generation == generation_key(generation))
        {
            if let Some(row) = self.holds.get(at) {
                send(row.query.rid, row.owed().unwrap_or(QosLevel::DEFAULT));
            }
            if !self.end_goes(at) {
                break;
            }
        }
    }

    /// The query of `rid` on link `generation` left its dispatch neither owed its Final nor
    /// closed, the dispatch's defect: counted ([`Self::forgotten`]) and owed a Final of the default
    /// QoS, so its requester is answered rather than left to time out. A query that holds no row
    /// is counted alone.
    pub fn forget(&mut self, generation: u64, rid: RequestId) {
        self.forgotten = self.forgotten.saturating_add(1);
        self.owe(generation, rid, QosLevel::DEFAULT);
    }

    /// How many Requests a dispatch left neither owed nor closed ([`Self::forget`]).
    pub fn forgotten(&self) -> u32 {
        u32::from(self.forgotten)
    }

    /// The row at `at` goes when nothing holds it: the Final it owes. Within
    /// [`Self::keeping_finals`] a row that owes a Final stays, owed, until its link took it
    /// ([`Self::final_left`]).
    fn settle(&mut self, at: usize) -> Option<QosLevel> {
        let keeps = self.keeps;
        let hold = self.holds.get_mut(at)?;
        if hold.is_live() {
            return None;
        }
        // A row nothing holds says of the queries past its own where it kept its keeps and its QoS.
        hold.set_past(0, false);
        hold.marks.set(Marks::MORE, false);
        let due = hold.owed();
        // No Err says that an answer was cut in a build that writes none.
        #[cfg(not(feature = "query-reply-err"))]
        let due = due.filter(|_| hold.marks.went() == Went::Whole);
        if keeps && due.is_some() {
            return due;
        }
        let _ = self.drop_row(at);
        due
    }

    /// `f` on the table, each Final that leaves meanwhile kept in its row, owed, until its link took
    /// it ([`Self::final_left`]): what an engine whose link may have no room for a Final does, so
    /// the Final is sent again rather than lost and the row stays the query's one reservation until
    /// it leaves. A row so kept counts against the table's quota as a held one does, which is what
    /// bounds the Finals owed: those numbered near one another share a row once few are free
    /// (`Self::join_ends`).
    pub fn keeping_finals<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = core::mem::replace(&mut self.keeps, true);
        let answer = f(self);
        self.keeps = before;
        answer
    }

    /// The first Final owed to place `at` ([`Self::keeping_finals`]), whichever link of it the query
    /// came on: what the engine sends there before it reads another record of the place.
    pub fn owed_at(&self, at: usize) -> Option<UnsentFinal> {
        let row = self.holds.get(self.owed_row_at(at)?)?;
        Some(row.unsent())
    }

    /// The row of the first Final owed to place `at`.
    fn owed_row_at(&self, at: usize) -> Option<usize> {
        self.holds
            .iter()
            .position(|row| row.owes() && usize::from(row.at) == at)
    }

    /// The Final owed to place `at` ([`Self::owed_at`]) and whether its query fell short of a reply,
    /// read in one hold: what the writer of a place's owed answers reads before it sends a Final.
    pub fn row_final_at(&self, at: usize) -> Option<RowFinal> {
        let row = self.owed_row_at(at)?;
        let first = self.holds.get(row)?;
        let went = first.marks.went();
        Some(RowFinal {
            of: first.unsent(),
            short: went != Went::Whole,
            untold: went.ends_as() == Went::Cut && !first.first_told(),
            #[cfg(feature = "link-loss-count")]
            unsaid: self.unsaid_of(row),
        })
    }

    /// The Final `unsent` ([`Self::owed_at`]) left its row: its link took it, or its place holds
    /// another session since, which never asked it. Whether a row owed it.
    pub fn final_left(&mut self, unsent: &UnsentFinal) -> bool {
        let row = self
            .holds
            .iter()
            .position(|h| h.owes() && h.query.is(&unsent.query));
        row.is_some_and(|row| self.end_goes(row))
    }

    /// The first Final the row at `at` owes left, and the row with it where it owes no other: whether
    /// there was one.
    fn end_goes(&mut self, at: usize) -> bool {
        let alone = |row: &FinalHold| row.past() == 0 && !self.has_more(at);
        if self.holds.get(at).is_none_or(alone) {
            return self.drop_row(at);
        }
        self.first_goes(at)
    }

    /// [`Self::end_goes`] of a row that stands for more queries than its own.
    // Out of line: a row stands for one query but where the table ran out of rows.
    #[cold]
    #[inline(never)]
    fn first_goes(&mut self, at: usize) -> bool {
        let next = (1..=REACH).find_map(|by| Some((by, self.went_past(at, by)?)));
        let (Some((by, (went, more))), Some(row)) = (next, self.holds.get_mut(at)) else {
            return self.drop_row(at);
        };
        row.goes_on(by, went);
        let rid = row.query.rid;
        if let Some((at, row)) = more.and_then(|at| Some((at, self.holds.get_mut(at)?))) {
            row.set_number(rid, 0);
            if row.numbers() == [0; 3] {
                let _ = self.drop_row(at);
            }
        }
        true
    }

    /// The rows whose Final is owed.
    fn owed(&self) -> impl Iterator<Item = &FinalHold> {
        self.holds.iter().filter(|h| h.owes())
    }

    /// Whether a Final is owed to any place ([`Self::owed_at`]).
    pub fn has_unsent(&self) -> bool {
        self.owed().next().is_some()
    }

    /// How many queries hold a row.
    pub fn len(&self) -> usize {
        self.holds.len()
    }

    /// Whether no query holds a row.
    pub fn is_empty(&self) -> bool {
        self.holds.is_empty()
    }
}

/// A row put in its table, a Request's ([`FinalHolds::arrive`]) or the replies' refused of a query, run
/// where the table's policy's tables hold values ([`Storage::when_grows`]): whether the table took it.
struct Put<'a, T, P: Storage> {
    rows: &'a mut BoundedVec<T, { caps::MAX_PENDING_FINALS }, P>,
    row: T,
}

impl<T, P: Storage> crate::bounded::GrowsWith<P> for Put<'_, T, P> {
    type Out = bool;

    fn run(self) -> bool
    where
        P: SeqsGrow,
    {
        self.rows.push(self.row).is_ok()
    }
}

/// The queries of one link that come by one place, as a dispatch that holds their table tells of
/// their Finals ([`FinalHolds::of_link`]).
pub struct LinkRows<'a, P: Storage> {
    rows: &'a mut FinalHolds<P>,
    generation: u64,
    at: usize,
}

impl<P: Storage> RequestFinals for LinkRows<'_, P> {
    fn arrive(&mut self, rid: RequestId) -> bool {
        self.rows.arrive(self.generation, rid, self.at)
    }

    fn owe_final(&mut self, rid: RequestId, qos: QosLevel) {
        let generation = self.generation;
        let _ = self
            .rows
            .keeping_finals(|rows| rows.end_owing(generation, rid, qos));
    }

    fn close(&mut self, rid: RequestId) {
        self.rows.close(self.generation, rid);
    }

    fn forget(&mut self, rid: RequestId) {
        let generation = self.generation;
        self.rows.forget(generation, rid);
        let _ = self
            .rows
            .keeping_finals(|rows| rows.release(generation, rid));
    }
}

/// The place the session's own get's queries come by: no face's or group's, as its answer goes to
/// the get's pending entry.
pub const OWN_PLACE: usize = u16::MAX as usize;

// The tests lend their rows from an arena over memory the test leaks, which needs the allocator.
#[cfg(all(test, feature = "alloc"))]
pub(crate) mod tests;
