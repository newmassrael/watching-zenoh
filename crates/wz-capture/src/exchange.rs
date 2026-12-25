// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y615 (§1.1f) — the second AGGREGATION plane: Query/Reply EXCHANGES, and
//! the latency of each.
//!
//! [`crate::agg`] answers "what is this capture carrying". This one answers
//! "how long did the other side take", which is the question a passive reader
//! opens a capture to ask when something is slow, and the crate could not
//! answer it at all: a decoded frame carried no time, so no two frames could be
//! subtracted. R311y615 put the capture clock on
//! [`PassiveFrame::observed_at_ms`] first; this module is its first consumer.
//!
//! ## What a `rid` correlates, and in whose space
//!
//! A `Request` carries a `rid` minted by the SENDER, and every `Response` and
//! the closing `ResponseFinal` echo it back in `request_id`. So the key is not
//! the id alone — it is the id PLUS the direction that minted it, exactly as
//! [`crate::agg::KeyexprSpaces`] treats a keyexpr id. Two directions may both
//! be querying, both from 1, and a table keyed on the bare id would merge a
//! request with someone else's reply and produce a latency out of two unrelated
//! events.
//!
//! ```text
//!   A ──Request{rid=7, keyexpr=demo/**}──▶ B     opens (A,7)
//!   A ◀─Response{request_id=7, Reply}──── B      first-reply latency
//!   A ◀─Response{request_id=7, Reply}──── B
//!   A ◀─ResponseFinal{request_id=7}────── B      completion latency, closes it
//! ```
//!
//! ## What the latency IS
//!
//! The interval between two instants AT THE TAP. A tap beside the querier
//! measures that querier's round trip to within its own delay; a tap beside the
//! responder measures almost none of it. Nothing in a capture says which
//! position the tap held, so this plane reports the interval it can defend and
//! names it for the vantage point rather than calling it "the" RTT.
//!
//! ## What is never invented
//!
//! - A frame with no clock ([`PassiveFrame::observed_at_ms`] `None`) yields NO
//!   sample. It is counted in [`crate::exchange::ExchangeGaps::unstamped`], because a capture
//!   format that carries no timestamps must not read as a capture whose every
//!   exchange took zero milliseconds.
//! - A completion that precedes its request — an out-of-order capture, a clock
//!   stepped backwards — yields no sample either
//!   ([`crate::exchange::ExchangeGaps::non_monotonic`]). A `saturating_sub` would have turned
//!   both into a confident `0`.
//! - A `Response` whose `Request` was never seen is an ORPHAN
//!   ([`crate::exchange::ExchangeGaps::orphan_responses`]), the ordinary signature of a capture
//!   started mid-query, and it is reported rather than dropped.
//! - An exchange still open when the flow's frames run out is UNCLOSED
//!   ([`crate::exchange::ExchangeTable::unclosed`]), not a completion with a missing half.
//!
//! ## Memory, without a new constant
//!
//! Open exchanges live only for the duration of one
//! [`crate::exchange::ExchangeTable::observe_flow_where`] call
//! and are keyed within that flow, so the map is bounded by the number of
//! `Request` records in the frames the caller handed in — which the caller
//! already bounds through [`crate::DissectionLimits::frames_per_flow`]. A consumer that
//! streams frames without retaining them must therefore call this per flow and
//! per bounded window; that is a real limit and it is stated rather than
//! papered over with a cap number nobody measured.
//!
//! R311y636 (§1.1v) held one more thing in that map: an exchange a selector
//! will go on to reject is now carried to its close rather than dropped at its
//! request, because the selector cannot be asked until the outcome exists. The
//! BOUND is unchanged — it was already "one entry per `Request` in the window",
//! and a filtered run simply reaches it where an unfiltered run always did.
//!
//! The table keeps one more thing, and it outlives the call: what the selector
//! said of the message rows that are an exchange's ends
//! ([`crate::exchange::ExchangeTable::row_verdict`]). That is at most one entry
//! per `Request` and one per `ResponseFinal` in the same window, so it is bounded
//! by the same frames and the same ceiling, and a census that wants totals only
//! carries it as the payload plane carries its own row verdicts.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::network_message::{BatchParse, NetworkMessage};
use wz_session_core::passive::{Carried, Direction, PassiveFrame, NANOS_PER_MILLI};

use crate::agg::{KeyexprSpaces, ThroughputGaps};
use crate::filter::{Filter, OutcomeView, RecordView, Selection, Truth};
use crate::list_moves::ListMoves;

fn dir_index(d: Direction) -> usize {
    match d {
        Direction::A => 0,
        Direction::B => 1,
    }
}

/// One measured interval, in the two readings a distribution keeps of it.
///
/// `ms` is the difference of the two ends' MILLISECOND readings and `ns` the
/// difference of their nanosecond ones. They are not the same interval rounded:
/// each end is truncated to its millisecond before the subtraction, so a
/// 0.575 ms round trip reads `ms == 1` when it straddles a millisecond boundary
/// and `ms == 0` when it does not, and `ns == 575_000` either way. The `ms`
/// reading is kept because it is the one every older key reports, and it is
/// the one a `first_reply` / `completion` selector term is judged on; the `ns`
/// reading is the one a mean should be taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interval {
    ms: u64,
    ns: u64,
}

/// What two instants of one exchange give: an interval, or why there is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Measured {
    /// Both ends had a clock, in order.
    Interval(Interval),
    /// The later end reads an earlier millisecond than the earlier end.
    Backwards,
    /// An end had no clock.
    Unstamped,
}

impl Measured {
    /// The interval from `from` to `to`, both capture instants in nanoseconds.
    ///
    /// The verdict on direction is taken on the MILLISECOND readings, as it
    /// always was: an exchange is backwards when its later end reads an earlier
    /// millisecond than its earlier end. The nanosecond reading is then the
    /// difference of the same two instants, floored at zero, so a reply stamped
    /// a few hundred microseconds BEFORE its request inside one millisecond is
    /// a 0 ms sample and a 0 ns one. The census's distributions and a row's
    /// round trip are both taken here, so the two cannot measure one exchange
    /// two ways.
    fn between(from: Option<u64>, to: Option<u64>) -> Self {
        match (from, to) {
            (Some(f), Some(t)) if t / NANOS_PER_MILLI >= f / NANOS_PER_MILLI => {
                Self::Interval(Interval {
                    ms: t / NANOS_PER_MILLI - f / NANOS_PER_MILLI,
                    ns: t.saturating_sub(f),
                })
            }
            (Some(_), Some(_)) => Self::Backwards,
            _ => Self::Unstamped,
        }
    }

    fn interval(self) -> Option<Interval> {
        match self {
            Self::Interval(i) => Some(i),
            Self::Backwards | Self::Unstamped => None,
        }
    }
}

/// A latency distribution, accumulated without keeping every sample.
///
/// `min` / `max` are `Option` rather than sentinel-initialised: a `0` floor on
/// an empty set is a number a reader can print, and printing it would claim a
/// measurement that was never taken.
///
/// Every figure is kept twice, in whole milliseconds and in nanoseconds, and the
/// two share one `count`: the millisecond figures are what they always were
/// (each end truncated, then subtracted, as `Interval` records) and the nanosecond
/// ones are the same samples measured without that truncation.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LatencySamples {
    count: usize,
    min_ms: Option<u64>,
    max_ms: Option<u64>,
    total_ms: u64,
    min_ns: Option<u64>,
    max_ns: Option<u64>,
    total_ns: u64,
}

impl LatencySamples {
    fn add(&mut self, interval: Interval) {
        let Interval { ms, ns } = interval;
        self.count += 1;
        self.min_ms = Some(match self.min_ms {
            Some(m) => m.min(ms),
            None => ms,
        });
        self.max_ms = Some(match self.max_ms {
            Some(m) => m.max(ms),
            None => ms,
        });
        self.total_ms += ms;
        self.min_ns = Some(match self.min_ns {
            Some(m) => m.min(ns),
            None => ns,
        });
        self.max_ns = Some(match self.max_ns {
            Some(m) => m.max(ns),
            None => ns,
        });
        // Saturating: a sum of nanoseconds reaches `u64` after 584 years of
        // summed latency, which is a capture with corrupt timestamps and not a
        // long one, and a sum that wrapped would read as a short latency.
        self.total_ns = self.total_ns.saturating_add(ns);
    }

    fn merge(&mut self, other: &Self) {
        if other.count == 0 {
            return;
        }
        self.count += other.count;
        self.total_ms += other.total_ms;
        self.total_ns = self.total_ns.saturating_add(other.total_ns);
        self.min_ms = match (self.min_ms, other.min_ms) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.max_ms = match (self.max_ms, other.max_ms) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        self.min_ns = match (self.min_ns, other.min_ns) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.max_ns = match (self.max_ns, other.max_ns) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
    }

    /// How many intervals went in.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The shortest, or `None` when nothing was sampled.
    pub fn min_ms(&self) -> Option<u64> {
        self.min_ms
    }

    /// The longest, or `None` when nothing was sampled.
    pub fn max_ms(&self) -> Option<u64> {
        self.max_ms
    }

    /// The arithmetic mean, truncated to whole milliseconds, or `None` when
    /// nothing was sampled.
    pub fn mean_ms(&self) -> Option<u64> {
        (self.count > 0).then(|| self.total_ms / self.count as u64)
    }

    /// Every interval summed — the figure a caller needs to re-derive a mean at
    /// a different granularity, and the one a merge is built on.
    pub fn total_ms(&self) -> u64 {
        self.total_ms
    }

    /// The shortest interval in nanoseconds, or `None` when nothing was
    /// sampled. The same sample [`Self::min_ms`] reports, without the
    /// truncation of each end to its millisecond.
    pub fn min_ns(&self) -> Option<u64> {
        self.min_ns
    }

    /// The longest interval in nanoseconds, or `None` when nothing was sampled.
    pub fn max_ns(&self) -> Option<u64> {
        self.max_ns
    }

    /// The arithmetic mean in nanoseconds, truncated to a whole nanosecond, or
    /// `None` when nothing was sampled.
    ///
    /// Taken from the unrounded intervals: the mean of 0.379 ms and 0.575 ms is
    /// 0.477 ms here, where [`Self::mean_ms`] -- a mean of intervals that were
    /// each rounded by their ends' truncation -- reads 0 or 1.
    pub fn mean_ns(&self) -> Option<u64> {
        (self.count > 0).then(|| self.total_ns / self.count as u64)
    }

    /// Every interval summed, in nanoseconds: the figure a caller divides by
    /// [`Self::count`] to get a mean at any granularity it likes. Saturates at
    /// the top of `u64` rather than wrapping.
    pub fn total_ns(&self) -> u64 {
        self.total_ns
    }

    /// `true` when no interval was ever measurable.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

/// One queried keyexpr's exchange row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExchangeRow {
    /// The keyexpr the `Request` named, after alias resolution.
    pub keyexpr: String,
    /// `Request` records opened here.
    pub requests: usize,
    /// Of those, the ones a `ResponseFinal` closed.
    pub completed: usize,
    /// `Response` records carrying a `Reply`.
    pub replies: usize,
    /// `Response` records carrying an `Err`.
    pub errs: usize,
    /// Request → FIRST `Response`. What a querier feels as "time to first
    /// result", and the only latency a streaming query has before it ends.
    pub first_reply: LatencySamples,
    /// Request → `ResponseFinal`. The whole exchange, which for a query that
    /// returns many samples is dominated by the SOURCE's pace rather than by
    /// the network, so it is kept apart from the first-reply figure above.
    pub completion: LatencySamples,
}

impl ExchangeRow {
    fn new(keyexpr: String) -> Self {
        Self {
            keyexpr,
            requests: 0,
            completed: 0,
            replies: 0,
            errs: 0,
            first_reply: LatencySamples::default(),
            completion: LatencySamples::default(),
        }
    }

    /// Requests that this capture never saw closed.
    pub fn unclosed(&self) -> usize {
        self.requests - self.completed
    }
}

/// R311y615 — everything this plane saw and could not turn into a sample, on
/// the rule [`ThroughputGaps`] is written to: a total that is quietly short is
/// indistinguishable from one that is right.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ExchangeGaps {
    /// `Response` / `ResponseFinal` whose `Request` this capture never carried.
    pub orphan_responses: usize,
    /// Exchanges that correlated but where one of the two frames had no capture
    /// clock, so no interval exists to measure.
    pub unstamped: usize,
    /// Correlated, stamped, and the later event's clock reads EARLIER than the
    /// first's. No sample, because the only alternatives are a negative
    /// duration or a fabricated zero.
    pub non_monotonic: usize,
    /// `Request` records whose keyexpr did not resolve against either id space,
    /// so the exchange belongs to no row. Tracked for correlation regardless —
    /// its latency is still counted in [`ExchangeTable::totals`].
    pub unattributed_requests: usize,
}

impl ExchangeGaps {
    /// `true` when every record this plane was shown became a row or a sample.
    pub fn is_clean(&self) -> bool {
        *self == Self::default()
    }
}

/// One exchange awaiting its close, within one flow.
///
/// R311y636 (§1.1v) — it carries the REQUEST's own filterable fields as well as
/// the accumulating outcome, because the single verdict is taken at the close
/// and the request is long past by then. Copying five scalars per open exchange
/// is what lets the language stay one language: `key == demo/** and replies ==
/// 0` is one predicate over one view, not a request-time half joined to an
/// outcome-time half.
/// R2512 (open-debt item 713) — the exchanges a fold has opened and not yet
/// closed, keyed `(scope, rid)`.
///
/// It was a local of the per-list loop, so the list scoped it by construction.
/// The walk may now interleave two lists
/// ([`ExchangeTable::observe_frame_where`]), so the scope is said in the KEY.
///
/// A REQUEST ID IS THE SESSION'S, NOT THE LINK'S. A session over several links
/// is one transport, and its sender mints one sequence of ids for it, so the
/// `Response` to a `Request` sent on one link may come back on another. Where
/// the capture names the flow's session the scope is the two zids
/// ([`ExchangeScope::Session`]): every link of the session reaches the same
/// open exchange, whichever of its two halves each link calls `a`. Where it
/// cannot, the scope stays the list ([`ExchangeScope::List`]), the only scope
/// this observer can defend, and the exchanges it leaves unpaired are counted
/// as ones that may be on another link ([`ExchangeTable::without_session`]).
pub type OpenExchanges =
    BTreeMap<(ExchangeScope, wz_session_core::wire_id::RequestId), OpenExchange>;

/// Whose request ids an exchange's id is one of. See [`OpenExchanges`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExchangeScope {
    /// A session the capture names: the zid of the side that asked, then the
    /// zid of the side that answers.
    Session {
        /// The asker's zid.
        asker: Vec<u8>,
        /// The answerer's zid.
        answerer: Vec<u8>,
    },
    /// One list whose session the capture cannot name, and the direction the
    /// asker sends in on it.
    List {
        /// The list's index.
        list: usize,
        /// `dir_index` of the asker's direction.
        asker: usize,
    },
}

impl ExchangeScope {
    /// The scope of an exchange whose asker sends in `asker` on the list `ctx`
    /// describes.
    fn of(ctx: crate::node::ListContext<'_>, asker: Direction) -> Self {
        match (ctx.zid(asker), ctx.zid(asker.peer())) {
            (Some(a), Some(b)) => ExchangeScope::Session {
                asker: a.to_vec(),
                answerer: b.to_vec(),
            },
            _ => ExchangeScope::List {
                list: ctx.list(),
                asker: dir_index(asker),
            },
        }
    }

    fn names_a_session(&self) -> bool {
        matches!(self, ExchangeScope::Session { .. })
    }

    /// This scope, its list named by where it stands now. A session is named by
    /// its zids, which do not move.
    fn relisted(self, moves: &ListMoves) -> Self {
        match self {
            Self::List { list, asker } => Self::List {
                list: moves.list(list),
                asker,
            },
            session @ Self::Session { .. } => session,
        }
    }
}

/// Where one end of an exchange was carried, kept past its frame so the row it
/// sits on can be judged with its own row facts when the exchange is.
#[derive(Debug, Clone, Copy)]
struct RowPlace {
    names: crate::filter::MessageNames,
    place: Option<(crate::link::FlowKey, Option<usize>)>,
    /// The row's produced-index in its list, for a `row` term.
    produced: Option<u64>,
    list: usize,
    direction: Direction,
    /// The flow's word for whether its bytes are zenoh, as the walk's census
    /// held it, kept with the place for the same reason the place is.
    zenoh: Option<crate::session_table::ZenohVerdict>,
    /// The capture interface the row's packet was read off, kept with the
    /// place for the same reason.
    interface: Option<crate::ip_facts::PacketInterface>,
}

impl RowPlace {
    fn of(
        ctx: crate::node::ListContext<'_>,
        frame: &PassiveFrame,
        message: &NetworkMessage,
    ) -> Self {
        Self {
            names: crate::filter::MessageNames::of(frame, Some(message.name())),
            place: ctx.place(),
            produced: ctx.produced(),
            list: ctx.list(),
            direction: frame.direction,
            zenoh: ctx.zenoh(),
            interface: ctx.interface(frame.direction),
        }
    }

    fn facts(&self) -> Option<crate::filter::RowFacts<'_>> {
        let (flow, packet) = self.place?;
        Some(
            crate::filter::RowFacts::of(
                self.names.as_slice(),
                packet,
                self.produced,
                self.list,
                &flow,
                self.direction,
                self.zenoh,
            )
            .with_interface(self.interface),
        )
    }
}

#[derive(Debug, Clone)]
pub struct OpenExchange {
    /// The request's row, for the row terms of a selector judged at close.
    place: RowPlace,
    /// The exchange is scoped by a session the capture names
    /// ([`ExchangeScope::Session`]); an unclosed one that is not may have been
    /// closed on another link ([`ExchangeTable::without_session`]).
    in_session: bool,
    /// `None` when the request's keyexpr did not resolve — the exchange is
    /// still correlated and still timed, it just has no row to land in.
    keyexpr: Option<String>,
    /// The direction that minted the rid, for a `dir` term at close.
    direction: Direction,
    /// R2757 (open debt 790) — the ZID that minted the rid, for a `zid` term
    /// at close, and OWNED for the same reason the fields around it are: an
    /// exchange outlives the frame that opened it, so nothing borrowed from
    /// that frame's [`crate::node::ListContext`] could still be alive when
    /// [`ExchangeTable::finish`] judges it.
    ///
    /// The REQUESTER's, not the replier's, on the rule `direction` above
    /// already states: an exchange is a pair of records and only one of them
    /// can anchor an axis, and every other term here already anchors on the
    /// request. A `zid` that meant the replier on a row whose `dir` meant the
    /// requester would be two ends of one exchange wearing one row.
    zid: Option<alloc::vec::Vec<u8>>,
    /// The ZID of the end the request went TO, the replier's, owned for the
    /// reason `zid` is: what the `zids` and `session` terms read beside it.
    receiver_zid: Option<alloc::vec::Vec<u8>>,
    /// The request's kind and payload size, from the throughput plane's
    /// classifier, for `kind` and `bytes` terms at close.
    kind: crate::filter::RecordKind,
    /// `None` when the request carries a payload this build cannot size — a
    /// `Query` whose value rides its ext chain (R311y637, §1.1w).
    payload_bytes: Option<u64>,
    /// The request's payload bytes, for a `value` term at close, and OWNED for
    /// the reason `zid` above is: the exchange outlives the message that
    /// carried them. `None` is `Content::Unavailable` -- the payload cannot be
    /// told (its row had let go of it when the exchange was opened included), or
    /// was not kept because no term of the selector reads it
    /// ([`Filter::reads_value`]), in which case nothing asks.
    value: Option<alloc::vec::Vec<u8>>,
    /// The request's dissection, for a path term at close, and OWNED for the
    /// reason `value` is. `None` when no term of the selector names a path
    /// ([`Filter::reads_tree`]) or the request's bytes did not walk.
    ///
    /// The REQUEST's tree, and the close's row answers with it: a
    /// `ResponseFinal` answers every record term as the request it closes, and
    /// a path into the record is a record term.
    tree: Option<crate::field_path::RecordTree>,
    /// The capture instant of the request, in nanoseconds: the packet that
    /// carried its first byte. Every instant this plane holds is in nanoseconds
    /// and is divided down only where a millisecond is wanted, so the two
    /// readings of one exchange cannot come from two clocks.
    requested_at_ns: Option<u64>,
    /// R311y641 (§1.1n) — the REQUEST's byte offset within its framing unit,
    /// taken at the same instant `requested_at_ns` is. An exchange is a pair of
    /// records and only one of them can anchor the axis; the request is the one
    /// `time` and `elapsed` already name, so a selector cannot end up with two
    /// terms pointing at opposite ends of the same exchange.
    requested_unit_offset: Option<u64>,
    /// R311y644 (§1.1p) — the REQUEST's source-to-observer delay, if it had one.
    requested_delay_ms: Option<u64>,
    /// The message row that carried the `Request`, so the exchange's verdict can
    /// be written onto it when the exchange is judged. See
    /// [`ExchangeTable::row_verdict`].
    row: crate::payload::RowKey,
    /// Which of that row's batched records the `Request` was, so a final can name
    /// the record and not only the row. A row may batch several.
    record: usize,
    first_reply_at_ns: Option<u64>,
    replies: usize,
    errs: usize,
    /// The verdict it takes judged as unclosed, once a table read with it still
    /// open judged it ([`ExchangeTable::unclosed_truth`]), kept until a response
    /// to it arrives, so a table read at every call judges only the exchanges
    /// that opened or moved since the last.
    unclosed: Option<Truth>,
}

/// How an exchange ended, as [`ExchangeTable::finish`] needs to know it.
///
/// A two-state enum and not `Option<Option<u64>>`, because the two `None`s
/// there mean different things — "no close" and "no clock on the close" — and a
/// caller reading the signature would have to guess which nesting was which.
///
/// The close's variant is far larger than the empty one (it carries the
/// close's row place). An ending is a value handed to [`ExchangeTable::finish`]
/// once and never stored, so the bytes the empty variant leaves unused stand
/// on one stack frame, where boxing the place would allocate on every close.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
enum Ending {
    /// A `ResponseFinal` closed it, at this capture instant in nanoseconds, and
    /// was carried by this message row. `at` is `None` when the frame that
    /// carried the close had no timestamp.
    Closed {
        at: Option<u64>,
        row: crate::payload::RowKey,
        /// Which of that row's batched records the `ResponseFinal` was.
        record: usize,
        /// The close's row, whose row terms are its own.
        place: RowPlace,
        /// The close's own tree, where the selector reads one: what its row
        /// shows, read beside the request's ([`crate::field_path::RecordTree`]).
        /// Boxed, as a tree is large beside the other fields of an ending.
        tree: Option<alloc::boxed::Box<crate::field_path::RecordTree>>,
    },
    /// The capture never showed a close: the flow's frames ran out, or the rid
    /// was reused before one arrived.
    Unclosed,
}

/// The request a `ResponseFinal` closed, as the row that carried the final can say
/// it: where the request's row is, and what kind of record the request was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closing {
    /// The message row that carried the `Request`.
    pub request: crate::payload::RowKey,
    /// Which of that row's batched records the `Request` was.
    pub request_record: usize,
    /// The request's kind, in the selector grammar's words (`query`).
    pub kind: crate::filter::RecordKind,
    /// The request to this final, in nanoseconds: the interval the census's
    /// `completion` distribution takes for this exchange, or `None` when an end
    /// had no clock or the two read backwards.
    pub completion_ns: Option<u64>,
}

/// The request a `Response` answered, as the row that carried the response can
/// say it, the interval from that request on every response, and the round trip
/// when it is the exchange's first reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    /// The message row that carried the `Request`.
    pub request: crate::payload::RowKey,
    /// Which of that row's batched records the `Request` was.
    pub request_record: usize,
    /// The request's kind, in the selector grammar's words (`query`).
    pub kind: crate::filter::RecordKind,
    /// This response is the exchange's first (a `Reply` or an `Err`).
    pub first_reply: bool,
    /// The request to this response, in nanoseconds, on the first reply only:
    /// the interval the census's `first_reply` distribution takes for this
    /// exchange. `None` on a later reply, and on a first reply when an end had
    /// no clock or the two read backwards.
    pub round_trip_ns: Option<u64>,
    /// The request to this response, in nanoseconds, on EVERY response the
    /// exchange pairs (a `Reply` or an `Err`, first or later), by the rule
    /// `round_trip_ns` takes: `None` when an end had no clock or the two read
    /// backwards. On the first reply it is `round_trip_ns`; on a later one it
    /// is what that field leaves unsaid, how far into the exchange the response
    /// arrived.
    pub since_request_ns: Option<u64>,
}

/// Query/Reply exchanges and their latencies, over one or more flows.
#[derive(Debug, Default, Clone)]
pub struct ExchangeTable {
    rows: BTreeMap<String, ExchangeRow>,
    requests: usize,
    completed: usize,
    replies: usize,
    errs: usize,
    unclosed: usize,
    first_reply: LatencySamples,
    completion: LatencySamples,
    gaps: ExchangeGaps,
    unread: ThroughputGaps,
    selection: Selection,
    /// What the selector said of each message ROW that is one end of an
    /// exchange: the row that carried its `Request`, and the row that carried the
    /// `ResponseFinal` that closed it. Both are given the exchange's verdict.
    ///
    /// Not merged by [`Self::merge`]: a row key names a row of ONE capture's
    /// lists, and the same key in another capture is another row.
    row_verdicts: crate::verdict_column::VerdictColumn,
    /// For each batched RECORD (a row and the record's place in it) that was a
    /// `ResponseFinal` closing an exchange the capture held the `Request` of: the
    /// request it closed. A row can batch several records, so the key is the row AND
    /// the record's index in it. Recorded whatever the
    /// selector said of the exchange, because which request a final closes is a
    /// fact about the pair and not an answer to a question; a final whose request
    /// the capture never held has no entry (see [`Self::closing`]).
    ///
    /// Not merged by [`Self::merge`], for the reason `row_verdicts` is not.
    closings: crate::overlay_map::OverlayMap<(crate::payload::RowKey, usize), Option<Closing>>,
    /// For each batched RECORD that was a `Response` to a request the capture
    /// held: the request it answered, and on the first reply the round trip.
    /// Recorded when the response passes and whatever the selector says, for
    /// the reason `closings` is; a response whose request the capture never
    /// held has no entry (see [`Self::answer`]).
    ///
    /// Not merged by [`Self::merge`], for the reason `row_verdicts` is not.
    answers: crate::overlay_map::OverlayMap<(crate::payload::RowKey, usize), Option<Answer>>,
    /// R311y638 (§1.1r) — where the capture began, for the `elapsed` term. Set
    /// only by [`exchanges_where`], the entry point that has the whole capture.
    capture_origin_ms: Option<u64>,
    /// The ends this table could not pair on a flow whose session the capture
    /// does not name: see [`Self::without_session`].
    without_session: WithoutSession,
}

/// The exchange ends left unpaired on flows whose session the capture cannot
/// name, so whose other end MAY be on another link of that session: a request
/// id belongs to the session, and the link it was answered on is not known.
/// Part of [`ExchangeGaps::orphan_responses`] and [`ExchangeTable::unclosed`],
/// and never more than them. On a session the capture names, every link shares
/// one scope ([`ExchangeScope::Session`]), and an end left unpaired there was
/// not on any link the capture holds.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WithoutSession {
    /// `Response` and `ResponseFinal` records whose request was not found.
    pub orphan_responses: usize,
    /// Admitted requests never seen closed.
    pub unclosed: usize,
}

impl ExchangeTable {
    /// Name every row by where `moves` says its list stands now.
    fn relist(&mut self, moves: &ListMoves) {
        let Self {
            rows: _,
            requests: _,
            completed: _,
            replies: _,
            errs: _,
            unclosed: _,
            first_reply: _,
            completion: _,
            gaps: _,
            unread: _,
            selection: _,
            row_verdicts,
            closings,
            answers,
            capture_origin_ms: _,
            without_session: _,
        } = self;
        row_verdicts.relist(moves);
        closings.rewrite_in_order(|(row, _), closing| {
            *row = row.relisted(moves);
            if let Some(closing) = closing {
                closing.request = closing.request.relisted(moves);
            }
        });
        answers.rewrite_in_order(|(row, _), answer| {
            *row = row.relisted(moves);
            if let Some(answer) = answer {
                answer.request = answer.request.relisted(moves);
            }
        });
    }

    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// The ends left unpaired on flows with no named session, which may be
    /// paired on another link: see [`WithoutSession`].
    pub fn without_session(&self) -> WithoutSession {
        self.without_session
    }

    /// A `Response` or `ResponseFinal` whose request was not found in `scope`.
    fn orphan(&mut self, scope: &ExchangeScope) {
        self.gaps.orphan_responses += 1;
        if !scope.names_a_session() {
            self.without_session.orphan_responses += 1;
        }
    }

    /// R311y618 (§1.1q) — the same correlation, over the exchanges a selector
    /// picks.
    ///
    /// ## The unit judged is the EXCHANGE, and it is judged when it is COMPLETE
    ///
    /// A selector is asked ONCE PER EXCHANGE. The alternative — judging each
    /// `Response` on its own — is not merely different, it is unsound here: a
    /// `Response` identifies itself by `request_id` and its keyexpr field is
    /// the responder's, so a `key ==` term could admit a request and reject its
    /// own reply, leaving a completion latency measured against an exchange the
    /// table says never happened.
    ///
    /// R311y618 asked at the `Request`. R311y636 (§1.1v) moved the SAME single
    /// question to the exchange's close — its `ResponseFinal`, or the end of
    /// the flow for one that never closed — because that is the first moment
    /// `replies`, `errs`, `first_reply`, `completion` and `closed` are facts.
    /// A selector built only from request-time fields is unaffected: the
    /// request's own fields are carried on `OpenExchange` and answer the same
    /// way whenever they are asked.
    ///
    /// ## What a rejected exchange does NOT do
    ///
    /// It does not become an orphan. Its responses land in its own open entry
    /// and go with it, WITHOUT touching [`crate::exchange::ExchangeGaps::orphan_responses`],
    /// because that counter means "this capture began mid-query" and a selector
    /// that manufactured it out of its own choice would make the number
    /// unreadable — the reader could no longer tell a truncated capture from a
    /// narrow question. For the same reason a rejected exchange is never
    /// [`Self::unclosed`].
    ///
    /// ## Where the filter still does not reach
    ///
    /// Batch-level loss is unfiltered, exactly as in [`crate::agg`]: a halted
    /// batch is traffic no predicate can be evaluated against, so it stays in
    /// [`Self::unread`]. [`ExchangeGaps::unattributed_requests`] DOES follow
    /// the selection, and the difference is principled — that record was read,
    /// and a filter can judge it (to [`crate::filter::Truth::Unknown`] at worst, which
    /// [`Self::selection`] counts).
    ///
    /// R2457 (open-debt item 702) — `spaces` is the CAPTURE's and is handed in.
    /// See [`crate::agg::SpaceOwner`] for why one instance per flow was the
    /// wrong unit.
    pub fn observe_flow_where<'r>(
        &mut self,
        frames: impl IntoIterator<Item = crate::messages::Row<'r>>,
        filter: &Filter,
        ctx: crate::node::ListContext<'_>,
        spaces: &mut KeyexprSpaces,
    ) {
        let mut open: OpenExchanges = BTreeMap::new();
        for frame in frames {
            // R2757 (open debt 790) — the list this door used to hardcode as
            // `0` now arrives inside `ctx`, which is what lets a caller that
            // HAS a census say so. One with none passes
            // `ListContext::unattributed(0)` and gets the old behaviour
            // exactly, with the difference that the absence is now stated.
            self.observe_frame_where(&frame, filter, ctx, &mut open, spaces);
        }
        // Whatever is still open when the flow's frames run out was never
        // closed on the wire this observer saw. It is judged here — an unclosed
        // exchange is a complete OBSERVATION even though it is an incomplete
        // exchange, and `closed == no` is precisely the selector that asks for
        // these. Counted, never completed: a query whose reply the capture
        // missed is not a query that answered instantly.
        //
        // Drained in key order rather than by iterating and clearing, so the
        // sequence of verdicts over one flow does not depend on map internals.
        self.drain_open(&mut open, filter);
    }

    /// R2512 (open-debt item 713) — ONE frame of one list, which is what the
    /// loop above always was.
    ///
    /// Split out so a driver can choose its ORDER; [`exchanges_grouped`] walks
    /// [`crate::Dissection::message_frames_in_capture_order`], and
    /// `crate::agg::aggregate_grouped` carries the argument. This plane resolves
    /// a request's keyexpr AT THE REQUEST, so list order cost it more than a
    /// blank field: [`ExchangeRow`] is keyed by a `String`, so an unattributed
    /// request gets no row, and the topic's latency distributions went missing
    /// from the table whenever the `DeclKexpr` had gone out on the session's
    /// other link.
    ///
    /// The open-exchange key is scoped by the session where the capture names
    /// it and by the list where it does not ([`OpenExchanges`]), so the walk may
    /// interleave two lists: a sibling link of a named session closes the
    /// request its sibling opened, as the session's one request-id sequence
    /// means, and two unnamed flows stay apart.
    pub fn observe_frame_where(
        &mut self,
        frame: &crate::messages::Row<'_>,
        filter: &Filter,
        ctx: crate::node::ListContext<'_>,
        open: &mut OpenExchanges,
        spaces: &mut KeyexprSpaces,
    ) {
        match &frame.carried {
            Carried::Batch(batch) => self.observe_batch(spaces, open, ctx, frame, batch, filter),
            #[cfg(feature = "reassembly")]
            Carried::Reassembled { batch, .. } => {
                self.observe_batch(spaces, open, ctx, frame, batch, filter)
            }
            // Matched by name for the reason R311y614 matched them by name
            // in the throughput plane: a new `Carried` variant must fail to
            // compile here rather than join the silent set.
            Carried::Undecompressible => self.unread.undecompressible_batches += 1,
            #[cfg(feature = "reassembly")]
            Carried::FragmentWithoutResolution => self.unread.unresolvable_fragments += 1,
            Carried::Nothing => {}
            #[cfg(feature = "reassembly")]
            Carried::Fragment { .. } => {}
        }
    }

    /// R2512 — judge whatever is still open, in key order.
    ///
    /// Whatever the walk did not see closed was never closed on the wire this
    /// observer saw. An unclosed exchange is a complete OBSERVATION even though
    /// it is an incomplete exchange, and `closed == no` is precisely the
    /// selector that asks for these. Counted, never completed: a query whose
    /// reply the capture missed is not a query that answered instantly.
    ///
    /// Drained by `pop_first` rather than by iterating and clearing, so the
    /// sequence of verdicts does not depend on map internals — and since the key
    /// now leads with the list, that sequence is list by list, which is what it
    /// was when each list drained at its own end.
    pub fn drain_open(&mut self, open: &mut OpenExchanges, filter: &Filter) {
        while let Some((_, entry)) = open.pop_first() {
            self.finish(entry, Ending::Unclosed, filter);
        }
    }

    fn observe_batch(
        &mut self,
        spaces: &mut KeyexprSpaces,
        open: &mut OpenExchanges,
        ctx: crate::node::ListContext<'_>,
        frame: &crate::messages::Row<'_>,
        batch: &BatchParse,
        filter: &Filter,
    ) {
        if batch.halt.is_some() {
            self.unread.halted_batches += 1;
            self.unread.unparsed_bytes += batch.unparsed_bytes;
        }
        // R311y641 (§1.1n) — paired with the bytes each record came from, so
        // this plane can say WHERE a record was and not only that it was.
        let envelope = crate::field_path::envelope_for(filter, frame, ctx);
        for (record, (message, span)) in batch.records().enumerate() {
            let at = crate::field_path::RecordAt::new(frame, record, span, envelope.as_ref());
            self.observe_message(spaces, open, ctx, frame, (record, message, at), filter);
        }
    }

    // R2512 — the eighth argument is `list`, which the open-exchange key now
    // leads with. Allowed rather than bundled, on this crate's own precedent:
    // `crate::interest` carries the same attribute three times for the same
    // shape — a per-message fold threading the spaces, the correlation state,
    // the frame and its anchor. A struct invented here to satisfy the count
    // would be a type whose only member is "the arguments of one function".
    #[allow(clippy::too_many_arguments)]
    fn observe_message(
        &mut self,
        spaces: &mut KeyexprSpaces,
        open: &mut OpenExchanges,
        ctx: crate::node::ListContext<'_>,
        frame: &crate::messages::Row<'_>,
        (record, message, place): (usize, &NetworkMessage, crate::field_path::RecordAt<'_>),
        filter: &Filter,
    ) {
        let span = place.span;
        let list = ctx.list();
        let direction = frame.direction;
        let at = frame.observed_at_ns;
        match message {
            NetworkMessage::Declare(d) => spaces.absorb(direction, d),
            NetworkMessage::Request(r) => {
                let key = (ExchangeScope::of(ctx, direction), r.rid);
                let in_session = key.0.names_a_session();
                // Resolution happens HERE and not at the close, because a
                // keyexpr id is resolved against the space as it stood when the
                // request went past: a `DeclKexpr` arriving later must not
                // retroactively name an earlier request's alias.
                let resolved = spaces.resolve(direction, &r.keyexpr.body);
                // The record's kind and payload size come from the THROUGHPUT
                // plane's classifier so `kind == query` means the same thing
                // whichever plane a reader points it at.
                let (kind, payload_bytes) = match crate::agg::classify(message, place.unread) {
                    Some((_, counts, kind)) => (kind, crate::agg::sized_payload(&counts)),
                    None => (crate::filter::RecordKind::Query, Some(0)),
                };
                // R311y636 (§1.1v) — no verdict and no counter moves here. The
                // exchange is opened whatever the selector will say about it,
                // and `finish` is the single place that judges and commits.
                let entry = OpenExchange {
                    place: RowPlace::of(ctx, frame, message),
                    in_session,
                    keyexpr: resolved.ok(),
                    direction,
                    zid: ctx.zid(direction).map(<[u8]>::to_vec),
                    receiver_zid: ctx.zid(direction.peer()).map(<[u8]>::to_vec),
                    kind,
                    payload_bytes,
                    value: match crate::agg::payload_content(frame, message, place.unread) {
                        crate::filter::Content::Whole(bytes) if filter.reads_value() => {
                            Some(bytes.to_vec())
                        }
                        _ => None,
                    },
                    tree: place.tree(frame),
                    requested_at_ns: at,
                    requested_unit_offset: crate::agg::record_unit_offset(frame, span),
                    requested_delay_ms: crate::agg::source_delay_ms(
                        frame.observed_at_ms,
                        crate::agg::source_timestamp(message),
                    )
                    .unwrap_or(None),
                    row: crate::payload::RowKey::of(list, frame),
                    record,
                    first_reply_at_ns: None,
                    replies: 0,
                    errs: 0,
                    unclosed: None,
                };
                // A repeated rid inside one flow means the first exchange was
                // never closed — the same loss `unclosed` counts at the end of
                // the flow, reached one query earlier. It is judged on its own
                // merits: a later request's verdict is not evidence about it.
                if let Some(displaced) = open.insert(key, entry) {
                    self.finish(displaced, Ending::Unclosed, filter);
                }
            }
            NetworkMessage::Response(r) => {
                // The reply travels back, so the rid lives in the PEER's space.
                let key = (ExchangeScope::of(ctx, direction.peer()), r.request_id);
                let Some(entry) = open.get_mut(&key) else {
                    self.orphan(&key.0);
                    return;
                };
                use wz_codecs::response::ResponseOwnedVariant;
                // The FIRST response is the first reply, whether or not its
                // frame had a clock: one with none leaves the exchange without
                // a first-reply interval (an unstamped one), and a later
                // response does not stand in for it. Its row and the census
                // then name the same response.
                let first_reply = entry.replies + entry.errs == 0;
                // A response moves what the exchange would be judged by.
                entry.unclosed = None;
                match &r.body {
                    ResponseOwnedVariant::CodecZenohErr(_) => entry.errs += 1,
                    _ => entry.replies += 1,
                }
                let since_request_ns = Measured::between(entry.requested_at_ns, at)
                    .interval()
                    .map(|i| i.ns);
                let round_trip_ns = if first_reply {
                    entry.first_reply_at_ns = at;
                    since_request_ns
                } else {
                    None
                };
                // Before any selector is asked, for the reason the closing of a
                // final is: which request a response answered is a fact about
                // the pair.
                *self
                    .answers
                    .entry_or_default((crate::payload::RowKey::of(list, frame), record)) =
                    Some(Answer {
                        request: entry.row,
                        request_record: entry.record,
                        kind: entry.kind,
                        first_reply,
                        round_trip_ns,
                        since_request_ns,
                    });
            }
            NetworkMessage::ResponseFinal(f) => {
                let key = (ExchangeScope::of(ctx, direction.peer()), f.request_id);
                let Some(entry) = open.remove(&key) else {
                    self.orphan(&key.0);
                    return;
                };
                let tree = place.tree(frame).map(alloc::boxed::Box::new);
                let row = crate::payload::RowKey::of(list, frame);
                let place = RowPlace::of(ctx, frame, message);
                self.finish(
                    entry,
                    Ending::Closed {
                        at,
                        row,
                        record,
                        place,
                        tree,
                    },
                    filter,
                );
            }
            _ => {}
        }
    }

    /// R311y636 (§1.1v) — judge one COMPLETE exchange, and fold it in if the
    /// selector admits it.
    ///
    /// The single place a verdict is taken and the single place a counter
    /// moves, which is what keeps the two in step: there is no path by which a
    /// rejected exchange reaches a total, and none by which an admitted one
    /// skips a gap counter it earned.
    ///
    /// ## What the outcome view reports, and what the TABLE accumulates
    ///
    /// They are deliberately not the same set. The view describes the exchange
    /// as it can be measured — an unclosed exchange that was answered has a
    /// real first-reply interval, and `first_reply > 100 and closed == no` is a
    /// question about exactly those. The latency samples still accumulate only
    /// over COMPLETED exchanges, unchanged since R311y615: a table row summing
    /// half-observed exchanges into its mean would answer "how long does this
    /// keyexpr take" with a number built partly from exchanges that never
    /// finished.
    ///
    /// The two gap counters are raised AT MOST ONCE PER EXCHANGE, not once per
    /// interval. An unstamped capture would otherwise report twice as many
    /// unstamped exchanges as it holds, and a reader comparing that figure
    /// against [`Self::completed`] would conclude the file was internally
    /// inconsistent. They are raised only for a CLOSED exchange, because an
    /// unclosed one is not missing a timestamp — it is missing a close.
    fn finish(&mut self, entry: OpenExchange, ending: Ending, filter: &Filter) {
        let closed_at = match ending {
            Ending::Closed { at, .. } => at,
            // One rule for an exchange the capture never saw closed, wherever it
            // is met, so a verdict an exchange still open was given when a table
            // was read is the one it keeps when a later request displaces it.
            Ending::Unclosed => {
                let truth = entry
                    .unclosed
                    .unwrap_or_else(|| self.unclosed_truth(&entry, filter));
                self.commit_unclosed(&entry, truth);
                return;
            }
        };

        let mut unstamped = false;
        let mut backwards = false;
        // The counters say which of the exchange's intervals could not be taken
        // and why ([`Measured::between`]).
        let mut measure = |from: Option<u64>, to: Option<u64>| {
            let m = Measured::between(from, to);
            match m {
                Measured::Interval(_) => {}
                Measured::Backwards => backwards = true,
                Measured::Unstamped => unstamped = true,
            }
            m.interval()
        };
        // A first reply that never arrived is not a missing CLOCK — the
        // exchange has no first-reply interval at all, and `replies == 0` on
        // the row is what says so. Asking for it anyway would have made every
        // empty query answer look like a timestamp problem.
        let saw_reply = entry.replies + entry.errs > 0;
        let first = if saw_reply {
            measure(entry.requested_at_ns, entry.first_reply_at_ns)
        } else {
            None
        };
        let total = measure(entry.requested_at_ns, closed_at);

        let view = self.view(&entry, first, total, true);
        let truth = filter.matches(&view);
        self.selection.record(truth);
        // The exchange's one verdict is also the verdict of the two message rows
        // that are its ends. Written BEFORE the early return, for the reason
        // `crate::payload` records its own rows above its: below it only `Yes`
        // would ever be seen, and every end of every exchange would read `yes`.
        //
        // The close's row exists only for an exchange that was closed, and a
        // close the capture never saw leaves the request's row the only one.
        self.row_verdicts.record(entry.row, truth);
        if let Ending::Closed {
            row,
            record,
            place,
            tree,
            ..
        } = ending
        {
            // The close's row answers every record term as the request does,
            // and its ROW terms as itself: `msg == ResponseFinal` and its own
            // packet are facts of the close, not of the request. Its paths are
            // read in the request's tree and in its own, beside it, which is
            // what its row shows. A selector with no row term and no path reads
            // the two views alike and the verdict is the exchange's.
            let close_truth = if filter.reads_row() || filter.reads_tree() {
                let beside = match (&entry.tree, tree) {
                    (Some(request), Some(close)) => Some(request.clone().beside(*close)),
                    (request, _) => request.clone(),
                };
                filter.matches(&RecordView {
                    row: place.facts(),
                    tree: beside.as_ref(),
                    ..view
                })
            } else {
                truth
            };
            self.row_verdicts.record(row, close_truth);
            // Before the early return below as well: the pairing does not depend
            // on what a selector thought of the exchange.
            *self.closings.entry_or_default((row, record)) = Some(Closing {
                request: entry.row,
                request_record: entry.record,
                kind: entry.kind,
                completion_ns: total.map(|i| i.ns),
            });
        }
        if truth != Truth::Yes {
            return;
        }

        self.count_request(entry.keyexpr.as_deref());
        self.completed += 1;
        self.replies += entry.replies;
        self.errs += entry.errs;
        if unstamped {
            self.gaps.unstamped += 1;
        }
        if backwards {
            self.gaps.non_monotonic += 1;
        }
        if let Some(interval) = first {
            self.first_reply.add(interval);
        }
        if let Some(interval) = total {
            self.completion.add(interval);
        }

        let Some(keyexpr) = entry.keyexpr else {
            return;
        };
        let row = self
            .rows
            .entry(keyexpr.clone())
            .or_insert_with(|| ExchangeRow::new(keyexpr));
        row.completed += 1;
        row.replies += entry.replies;
        row.errs += entry.errs;
        if let Some(interval) = first {
            row.first_reply.add(interval);
        }
        if let Some(interval) = total {
            row.completion.add(interval);
        }
    }

    /// The view an exchange is judged by: the REQUEST's fields and the outcome
    /// so far, with `first` and `total` its intervals where they were taken.
    fn view<'e>(
        &self,
        entry: &'e OpenExchange,
        first: Option<Interval>,
        total: Option<Interval>,
        closed: bool,
    ) -> RecordView<'e> {
        let requested_at_ms = entry.requested_at_ns.map(|ns| ns / NANOS_PER_MILLI);
        RecordView {
            // The REQUEST's row: the exchange's own verdict, and its row's.
            row: entry.place.facts(),
            direction: entry.direction,
            // R2757 (open debt 790) — the requester's, kept since the rid was
            // minted; see `OpenExchange::zid` for why it is that end.
            zid: entry.zid.as_deref(),
            receiver_zid: entry.receiver_zid.as_deref(),
            keyexpr: entry.keyexpr.as_deref(),
            kind: crate::filter::Record::Is(entry.kind),
            payload_bytes: entry.payload_bytes,
            value: entry.value.as_deref().map_or(
                crate::filter::Content::Unavailable,
                crate::filter::Content::Whole,
            ),
            // The REQUEST's instant, so `time` keeps meaning what it meant when
            // R311y618 asked at the request. A `time` term that silently became
            // "when it closed" would move every reader's window by the latency
            // they were trying to measure.
            unit_offset: entry.requested_unit_offset,
            // The REQUEST's delay, at the same instant `time` is taken. A
            // `Query` carries no source stamp, so this is `None` for the shape
            // this plane most often holds -- and that is the honest answer
            // rather than the close's delay standing in for the request's.
            source_delay_ms: entry.requested_delay_ms,
            observed_at_ns: entry.requested_at_ns,
            // A request and its close are an exchange, never a published
            // sample: no frame, whatever the declarations say.
            e2e: Some(crate::e2e_words::E2eWords::NONE),
            tree: entry.tree.as_ref(),
            // R311y638 (§1.1r) — relative to the CAPTURE and taken at the same
            // instant `time` is, so the two fields cannot name different
            // moments of one exchange.
            elapsed_ms: crate::agg::elapsed_since(self.capture_origin_ms, requested_at_ms),
            outcome: Some(OutcomeView {
                replies: entry.replies as u64,
                errs: entry.errs as u64,
                // The selector terms are millisecond terms, so they are judged
                // on the millisecond reading of each interval.
                first_reply_ms: first.map(|i| i.ms),
                completion_ms: total.map(|i| i.ms),
                closed,
            }),
        }
    }

    /// The verdict an exchange still open takes when it is judged as one the
    /// capture never saw closed: what [`Self::finish`] gives it under
    /// [`Ending::Unclosed`], taken without committing it. It depends only on the
    /// exchange as it stands and on the table's origin, so it holds until a
    /// response to the exchange arrives.
    fn unclosed_truth(&self, entry: &OpenExchange, filter: &Filter) -> Truth {
        // A first reply that never arrived is no interval, as in `finish`.
        let first = if entry.replies + entry.errs > 0 {
            Measured::between(entry.requested_at_ns, entry.first_reply_at_ns).interval()
        } else {
            None
        };
        filter.matches(&self.view(entry, first, None, false))
    }

    /// Commit an exchange the capture never saw closed under `truth`: its
    /// verdict, the request's row's, and the counters an admitted one moves.
    /// Counted, never completed: a query whose reply the capture missed is not a
    /// query that answered instantly, and an unclosed exchange is not missing a
    /// timestamp, it is missing a close.
    fn commit_unclosed(&mut self, entry: &OpenExchange, truth: Truth) {
        self.selection.record(truth);
        self.row_verdicts.record(entry.row, truth);
        if truth != Truth::Yes {
            return;
        }
        self.count_request(entry.keyexpr.as_deref());
        self.unclosed += 1;
        if !entry.in_session {
            self.without_session.unclosed += 1;
        }
    }

    /// Count an admitted request, under its keyexpr's row when it has one.
    fn count_request(&mut self, keyexpr: Option<&str>) {
        self.requests += 1;
        match keyexpr {
            None => self.gaps.unattributed_requests += 1,
            Some(k) => {
                self.rows
                    .entry(String::from(k))
                    .or_insert_with(|| ExchangeRow::new(String::from(k)))
                    .requests += 1;
            }
        }
    }

    /// Every queried keyexpr, slowest first.
    ///
    /// Ordered by mean completion, then by request count, then by the keyexpr
    /// itself — the last tiebreak is what makes the order TOTAL, so two runs
    /// over one capture cannot disagree. A row with no measurable completion
    /// sorts LAST rather than first: an unmeasured exchange is not a fast one.
    pub fn rows(&self) -> Vec<&ExchangeRow> {
        let mut rows: Vec<&ExchangeRow> = self.rows.values().collect();
        rows.sort_by(|a, b| {
            let (ka, kb) = (
                a.completion.mean_ms().unwrap_or(0),
                b.completion.mean_ms().unwrap_or(0),
            );
            kb.cmp(&ka)
                .then_with(|| b.requests.cmp(&a.requests))
                .then_with(|| a.keyexpr.cmp(&b.keyexpr))
        });
        rows
    }

    /// One queried keyexpr's row, if it has one.
    pub fn row(&self, keyexpr: &str) -> Option<&ExchangeRow> {
        self.rows.get(keyexpr)
    }

    /// `Request` records seen, attributed or not.
    pub fn requests(&self) -> usize {
        self.requests
    }

    /// Exchanges a `ResponseFinal` closed.
    pub fn completed(&self) -> usize {
        self.completed
    }

    /// Requests this capture never saw closed — the flow's frames ended first,
    /// or the rid was reused before a close arrived.
    pub fn unclosed(&self) -> usize {
        self.unclosed
    }

    /// `Response` records carrying a `Reply`, and carrying an `Err`.
    pub fn responses(&self) -> (usize, usize) {
        (self.replies, self.errs)
    }

    /// Latency across every keyexpr — `(first reply, completion)`.
    ///
    /// Includes exchanges whose keyexpr did not resolve, which is why it is not
    /// the sum of [`Self::rows`]: a correlated exchange is a measurement even
    /// when nobody can name what it asked for.
    pub fn totals(&self) -> (LatencySamples, LatencySamples) {
        (self.first_reply, self.completion)
    }

    /// What this plane could not turn into a sample.
    pub fn gaps(&self) -> ExchangeGaps {
        self.gaps
    }

    /// What this plane could not READ — the same measurement
    /// [`crate::agg::ThroughputTable::gaps`] makes, over the same frames.
    ///
    /// Reported by both planes rather than shared, because the two are fed
    /// independently: a consumer that runs only this one still has to be told
    /// its rows are short.
    pub fn unread(&self) -> ThroughputGaps {
        self.unread
    }

    /// R311y618 (§1.1q) — what the selector did to the EXCHANGES it was shown.
    ///
    /// One verdict per `Request`, never one per message, so
    /// [`crate::filter::Selection::seen`] here is a count of exchanges and is
    /// directly comparable with [`Self::requests`] — which the throughput
    /// plane's identically-named figure is NOT, since that one counts records.
    /// The two planes answer different questions about the same capture and
    /// this accessor says which.
    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// What the selector said of one message ROW that is an end of an exchange,
    /// or `None` for a row that is neither the `Request` of one nor the
    /// `ResponseFinal` that closed one.
    ///
    /// # A row of this plane is judged as the EXCHANGE it belongs to
    ///
    /// The `Request` row and the `ResponseFinal` row of one exchange get the
    /// same answer, and it is the answer [`Self::selection`] counted: the one
    /// verdict taken at the close, over the request's own fields and the
    /// exchange's outcome. So a `ResponseFinal`, which carries no keyexpr, no
    /// kind and no payload of its own, answers `kind == query` as the request it
    /// terminates would, and `kind == put` `no` when that request was a query.
    /// The number of `yes` request rows is [`Self::requests`], and the number of
    /// `yes` close rows is [`Self::completed`], for any selector, on a capture
    /// where each row carries one record.
    ///
    /// ⚠ THAT `None` IS NOT "NO". A `ResponseFinal` whose `Request` the capture
    /// never carried is an orphan ([`ExchangeGaps::orphan_responses`]): nothing
    /// was asked of it, so it has no row verdict, and a selector's `unjudged`
    /// is the true word. Answering `no` would claim the exchange had been seen
    /// and rejected.
    ///
    /// Only the rows of `Request` and `ResponseFinal` records are here. A
    /// `Response` is judged as the record it is, by [`crate::payload`], and
    /// `kind == reply` / `kind == err` are its kinds.
    pub fn row_verdict(&self, key: &crate::payload::RowKey) -> Option<&crate::payload::RowVerdict> {
        self.row_verdicts.get(key)
    }

    /// The request the `ResponseFinal` carried by this message row closed, or
    /// `None` when the row is not a final, or is one whose request the capture
    /// never held.
    ///
    /// ⚠ THAT `None` IS NOT "NO REQUEST EXISTED". It is "this capture does not say
    /// which": a capture that began mid-query, or whose list was trimmed past the
    /// request, holds the final and not the request. A caller that can tell a
    /// final from other rows (by the row's message name) reads `None` there as an
    /// orphan, which [`ExchangeGaps::orphan_responses`] counts.
    ///
    /// Not a verdict and not selector-dependent: it is the same for every
    /// selector, including the one that rejects the exchange.
    pub fn closing(&self, final_row: &crate::payload::RowKey, record: usize) -> Option<&Closing> {
        self.closings.get(&(*final_row, record))?.as_ref()
    }

    /// The request the `Response` that is record `record` of `response_row`
    /// answered, and its round trip when it was the first reply; `None` when
    /// the capture never held the request (the orphan) or the record is not a
    /// response.
    pub fn answer(&self, response_row: &crate::payload::RowKey, record: usize) -> Option<&Answer> {
        self.answers.get(&(*response_row, record))?.as_ref()
    }

    /// Merge another table's rows and totals into this one.
    ///
    /// For a consumer aggregating across captures. Latency merges exactly —
    /// [`LatencySamples`] keeps a sum and a count rather than a running mean —
    /// so a merge of two files gives the number one file of both would.
    pub fn merge(&mut self, other: &Self) {
        for (key, row) in &other.rows {
            let dst = self
                .rows
                .entry(key.clone())
                .or_insert_with(|| ExchangeRow::new(key.clone()));
            dst.requests += row.requests;
            dst.completed += row.completed;
            dst.replies += row.replies;
            dst.errs += row.errs;
            dst.first_reply.merge(&row.first_reply);
            dst.completion.merge(&row.completion);
        }
        self.requests += other.requests;
        self.completed += other.completed;
        self.replies += other.replies;
        self.errs += other.errs;
        self.unclosed += other.unclosed;
        self.first_reply.merge(&other.first_reply);
        self.completion.merge(&other.completion);
        self.gaps.orphan_responses += other.gaps.orphan_responses;
        self.gaps.unstamped += other.gaps.unstamped;
        self.gaps.non_monotonic += other.gaps.non_monotonic;
        self.gaps.unattributed_requests += other.gaps.unattributed_requests;
        self.without_session.orphan_responses += other.without_session.orphan_responses;
        self.without_session.unclosed += other.without_session.unclosed;
        self.unread.halted_batches += other.unread.halted_batches;
        self.unread.unparsed_bytes += other.unread.unparsed_bytes;
        self.unread.undecompressible_batches += other.unread.undecompressible_batches;
        self.unread.unresolvable_fragments += other.unread.unresolvable_fragments;
        self.selection.matched += other.selection.matched;
        self.selection.rejected += other.selection.rejected;
        self.selection.undecided += other.selection.undecided;
    }
}

/// Correlate an entire [`crate::Dissection`] — every stream flow and every
/// datagram flow, each correlated within its own request-id space.
pub fn exchanges(dissection: &crate::Dissection) -> ExchangeTable {
    exchanges_where(dissection, &Filter::any())
}

/// R311y618 (§1.1q) — the same correlation, over the exchanges a selector picks.
///
/// The second of the three planes to take a [`Filter`], and it takes the SAME
/// one: a reader compiles one selector and points it at throughput, exchanges
/// and payloads, rather than learning a second vocabulary per plane.
pub fn exchanges_where(dissection: &crate::Dissection, filter: &Filter) -> ExchangeTable {
    exchanges_grouped(
        dissection,
        filter,
        &crate::node::session_grouping(dissection),
    )
}

/// R2457 (open-debt item 702) — the same correlation, against a grouping the
/// caller already has.
///
/// The keyexpr a request carries is resolved here exactly as
/// `crate::agg` resolves a record's, so the same per-flow id space was the same
/// defect: a query issued on the second link of a `max_links: 2` session named
/// an alias this plane could not expand. `crate::agg::aggregate_grouped` carries
/// the ordering argument for both.
pub fn exchanges_grouped(
    dissection: &crate::Dissection,
    filter: &Filter,
    grouping: &crate::node::SessionGrouping,
) -> ExchangeTable {
    // R311y721 — see `agg::aggregate_where`: the dissection's enumeration, so
    // a producer that is not a flow at all still reaches this plane.
    // R2457 — `.enumerate()`, because the grouping is keyed by list index and
    // the three walks agree only by walking the same enumeration.
    // R2512 (open-debt item 713) — and in CAPTURE order, the way
    // `crate::agg`'s module heading always stated it. List order made this plane
    // file a query as unattributed — with no row, so no latency either —
    // whenever its `DeclKexpr` had gone out on the session's other link.
    let mut fold = ExchangeFold::begin(dissection, filter, grouping);
    crate::ordered_fold::fold_whole_capture(&mut fold, dissection, grouping);
    fold.table()
}

/// The exchange plane's fold over a capture in capture order, as a value that
/// can be kept and continued. See `crate::agg::AggFold`.
///
/// The open exchanges are hoisted with the walk and drained once at the end,
/// which is the same set of verdicts in the same sequence: the key leads with the
/// list, so `pop_first` still walks list by list. [`Self::table`] commits them
/// into a COPY of the table, under the verdict each was given when a walk last
/// ended ([`crate::ordered_fold::OrderedFold::settle`]), so the fold itself can
/// take more messages after it has been read.
#[derive(Debug, Clone)]
pub(crate) struct ExchangeFold {
    table: ExchangeTable,
    open: OpenExchanges,
    spaces: KeyexprSpaces,
    filter: Filter,
}

impl ExchangeFold {
    /// Bytes the fold holds that follow the row count: the verdict of every row
    /// that is one end of an exchange, and the request each closing record
    /// closed.
    #[cfg(feature = "dissect")]
    pub(crate) fn memory(&self) -> usize {
        self.table.row_verdicts.memory()
            + self.table.closings.memory(|_| 0)
            + self.table.answers.memory(|_| 0)
    }

    /// A fold that has taken no message.
    pub(crate) fn begin(
        dissection: &crate::Dissection,
        filter: &Filter,
        grouping: &crate::node::SessionGrouping,
    ) -> Self {
        // The selector's `zid` terms are read against THIS capture's zids first;
        // see `crate::agg::aggregate_grouped`.
        let resolved = grouping.resolve(filter);
        let mut table = ExchangeTable::new();
        table.capture_origin_ms = dissection.capture_origin_ms();
        Self {
            table,
            open: BTreeMap::new(),
            spaces: KeyexprSpaces::new(),
            filter: resolved.filter().clone(),
        }
    }

    /// How many entries this fold keeps that grow with the messages it has taken
    /// and not with the keyexprs it has seen: the exchanges still open and the
    /// per-row tables. What a reader that keeps the fold across front trims
    /// compares with what the lists hold, to know when it has outgrown them.
    pub(crate) fn kept_entries(&self) -> usize {
        self.open.len()
            + self.table.closings.len()
            + self.table.answers.len()
            + self.table.row_verdicts.len()
    }

    /// Give up what the per-row tables hold of the rows `keep` says no to: the
    /// rows no list holds any more, which nothing will ask for again. The
    /// exchanges still open stay whatever row their request was in, since a
    /// close to come is judged by them.
    pub(crate) fn forget_rows(&mut self, keep: &impl Fn(&crate::payload::RowKey) -> bool) {
        self.table.row_verdicts.retain(keep);
        self.table.closings.retain(|(row, _)| keep(row));
        self.table.answers.retain(|(row, _)| keep(row));
    }

    /// Give up the exchanges still open whose request's row `keep` says no to: a
    /// final that closes one later names no request, as it would to a fold that
    /// began at the oldest row held.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn forget_open(&mut self, keep: &impl Fn(&crate::payload::RowKey) -> bool) {
        self.open.retain(|_, exchange| keep(&exchange.row));
    }

    /// The keyexpr bindings of every message taken, each stamped with the packet
    /// it went past at: a reader that resolves a row at its own packet
    /// ([`KeyexprSpaces::at_packet`]) reads them as the fold did when it took
    /// that row. Where the reader leaves the walk's place in them is nobody's:
    /// the fold sets it at each message.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn spaces_mut(&mut self) -> &mut KeyexprSpaces {
        &mut self.spaces
    }

    /// The table with every exchange still open given its verdict, over a copy.
    pub(crate) fn table(&self) -> ExchangeTable {
        let mut table = self.table.clone();
        self.commit_open(&mut table);
        table
    }

    /// Commit every exchange still open into `table` as unclosed, in key order
    /// (the order [`ExchangeTable::drain_open`] judges them in), under the
    /// verdict [`Self::settle`] kept for it, and judged here only where none was
    /// kept. The exchanges themselves are not copied.
    fn commit_open(&self, table: &mut ExchangeTable) {
        for entry in self.open.values() {
            let truth = entry
                .unclosed
                .unwrap_or_else(|| self.table.unclosed_truth(entry, &self.filter));
            table.commit_unclosed(entry, truth);
        }
    }

    /// The table as the messages taken so far left it: every exchange that was
    /// closed or displaced has its verdict in it, and none still open does.
    /// Which request each `ResponseFinal` closed is complete in it, since a close
    /// is recorded when the final is taken.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn table_so_far(&self) -> &ExchangeTable {
        &self.table
    }

    /// Every exchange still open given its verdict, in a table of their own.
    ///
    /// [`Self::table`] is this table and [`Self::table_so_far`] together, without
    /// the copy of the second: a reader that asks a row's verdict of both, in
    /// that order, reads the records [`Self::table`] holds for it in the order it
    /// holds them. It costs a pass over the exchanges still open, judging only
    /// those [`Self::settle`] kept no verdict for.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn open_judged(&self) -> ExchangeTable {
        let mut table = ExchangeTable::new();
        table.capture_origin_ms = self.table.capture_origin_ms;
        self.commit_open(&mut table);
        table
    }

    /// The row that carried the request of each exchange still open: the rows
    /// whose verdict a later message can still change, as the close that ends
    /// the exchange or the request that displaces it.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn open_rows(&self) -> impl Iterator<Item = crate::payload::RowKey> + '_ {
        self.open.values().map(|entry| entry.row)
    }
}

impl crate::ordered_fold::OrderedFold for ExchangeFold {
    fn key_ids_mut(&mut self) -> Vec<&mut KeyexprSpaces> {
        alloc::vec![&mut self.spaces]
    }

    fn key_ids(&self) -> Option<&KeyexprSpaces> {
        Some(&self.spaces)
    }

    fn relist(&mut self, moves: &ListMoves) {
        let Self {
            table,
            open,
            spaces,
            filter: _,
        } = self;
        table.relist(moves);
        *open = core::mem::take(open)
            .into_iter()
            .map(|((scope, id), mut exchange)| {
                exchange.place.list = moves.list(exchange.place.list);
                exchange.row = exchange.row.relisted(moves);
                ((scope.relisted(moves), id), exchange)
            })
            .collect();
        spaces.relist(moves);
    }

    fn moving_facts(&self) -> crate::filter::MovingFacts {
        self.filter.moving_facts()
    }

    fn regroups(&self) -> bool {
        !self.filter.reads_zid()
    }

    fn reads_tree(&self) -> bool {
        self.filter.reads_tree()
    }

    /// A payload's length is counted, and its bytes are the selector's to read.
    fn payload_bytes_read(&self) -> usize {
        self.filter.payload_bytes_read()
    }

    /// Judge, as unclosed, every exchange still open that has no verdict kept:
    /// the ones opened or answered since the last walk. The others keep theirs,
    /// so a capture whose queries never close pays for each once and not at
    /// every reading.
    fn settle(&mut self) {
        let Self {
            table,
            open,
            filter,
            ..
        } = self;
        for entry in open.values_mut() {
            if entry.unclosed.is_none() {
                let truth = table.unclosed_truth(entry, filter);
                entry.unclosed = Some(truth);
            }
        }
        table.row_verdicts.settle();
        table.closings.settle();
        table.answers.settle();
    }

    fn feed(
        &mut self,
        flow: &crate::link::FlowKey,
        list: usize,
        packet: usize,
        frame: &crate::messages::Row<'_>,
        message: Option<&[u8]>,
        grouping: &crate::node::SessionGrouping,
    ) {
        self.spaces.enter_flow(grouping.owners(list));
        // R2513 — see `crate::agg::KeyexprSpaces::at_packet`.
        self.spaces.at_packet(packet);
        self.table.observe_frame_where(
            frame,
            &self.filter,
            // Placed and holding: see `crate::payload`'s fold.
            grouping
                .context(list)
                .placed(*flow, Some(packet), frame.produced())
                .holding(message),
            &mut self.open,
            &mut self.spaces,
        );
    }
}

// R311y615 — `pub(crate)`, on the precedent R311y613 set for `ws::tests` and
// with the same trade named: the export plane's end-to-end test needs a capture
// that CARRIES an exchange, and the record builders for one live here. The
// alternative is a second Request/Response encoder in `report::tests`, which is
// the copy that drifts. The cost is that `cfg(test)` visibility widens to the
// crate -> [[feedback_cfg_test_is_a_widener_not_a_gate]].
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::datagram_tests::udp_packet;
    use crate::link::LINKTYPE_ETHERNET;
    use crate::Dissection;

    use wz_codecs::lent::{Wireexpr, WireexprLocal, WireexprNonlocal, WireexprVariant};
    use wz_codecs::wire_const::FLAG_N_N;

    const LOW: [u8; 4] = [10, 0, 0, 1];
    const HIGH: [u8; 4] = [10, 0, 0, 2];

    /// `M=1` — the id lives in the SENDER's space.
    ///
    /// At the lifetime of the record it goes into: the codec's borrowed messages
    /// are invariant in theirs, so a key made at `'static` could ride only with a
    /// `'static` payload.
    pub(crate) fn sender_space<'a>(
        id: wz_session_core::wire_id::ExprId,
        suffix: Option<&'a str>,
    ) -> Wireexpr<'a> {
        Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id,
                suffix_len: suffix.map(|s| s.len() as u64).into(),
                suffix: suffix.map(|s| wz_codecs::Text::try_from(s).unwrap()).into(),
            }),
        }
    }

    /// `M=0` — the id lives in the RECEIVER's space.
    pub(crate) fn receiver_space<'a>(
        id: wz_session_core::wire_id::ExprId,
        suffix: Option<&'a str>,
    ) -> Wireexpr<'a> {
        Wireexpr {
            body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                id,
                suffix_len: suffix.map(|s| s.len() as u64).into(),
                suffix: suffix.map(|s| wz_codecs::Text::try_from(s).unwrap()).into(),
            }),
        }
    }

    pub(crate) fn has_suffix(keyexpr: &Wireexpr<'_>) -> bool {
        match &keyexpr.body {
            WireexprVariant::WireexprLocal(a) => a.suffix.is_some(),
            WireexprVariant::WireexprNonlocal(a) => a.suffix.is_some(),
        }
    }

    /// A `Request` carrying a `Query` for `keyexpr`, under `rid`.
    ///
    /// The MID comes from the codec's generated `Default` and the `N` bit from
    /// [`FLAG_N_N`] — R311y615 named it precisely so this line, and the census
    /// fixtures beside it, stop spelling `0x20`.
    pub(crate) fn request_query(
        rid: wz_session_core::wire_id::RequestId,
        keyexpr: Wireexpr<'static>,
    ) -> Vec<u8> {
        let n = if has_suffix(&keyexpr) { FLAG_N_N } else { 0 };
        wz_codecs::lent::Request {
            header: wz_codecs::lent::Request::default().header | n,
            rid,
            keyexpr,
            body: wz_codecs::lent::RequestVariant::CodecZenohQuery(
                wz_codecs::lent::Query::default(),
            ),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// A `Request` carrying a `MsgPut` of `payload` — a put that expects an
    /// answer, and the only request shape on this plane that carries BYTES.
    ///
    /// A `Query` request has a payload too, but zenoh carries it as an ext-chain
    /// entry rather than a decoded field (`out/wz-codecs/query.rs:33-38`), so
    /// [`crate::agg::classify`] cannot size it and reports `0`. That limit is a
    /// property of the codec's reach, not of this fixture; a `bytes` term over
    /// this plane is therefore driven with the shape whose size the decoder
    /// actually knows.
    pub(crate) fn request_put<'a>(
        rid: wz_session_core::wire_id::RequestId,
        keyexpr: Wireexpr<'a>,
        payload: &'a [u8],
    ) -> Vec<u8> {
        let n = if has_suffix(&keyexpr) { FLAG_N_N } else { 0 };
        wz_codecs::lent::Request {
            header: wz_codecs::lent::Request::default().header | n,
            rid,
            keyexpr,
            body: wz_codecs::lent::RequestVariant::CodecZenohMsgPut(wz_codecs::lent::MsgPut {
                payload_len: Some(payload.len() as u64).into(),
                extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                    extensions: None,
                    payload: wz_codecs::Bytes::try_from(payload).unwrap(),
                },
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// A `Response` carrying a `Reply` with `payload`, echoing `request_id`.
    pub(crate) fn response_reply<'a>(
        request_id: wz_session_core::wire_id::RequestId,
        keyexpr: Wireexpr<'a>,
        payload: &'a [u8],
    ) -> Vec<u8> {
        let n = if has_suffix(&keyexpr) { FLAG_N_N } else { 0 };
        wz_codecs::lent::Response {
            header: wz_codecs::lent::Response::default().header | n,
            request_id,
            keyexpr,
            body: wz_codecs::lent::ResponseVariant::CodecZenohReply(wz_codecs::lent::Reply {
                body: wz_codecs::lent::ReplyVariant::CodecZenohMsgPut(wz_codecs::lent::MsgPut {
                    payload_len: Some(payload.len() as u64).into(),
                    extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                        extensions: None,
                        payload: wz_codecs::Bytes::try_from(payload).unwrap(),
                    },
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// A `Response` carrying an `Err`, echoing `request_id`.
    pub(crate) fn response_err(
        request_id: wz_session_core::wire_id::RequestId,
        keyexpr: Wireexpr<'static>,
    ) -> Vec<u8> {
        let n = if has_suffix(&keyexpr) { FLAG_N_N } else { 0 };
        wz_codecs::lent::Response {
            header: wz_codecs::lent::Response::default().header | n,
            request_id,
            keyexpr,
            body: wz_codecs::lent::ResponseVariant::CodecZenohErr(wz_codecs::lent::Err {
                payload_len: 3,
                payload: wz_codecs::Bytes::try_from(b"nak" as &[u8]).unwrap(),
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// The closing `ResponseFinal`.
    pub(crate) fn response_final(request_id: wz_session_core::wire_id::RequestId) -> Vec<u8> {
        wz_codecs::lent::ResponseFinal {
            request_id,
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// `DeclKexpr`: bind `id` to `suffix` in the SENDER's space.
    pub(crate) fn declare_kexpr(id: u64, suffix: &'static str) -> Vec<u8> {
        wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(
                wz_codecs::lent::DeclKexpr {
                    header: wz_session_core::wire_const::D_MID_KEXPR
                        | wz_session_core::wire_const::FLAG_D_N,
                    id,
                    keyexpr: sender_space(0, Some(suffix)),
                    extensions: Default::default(),
                },
            ),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// One record per UDP datagram, with the capture instant the tuple names.
    ///
    /// Deliberately the WHOLE pipeline — packet bytes in, table out — and
    /// deliberately through [`Dissection::push_packet_at`], because the clock
    /// this plane measures is one the packet source supplies and a test that
    /// built `PassiveFrame`s itself would stamp them by hand and prove nothing
    /// about the wiring.
    pub(crate) fn dissect(records: &[(bool, Option<u64>, Vec<u8>)]) -> Dissection {
        let mut d = Dissection::new();
        for (i, (from_low, ts, record)) in records.iter().enumerate() {
            let wire = crate::datagram_tests::frame_carrying(record);
            let pkt = if *from_low {
                udp_packet(LOW, 43210, HIGH, 7447, &wire)
            } else {
                udp_packet(HIGH, 7447, LOW, 43210, &wire)
            };
            d.push_packet_at(LINKTYPE_ETHERNET, i, *ts, &pkt);
        }
        d
    }

    pub(crate) fn correlate(records: &[(bool, Option<u64>, Vec<u8>)]) -> ExchangeTable {
        exchanges(&dissect(records))
    }

    /// One query exchange, stamped: A asks at 1000, B first replies at 1030,
    /// B closes at 1050.
    fn one_query() -> Vec<(bool, Option<u64>, Vec<u8>)> {
        alloc::vec![
            (
                true,
                Some(1_000),
                request_query(7, sender_space(0, Some("demo/**")))
            ),
            (
                false,
                Some(1_030),
                response_reply(7, sender_space(0, Some("demo/a")), b"first")
            ),
            (
                false,
                Some(1_040),
                response_reply(7, sender_space(0, Some("demo/b")), b"second")
            ),
            (false, Some(1_050), response_final(7)),
        ]
    }

    /// ANTI-VACUITY. Everything below asserts about `Request` / `Response` /
    /// `ResponseFinal` records; this asserts the fixture actually produces
    /// them. Without it a build that decoded all three as `Unknown` would give
    /// an empty table and every "no orphan / no gap" assertion would pass on
    /// absence — the exact shape R311y613 found in the network census.
    #[test]
    fn the_fixture_puts_real_request_and_response_records_on_the_wire() {
        let d = dissect(&one_query());
        let frames = d.datagram_flows()[0].frames();
        assert_eq!(frames.len(), 4, "one frame per datagram");
        let mut kinds = Vec::new();
        for f in frames {
            let Carried::Batch(b) = &f.carried else {
                panic!("frame carried no batch: {:?}", f.carried);
            };
            assert!(b.halt.is_none(), "batch walk halted: {:?}", b.halt);
            assert_eq!(b.messages.len(), 1, "one record per batch");
            kinds.push(match &b.messages[0] {
                NetworkMessage::Request(_) => "request",
                NetworkMessage::Response(_) => "response",
                NetworkMessage::ResponseFinal(_) => "final",
                other => panic!("unexpected record: {other:?}"),
            });
        }
        assert_eq!(kinds, ["request", "response", "response", "final"]);
    }

    /// The wiring R311y615 added, asserted at the seam it crosses: the capture
    /// instant handed to `push_packet_at` comes back out on the FRAME.
    #[test]
    fn the_capture_clock_reaches_every_frame() {
        let d = dissect(&one_query());
        let stamps: Vec<Option<u64>> = d.datagram_flows()[0]
            .frames()
            .iter()
            .map(|f| f.observed_at_ms)
            .collect();
        assert_eq!(stamps, [Some(1_000), Some(1_030), Some(1_040), Some(1_050)]);
    }

    /// §1.1f, the plane itself.
    #[test]
    fn a_query_exchange_reports_its_latency_at_the_tap() {
        let t = correlate(&one_query());
        assert_eq!(t.requests(), 1);
        assert_eq!(t.completed(), 1);
        assert_eq!(t.unclosed(), 0);
        assert_eq!(t.responses(), (2, 0));
        assert!(t.gaps().is_clean(), "unexpected gaps: {:?}", t.gaps());

        let row = t.row("demo/**").expect("the queried keyexpr has a row");
        assert_eq!(row.first_reply.count(), 1);
        assert_eq!(row.first_reply.mean_ms(), Some(30), "1030 - 1000");
        assert_eq!(row.completion.mean_ms(), Some(50), "1050 - 1000");
        assert_eq!(row.completion.min_ms(), Some(50));
        assert_eq!(row.completion.max_ms(), Some(50));
    }

    /// THE ANTI-FABRICATION LEG, and the reason `observed_at_ms` is an
    /// `Option`. The identical exchange with NO capture timestamps must report
    /// no latency — not a confident zero, which is what a `u64` clock
    /// defaulting to 0 would have produced for every exchange in the file.
    #[test]
    fn a_capture_without_timestamps_reports_no_latency_rather_than_zero() {
        let unstamped: Vec<(bool, Option<u64>, Vec<u8>)> = one_query()
            .into_iter()
            .map(|(from_low, _, rec)| (from_low, None, rec))
            .collect();
        let t = correlate(&unstamped);

        assert_eq!(t.completed(), 1, "correlation does not need a clock");
        let row = t.row("demo/**").expect("the row still exists");
        assert!(row.completion.is_empty(), "no completion sample");
        assert!(row.first_reply.is_empty(), "no first-reply sample");
        assert_eq!(row.completion.mean_ms(), None);
        assert_eq!(row.completion.min_ms(), None, "not a zero floor");
        assert_eq!(
            t.gaps().unstamped,
            1,
            "counted ONCE per exchange, not once per interval"
        );
        assert_eq!(
            t.gaps().non_monotonic,
            0,
            "a missing clock is not a reordered one"
        );
    }

    /// A clock that steps backwards is a reordering fact about two packets, and
    /// it must not become a duration. `saturating_sub` would have made it 0.
    #[test]
    fn a_backwards_clock_yields_no_sample_and_says_so() {
        let t = correlate(&[
            (
                true,
                Some(5_000),
                request_query(1, sender_space(0, Some("k"))),
            ),
            (false, Some(4_000), response_final(1)),
        ]);
        assert_eq!(t.completed(), 1);
        assert_eq!(t.gaps().non_monotonic, 1);
        assert_eq!(t.gaps().unstamped, 0);
        assert!(t.totals().1.is_empty(), "no completion sample");
    }

    /// THE DISCRIMINATOR for the two-space key. Both directions query with
    /// `rid = 1` at the same time; a table keyed on the bare id would close A's
    /// request with B's `ResponseFinal` and mint two latencies out of four
    /// unrelated instants.
    ///
    /// Wire order: A asks (t=100), B asks (t=110), A answers B (t=115),
    /// B answers A (t=180). The correct answer is A→B 80 ms and B→A 5 ms; the
    /// bare-id answer is 15 ms and 70 ms.
    #[test]
    fn each_direction_owns_its_request_id_space() {
        let t = correlate(&[
            (
                true,
                Some(100),
                request_query(1, sender_space(0, Some("from/a"))),
            ),
            (
                false,
                Some(110),
                request_query(1, sender_space(0, Some("from/b"))),
            ),
            (true, Some(115), response_final(1)),
            (false, Some(180), response_final(1)),
        ]);
        assert_eq!(t.completed(), 2);
        assert_eq!(t.unclosed(), 0);
        assert_eq!(t.gaps().orphan_responses, 0);
        assert_eq!(
            t.row("from/a").expect("A's row").completion.mean_ms(),
            Some(80),
            "A asked at 100 and B closed it at 180"
        );
        assert_eq!(
            t.row("from/b").expect("B's row").completion.mean_ms(),
            Some(5),
            "B asked at 110 and A closed it at 115"
        );
    }

    /// R311y621 (§1.4i) — the correlation plane says what it could not READ,
    /// and a body this build cannot decompress is exactly that.
    ///
    /// The distinction this page turns on: a capture with no exchanges and a
    /// capture whose exchanges were unreadable produce the SAME rows. `unread`
    /// is the only thing that tells them apart, so a reader who sees
    /// `0 requests` has to be able to find out which one they are looking at.
    /// `gaps()` is pinned clean beside it because the two are different
    /// questions — an ORPHAN is a record this plane read and could not
    /// correlate, and nothing here was read at all.
    #[test]
    fn a_batch_this_build_cannot_decompress_is_unread_rather_than_absent() {
        let t = exchanges(&crate::datagram_tests::compressed_session_dissection());

        let unread = t.unread();
        assert_eq!(unread.undecompressible_batches, 1);
        assert_eq!(unread.halted_batches, 0);
        assert_eq!(unread.unparsed_bytes, 0);
        assert_eq!(unread.unresolvable_fragments, 0);
        assert!(!unread.is_clean(), "the shortfall must be visible at all");
        assert_eq!(t.requests(), 0);
        assert_eq!(
            t.gaps().orphan_responses,
            0,
            "an orphan is a record this plane READ; nothing here was read"
        );
    }

    /// R311y621 (§1.4i) — the same plane, for a capture that began mid-session:
    /// fragments whose chain could never be resolved are counted.
    ///
    /// `unclosed` is pinned at zero and that is the load-bearing half. An
    /// unresolvable fragment is traffic this plane never saw the inside of, so
    /// it must not manufacture a query that never closed out of it — the same
    /// rule R311y618 wrote for a rejected exchange, reached from the other side.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_fragment_with_no_resolution_is_unread_rather_than_an_unclosed_query() {
        let t = exchanges(&crate::datagram_tests::midsession_fragment_dissection());

        let unread = t.unread();
        assert_eq!(unread.unresolvable_fragments, 1);
        assert_eq!(unread.undecompressible_batches, 0);
        assert_eq!(unread.halted_batches, 0);
        assert_eq!(unread.unparsed_bytes, 0);
        assert!(!unread.is_clean(), "the shortfall must be visible at all");
        assert_eq!(t.requests(), 0);
        assert_eq!(
            t.unclosed(),
            0,
            "traffic never read cannot be an exchange that failed to close"
        );
    }

    /// A capture that starts mid-query carries replies whose request went past
    /// before the tap was listening. Reported, never invented.
    #[test]
    fn a_reply_whose_request_was_never_captured_is_an_orphan() {
        let t = correlate(&[
            (
                false,
                Some(10),
                response_reply(9, sender_space(0, Some("mid/session")), b"x"),
            ),
            (false, Some(20), response_final(9)),
        ]);
        assert_eq!(t.requests(), 0);
        assert_eq!(t.completed(), 0);
        assert_eq!(t.gaps().orphan_responses, 2, "the reply AND the close");
        assert!(t.rows().is_empty(), "nothing to attribute");
        assert_eq!(
            t.without_session().orphan_responses,
            2,
            "the flow names no session, so its request may be on another link"
        );
    }

    /// A REQUEST ID IS THE SESSION'S. One session over two links: the request
    /// goes out on the first, its reply and its close come back on the second.
    /// The exchange is paired and timed, nothing is an orphan, and nothing is
    /// counted as maybe on another link, because the session is named. The
    /// control is the same three records on one link.
    #[test]
    fn a_reply_on_the_sessions_other_link_answers_the_request() {
        for second in [true, false] {
            let t = exchanges(&crate::agg::tests::multilink_session_with(&[
                (
                    false,
                    true,
                    request_query(5, sender_space(0, Some("demo/q"))),
                ),
                (
                    second,
                    false,
                    response_reply(5, sender_space(0, Some("demo/q")), b"r"),
                ),
                (second, false, response_final(5)),
            ]));
            assert_eq!(t.requests(), 1, "second={second}");
            assert_eq!(t.completed(), 1, "second={second}");
            assert_eq!(t.gaps().orphan_responses, 0, "second={second}");
            assert_eq!(t.unclosed(), 0, "second={second}");
            assert_eq!(
                t.without_session(),
                WithoutSession::default(),
                "second={second}"
            );
        }
    }

    /// An exchange left open on a flow that names no session may have been
    /// closed on another link of it, and is counted so beside `unclosed`.
    #[test]
    fn an_unclosed_exchange_on_a_flow_with_no_session_may_be_on_another_link() {
        let t = correlate(&[(
            true,
            Some(10),
            request_query(3, sender_space(0, Some("demo/q"))),
        )]);
        assert_eq!(t.unclosed(), 1);
        assert_eq!(t.without_session().unclosed, 1);
    }

    /// A query whose close the capture never carried is UNCLOSED. It must not
    /// read as an exchange that completed, and it must not contribute a
    /// completion sample of any value.
    #[test]
    fn an_exchange_the_capture_never_saw_closed_is_unclosed() {
        let t = correlate(&[
            (
                true,
                Some(1),
                request_query(3, sender_space(0, Some("never/closed"))),
            ),
            (
                false,
                Some(2),
                response_reply(3, sender_space(0, Some("never/closed")), b"partial"),
            ),
        ]);
        assert_eq!(t.requests(), 1);
        assert_eq!(t.completed(), 0);
        assert_eq!(t.unclosed(), 1);
        assert!(t.totals().1.is_empty());
        let row = t.row("never/closed").expect("the request opened a row");
        assert_eq!(row.unclosed(), 1);
    }

    /// AN EXCHANGE STILL OPEN IS JUDGED ONCE, UNTIL A RESPONSE MOVES IT. A fold
    /// that settles at the end of a walk keeps the verdict of every exchange
    /// still open; a table read under the kept verdicts is the table judged
    /// afresh, a kept verdict is the one read (one planted shows through), and a
    /// response gives up the verdict of the exchange it answers and of no other.
    #[test]
    fn an_open_exchange_is_judged_once_until_a_response_moves_it() {
        use crate::ordered_fold::OrderedFold;
        let d = dissect(&[
            (
                true,
                Some(1),
                request_query(3, sender_space(0, Some("never/closed"))),
            ),
            (
                true,
                Some(2),
                request_query(4, sender_space(0, Some("still/open"))),
            ),
            (
                false,
                Some(3),
                response_reply(3, sender_space(0, Some("never/closed")), b"partial"),
            ),
        ]);
        let grouping = crate::node::session_grouping(&d);
        let mut fold = ExchangeFold::begin(&d, &Filter::any(), &grouping);
        let kept = |fold: &ExchangeFold| -> Vec<Option<Truth>> {
            fold.open.values().map(|entry| entry.unclosed).collect()
        };
        let order = d.message_frames_in_capture_order();
        for (n, (flow, list, packet, frame)) in order.iter().enumerate() {
            fold.feed(&flow, list, packet, &frame, None, &grouping);
            if n != 1 {
                continue;
            }
            assert_eq!(
                kept(&fold),
                [None, None],
                "nothing is judged while a walk feeds"
            );
            let afresh = alloc::format!("{:?}", fold.table());
            fold.settle();
            assert_eq!(kept(&fold), [Some(Truth::Yes), Some(Truth::Yes)]);
            assert_eq!(
                alloc::format!("{:?}", fold.table()),
                afresh,
                "the kept verdicts give the table judged afresh"
            );
            if let Some(entry) = fold.open.values_mut().next() {
                entry.unclosed = Some(Truth::No);
            }
            assert_eq!(
                fold.table().unclosed(),
                1,
                "a kept verdict is read, not judged again"
            );
            assert_eq!(fold.table().requests(), 1);
            for entry in fold.open.values_mut() {
                entry.unclosed = Some(Truth::Yes);
            }
        }
        assert_eq!(
            kept(&fold),
            [None, Some(Truth::Yes)],
            "the response gave up the answered exchange's verdict and only it"
        );
        fold.settle();
        assert_eq!(kept(&fold), [Some(Truth::Yes), Some(Truth::Yes)]);
        let table = fold.table();
        assert_eq!(table.unclosed(), 2);
        assert_eq!(
            table.row("never/closed").map(ExchangeRow::unclosed),
            Some(1)
        );
    }

    /// An `Err` is an answer, and a different one from a `Reply`. A plane that
    /// folded them together could not tell a queryable that is slow from one
    /// that is failing.
    #[test]
    fn an_err_answer_is_counted_apart_from_a_reply() {
        let t = correlate(&[
            (
                true,
                Some(0),
                request_query(2, sender_space(0, Some("q/err"))),
            ),
            (
                false,
                Some(7),
                response_err(2, sender_space(0, Some("q/err"))),
            ),
            (false, Some(9), response_final(2)),
        ]);
        assert_eq!(t.responses(), (0, 1));
        let row = t.row("q/err").expect("row");
        assert_eq!((row.replies, row.errs), (0, 1));
        assert_eq!(
            row.first_reply.mean_ms(),
            Some(7),
            "an Err is what the querier waited for"
        );
    }

    /// The row is named by the DECLARED keyexpr, resolved through the same
    /// two-space rule R311y613 built for throughput — including the `M=0`
    /// reference, which a single-space participant must refuse.
    #[test]
    fn a_declared_alias_names_the_exchange_row() {
        let t = correlate(&[
            // B declares id 4 = "sensors/**" in B's own space.
            (false, Some(0), declare_kexpr(4, "sensors/**")),
            // A queries it. Travelling A→B with M=0, the id names the
            // RECEIVER's space, which is B's — the shape zenoh emits.
            (true, Some(100), request_query(5, receiver_space(4, None))),
            (false, Some(160), response_final(5)),
        ]);
        assert_eq!(t.gaps().unattributed_requests, 0);
        let row = t
            .row("sensors/**")
            .expect("the alias resolved against B's space");
        assert_eq!(row.requests, 1);
        assert_eq!(row.completion.mean_ms(), Some(60));
    }

    /// An id no space has bound is NOT attributed to a keyexpr — and the
    /// exchange is still correlated and still timed, because a latency is a
    /// fact about two packets whether or not anyone can name the topic.
    #[test]
    fn an_unresolvable_request_keyexpr_is_timed_but_unattributed() {
        let t = correlate(&[
            (true, Some(10), request_query(6, sender_space(99, None))),
            (false, Some(35), response_final(6)),
        ]);
        assert_eq!(t.gaps().unattributed_requests, 1);
        assert!(t.rows().is_empty(), "no row to put it in");
        assert_eq!(t.completed(), 1);
        assert_eq!(
            t.totals().1.mean_ms(),
            Some(25),
            "the total still holds the measurement"
        );
    }

    /// R2512 (open-debt item 713) — the COMPLEMENT of the guard above: an alias
    /// this capture DID see bound, on the other link of the same session.
    ///
    /// Above, id 99 was bound by nobody, so filing the exchange as unattributed
    /// is true and the latency is kept anyway. Here `id 7 -> demo/temp` went out
    /// two packets earlier on the session's OTHER link, and a walk that takes
    /// one list to its end before starting the next had not read it yet.
    ///
    /// This plane loses more to that than a blank field. `ExchangeRow.keyexpr`
    /// is a `String`, not an `Option`, so an unattributed request gets NO ROW AT
    /// ALL: the topic's request count, its reply counts and both of its latency
    /// distributions are absent from the table rather than merely unnamed. A
    /// reader asking "how does `demo/temp` respond" is answered by silence about
    /// a capture that measured it.
    ///
    /// `requests()` is asserted first as anti-vacuity: an undecodable fixture
    /// would otherwise read as an unattributed one, which is the mis-attribution
    /// R2510 nearly made one plane over.
    #[test]
    fn a_request_is_filed_under_a_keyexpr_its_sibling_link_bound() {
        let t = exchanges(
            &crate::agg::tests::multilink_session_declaring_on_the_later_link_carrying(
                request_query(5, sender_space(7, None)),
            ),
        );

        assert_eq!(t.requests(), 1, "the aliased request was read at all");
        assert_eq!(
            t.gaps().unattributed_requests,
            0,
            "the sibling link bound this alias BEFORE the request went out"
        );
        let row = t
            .row("demo/temp")
            .expect("so the exchange is filed under the topic the session named");
        assert_eq!(row.requests, 1);
    }

    /// Slowest first, and an UNMEASURED row sorts last rather than first: an
    /// exchange nobody could time is not a fast one.
    #[test]
    fn the_rows_are_ordered_slowest_first() {
        let t = correlate(&[
            (
                true,
                Some(0),
                request_query(1, sender_space(0, Some("fast"))),
            ),
            (false, Some(5), response_final(1)),
            (
                true,
                Some(0),
                request_query(2, sender_space(0, Some("slow"))),
            ),
            (false, Some(500), response_final(2)),
            (
                true,
                None,
                request_query(3, sender_space(0, Some("untimed"))),
            ),
            (false, None, response_final(3)),
        ]);
        let order: Vec<&str> = t.rows().iter().map(|r| r.keyexpr.as_str()).collect();
        assert_eq!(order, ["slow", "fast", "untimed"]);
    }

    /// A merge of two tables gives what one table over both captures gives.
    /// True only because [`LatencySamples`] keeps a SUM and a COUNT: a running
    /// mean cannot be merged without weights, and averaging two means is the
    /// classic way to get a number that is nobody's measurement.
    #[test]
    fn merging_two_tables_equals_one_table_over_both() {
        let left = one_query();
        let right = alloc::vec![
            (
                true,
                Some(9_000),
                request_query(11, sender_space(0, Some("demo/**")))
            ),
            (false, Some(9_400), response_final(11)),
        ];

        let mut merged = correlate(&left);
        merged.merge(&correlate(&right));

        let mut both = left;
        both.extend(right);
        let single = correlate(&both);

        let (m, s) = (
            merged.row("demo/**").expect("merged row"),
            single.row("demo/**").expect("single row"),
        );
        assert_eq!(m.requests, s.requests);
        assert_eq!(m.completed, s.completed);
        assert_eq!(m.completion.count(), s.completion.count());
        assert_eq!(m.completion.total_ms(), s.completion.total_ms());
        assert_eq!(m.completion.mean_ms(), s.completion.mean_ms());
        assert_eq!(m.completion.mean_ms(), Some(225), "(50 + 400) / 2");
        assert_eq!(merged.completed(), single.completed());
    }

    /// The read-loss half, on the rule the throughput plane follows: a batch
    /// this plane could not walk makes its rows INCOMPLETE, and the reader has
    /// to be able to see that.
    #[test]
    fn a_batch_this_plane_could_not_walk_is_reported_not_swallowed() {
        // MID 0x0F is in no network dispatch arm, so the walk absorbs the rest
        // of the batch and halts — with the ResponseFinal behind it.
        let mut record = alloc::vec![0x0Fu8, 0x00, 0x00];
        record.extend_from_slice(&response_final(4));
        let t = correlate(&[
            (
                true,
                Some(0),
                request_query(4, sender_space(0, Some("halted"))),
            ),
            (false, Some(50), record),
        ]);
        assert_eq!(t.unread().halted_batches, 1);
        assert!(t.unread().unparsed_bytes > 0);
        assert_eq!(
            t.completed(),
            0,
            "the close was behind the halt and is not invented"
        );
        assert_eq!(t.unclosed(), 1);
    }

    // R311y618 (§1.1q) — the selector reaches this plane. The rule under test
    // is that the REQUEST is judged and the exchange follows it.

    fn correlate_where(
        records: &[(bool, Option<u64>, Vec<u8>)],
        selector: &str,
    ) -> (ExchangeTable, ExchangeTable) {
        let d = dissect(records);
        let filter = crate::filter::Filter::parse(selector).expect("the selector must compile");
        (exchanges_where(&d, &filter), exchanges(&d))
    }

    /// Two exchanges on two topics, one of them stamped slower.
    fn two_topics() -> Vec<(bool, Option<u64>, Vec<u8>)> {
        alloc::vec![
            (
                true,
                Some(1_000),
                request_query(1, sender_space(0, Some("demo/a")))
            ),
            (false, Some(1_010), response_final(1)),
            (
                true,
                Some(2_000),
                request_query(2, sender_space(0, Some("demo/b")))
            ),
            (false, Some(2_500), response_final(2)),
        ]
    }

    /// ANTI-VACUITY, and the invariant the whole design rests on: the identity
    /// filter is the unfiltered path. Every assertion below would be
    /// uninteresting if the filtered walk were a different walk.
    #[test]
    fn the_identity_filter_is_the_unfiltered_exchange_plane() {
        let (filtered, plain) = correlate_where(&two_topics(), "");
        assert_eq!(filtered.requests(), plain.requests());
        assert_eq!(filtered.completed(), plain.completed());
        assert_eq!(filtered.totals().1.mean_ms(), plain.totals().1.mean_ms());
        assert_eq!(filtered.rows().len(), plain.rows().len());
        assert_eq!(
            filtered.selection(),
            crate::filter::Selection {
                matched: 2,
                rejected: 0,
                undecided: 0
            }
        );
    }

    /// The narrowing itself: one topic's exchange survives, and the LATENCY
    /// follows it — the mean is the surviving exchange's, not the average of
    /// both, which is what proves the reply was admitted with its request.
    #[test]
    fn a_selector_narrows_the_plane_and_the_latency_follows_the_request() {
        let (t, plain) = correlate_where(&two_topics(), "key == demo/b");
        assert_eq!(plain.totals().1.mean_ms(), Some(255), "the control");
        assert_eq!(t.requests(), 1);
        assert_eq!(t.completed(), 1);
        assert_eq!(
            t.totals().1.mean_ms(),
            Some(500),
            "the slow exchange's own interval, not a blend"
        );
        assert_eq!(t.rows().len(), 1);
        assert_eq!(t.rows()[0].keyexpr, "demo/b");
        assert_eq!(
            t.selection(),
            crate::filter::Selection {
                matched: 1,
                rejected: 1,
                undecided: 0
            }
        );
    }

    /// THE RULE, stated as a test: the responses to a request the selector did
    /// not admit are dropped in SILENCE. They are not orphans — that counter
    /// means the capture began mid-query — and the exchange is not unclosed.
    ///
    /// The control leg matters as much as the assertion: the same table still
    /// reports a real orphan, so `orphan_responses == 0` here is a decision and
    /// not a counter that stopped working.
    #[test]
    fn the_responses_to_a_rejected_request_are_not_orphans() {
        // BOTH answering arms must be driven, and the first draft of this test
        // drove only one: `two_topics` closes with a bare `ResponseFinal`, so
        // deleting the suppression check from the `Response` arm changed
        // nothing and the test still passed. The rejected exchange below
        // carries a REPLY as well as its close.
        let mut records = two_topics();
        records.insert(
            3,
            (
                false,
                Some(2_100),
                response_reply(2, sender_space(0, Some("demo/b")), b"answer"),
            ),
        );
        // A genuine orphan: a close for a request this capture never saw.
        records.push((false, Some(3_000), response_final(9)));
        let (t, plain) = correlate_where(&records, "key == demo/a");
        assert_eq!(
            plain.gaps().orphan_responses,
            1,
            "the control: one real orphan is in this capture"
        );
        assert_eq!(t.requests(), 1);
        assert_eq!(
            t.gaps().orphan_responses,
            1,
            "the REAL orphan survives the selector, and the rejected exchange's \
             own close did not join it"
        );
        assert_eq!(
            t.unclosed(),
            0,
            "a rejected exchange is not an unclosed one"
        );
    }

    /// A rejected request that never closes leaves nothing behind either — the
    /// end-of-flow sweep counts only exchanges the selector admitted.
    #[test]
    fn a_rejected_request_that_never_closes_is_not_unclosed() {
        let (t, plain) = correlate_where(
            &alloc::vec![(
                true,
                Some(10),
                request_query(3, sender_space(0, Some("noise/x")))
            )],
            "key == demo/a",
        );
        assert_eq!(
            plain.unclosed(),
            1,
            "the control: unfiltered it is unclosed"
        );
        assert_eq!(t.unclosed(), 0);
        assert_eq!(t.selection().rejected, 1);
    }

    /// An id no space bound makes a `key` term UNDECIDABLE, not false. The
    /// exchange leaves the rows, and it leaves `unattributed_requests` too:
    /// that gap qualifies the rows a reader is looking at, and a record the
    /// reader is not being shown must not add to it.
    #[test]
    fn an_unresolvable_request_keyexpr_is_undecided_rather_than_rejected() {
        let (t, plain) = correlate_where(
            &alloc::vec![
                (true, Some(10), request_query(6, sender_space(99, None))),
                (false, Some(35), response_final(6)),
            ],
            "key == demo/a",
        );
        assert_eq!(
            plain.gaps().unattributed_requests,
            1,
            "the control: unfiltered the request is counted and unattributed"
        );
        assert_eq!(
            t.selection(),
            crate::filter::Selection {
                matched: 0,
                rejected: 0,
                undecided: 1
            },
            "undecided, which is not the same answer as rejected"
        );
        assert_eq!(t.requests(), 0);
        assert_eq!(t.gaps().unattributed_requests, 0);
    }

    /// A term over something a `Request` carries that is NOT its keyexpr, to
    /// show the view is the shared one: `kind == query` admits a query and the
    /// direction term admits only the asker's side.
    #[test]
    fn the_exchange_view_answers_kind_and_direction_terms() {
        let (kinds, _) = correlate_where(&two_topics(), "kind == query");
        assert_eq!(kinds.requests(), 2, "both requests are queries");
        let (dels, _) = correlate_where(&two_topics(), "kind == del");
        assert_eq!(dels.requests(), 0);
        assert_eq!(dels.selection().rejected, 2);
        let (asker, _) = correlate_where(&two_topics(), "dir == a");
        assert_eq!(asker.requests(), 2, "every request travelled A to B");
        let (other, _) = correlate_where(&two_topics(), "dir == b");
        assert_eq!(other.requests(), 0);
    }

    // R311y620 (§1.4k) — the two fields the R311y618 selector work left
    // undriven on this plane, each on its own page for the reason the
    // throughput plane's four are separate: a page carrying several terms is
    // satisfied by any one of them and gates none.

    /// A `bytes` term, against requests whose payloads differ.
    ///
    /// Both requests are on ONE keyexpr and are the same kind, so nothing but
    /// the size can be doing the narrowing.
    #[test]
    fn the_exchange_view_answers_a_bytes_term_off_the_wire() {
        let records = alloc::vec![
            (
                true,
                Some(1_000),
                request_put(1, sender_space(0, Some("sized/topic")), &[0u8; 10])
            ),
            (false, Some(1_010), response_final(1)),
            (
                true,
                Some(2_000),
                request_put(2, sender_space(0, Some("sized/topic")), &[0u8; 100])
            ),
            (false, Some(2_010), response_final(2)),
        ];

        let (heavy, plain) = correlate_where(&records, "bytes > 50");
        assert_eq!(plain.requests(), 2, "the control: unfiltered both are seen");
        assert_eq!(heavy.requests(), 1, "only the 100-byte put");
        assert_eq!(heavy.selection().rejected, 1);
        assert_eq!(heavy.unclosed(), 0, "and the admitted one still closed");

        // The complementary term, so a view reporting a constant size cannot
        // satisfy the assertions above.
        let (light, _) = correlate_where(&records, "bytes < 50");
        assert_eq!(light.requests(), 1);
        assert_eq!(light.selection().rejected, 1);
    }

    /// A `value` term, judged on the REQUEST's payload as kept since the
    /// request went past and read at the close. Two puts and a valued query say
    /// `alpha` and `bravo`; a bare query has no payload at all and is
    /// undecided, so the three answers come from three different requests.
    #[test]
    fn the_exchange_view_answers_a_value_term_off_the_requests_payload() {
        let topic = || sender_space(0, Some("v/topic"));
        let records = alloc::vec![
            (true, Some(1_000), request_put(1, topic(), b"alpha")),
            (false, Some(1_010), response_final(1)),
            (true, Some(2_000), request_put(2, topic(), b"bravo")),
            (false, Some(2_010), response_final(2)),
            (
                true,
                Some(3_000),
                crate::agg::tests::request_query_valued(3, topic(), Some(b"alpha"))
            ),
            (false, Some(3_010), response_final(3)),
            (true, Some(4_000), request_query(4, topic())),
            (false, Some(4_010), response_final(4)),
        ];

        let (alpha, plain) = correlate_where(&records, r#"value contains "alp""#);
        assert_eq!(plain.requests(), 4, "the control: unfiltered all are seen");
        assert_eq!(
            alpha.selection(),
            crate::filter::Selection {
                matched: 2,
                rejected: 1,
                undecided: 1
            }
        );
        assert_eq!(alpha.requests(), 2);
        assert_eq!(alpha.unclosed(), 0, "and the admitted ones still closed");

        let (bravo, _) = correlate_where(&records, r#"value == "bravo""#);
        assert_eq!(bravo.requests(), 1);
        // Nothing else asks for the payload, so nothing keeps it: a selector
        // without a `value` term judges the same exchanges it always did.
        let (kinds, _) = correlate_where(&records, "kind == put");
        assert_eq!(kinds.requests(), 2);
    }

    /// A `time` term, judged on the REQUEST — which is this plane's rule from
    /// R311y618, and the reason the term needs its own page here rather than
    /// inheriting the throughput plane's.
    ///
    /// The responses are stamped LATER than the window deliberately: an
    /// exchange follows the request that opened it, so a plane that judged the
    /// response instead would admit the pair the term excludes.
    #[test]
    fn the_exchange_view_answers_a_time_term_off_the_wire() {
        let (early, plain) = correlate_where(&two_topics(), "time < 1500");
        assert_eq!(plain.requests(), 2, "the control: two exchanges in all");
        assert_eq!(early.requests(), 1, "the one asked at 1000");
        assert_eq!(early.selection().rejected, 1);
        assert_eq!(early.selection().undecided, 0, "both stamps were carried");

        let (late, _) = correlate_where(&two_topics(), "time >= 1500");
        assert_eq!(late.requests(), 1, "and the one asked at 2000");
        assert_eq!(late.selection().rejected, 1);
    }

    /// A request the capture could not time leaves a `time` term undecided.
    ///
    /// Without this the test above is free: a plane that read `0` for a missing
    /// instant would answer every `time <` term with a confident yes, and a
    /// reader would take "the whole capture happened before 1500" off a source
    /// that never said when anything happened.
    #[test]
    fn an_unclocked_request_leaves_a_time_term_undecided() {
        let records = alloc::vec![
            (
                true,
                None,
                request_query(1, sender_space(0, Some("dark/topic")))
            ),
            (false, None, response_final(1)),
        ];

        let (asked, plain) = correlate_where(&records, "time < 1500");
        assert_eq!(plain.requests(), 1, "the control: the exchange is there");
        assert_eq!(
            asked.selection(),
            crate::filter::Selection {
                matched: 0,
                rejected: 0,
                undecided: 1
            },
            "a question the capture cannot answer is not a Yes either"
        );
        assert_eq!(asked.requests(), 0);
        assert_eq!(asked.unclosed(), 0, "an unjudged exchange is not unclosed");
    }

    /// Merging carries the selection, so a consumer folding two captures under
    /// one selector still sees how much of the pair went unjudged.
    #[test]
    fn merging_carries_the_selection() {
        let (a, _) = correlate_where(&two_topics(), "key == demo/a");
        let (b, _) = correlate_where(&two_topics(), "key == demo/a");
        let mut merged = a.clone();
        merged.merge(&b);
        assert_eq!(merged.selection().matched, 2);
        assert_eq!(merged.selection().rejected, 2);
    }

    // R311y636 (§1.1v) — the OUTCOME axis, end to end. Every case below goes in
    // as packet bytes and comes out as a table, so what is under test is the
    // wiring from the correlator's close through the view into the verdict, not
    // a `RecordView` a test built by hand.

    /// Four exchanges whose only interesting difference is how they turned out.
    ///
    /// Every one of them is a `Query` from A on its own keyexpr, so no
    /// request-time term separates them and a selector that picked the right
    /// one can only have done it on the outcome.
    fn four_outcomes() -> Vec<(bool, Option<u64>, Vec<u8>)> {
        alloc::vec![
            // Answered quickly, closed.
            (
                true,
                Some(1_000),
                request_query(1, sender_space(0, Some("demo/fast")))
            ),
            (
                false,
                Some(1_010),
                response_reply(1, sender_space(0, Some("demo/fast")), b"x")
            ),
            (false, Some(1_020), response_final(1)),
            // Answered slowly, closed.
            (
                true,
                Some(2_000),
                request_query(2, sender_space(0, Some("demo/slow")))
            ),
            (
                false,
                Some(2_400),
                response_reply(2, sender_space(0, Some("demo/slow")), b"x")
            ),
            (false, Some(2_450), response_final(2)),
            // Closed with NOTHING in it — the empty query answer.
            (
                true,
                Some(3_000),
                request_query(3, sender_space(0, Some("demo/silent")))
            ),
            (false, Some(3_005), response_final(3)),
            // Never closed at all.
            (
                true,
                Some(4_000),
                request_query(4, sender_space(0, Some("demo/hung")))
            ),
        ]
    }

    /// ANTI-VACUITY for the four: unfiltered, the plane really does see four
    /// distinct outcomes. Without this leg every selector below could be
    /// picking from a fixture that only ever held one exchange.
    #[test]
    fn the_four_outcomes_fixture_really_carries_four_different_outcomes() {
        let t = correlate(&four_outcomes());
        assert_eq!(t.requests(), 4);
        assert_eq!(t.completed(), 3);
        assert_eq!(t.unclosed(), 1);
        assert_eq!(t.responses(), (2, 0));
        assert_eq!(
            t.row("demo/fast").expect("row").first_reply.mean_ms(),
            Some(10)
        );
        assert_eq!(
            t.row("demo/slow").expect("row").first_reply.mean_ms(),
            Some(400)
        );
        assert!(t.row("demo/silent").expect("row").first_reply.is_empty());
        assert_eq!(t.row("demo/hung").expect("row").completed, 0);
    }

    /// §1.1v, the first shape the debt named: *which exchanges took longer than
    /// 100ms*. No request-time term can express it — the four requests differ
    /// only in their keyexpr, and the reader does not know which keyexpr was
    /// slow, which is why they asked.
    #[test]
    fn a_first_reply_term_picks_the_slow_exchange_out_of_four() {
        let (t, plain) = correlate_where(&four_outcomes(), "first_reply > 100");
        assert_eq!(
            plain.requests(),
            4,
            "the control: all four are in the capture"
        );
        assert_eq!(t.requests(), 1);
        assert_eq!(t.rows().len(), 1);
        assert_eq!(t.rows()[0].keyexpr, "demo/slow");
        assert_eq!(t.totals().0.mean_ms(), Some(400));
        assert_eq!(
            t.selection(),
            crate::filter::Selection {
                matched: 1,
                // `demo/fast` is decidably not slow; `demo/silent` and
                // `demo/hung` have no first-reply interval to compare, and
                // being told that is the point.
                rejected: 1,
                undecided: 2,
            }
        );
    }

    /// §1.1v, the second shape: *which exchanges went unanswered*. Both the
    /// closed-but-empty one and the one that never closed qualify, and the
    /// conjunction with `closed` separates them — which is the proof that the
    /// two outcome fields are independent axes rather than one restated.
    #[test]
    fn a_replies_term_picks_the_exchanges_nothing_answered() {
        let (t, _) = correlate_where(&four_outcomes(), "replies == 0");
        let mut named: Vec<&str> = t.rows().iter().map(|r| r.keyexpr.as_str()).collect();
        named.sort_unstable();
        assert_eq!(named, ["demo/hung", "demo/silent"]);

        let (closed, _) = correlate_where(&four_outcomes(), "replies == 0 and closed == yes");
        assert_eq!(closed.rows().len(), 1);
        assert_eq!(closed.rows()[0].keyexpr, "demo/silent");
        assert_eq!(closed.completed(), 1);
        assert_eq!(closed.unclosed(), 0);
    }

    /// The END-OF-FLOW sweep judges rather than counts: an exchange that never
    /// closed is a complete OBSERVATION, so `closed == no` selects it and
    /// `closed == yes` does not.
    ///
    /// This is the leg that fails if the sweep goes back to adding `open.len()`
    /// to `unclosed` without asking the filter.
    #[test]
    fn the_exchange_that_never_closed_is_judged_and_not_merely_counted() {
        let (hung, plain) = correlate_where(&four_outcomes(), "closed == no");
        assert_eq!(plain.unclosed(), 1, "the control");
        assert_eq!(hung.requests(), 1);
        assert_eq!(hung.unclosed(), 1);
        assert_eq!(hung.completed(), 0);
        assert_eq!(hung.rows().len(), 1);
        assert_eq!(hung.rows()[0].keyexpr, "demo/hung");

        let (settled, _) = correlate_where(&four_outcomes(), "closed == yes");
        assert_eq!(settled.completed(), 3);
        assert_eq!(
            settled.unclosed(),
            0,
            "the unclosed exchange was REJECTED, not counted"
        );
    }

    /// An exchange the outcome selector rejects leaves no trace, exactly as a
    /// request-time rejection leaves none: not in the totals, not in the rows,
    /// not in the latency samples, and not in the gaps.
    #[test]
    fn an_outcome_rejection_leaves_no_trace_in_the_totals() {
        let (t, plain) = correlate_where(&four_outcomes(), "completion < 100");
        assert_eq!(plain.completed(), 3, "the control");
        // `demo/fast` (20ms) and `demo/silent` (5ms) survive; `demo/slow`
        // (450ms) is rejected and `demo/hung` has no completion at all.
        assert_eq!(t.completed(), 2);
        assert_eq!(t.responses(), (1, 0), "only the fast exchange's reply");
        assert_eq!(t.totals().1.max_ms(), Some(20));
        assert!(t.row("demo/slow").is_none());
        assert!(t.row("demo/hung").is_none());
        assert!(t.gaps().is_clean(), "unexpected gaps: {:?}", t.gaps());
    }

    /// R311y636 — a `time` term still means the REQUEST's instant after the
    /// verdict moved to the close. Driven at a boundary that separates the two:
    /// `demo/slow` is requested at 2000 and closed at 2450, so a `time < 2400`
    /// window admits it under the request reading and rejects it under the
    /// close reading.
    #[test]
    fn moving_the_verdict_to_the_close_did_not_move_what_time_means() {
        let (t, _) = correlate_where(&four_outcomes(), "time >= 2000 and time < 2400");
        assert_eq!(t.requests(), 1);
        assert_eq!(t.rows()[0].keyexpr, "demo/slow");
    }

    /// The honest-degradation leg, wired: the same selector pointed at the
    /// THROUGHPUT plane, which correlates nothing, reports every record
    /// undecided instead of an empty table.
    ///
    /// The control is what makes it a claim — a request-time selector over the
    /// same records decides them all, so `undecided` here is this plane saying
    /// "not my question" rather than a filter that stopped working.
    #[test]
    fn the_throughput_plane_reports_an_outcome_term_as_undecided_not_empty() {
        let d = dissect(&four_outcomes());
        let outcome = crate::filter::Filter::parse("replies == 0").expect("parses");
        let table = crate::agg::aggregate_where(&d, &outcome);
        let selection = table.selection();
        assert_eq!(selection.matched, 0);
        assert_eq!(selection.rejected, 0);
        assert!(
            selection.undecided > 0 && selection.undecided == selection.seen(),
            "every record must be undecided, got {selection:?}"
        );
        assert!(!selection.is_decisive());

        let request_time = crate::filter::Filter::parse("kind == query").expect("parses");
        let control = crate::agg::aggregate_where(&d, &request_time).selection();
        assert!(
            control.is_decisive() && control.matched > 0,
            "the control: this plane decides a request-time term, got {control:?}"
        );
    }
}
