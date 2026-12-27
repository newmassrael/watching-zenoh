// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y613 (§1.1f) — the first AGGREGATION plane: per-keyexpr throughput.
//!
//! Every layer below this one answers a question about ONE message. A reader
//! asking "which keyexpr is this capture actually carrying, and how much" had
//! to write the fold itself, and the fold is not the easy part — resolving a
//! wire keyexpr is, and the crate had no home for it.
//!
//! ## Why the observer can resolve what a participant cannot
//!
//! A keyexpr id means nothing on its own: it indexes the id space of whoever
//! DECLARED it, and the `M` bit picks the space. A participant holds ONE of the
//! two tables — the peer's — so [`wz_session_core::wireexpr_resolve`] answers
//! `None` for an `M=0` reference rather than reading it out of the wrong space,
//! and that refusal is correct there (R311y604).
//!
//! An observer is in a different position, and it is the whole reason this
//! module can exist: it sees BOTH directions, so it can build BOTH spaces and
//! the `M` bit becomes a routing decision rather than a refusal.
//!
//! | travelling | `M` | names | resolved against |
//! |---|---|---|---|
//! | A→B | 1 (`WireexprLocal`) | the sender's space | A's table |
//! | A→B | 0 (`WireexprNonlocal`) | the receiver's space | B's table |
//! | either | — | `id == 0`: the suffix IS the keyexpr | no table |
//!
//! zenoh reaches the `M=0` row constantly rather than theoretically: when it
//! renders a keyexpr for a face it PREFERS the id the peer declared and stamps
//! it `Mapping::Receiver` (`dispatcher/resource.rs:625`). A capture of any
//! session where both sides declare is therefore full of references a
//! single-space resolver must refuse.
//!
//! ## What is never guessed
//!
//! A reference this table cannot resolve is COUNTED AND NAMED
//! ([`crate::agg::ThroughputTable::unresolved`]), never attributed to a keyexpr. Both sides
//! number their mappings from 1, so a wrong-space or stale read very likely
//! FINDS an entry and produces a confident, wrong row — which is worse than a
//! missing one, because a total that is quietly wrong is indistinguishable from
//! a total that is right.
//!
//! ## One pass, in capture order
//!
//! Declarations are absorbed as they travel and references resolve against the
//! table AS OF that moment. A second pass would resolve more references and
//! would be wrong to: ids are UNDECLARED and reused, so a late binding applied
//! backwards attributes traffic to a keyexpr that was not what the id meant
//! when the bytes went past. A reference that precedes its declaration is what
//! a capture started mid-session looks like, and it belongs in
//! [`crate::agg::ThroughputTable::unresolved`] rather than in a row.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;

#[cfg(feature = "network-codecs")]
use wz_session_core::held_list::HeldList;
use wz_session_core::network_message::{BatchParse, NetworkMessage};
use wz_session_core::passive::{Carried, Direction, PassiveFrame};

use wz_codecs::wireexpr::{WireexprOwnedVariant, WireexprStorage};
use wz_session_core::wire::parts::WireexprOwnedVariant as WireKeyexpr;

use crate::filter::{Content, Filter, RecordKind, RecordView, Selection, Truth};
use crate::key_place::KeyPlace;
use crate::list_moves::ListMoves;

/// What one keyexpr carried, on one side of one flow.
///
/// Counts and bytes are kept apart because they answer different questions: a
/// keyexpr with 10 000 empty Puts and one with a single 4 MiB Put are both
/// "traffic", and a plane that folded them into one number could not tell a
/// chatty control topic from a bulk one.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct KeyexprCounts {
    /// `Push` / `Request` carrying a `MsgPut`.
    pub puts: usize,
    /// `Push` / `Request` carrying a `MsgDel`.
    pub dels: usize,
    /// `Request` carrying a `Query`.
    pub queries: usize,
    /// `Response` carrying a `Reply`.
    pub replies: usize,
    /// `Response` carrying an `Err`.
    pub errs: usize,
    /// Application bytes carried under this keyexpr — the payload of every
    /// `MsgPut` and `Err` above.
    ///
    /// The payload BYTES PRESENT, not the VLE length the sender declared: a
    /// truncated or lying record must not be able to inflate a total, and the
    /// two disagreeing is itself a decode error the codec already reports.
    ///
    /// A `Query`'s parameters are deliberately NOT counted here. They are a
    /// selector, not data, and folding them in would make a busy query topic
    /// read as though it were publishing.
    ///
    /// R311y637 (§1.1w) — this total is SHORT by an unknown amount whenever
    /// [`Self::unsized_payloads`] is non-zero. Read the two together.
    pub payload_bytes: u64,
    /// R311y637 (§1.1w) — records attributed here that CARRY a payload this
    /// build cannot size.
    ///
    /// Two cases, and every one of them reaches this counter through
    /// `Self::record_payload` rather than by assigning the byte total
    /// directly, so a third cannot arrive by writing a number the way the two
    /// below each once did:
    ///
    /// 1. A `Query` whose value rides the
    ///    [`QUERY_BODY`](wz_session_core::ext_header::body_ext_id::QUERY_BODY)
    ///    ext. The ext body is `encoding` followed by `payload`
    ///    (`zenoh-protocol-1.5.0/src/zenoh/mod.rs:205-210`), and this decoder
    ///    models it as one opaque ZBUF, so the application half of it cannot be
    ///    separated out. The bytes are REAL and their count is unknown.
    /// 2. R311y639 (§4.30) — a `MsgPut` or `Err` whose chain carries the
    ///    [`SHM`](wz_session_core::ext_header::body_ext_id::SHM) marker. That
    ///    marker means the payload slot holds a DESCRIPTOR and the data never
    ///    traversed the network at all, so no length on this wire is the
    ///    application's. Worse than a descriptor's own size being reported: the
    ///    marker also switches the field's FRAMING from `len || bytes` to a
    ///    slice sequence (`zenoh-codec-1.5.0/src/core/zbuf.rs:131-158`,
    ///    `Zenoh080Sliced`), so the figure this decoder had been reporting was
    ///    the SLICE COUNT — typically `1` — presented as a byte total.
    ///
    /// A record with NO such ext is not counted here: it carries what it
    /// carries, its number is a measurement, and conflating the two would make
    /// the honest zero unreadable — which is the whole defect this field exists
    /// to end.
    ///
    /// R311y646 (§4.34) — the SUM of the two fields below, kept because
    /// `payload_is_complete` and every existing reader ask exactly this
    /// question. Which of the two it was is the new answer, not a replacement.
    pub unsized_payloads: usize,
    /// R311y646 (§4.34) — records whose payload bytes are NOT IN THIS CAPTURE.
    ///
    /// The SHM case: the payload slot holds a descriptor and the data went
    /// through shared memory, so no number on this wire is the application's and
    /// none ever will be. A reader wanting those bytes needs a different capture
    /// point, not a better decoder.
    pub payloads_elsewhere: usize,
    /// R311y646 (§4.34) — records whose payload bytes ARE in this capture and
    /// could not be separated from what precedes them.
    ///
    /// The unresolvable-`Query`-body case: the ext holds `encoding` then the
    /// payload, and a body whose length prefix disagrees with the bytes behind
    /// it is not measured from its own claim. The distinction from
    /// [`Self::payloads_elsewhere`] is what a reader can DO about it — these
    /// bytes are in the file, and [`Self::unresolved_at_most_bytes`] bounds them.
    pub payloads_unresolved: usize,
    /// R311y646 (§4.28) — an UPPER BOUND on the application bytes the
    /// [`Self::payloads_unresolved`] records hold, read off the wire.
    ///
    /// NOT a measurement and never folded into [`Self::payload_bytes`]: it is
    /// what the enclosing ext could hold at most, so the true figure is this or
    /// less. Zero when there are no such records — and also the honest answer
    /// for a record whose enclosing bytes bound it at zero.
    ///
    /// The two totals answer different halves of one question: `payload_bytes`
    /// is a FLOOR on the application bytes this capture carried and
    /// `payload_bytes + unresolved_at_most_bytes` is a CEILING. Before this the
    /// reader had the floor and a count of records standing between it and any
    /// ceiling at all.
    pub unresolved_at_most_bytes: u64,
}

/// R311y646 (§4.28 / §4.34) — what one record's application payload amounts to,
/// as [`KeyexprCounts::record_payload`] is told it.
///
/// Three arms and not an `Option`, because "unknown" was two facts wearing one
/// name. R311y639 introduced the `Option` to stop a carrier reporting a
/// confident number for bytes it could not size; what it could not express is
/// that one of those carriers has NOTHING to measure here at any resolution
/// (the bytes went through shared memory) while the other has bytes present in
/// this very capture and merely no separation — and the wire says how many they
/// are at most.
#[cfg(feature = "network-codecs")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PayloadSize {
    /// `n` application bytes, measured.
    Measured(u64),
    /// The bytes did not traverse this network at all.
    Elsewhere,
    /// The bytes are here and unseparated; they number `at_most` or fewer.
    Unresolved { at_most: u64 },
}

/// The words are the field document's, so they exist where it does.
#[cfg(all(feature = "network-codecs", feature = "dissect"))]
impl PayloadSize {
    /// The word the field document's `size_verdict` writes for this arm.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Measured(_) => "measured",
            Self::Elsewhere => "elsewhere",
            Self::Unresolved { .. } => "unresolved",
        }
    }

    /// The next arm, so the walk visits every one without a list.
    ///
    /// `#[cfg(test)]` with its caller: the vocabulary gate is the only consumer.
    #[cfg(test)]
    fn next(self) -> Option<Self> {
        Some(match self {
            Self::Measured(_) => Self::Elsewhere,
            Self::Elsewhere => Self::Unresolved { at_most: 0 },
            Self::Unresolved { .. } => return None,
        })
    }

    /// Every word [`Self::name`] can return, WALKED rather than written down.
    #[cfg(test)]
    pub(crate) fn names() -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut cur = Some(Self::Measured(0));
        while let Some(v) = cur {
            out.push(v.name());
            cur = v.next();
        }
        out
    }
}

impl KeyexprCounts {
    /// Every record attributed to this keyexpr, whatever kind.
    pub fn messages(&self) -> usize {
        self.puts + self.dels + self.queries + self.replies + self.errs
    }

    /// `true` when nothing at all landed here.
    pub fn is_empty(&self) -> bool {
        self.messages() == 0 && self.payload_bytes == 0
    }

    /// R311y637 (§1.1w) — `true` when [`Self::payload_bytes`] is the whole
    /// answer for this row rather than a floor.
    pub fn payload_is_complete(&self) -> bool {
        self.unsized_payloads == 0
    }

    /// R311y639 (§4.30) — the ONE door a payload measurement enters by.
    ///
    /// `Some(n)`: this record's slot held `n` application bytes, and that is a
    /// MEASUREMENT. `None`: the slot held something real whose size is not on
    /// this wire, so there is no number to add and the record is counted as the
    /// admission it is.
    ///
    /// It exists because the alternative had already failed twice in the same
    /// shape. Both R311y637's query value and this round's SHM descriptor were
    /// carriers whose payload is not the field it looks like, and both reached
    /// the totals as `counts.payload_bytes = <field>.len()` — a plain
    /// assignment that cannot express "unknown", so the arm that wrote it had
    /// no way to say so even had its author noticed. A third carrier arriving
    /// through this method must supply an `Option`, which is the question
    /// asked at the only moment the answer is available.
    ///
    /// Gated exactly as [`classify`]'s carrier arms are: with `network-codecs`
    /// off there is no arm left that can name a payload, so the door leads
    /// nowhere and an ungated one would be dead code the no-default lane fails
    /// on rather than a wider reach.
    /// R311y646 (§4.34) — the parameter is a [`PayloadSize`] and no longer an
    /// `Option`, so a carrier that cannot measure its payload must still say
    /// WHICH of the two unmeasurable states it is in and, where the bytes are
    /// present, what bounds them.
    #[cfg(feature = "network-codecs")]
    fn record_payload(&mut self, size: PayloadSize) {
        match size {
            PayloadSize::Measured(n) => self.payload_bytes += n,
            PayloadSize::Elsewhere => {
                self.unsized_payloads += 1;
                self.payloads_elsewhere += 1;
            }
            PayloadSize::Unresolved { at_most } => {
                self.unsized_payloads += 1;
                self.payloads_unresolved += 1;
                self.unresolved_at_most_bytes += at_most;
            }
        }
    }

    /// R311y869 — `pub(crate)`, so [`crate::interest`] sums a declaration's
    /// covered rows through the SAME addition every row already uses. The
    /// alternative is a second spelling of "how these counts add", which is a
    /// second chance for one of them to forget a field the next round adds.
    pub(crate) fn add(&mut self, other: &KeyexprCounts) {
        self.puts += other.puts;
        self.dels += other.dels;
        self.queries += other.queries;
        self.replies += other.replies;
        self.errs += other.errs;
        self.payload_bytes += other.payload_bytes;
        self.unsized_payloads += other.unsized_payloads;
        self.payloads_elsewhere += other.payloads_elsewhere;
        self.payloads_unresolved += other.payloads_unresolved;
        self.unresolved_at_most_bytes += other.unresolved_at_most_bytes;
    }
}

/// R311y642 (§1.1t) — one node of the keyexpr hierarchy, with the totals of
/// everything at or beneath it.
///
/// Built by [`ThroughputTable::subtrees`]. The root names the empty prefix and
/// carries the whole capture, so a consumer walking down from it never has to
/// special-case "no common prefix".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyexprSubtree {
    /// The full prefix this node names — `robot/1` for the node holding
    /// `robot/1/pose` and `robot/1/twist`. Empty at the root.
    pub prefix: String,
    /// Every record at or beneath this node.
    pub totals: KeyexprCounts,
    /// How many LITERAL keyexprs fold into it.
    ///
    /// The field that makes a node's weight readable: `rows == 1` is a leaf
    /// wearing a prefix's name and says nothing a row did not, while a heavy
    /// node with many rows is exactly the finding the flat list cannot show.
    pub rows: usize,
    /// Ordered as [`ThroughputTable::rows`] is: heaviest first, then by record
    /// count, then by prefix.
    pub children: Vec<KeyexprSubtree>,
}

impl KeyexprSubtree {
    fn new(prefix: String) -> Self {
        Self {
            prefix,
            totals: KeyexprCounts::default(),
            rows: 0,
            children: Vec::new(),
        }
    }

    /// Add one literal keyexpr's totals along its whole path from the root.
    ///
    /// Split on `/` and on nothing else. A zenoh keyexpr's separator is the one
    /// this crate resolves suffixes with, and inventing a second notion of
    /// "part of a key" here is how a rollup starts disagreeing with the rows it
    /// was folded from.
    fn insert(&mut self, keyexpr: &str, totals: &KeyexprCounts) {
        self.totals.add(totals);
        self.rows += 1;
        let Some((head, tail)) = split_segment(keyexpr) else {
            return;
        };
        let prefix = if self.prefix.is_empty() {
            head.to_string()
        } else {
            alloc::format!("{}/{}", self.prefix, head)
        };
        let child = match self.children.iter().position(|c| c.prefix == prefix) {
            Some(i) => &mut self.children[i],
            None => {
                self.children.push(KeyexprSubtree::new(prefix));
                self.children.last_mut().expect("just pushed")
            }
        };
        match tail {
            Some(rest) => child.insert(rest, totals),
            None => {
                child.totals.add(totals);
                child.rows += 1;
            }
        }
    }

    fn sort(&mut self) {
        self.children.sort_by(|a, b| {
            b.totals
                .payload_bytes
                .cmp(&a.totals.payload_bytes)
                .then_with(|| b.totals.messages().cmp(&a.totals.messages()))
                .then_with(|| a.prefix.cmp(&b.prefix))
        });
        for c in &mut self.children {
            c.sort();
        }
    }

    /// The heaviest node that stands for MORE THAN ONE literal keyexpr.
    ///
    /// The one line a reader of the flat ranking is missing: a node with a
    /// single row is a row they can already see, and the deepest such node is
    /// the most specific true statement about where the traffic is. `None` when
    /// every key in the capture is its own subtree, which is the honest answer
    /// for a flat key space rather than a root node dressed up as a finding.
    pub fn heaviest_shared(&self) -> Option<&KeyexprSubtree> {
        let mut best: Option<&KeyexprSubtree> = None;
        let mut stack = alloc::vec![self];
        while let Some(node) = stack.pop() {
            if !node.prefix.is_empty() && node.rows > 1 {
                let better = match best {
                    None => true,
                    Some(b) => {
                        (node.totals.payload_bytes, node.prefix.len())
                            > (b.totals.payload_bytes, b.prefix.len())
                    }
                };
                if better {
                    best = Some(node);
                }
            }
            for c in &node.children {
                stack.push(c);
            }
        }
        best
    }
}

/// `("robot", Some("1/pose"))` for `robot/1/pose`, `("pose", None)` for the
/// last segment, `None` for an empty key.
fn split_segment(keyexpr: &str) -> Option<(&str, Option<&str>)> {
    if keyexpr.is_empty() {
        return None;
    }
    Some(match keyexpr.split_once('/') {
        Some((head, rest)) => (head, Some(rest)),
        None => (keyexpr, None),
    })
}

/// R2123 (open-debt item 453) — one coordinate space's extent inside a row,
/// and how many of the row's records are in it.
///
/// `records` is what makes the set of these an ANSWER rather than a longer
/// way of saying "partial": the counts sum to the row's own message total, so
/// a reader can see that the interval they were given covers three records of
/// four hundred without having to trust the word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnchorInterval {
    /// Which coordinate space this extent is in, as a document spells it.
    pub anchors: crate::AnchorSpace,
    /// Lowest anchor seen in this space for this row.
    pub first: usize,
    /// Highest anchor seen in this space for this row.
    pub last: usize,
    /// Records of this row that landed in this space.
    pub records: usize,
    /// The internal token this extent belongs to.
    ///
    /// `pub(crate)` for [`KeyexprAggregate::space`]'s reason: it is a small integer
    /// with no meaning outside this crate's walk, and what a document gets is
    /// the KIND beside it.
    pub(crate) token: usize,
}

/// One resolved keyexpr's row in the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyexprAggregate {
    /// The literal keyexpr, after alias resolution.
    pub keyexpr: String,
    /// Indexed by [`Direction`] — `[A→B, B→A]`.
    ///
    /// Kept split rather than summed because the direction is the difference
    /// between a publisher and a subscriber, and a per-keyexpr view that hid it
    /// could not tell which end of the capture is producing.
    pub per_direction: [KeyexprCounts; 2],
    /// Capture anchor of the first record attributed here, and of the last.
    /// A packet index on a datagram flow and a stream offset on a stream one —
    /// whatever [`PassiveFrame::stream_offset`] carries for that link.
    ///
    /// R311y918 — the pair is an interval in ONE coordinate space, named by
    /// [`crate::AnchorSpace`], and [`Self::anchors_exact`] says whether every
    /// record in this row is in that space.
    pub first_anchor: usize,
    /// See [`Self::first_anchor`].
    pub last_anchor: usize,
    /// R311y918 (open-debt item 270's prerequisite) — `true` when every record
    /// folded here shares the coordinate space [`Self::first_anchor`] is in, so
    /// the pair covers all of them.
    ///
    /// # Why this exists, and what `false` means
    ///
    /// A row is keyed on the keyexpr ALONE, so it folds records from every flow
    /// and both directions. An anchor is a byte offset absolute within ONE
    /// direction of one stream, or a packet index — see [`crate::AnchorSpace`].
    /// Before this field the pair was updated from whichever record arrived,
    /// and a row carrying one keyexpr on both directions of a TCP flow reported
    /// the interval `[419, 0]`: not a span, and not anything.
    ///
    /// So the pair now belongs to the FIRST space that contributed and records
    /// from another space do not move it. `false` says other spaces also landed
    /// here, which makes the interval a statement about part of the row rather
    /// than a wrong statement about all of it. The name follows
    #[cfg_attr(
        feature = "network-codecs",
        doc = "[`crate::interest::Coverage::unclaimed_exact`], which draws the same"
    )]
    #[cfg_attr(
        not(feature = "network-codecs"),
        doc = "`interest::Coverage::unclaimed_exact` (the interest plane, with \
               `network-codecs`), which draws the same"
    )]
    /// line between an answer and a partial one.
    pub anchors_exact: bool,
    /// R311y919 (open-debt item 452) — WHICH coordinate space
    /// [`Self::first_anchor`] is in, so the pair is readable at all.
    ///
    /// R311y918 made the pair internally consistent and left it unlabelled on
    /// both surfaces, which means a reader still cannot tell a byte offset from
    /// a packet index. The field layer has named its own since R311y855; this
    /// is the same word, from [`crate::AnchorSpace::name`].
    pub anchors: crate::AnchorSpace,
    /// R2123 (open-debt item 453) — ONE INTERVAL PER COORDINATE SPACE THAT
    /// CONTRIBUTED, so "partial" stops being the whole answer.
    ///
    /// [`Self::anchors_exact`] says the pair covers part of the row. It does
    /// not say how much is outside it, or where that part lives, and a reader
    /// who cannot tell one stray record from a thousand cannot decide what to
    /// do next. R311y918 made the pair honest by refusing to absorb foreign
    /// anchors; this is where the absorbed-and-then-discarded ones went.
    ///
    /// One entry per space TOKEN and not per [`crate::AnchorSpace`] kind. Two
    /// directions of one stream are two spaces wearing one name, and merging
    /// them by kind would rebuild the `[419, 0]` interval this whole axis
    /// exists to stop reporting.
    ///
    /// Ordered by first appearance, so entry zero is the interval
    /// [`Self::first_anchor`] and [`Self::last_anchor`] repeat. Those two stay
    /// for the consumer that already reads them.
    pub anchor_intervals: Vec<AnchorInterval>,
    /// The space token [`Self::first_anchor`] is in, as composed by
    /// [`ThroughputTable::observe_frame_where`].
    ///
    /// Round 2019 (item 270) — `pub(crate)`, and the doc that stood here is
    /// what changed. It read "a consumer that needed to compare two rows'
    /// spaces would be asking a question this crate has not answered yet", and
    /// item 270 is exactly that question: a declaration's `declared_at` and a
    /// row's `first_anchor` can only be compared if they count the same thing,
    /// and this token is what says whether they do.
    ///
    /// Still not `pub`. It is an internal identity — a small integer with no
    /// meaning outside this crate's walk — and what a DOCUMENT gets is
    /// [`Self::anchors`], the kind, plus the verdicts the interest plane
    /// derives from comparing tokens.
    pub(crate) space: usize,
}

impl KeyexprAggregate {
    /// Both directions summed.
    pub fn totals(&self) -> KeyexprCounts {
        let mut t = self.per_direction[0];
        t.add(&self.per_direction[1]);
        t
    }
}

/// R311y646 (§4.28 / §4.34) — the two reasons a payload went unmeasured, and
/// the bound on the half that is still in the capture.
///
/// One struct rather than three accessors, because the three numbers are only
/// meaningful together: `at_most_bytes` bounds `unresolved` records and says
/// nothing whatever about `elsewhere` ones, and a reader handed the bound alone
/// would have no way to know which population it covered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UnmeasuredPayloads {
    /// Records whose payload bytes never traversed this network (SHM).
    pub elsewhere: usize,
    /// Records whose payload bytes are in the capture and unseparated.
    pub unresolved: usize,
    /// Upper bound on the application bytes those `unresolved` records hold.
    pub at_most_bytes: u64,
}

impl UnmeasuredPayloads {
    /// `true` when every payload was measured, so the totals beside this are
    /// the whole answer rather than a floor.
    pub fn is_empty(&self) -> bool {
        self.elsewhere == 0 && self.unresolved == 0
    }
}

/// A wire reference this table refused to resolve, and how often it appeared.
///
/// Carried rather than counted in one lump, for the reason
/// [`crate::SkippedPacket`] is carried: "41 unresolved references" is not
/// actionable, and an id plus the space it named says whether the capture
/// started mid-session (one id, many references) or whether a declaration was
/// lost (many ids).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnresolvedAlias {
    /// WHOSE space the reference named, after the `M` bit was applied to the
    /// direction it travelled — not the direction it travelled in.
    pub space: Direction,
    /// The id that space had no binding for.
    pub id: u64,
    /// How many records referenced it.
    pub references: usize,
    /// R2457 (open-debt item 702) — WHICH of the two failures this was.
    ///
    /// Part of the row's IDENTITY and not a decoration: the same id in the same
    /// space can be missed on a flow whose session is known and on one whose
    /// session is not, and folding those into one row would report a count with
    /// two meanings. See [`UnresolvedCause`] for what a reader does with each.
    pub cause: UnresolvedCause,
    /// The capture-global packet of the FIRST reference that missed, as the
    /// walk's [`KeyexprSpaces::at_row`] stood; `0` for a walk that sets none.
    pub first_reference_packet: usize,
    /// The packet of the first declaration of this id in this space that went
    /// past AFTER that reference, `None` while none did: a use seen before its
    /// declaration, which a session over two links shows when a reference on
    /// one overtakes the declaration on the other (census revision 27). The
    /// reference stays unresolved, because a declaration does not name a
    /// reference that came before it.
    pub declared_at_packet: Option<usize>,
    /// The owner of the space the id missed in, so a later declaration in that
    /// space can be matched to it whichever link it travelled.
    owner: SpaceOwner,
}

/// Which slot of a per-direction pair a [`Direction`] reads.
///
/// R2757 (open debt 790) — ONE spelling, and it is `pub(crate)` for that
/// reason rather than for a caller's convenience. `crate::filter` carried a
/// byte-for-byte copy of this function until this round, which made the
/// convention two facts that happened to agree. What they index is every
/// per-direction pair this crate builds — [`SpaceOwner`] pairs,
/// [`crate::node::SessionGrouping`]'s zids, a row's `per_direction` — and
/// `SessionGrouping::of` already names what a disagreement would do: resolve
/// every reference against the PEER's table. A rule with that consequence
/// should not be written down twice.
pub(crate) fn dir_index(d: Direction) -> usize {
    match d {
        Direction::A => 0,
        Direction::B => 1,
    }
}

/// R311y645 (§1.1n / §4.37 / §4.38) — a record's byte offset within the FRAMING
/// UNIT that carried it, or `None` when the capture holds no such coordinate.
///
/// THE ONE PLACE THIS IS COMPOSED, for the reason R311y639 made
/// `record_payload` one statement: the three planes each build their own
/// [`RecordView`] and each used to write `span.map(..).unwrap_or(0)` by hand.
/// Three copies of a coordinate is three chances for one of them to keep saying
/// `0` where the answer is "there is no offset", and a fabricated zero is
/// indistinguishable from the front of a unit.
///
/// Two absences fold into the same `None`, and both are real:
/// [`PassiveFrame::batch_offset`] is `None` when the batch's bytes were never on
/// the wire in that form, and `span` is `None` when the walk did not record
/// where this record stood.
///
/// THREE coordinates are added and each is measured by whoever owns it: where
/// the transport message stands in its unit, where the payload starts inside
/// that message, and where the record starts inside that payload. Dropping any
/// one of them still yields a plausible number, which is exactly why the two
/// tests below drive a fixture where all three differ.
pub(crate) fn record_unit_offset(
    frame: &PassiveFrame,
    span: Option<(usize, usize)>,
) -> Option<u64> {
    let batch_offset = frame.batch_offset?;
    let (record_offset, _) = span?;
    Some((frame.unit_offset + batch_offset + record_offset) as u64)
}

/// R2457 (open-debt item 702) — WHOSE keyexpr id space a side's declarations
/// land in.
///
/// # Why this is not a `Direction`
///
/// A keyexpr id is minted by a SESSION and is a fact about that session, but a
/// capture hands out FLOWS. The two coincide only while a session has one link.
/// Under `transport/unicast/max_links: 2` a `DeclKexpr` goes out on whichever
/// link was dialled first and the data that uses the alias may go out on the
/// second, so a table keyed by the flow's own direction holds the declaration
/// in one instance and the reference in another and resolves neither.
///
/// The two variants are the two states a passive observer can be in, and
/// keeping them apart is what lets [`UnresolvedAlias::cause`] say which one a
/// failed lookup was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SpaceOwner {
    /// One SIDE of a session this capture NAMED, shared by every link of it.
    ///
    /// The token is an index handed out by `crate::node::SessionGrouping`,
    /// which mints one per `(session, node)` pair. Two sessions therefore never
    /// share a token however their ids collide — the property the per-flow rule
    /// was protecting, kept.
    Session(usize),
    /// One side of ONE flow, for a flow whose session this capture cannot name.
    ///
    /// The conservative fallback, and the ONLY behaviour before R2457. A
    /// capture that joined a session already in progress has no handshake to
    /// read, so `crate::node::NodeCensus` records no link for the flow and
    /// nothing can say which session it belongs to. Resolution then reaches
    /// exactly as far as it did before — the flow's own declarations and no
    /// others — and a reference it misses is reported as
    /// [`UnresolvedCause::NoSession`] rather than as a missing declaration,
    /// because a sibling link outside this grouping may be holding the very
    /// `DeclKexpr` that would have bound it.
    Flow {
        /// The list's index in `crate::Dissection::message_lists`.
        list: usize,
        /// `dir_index` of the direction. Not a [`Direction`], which is not
        /// `Ord` and so cannot key the map these tokens key.
        side: usize,
    },
}

/// R2457 (open-debt item 702) — WHY a wire reference did not resolve.
///
/// The distinction a consumer asked for by name, and the reason it is not one
/// `unresolved` count: folded together, "this capture started mid-session" and
/// "a declaration is genuinely missing" are the same number, and a reader
/// chasing the second when it has the first searches a capture that never held
/// the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UnresolvedCause {
    /// The session is NAMED and nothing on it ever declared this id.
    ///
    /// Every link of the session that this capture holds was folded into one
    /// space, so the alias is genuinely absent here: either the `DeclKexpr`
    /// predates the capture, or it was in a batch this build could not read
    /// (which [`ThroughputGaps`] counts), or the sender referenced an id it
    /// never minted.
    NoDeclaration,
    /// NO SESSION is known for the flow this reference travelled on.
    ///
    /// The flow never showed a two-sided handshake, so it stands alone under
    /// [`SpaceOwner::Flow`] and a sibling link of the same session — if there
    /// is one — is a separate space this observer cannot join it to. The
    /// declaration may well be in the capture, one flow over.
    NoSession,
    /// The name was LET GO OF, or may have been.
    ///
    /// Rows that are gone declared keys this reader had not taken, and what they
    /// declared is kept no more, to stay inside the byte ceiling
    /// ([`crate::DissectionLimits::stream_bytes_total`]). The id may have been one of
    /// them, and may name another key than the last this reader knows of it. Or its
    /// key is written after an id of which that is so.
    LetGo,
}

impl UnresolvedCause {
    /// The word an emitted document carries. A closed set, declared to
    /// [`crate::doc_revision`] so a consumer can switch on it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::NoDeclaration => "no_declaration",
            Self::NoSession => "no_session",
            Self::LetGo => "declaration_let_go",
        }
    }

    /// Every word [`Self::name`] can return, WALKED rather than written down.
    ///
    /// The shape `crate::AnchorSpace::names` sets, and for its reason: `cause`
    /// is a key a consumer SWITCHES on, so the census document declares its
    /// vocabulary per revision and that declaration is joined to this walk. A
    /// third cause added later is forced at `cargo build` rather than at
    /// review.
    pub fn names() -> alloc::vec::Vec<&'static str> {
        let mut out = alloc::vec::Vec::new();
        let mut cur = Some(Self::NoDeclaration);
        while let Some(v) = cur {
            out.push(v.name());
            cur = v.next();
        }
        out
    }

    /// The next cause, so the walk above visits every arm without a list.
    fn next(self) -> Option<Self> {
        Some(match self {
            Self::NoDeclaration => Self::NoSession,
            Self::NoSession => Self::LetGo,
            Self::LetGo => return None,
        })
    }
}

/// The keyexpr id spaces a walk resolves against.
///
/// Public because a consumer walking frames itself — a live tap, a replay —
/// needs the same resolution without adopting [`ThroughputTable`]'s counters.
///
/// # R2457 (open-debt item 702) — one instance spans the CAPTURE, not one flow
///
/// It used to be `[BTreeMap<u64, String>; 2]`, one instance built per flow, and
/// that made the unit of an id space the FLOW. The unit is the SESSION: see
/// [`SpaceOwner`] for what a `max_links: 2` session does to a per-flow table.
///
/// So the tables are keyed by owner and the instance is created ONCE by the
/// driver, which calls [`Self::enter_flow`] before each list to say which owner
/// each direction of THAT list belongs to. Every link of one session names the
/// same two owners and folds into one pair of tables; two sessions name
/// different owners and stay apart.
///
/// [`Self::new`] leaves it in the state a single-flow caller wants — two
/// anonymous [`SpaceOwner::Flow`] sides — so a live tap or a replay that never
/// calls `enter_flow` behaves exactly as it did before this change.
///
/// What a declaration makes an id name from there on. A name is shared with the copies
/// of the history and with the list that keeps what its gone rows declared
/// ([`crate::taken_ids`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IdWord {
    Key(Arc<str>),
    /// None: it was withdrawn, or is written after an id that names none.
    NoKey,
    /// A key that is not known: it is written after an id whose name was let go of.
    LetGo,
}

/// What one keyexpr id did over a capture, in the order it went past ([`KeyPlace`]).
#[derive(Debug, Default, Clone)]
struct BindingHistory(Vec<(KeyPlace, IdWord)>);

impl BindingHistory {
    /// Put what happened to the id at `at` after everything that happened up to
    /// there, and say whether the history grew by it beyond one entry. A walk in
    /// capture order appends; a declaration of a row that is gone goes where that
    /// row stood.
    fn put(&mut self, at: KeyPlace, binding: IdWord) -> bool {
        let place = self.0.partition_point(|(anchor, _)| *anchor <= at);
        let before = place.checked_sub(1).map(|last| &self.0[last]);
        if before.is_some_and(|(anchor, held)| *anchor == at && *held == binding) {
            return false;
        }
        self.0.insert(place, (at, binding));
        self.0.len() > 1
    }

    /// Name the lists as `moves` says they stand now, and put what happened in one
    /// packet in the order they stand in.
    fn relist(&mut self, moves: &ListMoves) {
        for (at, _) in &mut self.0 {
            *at = at.relisted(moves);
        }
        self.0.sort_by_key(|(at, _)| *at);
    }

    /// Keep what the id names now and what it named wherever `reads(from, to)`
    /// says a record between the two places is still read, and say how many entries
    /// that is beyond one. A stretch nobody reads at is said to name NOTHING, and
    /// not left to the binding before it: a row found there after all is then
    /// unresolved, where it would have been given another time's key.
    fn forget_unread(&mut self, reads: impl Fn(KeyPlace, KeyPlace) -> bool) -> usize {
        let mut kept: Vec<(KeyPlace, IdWord)> = Vec::new();
        let mut entries = core::mem::take(&mut self.0).into_iter().peekable();
        while let Some((anchor, binding)) = entries.next() {
            let ends = entries.peek().map(|(next, _)| *next);
            if ends == Some(anchor) {
                continue;
            }
            let binding = match ends.is_none_or(|ends| reads(anchor, ends)) {
                true => binding,
                false => IdWord::NoKey,
            };
            // Nothing before the first entry, and nothing after nothing, is said already.
            let nothing = |word: &IdWord| *word == IdWord::NoKey;
            if !nothing(&binding) || kept.last().is_some_and(|(_, held)| !nothing(held)) {
                kept.push((anchor, binding));
            }
        }
        self.0 = kept;
        self.0.len().saturating_sub(1)
    }

    /// What the id was bound to at `at`, and since where: the last thing that
    /// happened to it up to there.
    fn at(&self, at: KeyPlace) -> Option<(KeyPlace, &IdWord)> {
        let after = self.0.partition_point(|(anchor, _)| *anchor <= at);
        let (since, binding) = &self.0[after.checked_sub(1)?];
        Some((*since, binding))
    }
}

/// Where in the capture the messages held read key ids: the rows of the lists each
/// id space is read by, and for a stream with a message still to be read,
/// everything from where that one stands. What a table that outlives the rows it
/// was made from keeps its bindings for ([`KeyexprSpaces::forget_unread`]).
pub(crate) struct IdReaders {
    /// The lists each space is read by.
    lists: BTreeMap<SpaceOwner, Vec<usize>>,
    /// The packet and the produced-index of each row held, ascending, by its list.
    rows: Vec<Vec<(usize, u64)>>,
    from: BTreeMap<SpaceOwner, crate::OrderKey>,
}

impl IdReaders {
    /// Of the messages `d` holds, their lists' spaces named by `grouping`.
    pub(crate) fn of(d: &crate::Dissection, grouping: &crate::node::SessionGrouping) -> Self {
        let mut rows: Vec<Vec<(usize, u64)>> = Vec::new();
        for (packet, list, produced) in d.message_frames_in_capture_order().rows() {
            if rows.len() <= list {
                rows.resize_with(list + 1, Vec::new);
            }
            rows[list].push((packet, produced));
        }
        let mut lists: BTreeMap<SpaceOwner, Vec<usize>> = BTreeMap::new();
        for (list, _) in rows.iter().enumerate().filter(|(_, rows)| !rows.is_empty()) {
            for owner in grouping.owners(list) {
                lists.entry(owner).or_default().push(list);
            }
        }
        let mut from: BTreeMap<SpaceOwner, crate::OrderKey> = BTreeMap::new();
        for place in d.unread_places() {
            for owner in grouping.owners(place.1) {
                let first = from.entry(owner).or_insert(place);
                *first = place.min(*first);
            }
        }
        Self { lists, rows, from }
    }

    /// Whether `owner`'s ids are read by a record between the places `from` and
    /// `to`.
    fn read(&self, owner: SpaceOwner, from: KeyPlace, to: KeyPlace) -> bool {
        let unread = self.from.get(&owner).copied();
        unread.is_some_and(|unread| KeyPlace::before_row(unread) < to)
            || self.lists.get(&owner).into_iter().flatten().any(|&list| {
                let rows = &self.rows[list];
                let next = rows.partition_point(|&(packet, produced)| {
                    KeyPlace::after_row((packet, list, produced)) < from
                });
                rows.get(next).is_some_and(|&(packet, produced)| {
                    KeyPlace::before_row((packet, list, produced)) < to
                })
            })
    }
}

/// The bindings an id may have had before the one it has, over every id, past
/// which a table is asked to give up the ones no held row reads: below it a pass
/// over what is held costs more than the bindings do.
pub(crate) const SUPERSEDED_FLOOR: usize = 256;

/// What an id names where it is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdName<'a> {
    Key(&'a str),
    NoKey,
    /// Not known: what it was may have been let go of
    /// ([`crate::taken_ids::TakenIds::let_go`]).
    LetGo,
}

/// What a list keeps of the key ids its gone rows declared, for a reader of the
/// lists ([`KeyexprSpaces::take_in`]).
pub(crate) struct GoneIds<'a> {
    /// Whose ids the two directions of the list declare.
    pub(crate) owners: [SpaceOwner; 2],
    /// Where the list stands among the lists.
    pub(crate) list: usize,
    pub(crate) taken: &'a crate::taken_ids::TakenIds,
    /// Where in the list the reader stood, for one that had read some of it.
    pub(crate) mark: Option<&'a crate::ListMark>,
}

/// A declaration of a row that is gone whose key is written after another id, for a
/// reader that has not come to where it stood ([`KeyexprSpaces::reach`]).
#[derive(Debug, Clone)]
struct WrittenAfter {
    /// Where it reads what the other id names.
    at: KeyPlace,
    owners: [SpaceOwner; 2],
    direction: Direction,
    id: u64,
    base: u64,
    suffix: Arc<str>,
}

#[derive(Debug, Default, Clone)]
pub struct KeyexprSpaces {
    /// The table of ids DECLARED by each owner.
    ///
    /// A map and not an array: the owners are not two, they are two per session
    /// plus two per unattributable flow, and only the walk knows how many that
    /// is.
    /// R2513 (open-debt item 713) — each id's BINDING HISTORY, not its current
    /// binding: `(anchor, Some(literal))` is a bind and `(anchor, None)` an
    /// undeclare, in the order they went past.
    ///
    /// # Why a history and not a value
    ///
    /// This module's rule is "one pass, in capture order", and its point is that
    /// a declaration must not name a reference that came BEFORE it — ids are
    /// undeclared and reused, so a late binding applied backwards attributes
    /// traffic to a keyexpr that was not what the id meant when the bytes went
    /// past. A single value gets that rule from the WALK: whoever folds last
    /// wins. That works for a fold, which can walk in capture order, and not for
    /// a RENDERER, whose rows have to come out grouped by flow.
    ///
    /// With the anchor beside each binding the rule stops depending on the walk.
    /// A reader absorbs in any order and asks for the binding in effect AT its
    /// own anchor, and the answer is the same one a capture-ordered fold would
    /// have had. That is what lets `crate::fields_json` and `wz-analyze`'s
    /// listings — five call sites of ONE resolver — resolve correctly while
    /// still rendering flow by flow.
    ///
    /// ⚠ A driver that never says where it is leaves every anchor at the end of the
    /// first packet, and then "the last binding up to there" is simply the last one
    /// pushed, which is exactly the value a map would have held.
    tables: BTreeMap<SpaceOwner, BTreeMap<u64, BindingHistory>>,
    /// Which owner each [`Direction`] of the CURRENT list belongs to, as
    /// [`Self::enter_flow`] last set it.
    sides: [Option<SpaceOwner>; 2],
    /// WHERE IN THE CAPTURE the reader currently is, as [`Self::at_row`],
    /// [`Self::at_record`] or [`Self::at_packet`] last set it. Both an absorb and a
    /// resolve are taken at this point.
    at: KeyPlace,
    /// The key ids a DECLARATION fixed (`crate::payload::formats::DeclarationKind::KeyBinding`):
    /// id to key expression, for a sender that never declares its ids on the
    /// wire.
    ///
    /// Kept apart from `tables` and consulted only through
    /// [`Self::fixed_binding`], never by [`Self::resolve_parts`]: the tables are
    /// what the WIRE said, and every plane that counts unresolved references
    /// counts what the wire did not say. A reader that applies a binding asks
    /// for it by name after the wire's answer was no, and says that it did.
    fixed: BTreeMap<u64, String>,
    /// How many bindings the histories hold beyond one for each id, and how many
    /// they held after they were last cut down.
    superseded: usize,
    superseded_after_forget: usize,
    /// The spaces of which declarations this reader never took were let go of, and
    /// the last packet of one: what an id was bound to up to there may be another
    /// key by then, and one bound nowhere may have been.
    let_go: BTreeMap<SpaceOwner, usize>,
    /// The declarations of gone rows the reader has not come to yet whose key is
    /// written after another id, in the order they stand in: a row still held may say
    /// what that id names, and is read on the way there.
    ahead: Vec<WrittenAfter>,
}

impl KeyexprSpaces {
    /// Name every space by what `moves` says its owner is named now.
    ///
    /// The tables are made again and not renamed where they stand: the sides of
    /// two sessions may change their order.
    pub(crate) fn relist(&mut self, moves: &ListMoves) {
        let Self {
            tables,
            sides,
            at,
            fixed: _,
            superseded: _,
            superseded_after_forget: _,
            let_go,
            ahead,
        } = self;
        *tables = core::mem::take(tables)
            .into_iter()
            .map(|(owner, table)| (moves.owner(owner), table))
            .collect();
        *let_go = core::mem::take(let_go)
            .into_iter()
            .map(|(owner, packet)| (moves.owner(owner), packet))
            .collect();
        for side in sides.iter_mut().flatten() {
            *side = moves.owner(*side);
        }
        if !moves.lists_stand() {
            *at = at.relisted(moves);
            for history in tables.values_mut().flat_map(BTreeMap::values_mut) {
                history.relist(moves);
            }
        }
        for made in ahead.iter_mut() {
            made.owners = made.owners.map(|owner| moves.owner(owner));
            made.at = made.at.relisted(moves);
        }
        ahead.sort_by_key(|made| made.at);
    }

    /// Take in what `lists` keep of the rows they hold no more, each declaration
    /// from the row that carried it on, and none a table already has from the
    /// row itself. A key written after another id is made when the reader comes to
    /// where that row stood.
    ///
    /// Where declarations this table's reader had not reached are kept no more, an
    /// id bound before them that no list names after its last gone row names none
    /// from here on: what it had named may have been withdrawn since.
    pub(crate) fn take_in(&mut self, lists: &[GoneIds<'_>]) {
        for list in lists {
            let reached = list.mark.map_or(0, |mark| mark.produced);
            if let Some(gone) = list.taken.let_go().filter(|gone| gone.produced > reached) {
                for owner in list.owners {
                    let packet = self.let_go.entry(owner).or_default();
                    *packet = gone.packet.max(*packet);
                }
            }
        }
        for unreached in lists {
            let left_out = unreached.taken.left_out();
            if unreached
                .mark
                .is_none_or(|mark| mark.produced >= left_out.produced)
            {
                continue;
            }
            for owner in unreached.owners {
                let named = |id: u64| {
                    lists.iter().any(|list| {
                        [Direction::A, Direction::B].into_iter().any(|side| {
                            list.owners[dir_index(side)] == owner && list.taken.names(side, id)
                        })
                    })
                };
                let Some(table) = self.tables.get_mut(&owner) else {
                    continue;
                };
                for (id, history) in table.iter_mut() {
                    let last = history.0.last().map(|(at, _)| *at);
                    if last.is_some_and(|at| at.packet() <= left_out.packet) && !named(*id) {
                        self.superseded -= history.0.len() - 1;
                        history.0.clear();
                    }
                }
            }
        }
        for GoneIds {
            owners,
            list,
            taken,
            mark,
        } in lists
        {
            let declared = taken.declarations_from(mark.map_or(0, |mark| mark.produced));
            // Those of one row stand in it one after another, as its records did.
            for row in declared.chunk_by(|one, next| one.produced == next.produced) {
                for (record, made) in row.iter().enumerate() {
                    if mark.is_some_and(|mark| mark.took(made.produced)) {
                        continue;
                    }
                    let row = KeyPlace::before_row((made.packet, *list, made.produced));
                    let at = row.at_record(record);
                    match &made.name {
                        Some(suffix) if made.base != 0 => self.ahead.push(WrittenAfter {
                            at,
                            owners: *owners,
                            direction: made.direction,
                            id: made.id,
                            base: made.base.into(),
                            suffix: suffix.clone(),
                        }),
                        name => {
                            let word = name.clone().map_or(IdWord::NoKey, IdWord::Key);
                            let owner = owners[dir_index(made.direction)];
                            self.bind(owner, made.id, at.after_record(), word);
                        }
                    }
                }
            }
        }
        self.ahead.sort_by_key(|made| made.at);
    }

    /// Come to `at`: every row before it that is held was read, so what the keys of
    /// gone rows up to there are written after is known, as far as anything says it.
    fn reach(&mut self, at: KeyPlace) {
        let passed = self.ahead.partition_point(|made| made.at <= at);
        if passed == 0 {
            return;
        }
        let ahead = self.ahead.split_off(passed);
        for made in core::mem::replace(&mut self.ahead, ahead) {
            let word = word_after(made.direction, made.base, &made.suffix, |space, id| {
                self.name_at(made.at, made.owners[dir_index(space)], id)
            });
            let owner = made.owners[dir_index(made.direction)];
            self.bind(owner, made.id, made.at.after_record(), word);
        }
    }

    /// Say what `owner`'s `id` names from `at` on. An id that was never bound names no
    /// key without a history that says so.
    fn bind(&mut self, owner: SpaceOwner, id: u64, at: KeyPlace, word: IdWord) {
        let history = match &word {
            IdWord::Key(_) | IdWord::LetGo => {
                self.tables.entry(owner).or_default().entry(id).or_default()
            }
            IdWord::NoKey => match self.tables.get_mut(&owner).and_then(|t| t.get_mut(&id)) {
                Some(history) => history,
                None => return,
            },
        };
        self.superseded += usize::from(history.put(at, word));
    }

    /// The bindings kept that others came after.
    #[cfg(all(test, feature = "network-codecs"))]
    pub(crate) fn superseded(&self) -> usize {
        self.superseded
    }

    /// Whether the bindings that others came after have doubled since they were
    /// last cut down, past a floor: what a reader that keeps the table while a
    /// ceiling takes the rows asks before it pays a pass over what is held.
    pub(crate) fn outgrown(&self) -> bool {
        self.superseded > 2 * self.superseded_after_forget + SUPERSEDED_FLOOR
    }

    /// Give up the bindings that no message held was read under, and the ids that
    /// name nothing now and named nothing for one: a sender that declares an id
    /// again and again would otherwise have every key it ever had kept. What an id
    /// names now stays, whoever declared it and however long ago.
    pub(crate) fn forget_unread(&mut self, readers: &IdReaders) {
        let mut superseded = 0;
        let mut written_after: BTreeMap<(SpaceOwner, u64), Vec<KeyPlace>> = BTreeMap::new();
        for made in &self.ahead {
            for owner in made.owners {
                let places = written_after.entry((owner, made.base)).or_default();
                places.push(made.at);
            }
        }
        for (owner, table) in &mut self.tables {
            table.retain(|id, history| {
                let after = written_after.get(&(*owner, *id));
                superseded += history.forget_unread(|from, to| {
                    let next = after.and_then(|places| {
                        places.get(places.partition_point(|place| *place < from))
                    });
                    readers.read(*owner, from, to) || next.is_some_and(|place| *place < to)
                });
                !history.0.is_empty()
            });
        }
        self.superseded = superseded;
        self.superseded_after_forget = superseded;
    }

    /// Two empty spaces, on an anonymous flow.
    ///
    /// The pre-R2457 behaviour exactly, and it is the right default for the
    /// callers that have one flow and no census: a live tap, a replay. A driver
    /// that HAS a session grouping calls [`Self::enter_flow`] instead of
    /// relying on this.
    ///
    /// ⚠ R2458 (open-debt item 703) struck `crate::fields_json` from that list,
    /// where it had been the example. It was the last production folder still
    /// building one instance per flow, so the field document rendered a
    /// `max_links: 2` session's second link with every reference unresolved
    /// while the census planes resolved the same bytes — the residue R2457 left
    /// when it closed the census half of item 702 and not this one.
    pub fn new() -> Self {
        Self::default()
    }

    /// R2457 (open-debt item 702) — BEGIN a list, saying whose spaces its two
    /// directions write into.
    ///
    /// Called once per list by the driver, before the fold. `owners` comes from
    /// `crate::node::SessionGrouping::owners`, which answers
    /// [`SpaceOwner::Session`] for a flow whose handshake this capture read and
    /// [`SpaceOwner::Flow`] for one it did not.
    ///
    /// # Why this is a call and not a constructor argument
    ///
    /// The tables have to SURVIVE the list boundary — that is the entire fix. A
    /// constructor taking the owners would be one instance per list again,
    /// which is one instance per flow under a different name.
    pub fn enter_flow(&mut self, owners: [SpaceOwner; 2]) {
        self.sides = [Some(owners[0]), Some(owners[1])];
    }

    /// Take the key ids a declaration text fixed, replacing any taken before.
    ///
    /// The ids apply to every space alike: a sender whose ids are fixed in
    /// advance uses one table for all of them, and the binding is a fact about
    /// the deployment rather than about one session.
    pub fn fix_key_ids<'k>(&mut self, bindings: impl IntoIterator<Item = (u64, &'k str)>) {
        self.fixed = bindings
            .into_iter()
            .map(|(id, keyexpr)| (id, keyexpr.to_string()))
            .collect();
    }

    /// The key ids a declaration fixed, with their key expressions.
    pub fn fixed_key_ids(&self) -> impl Iterator<Item = (u64, &str)> {
        self.fixed
            .iter()
            .map(|(id, keyexpr)| (*id, keyexpr.as_str()))
    }

    /// The key a FIXED id names, with `suffix` appended as
    /// [`Self::resolve_parts`] appends it; `None` when no declaration fixed
    /// `id`. Asked by a reader only after the wire's tables did not answer.
    pub fn fixed_binding(&self, id: u64, suffix: Option<&str>) -> Option<String> {
        let base = self.fixed.get(&id)?;
        let mut out = base.clone();
        if let Some(s) = suffix {
            out.push_str(s);
        }
        Some(out)
    }

    /// [`Self::resolve`], falling back to a fixed id when the wire's tables do
    /// not answer: `Ok` with the key and whether it came from a fixed id
    /// (`true`), or the wire's `Err` when neither answers.
    pub fn resolve_or_fixed<S: WireexprStorage>(
        &self,
        direction: Direction,
        body: &WireexprOwnedVariant<S>,
    ) -> Result<(String, bool), (Direction, u64)> {
        match self.resolve(direction, body) {
            Ok(keyexpr) => Ok((keyexpr, false)),
            Err(miss) => {
                let (id, suffix) = wz_session_core::wireexpr_resolve::id_and_suffix(body);
                match self.fixed_binding(wz_session_core::wire_id::peer_key(id), suffix) {
                    Some(keyexpr) => Ok((keyexpr, true)),
                    None => Err(miss),
                }
            }
        }
    }

    /// The owner of one direction of the current list.
    ///
    /// `Flow { list: 0, side }` before any [`Self::enter_flow`], which is what
    /// makes [`Self::new`] the single anonymous flow it documents.
    fn side(&self, space: Direction) -> SpaceOwner {
        let i = dir_index(space);
        self.sides[i].unwrap_or(SpaceOwner::Flow { list: 0, side: i })
    }

    /// R2457 (open-debt item 702) — why a lookup in `space` would fail.
    ///
    /// A name let go of is asked first, of the id: nothing the grouping knows says
    /// that one was. The rest is
    /// read off the OWNER and not off the tables: an empty table under a
    /// [`SpaceOwner::Session`] means the session declared nothing, which is
    /// [`UnresolvedCause::NoDeclaration`], while any table at all under a
    /// [`SpaceOwner::Flow`] leaves the sibling-link question open. The
    /// distinction is about what the GROUPING knows, never about what happens
    /// to be in a map.
    pub(crate) fn cause(&self, at: KeyPlace, space: Direction, id: u64) -> UnresolvedCause {
        let side = self.side(space);
        match side {
            _ if self.name_at(at, side, id) == IdName::LetGo => UnresolvedCause::LetGo,
            SpaceOwner::Session(_) => UnresolvedCause::NoDeclaration,
            SpaceOwner::Flow { .. } => UnresolvedCause::NoSession,
        }
    }

    /// Resolve one wire keyexpr seen travelling in `direction`.
    ///
    /// `Ok(literal)` when it resolved, `Err(alias)` naming the space and id
    /// when it did not. Never a lookup in the space the `M` bit did not name.
    pub fn resolve<S: WireexprStorage>(
        &self,
        direction: Direction,
        body: &WireexprOwnedVariant<S>,
    ) -> Result<String, (Direction, u64)> {
        // The variant tag IS the mapping bit (`wireexpr_resolve`'s rule): our
        // codec's `WireexprLocal` is `M=1` — the SENDER's space, which for a
        // record travelling in `direction` is `direction`'s own — and
        // `WireexprNonlocal` is `M=0`, the RECEIVER's, which is the peer's.
        let space = match body {
            WireexprOwnedVariant::WireexprLocal(_) => direction,
            WireexprOwnedVariant::WireexprNonlocal(_) => direction.peer(),
        };
        let (id, suffix) = wz_session_core::wireexpr_resolve::id_and_suffix(body);
        self.resolve_parts(
            self.at,
            space,
            wz_session_core::wire_id::peer_key(id),
            suffix,
        )
    }

    /// R2385 — resolve the keyexpr a `DeclKexpr` DECLARES, whose scope names a
    /// space the wire does not say.
    ///
    /// [`Self::resolve`] reads the space off the variant tag, which is the `M`
    /// bit for every message that HAS one. `D_KEXPR` has none: bit 6 of its
    /// header is Reserved
    /// (`commons/zenoh-protocol/src/network/declare.rs` @ `// pub const X: u8 = 1 << 6; // 0x40 Reserved`), so
    /// the tag on this one wireexpr is a decoder constant — pico's `remote`
    /// against zenoh's `Receiver`, opposite answers, neither ever emitted. The
    /// session plane's rule is
    /// `wz_session_core::wireexpr_resolve::resolve_declared_keyexpr`; this is
    /// the same rule over an observer's two flow-side tables, so a document
    /// cannot report a keyexpr the session would have resolved differently.
    ///
    /// `Err` names the DECLARER's space and id when nothing resolved, matching
    /// what [`Self::resolve`] reports for the same reference, and is also what
    /// an ambiguous scope yields: two candidate bases and no bit to choose.
    ///
    /// Taken from the PARTS a reader has, whether it holds a decoded message or a
    /// walked field tree.
    ///
    /// A field-tree reader derives the table of an ordinary key expression from
    /// the `mapping` node the walk records ([`Self::resolve_parts`]). A
    /// `DeclareKeyExpr` has no M bit, so its tree has no such node, and that is
    /// the reader's cue to come here instead: the rule is the one above, written
    /// once, so the row that carries a declaration cannot name a different key
    /// from the table the same declaration binds. `direction` is the declarer's.
    ///
    /// `at` is where the declaring record reads, as for [`Self::resolve_parts`].
    #[cfg(feature = "dissect")]
    pub(crate) fn resolve_declared_parts(
        &self,
        at: KeyPlace,
        direction: Direction,
        id: u64,
        suffix: Option<&str>,
    ) -> Result<String, (Direction, u64)> {
        declared_name(direction, id, suffix, |space, id| {
            self.name_at(at, self.side(space), id)
        })
    }

    /// R311y701 (PF2) — the same resolution, from the PARTS a reader has when
    /// it holds a walked field tree rather than a decoded message.
    ///
    /// `space` is the table the `M` bit named, already chosen by the caller —
    /// [`Self::resolve`] derives it from the codec variant, and a field-tree
    /// reader derives it from the `mapping` bit the walk records. Everything
    /// after that choice is one rule, in one place, because two copies of
    /// "prepend the base, then the suffix" is two chances to disagree about a
    /// keyexpr in a report whose whole output is keyexprs.
    ///
    /// `at` is where the reference stands: [`Self::here`], or a record of the row
    /// the reader stands at.
    pub(crate) fn resolve_parts(
        &self,
        at: KeyPlace,
        space: Direction,
        id: u64,
        suffix: Option<&str>,
    ) -> Result<String, (Direction, u64)> {
        if id == 0 {
            // No mapping named at all: the suffix IS the keyexpr, on either
            // arm, consulting no table. This is the overwhelming majority of
            // wire keyexprs and must not be routed through a space.
            return Ok(suffix.unwrap_or("").to_string());
        }
        // R2457 — the OWNER's table, which for a session is shared by every
        // link of it. `side` is what turns the direction of THIS list into the
        // owner that minted the id.
        match self.name_at(at, self.side(space), id) {
            IdName::Key(base) => {
                let mut out = base.to_string();
                if let Some(s) = suffix {
                    out.push_str(s);
                }
                Ok(out)
            }
            IdName::NoKey | IdName::LetGo => Err((space, id)),
        }
    }

    /// Absorb what the row at `row` declares, each declaration where its record
    /// stands, under the `owners` its list has, and stand at the row's end. THE step
    /// of every walk of a capture's rows, which are read against the table and never
    /// add to it themselves: a table two readers fill is two tables.
    ///
    /// A frame carrying no readable batch contributes nothing, which is the
    /// right answer rather than a silence: an undecompressible batch may well
    /// have held a declaration, and the ids that declaration would have bound
    /// stay unresolved — reported by whoever counts unresolved references,
    /// never guessed at here.
    pub(crate) fn absorb_row(
        &mut self,
        owners: [SpaceOwner; 2],
        row: crate::OrderKey,
        frame: &PassiveFrame,
    ) {
        self.enter_flow(owners);
        self.at = KeyPlace::before_row(row);
        self.reach(self.at);
        for (record, declare) in declares_in(frame) {
            self.at_record(record);
            self.absorb(frame.direction, declare);
        }
        self.at = KeyPlace::after_row(row);
    }

    /// Whether `frame` carries a `Declare`, which is what
    /// [`Self::absorb_row`] takes of one.
    #[cfg(feature = "dissect")]
    pub(crate) fn declares(frame: &PassiveFrame) -> bool {
        declares_in(frame).next().is_some()
    }

    /// Absorb one `Declare` travelling in `direction` into the DECLARER's
    /// space.
    ///
    /// A `DeclKexpr`'s own keyexpr may itself be aliased, so it is resolved
    /// against the tables as they stand before being bound — the composition
    /// rule `wireexpr_resolve::absorb_keyexpr_into` uses, through
    /// [`Self::resolve_declared_parts`]
    /// rather than [`Self::resolve`], because the D_KEXPR header carries no
    /// mapping bit for the arm to have come from
    /// (R2385). From an alias whose base does not resolve on, the id
    /// names NOTHING: a half-known prefix would make every later reference to it
    /// confidently wrong, and so would the key it had before; and so does an
    /// AMBIGUOUS one, which is why two disagreeing spaces bind nothing either.
    fn absorb(
        &mut self,
        direction: Direction,
        declare: &wz_codecs::declare::DeclareOwned<
            wz_session_core::transport_profile::TransportStorage,
        >,
    ) {
        if let Some((id, key)) = key_declared(declare) {
            let word = key.map_or(IdWord::NoKey, |(base, suffix)| {
                word_after(direction, base, suffix, |space, id| {
                    self.name_at(self.at, self.side(space), id)
                })
            });
            // R2457 — the sender's SESSION space where one is known, which is
            // what puts a declaration sent on link 1 in reach of a reference sent
            // on link 2, and a withdrawal on one of the other's binding. It stands
            // from the record after its own, so a reader before that still sees
            // the binding that was live then.
            let from = self.at.after_record();
            self.bind(self.side(direction), id, from, word);
        }
    }

    /// How many ids each side of the CURRENT list currently has bound —
    /// `[A, B]`.
    ///
    /// R2457 — of the current list's OWNERS, so two links of one session both
    /// report the session's count rather than their own share of it. That is
    /// the number a reader wants: the ids the side can resolve, which is what
    /// the session bound.
    pub fn bound(&self) -> [usize; 2] {
        // R2513 — the ids bound AT THIS POINT, which is what "currently has
        // bound" already meant. A history whose latest entry at this anchor is
        // an undeclare is not a binding, exactly as a removed key was not one.
        [Direction::A, Direction::B].map(|d| {
            let owner = self.side(d);
            self.tables
                .get(&owner)
                .map(|t| {
                    t.keys()
                        .filter(|id| matches!(self.name_at(self.at, owner, **id), IdName::Key(_)))
                        .count()
                })
                .unwrap_or(0)
        })
    }

    /// What `id` names at `at`: what the LAST entry up to there says, where nothing
    /// that may have come after it was let go of unread. For entries sharing a place —
    /// every entry, for a caller that sets none — the last pushed wins, which is what a
    /// map's `insert` did.
    fn name_at(&self, at: KeyPlace, owner: SpaceOwner, id: u64) -> IdName<'_> {
        let history = self.tables.get(&owner).and_then(|table| table.get(&id));
        let let_go = self.let_go.get(&owner);
        match (history.and_then(|history| history.at(at)), let_go) {
            (Some((since, _)), Some(through)) if since.packet() <= *through => IdName::LetGo,
            (None, Some(_)) => IdName::LetGo,
            (Some((_, IdWord::Key(name))), _) => IdName::Key(name),
            (Some((_, IdWord::LetGo)), _) => IdName::LetGo,
            (Some((_, IdWord::NoKey)), _) | (None, None) => IdName::NoKey,
        }
    }

    /// Where the reader stands.
    pub(crate) fn here(&self) -> KeyPlace {
        self.at
    }

    /// Say that the reader stands at the end of the row `produced` of list `list`,
    /// whose first byte the packet `packet` carried: what a record of it reads is
    /// asked at the record ([`Self::at_record`],
    /// [`crate::payload_decode::KeyexprAt`]). `packet` must be a CAPTURE-GLOBAL
    /// index, which `crate::Dissection::message_frames_in_capture_order` computes (a
    /// stream frame's own `stream_offset` is a byte offset inside one direction of
    /// one list and would order nothing across lists), and `list` the list's place
    /// in `crate::Dissection::message_lists`.
    pub fn at_row(&mut self, packet: usize, list: usize, produced: u64) {
        self.at = KeyPlace::after_row((packet, list, produced));
        self.reach(self.at);
    }

    /// Stand where record `record` of the row the reader is at reads: what the
    /// records before it declared is in effect, and what it declares is not.
    pub(crate) fn at_record(&mut self, record: usize) {
        self.at = self.at.at_record(record);
    }

    /// Say that the reader stands after everything packet `packet` carried, for one
    /// that has no row to name.
    ///
    /// A driver that never says where it is stands at the end of the first packet
    /// and keeps last-write-wins.
    pub fn at_packet(&mut self, packet: usize) {
        self.at = KeyPlace::after_packet(packet);
        self.reach(self.at);
    }
}

/// The `Declare`s `frame` carries, each with its place in the batch, in their
/// order: none of a frame with no batch that was read. Without `network-codecs` no
/// `Declare` is told from another record, and there is none to say.
pub(crate) fn declares_in(
    frame: &PassiveFrame,
) -> impl Iterator<
    Item = (
        usize,
        &wz_codecs::declare::DeclareOwned<wz_session_core::transport_profile::TransportStorage>,
    ),
> {
    let batch = match &frame.carried {
        Carried::Batch(batch) => Some(batch),
        #[cfg(feature = "reassembly")]
        Carried::Reassembled { batch, .. } => Some(batch),
        Carried::Undecompressible | Carried::Nothing => None,
        #[cfg(feature = "reassembly")]
        Carried::FragmentWithoutResolution | Carried::Fragment { .. } => None,
    };
    batch
        .into_iter()
        .flat_map(|batch| batch.records())
        .map(|(message, _)| match message {
            #[cfg(feature = "network-codecs")]
            NetworkMessage::Declare(declare) => Some(&**declare),
            _ => None,
        })
        .enumerate()
        .filter_map(|(record, declare)| Some((record, declare?)))
}

/// What `declare` makes of a key id: the id, minted in the sender's space whatever
/// space its key is written in, and that key as it is written, an id it comes after
/// (`0` for none) and the text; no key for a withdrawal, and `None` for a declaration
/// that binds no id.
pub(crate) fn key_declared(
    declare: &wz_codecs::declare::DeclareOwned<
        wz_session_core::transport_profile::TransportStorage,
    >,
) -> Option<(u64, Option<(u64, &str)>)> {
    use wz_codecs::declare::DeclareOwnedVariant;
    match &declare.body {
        DeclareOwnedVariant::CodecZenohDeclKexpr(d) => {
            let (base, suffix) = wz_session_core::wireexpr_resolve::id_and_suffix(&d.keyexpr.body);
            Some((
                wz_session_core::wire_id::declared_peer_key(d.id),
                Some((
                    wz_session_core::wire_id::peer_key(base),
                    suffix.unwrap_or(""),
                )),
            ))
        }
        DeclareOwnedVariant::CodecZenohUndeclKexpr(u) => {
            Some((wz_session_core::wire_id::declared_peer_key(u.id), None))
        }
        _ => None,
    }
}

/// What the key `suffix` written after the id `base`, declared in `direction`, comes to.
/// `named` says what an id of a space names where the declaration stands.
///
/// NO key where that id names none: a half-known prefix would make every later
/// reference to it wrong, and so would the key it had before. Where the id's name was
/// let go of, the key is not known either.
fn word_after<'n>(
    direction: Direction,
    base: u64,
    suffix: &str,
    named: impl Fn(Direction, u64) -> IdName<'n>,
) -> IdWord {
    match declared_name(direction, base, Some(suffix), &named) {
        Ok(name) => IdWord::Key(Arc::from(name)),
        Err((space, id)) if named(space, id) == IdName::LetGo => IdWord::LetGo,
        Err(_) => IdWord::NoKey,
    }
}

/// The key a `DeclKexpr` sent in `direction` declares, from the id and the suffix
/// it is written with ([`KeyexprSpaces::resolve_declared_parts`]).
pub(crate) fn declared_name<'n>(
    direction: Direction,
    id: u64,
    suffix: Option<&str>,
    named: impl Fn(Direction, u64) -> IdName<'n>,
) -> Result<String, (Direction, u64)> {
    let suffix = suffix.unwrap_or("");
    if id == 0 {
        return Ok(suffix.to_string());
    }
    match (named(direction, id), named(direction.peer(), id)) {
        // Both spaces claim the id under different literals; see the
        // session-plane rule for why a coin flip is worse than a refusal.
        (IdName::Key(a), IdName::Key(b)) if a != b => Err((direction, id)),
        // What was let go of may have been another literal.
        (IdName::Key(_), IdName::LetGo) => Err((direction.peer(), id)),
        (IdName::Key(base), _) | (IdName::NoKey, IdName::Key(base)) => {
            Ok(base.to_string() + suffix)
        }
        (IdName::LetGo, _) | (IdName::NoKey, _) => Err((direction, id)),
    }
}

/// R2515 (open-debt item 713) — absorb every declaration of the capture, in
/// CAPTURE order, each stamped with the packet that carried it. Binds only;
/// nothing is resolved here.
///
/// # Who needs this, and who does not
///
/// The FOLDS in this crate — this module, `crate::payload`, `crate::interest`
/// and `crate::exchange` — walk the capture in order and resolve as they go,
/// which is where their "a declaration must not name an earlier reference" rule
/// comes from. They do not need this pass and do not call it. Neither does a
/// renderer beside one that has taken the whole capture: the fold's own table is
/// the one this pass would make.
///
/// A RENDERER cannot walk that way: its document is GROUPED BY FLOW, so its rows
/// come out flow by flow whatever order the bytes arrived in. Absorbing while
/// rendering made the table's contents depend on which flow was being printed,
/// and a declaration that went out on the session's OTHER link was, for the flow
/// printed first, in the future — which is open-debt item 713, reported by a
/// consumer as `"cause":"no_declaration"` about a session whose own bytes
/// carried the declaration.
///
/// So the two halves are separated: everything is bound here, and the rule the
/// walk used to supply is supplied by the ANCHOR instead — each record resolves
/// where it stands ([`KeyexprSpaces::at_row`]), so a declaration that followed
/// it still cannot name it.
///
/// # Why it lives here, and BELOW the impl
///
/// It fills [`KeyexprSpaces`], and this module owns that. `crate::fields_json`
/// had it privately for one round; `wz-analyze`'s two listings need the same
/// pass for the same reason, and a copy per renderer is the second spelling of
/// one rule — the shape this crate has paid for more than once.
///
/// ⚠ Below the `impl`, not above the struct, and that is not taste: placed above
/// it this doc block MERGED with the struct's own, which left every `Self::` in
/// the struct's text resolving against a free function. Layer C1bz reported it
/// as two broken links, which is the gate doing exactly what it is for.
pub fn absorb_every_declaration(
    d: &crate::Dissection,
    grouping: &crate::node::SessionGrouping,
    spaces: &mut KeyexprSpaces,
) {
    spaces.take_in(&d.gone_ids(&crate::OrderMarks::default(), grouping));
    // The declarations are taken and no payload.
    for (_flow, list, packet, frame) in d.message_frames_in_capture_order().reading(0) {
        let row = (packet, list, frame.produced());
        spaces.absorb_row(grouping.owners(list), row, &frame);
    }
}

/// Per-keyexpr throughput over one or more flows.
///
/// Rows are global (a keyexpr string means the same thing wherever it appears)
/// while id spaces are per-session ([`KeyexprSpaces`]): two sessions' id `3` are
/// unrelated, and one table across both would cross-resolve them.
#[derive(Debug, Default, Clone)]
pub struct ThroughputTable {
    /// R311y918 — the coordinate space of the record currently being folded,
    /// composed by [`Self::observe_frame_where`] from the list's
    /// [`crate::AnchorSpace`], its position and the frame's direction.
    ///
    /// Carried on the table rather than threaded through `observe_batch` /
    /// `observe_message` / `fold` because it is a property of the WALK and not
    /// of any record: adding a parameter to four private methods to reach the
    /// one place that reads it would put the same value in four signatures.
    anchor_space: usize,
    /// R311y919 — the KIND of the space above, which is what a document reports.
    anchor_kind: crate::AnchorSpace,
    rows: BTreeMap<String, KeyexprAggregate>,
    /// R2457 (open-debt item 702) — keyed by CAUSE as well as by space and id,
    /// so the two failures [`UnresolvedCause`] separates cannot merge into one
    /// row on their way to a document.
    unresolved: BTreeMap<(usize, u64, UnresolvedCause), UnresolvedAlias>,
    declarations: usize,
    undeclarations: usize,
    records: usize,
    unattributed: usize,
    unsized_payloads: usize,
    payloads_elsewhere: usize,
    payloads_unresolved: usize,
    unresolved_at_most_bytes: u64,
    /// R311y644 (§1.1p) — records whose SOURCE stamped them later than this
    /// observer saw them.
    ///
    /// Not a delay and not zero: proof that the publisher's clock and the
    /// capture host's are offset, which makes every `delay` figure in the same
    /// capture suspect. Without it a capture full of ahead-running publishers
    /// reports no measured delays and says nothing about why.
    source_ahead_of_observer: usize,
    /// R311y645 (§4.38) — records this table read that have NO byte offset into
    /// the capture.
    ///
    /// Their bytes were never contiguous on the wire (a reassembled fragment
    /// chain) or were never on it in that form at all (a decompressed batch), so
    /// there is no packet a reader can be pointed at. Counted here rather than
    /// left to `selection().undecided`, which only speaks about a selector that
    /// happened to carry an `offset` term: a reader who never wrote one still
    /// needs to know that part of this report cannot be located in the file.
    unlocatable_records: usize,
    /// R311y638 (§1.1r) — where the capture began, for the `elapsed` term.
    /// Set only by the whole-capture entry points, because only they have seen
    /// the whole capture; a caller folding flows by hand leaves it `None` and
    /// an `elapsed` term is undecidable rather than counted from a guess.
    capture_origin_ms: Option<u64>,
    gaps: ThroughputGaps,
    /// R2211 (open-debt item 565) — what the chain-boundary markers did. See
    /// [`FragmentChains`]; kept apart from `gaps` because a chain is not a loss.
    chains: FragmentChains,
    selection: Selection,
}

/// R311y614 (§1.4i) — traffic this table could not read AT ALL, as opposed to
/// traffic it read and could not attribute ([`crate::agg::ThroughputTable::unresolved`]).
///
/// Every other layer of this crate reports what it lost — a
/// [`SkipReason`](crate::link::SkipReason) per packet, a
/// [`DesyncReason`](wz_session_core::passive::DesyncReason) per direction, a
/// drop counter per dissection. The aggregation plane R311y613 added did not:
/// it walked `Carried::Batch` and `Reassembled`, ignored `BatchParse::halt`
/// entirely, and let every other `Carried` arm fall through a `_ => {}`. So a
/// capture whose batches half-decoded produced a table that was quietly short
/// and said nothing — the one failure mode this crate is built to refuse.
///
/// A NON-ZERO field here does not make [`ThroughputTable::rows`] wrong. It
/// makes them INCOMPLETE, which is a different claim and one a reader summing
/// them has to be able to see.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ThroughputGaps {
    /// Batches whose record walk stopped early ([`BatchParse::halt`]).
    ///
    /// Everything behind the halt was on the wire and is in no row. HOW MANY
    /// records that is cannot be known — the walk stopped because it could not
    /// tell where the next one began — which is why the honest companion figure
    /// is [`Self::unparsed_bytes`] rather than a record count.
    pub halted_batches: usize,
    /// Payload bytes inside halted batches that were never walked.
    pub unparsed_bytes: usize,
    /// Frames whose batch could not be produced at all: the session negotiated
    /// compression and the body did not decompress
    /// ([`Carried::Undecompressible`]).
    ///
    /// Counted separately from a halt because the loss is total rather than
    /// partial — the bytes were there and are unreadable.
    pub undecompressible_batches: usize,
    /// Fragments the chain router could not place for want of the SN
    #[cfg_attr(
        feature = "reassembly",
        doc = "resolution ([`Carried::FragmentWithoutResolution`]): this observer never"
    )]
    #[cfg_attr(
        not(feature = "reassembly"),
        doc = "resolution (`Carried::FragmentWithoutResolution`, which a build without \
               `reassembly` never carries, so this stays 0): this observer never"
    )]
    /// saw an InitAck, and the step from the chain's last fragment to this one
    /// was not a plain `+1`, which only the ring could have judged. Each is the
    /// END of one chain, and the staged bytes of that chain never became a batch.
    ///
    /// It counts only those fragments. A capture that started mid-session and
    /// whose chains advance by `+1` reassembles them, and they are not here;
    /// the chains it did not reassemble are counted once each, at the fragment
    /// that broke them. [`FragmentChains::aborted_unresolvable`] is the same
    /// number read as chains.
    pub unresolvable_fragments: usize,
}

impl ThroughputGaps {
    /// `true` when this table's rows cover everything it was shown.
    pub fn is_clean(&self) -> bool {
        *self == Self::default()
    }
}

/// R2211 (open-debt item 565) — WHAT THE FRAGMENT CHAIN-BOUNDARY MARKERS DID,
/// which this table used to compute and throw away.
///
/// # The gap this closes, and the half of the item that was already closed
///
#[cfg_attr(
    feature = "reassembly",
    doc = "The `0x2 First` / `0x3 Drop` markers ([`wz_session_core::extfragment`])"
)]
#[cfg_attr(
    not(feature = "reassembly"),
    doc = "The `0x2 First` / `0x3 Drop` markers (`wz_session_core::extfragment`, in a build \
           with `reassembly`)"
)]
/// reach the consumption surface in TWO different senses, and item 565 was
/// filed over only one of them:
///
/// * the WIRE fact — that a particular Fragment carried the marker byte —
///   already reaches the FIELD document, named. `ext_name.rs`'s `FRAGMENT`
///   rows map `0x2 -> "first"` and `0x3 -> "drop"`, and
///   `dissect::walk_ext_entry` pushes that name as an `ext_name` field on
///   every entry it recognises. Neither emitter SPELLS the words, which is
///   why a sweep over `fields_json.rs` / `census_json.rs` reported an
///   absence: the name comes from a table one crate over and appears in the
///   emitted document as a VALUE.
/// * the SESSION fact — what the marker CAUSED — reached nothing. The
///   observer computes it in full: `passive.rs` hands the projected markers
///   to the router, which answers with an
#[cfg_attr(
    feature = "reassembly",
    doc = "  [`IngestOutcome`](wz_session_core::reassembly_dispatch::IngestOutcome)"
)]
#[cfg_attr(
    not(feature = "reassembly"),
    doc = "  `IngestOutcome` (with `reassembly`)"
)]
///   naming the chain-boundary consequences apart from every other cause
///   (`AbortReason::SenderDropped` is the sender saying so, `Superseded` is
///   a restart, `RefuseReason::MissingStartMarker` is a reader that joined
///   mid-chain). `observe_frame_where` then matched `Carried::Fragment(_)` and
///   discarded the whole outcome, correctly refusing to call it a GAP and
///   wrongly leaving it nowhere else.
///
/// This is where it lands. It is deliberately NOT part of [`ThroughputGaps`]:
/// a chain in progress is not traffic this table lost, and folding it into the
/// loss object would make `is_clean` false for a capture with nothing wrong
/// with it.
///
/// # Every counter here has a live path, and one arm is named for the opposite
///
/// `IngestOutcome::Reassembled` cannot arrive through `Carried::Fragment`:
/// the observer's `deliver` closure fills its buffer on that outcome, and a
/// filled buffer is what makes the frame `Carried::Reassembled` instead. So it
/// is folded into `completed` beside the arm that CAN fire, rather than given a
/// counter of its own that no capture could move — a field whose value is
/// always zero reads as a measurement and is a naming error.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FragmentChains {
    /// A chain-starting fragment was accepted into a fresh slot.
    pub begun: usize,
    /// An in-order continuation was accepted; the chain stays open.
    pub continued: usize,
    /// A chain finished and its reassembled batch was walked.
    pub completed: usize,
    /// Aborted because a continuation's SN was not the expected next one —
    /// a RECEIVER-side inference about a lossy link.
    pub aborted_out_of_order: usize,
    /// Aborted because staging the fragment would exceed the slot's capacity.
    pub aborted_capacity_overflow: usize,
    /// Aborted because the SENDER said so: a fragment carrying `0x3 Drop`.
    ///
    /// The distinction from [`Self::aborted_out_of_order`] is the whole point
    /// of carrying the reason: one is a lossy link and the other is a healthy
    /// sender whose TX pipeline could not obtain a batch mid-fragmentation.
    pub aborted_sender_dropped: usize,
    /// Aborted because a `0x2 First` arrived while a chain was already open on
    /// the same key: the sender restarted and the staged prefix is stranded.
    ///
    /// Counted off the router's displacement word on the restarting fragment
    /// (`Carried::displaced`, in a build with `reassembly`): that fragment's own
    /// outcome is its new chain's, so the abandoned chain is the second fact
    /// the one fragment decided.
    pub aborted_superseded: usize,
    /// Aborted because a continuation's SN was not the last plus one and this
    /// observer never saw the InitAck, so it could not say whether the step was
    /// a wrap or a loss.
    ///
    /// Counted apart from [`Self::aborted_out_of_order`] because the two are
    /// different claims: that one is the router's judgement on a ring it knows,
    /// and this is its refusal to judge on one it does not. A flow reports one
    /// or the other and never both.
    pub aborted_unresolvable: usize,
    /// A chain start was refused because the peer already holds its quota of
    /// open chains.
    pub refused_peer_quota: usize,
    /// A chain start was refused because every slot was occupied.
    pub refused_pool_exhausted: usize,
    /// A fragment would have STARTED a chain but carried no `0x2 First` on a
    /// session whose negotiated patch level demands one.
    ///
    /// For an OBSERVER this is the ordinary shape of attaching to a live flow,
    /// not a defect — which is exactly why it is counted apart from the two
    /// resource refusals above rather than summed with them.
    pub refused_missing_start_marker: usize,
}

impl FragmentChains {
    /// `true` when this capture showed no fragment chain activity at all.
    ///
    /// Not "nothing went wrong": a capture of a healthy fragmented transfer
    /// has `begun` and `completed` set and is not quiet. The report line is
    /// suppressed on quiet rather than on clean, because every field here is a
    /// fact about the wire and none of them is a shortfall.
    pub fn is_quiet(&self) -> bool {
        *self == Self::default()
    }

    /// Fold ONE router outcome in, by an exhaustive match.
    ///
    /// The match is the gate: a new `IngestOutcome` variant, or a new
    /// `AbortReason` / `RefuseReason`, fails to compile here rather than
    /// falling through a catch-all into silence — the rule
    /// `ThroughputTable::observe_frame_where` already applies to `Carried`,
    /// one layer in.
    #[cfg(feature = "reassembly")]
    fn fold(&mut self, outcome: wz_session_core::reassembly_dispatch::IngestOutcome) {
        use wz_session_core::reassembly_dispatch::{AbortReason, IngestOutcome, RefuseReason};
        match outcome {
            IngestOutcome::Begun => self.begun += 1,
            IngestOutcome::Continued => self.continued += 1,
            // Unreachable through this path and folded rather than counted
            // apart; see the type's own doc for why a dead field would be worse.
            IngestOutcome::Reassembled => self.completed += 1,
            IngestOutcome::Aborted(AbortReason::OutOfOrder) => self.aborted_out_of_order += 1,
            IngestOutcome::Aborted(AbortReason::CapacityOverflow) => {
                self.aborted_capacity_overflow += 1
            }
            IngestOutcome::Aborted(AbortReason::SenderDropped) => self.aborted_sender_dropped += 1,
            IngestOutcome::Aborted(AbortReason::Superseded) => self.aborted_superseded += 1,
            IngestOutcome::Aborted(AbortReason::Unresolvable) => self.aborted_unresolvable += 1,
            IngestOutcome::Refused(RefuseReason::PeerQuota) => self.refused_peer_quota += 1,
            IngestOutcome::Refused(RefuseReason::PoolExhausted) => self.refused_pool_exhausted += 1,
            IngestOutcome::Refused(RefuseReason::MissingStartMarker) => {
                self.refused_missing_start_marker += 1
            }
        }
    }

    /// Fold in the other chain one fragment ended, as the router named it.
    #[cfg(feature = "reassembly")]
    fn fold_displaced(
        &mut self,
        displaced: Option<wz_session_core::reassembly_dispatch::DisplacedChain>,
    ) {
        use wz_session_core::reassembly_dispatch::DisplacedChain;
        match displaced {
            Some(DisplacedChain::Superseded) => self.aborted_superseded += 1,
            // The observer's routers refuse a chain start on a full pool
            // rather than evict (`ReassemblyConfig::new`), so no capture
            // reaches this arm, and a counter for it would always read zero,
            // which the type's doc names a naming error.
            Some(DisplacedChain::Evicted) => {}
            None => {}
        }
    }
}

impl ThroughputTable {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Name every anchor space and every id space by what `moves` says it is
    /// named now.
    fn relist(&mut self, moves: &ListMoves) {
        let Self {
            anchor_space,
            anchor_kind: _,
            rows,
            unresolved,
            declarations: _,
            undeclarations: _,
            records: _,
            unattributed: _,
            unsized_payloads: _,
            payloads_elsewhere: _,
            payloads_unresolved: _,
            unresolved_at_most_bytes: _,
            source_ahead_of_observer: _,
            unlocatable_records: _,
            capture_origin_ms: _,
            gaps: _,
            chains: _,
            selection: _,
        } = self;
        *anchor_space = moves.anchor_space(*anchor_space);
        for row in rows.values_mut() {
            row.space = moves.anchor_space(row.space);
            for interval in &mut row.anchor_intervals {
                interval.token = moves.anchor_space(interval.token);
            }
        }
        for alias in unresolved.values_mut() {
            alias.owner = moves.owner(alias.owner);
        }
    }

    /// Fold one frame of the list `ctx` names, over the records a selector picks.
    ///
    /// The driver chooses the ORDER over the capture's frames, and it is capture
    /// order ([`crate::Dissection::message_frames_in_capture_order`]): a session's
    /// id space spans its links, and list order is not capture order. `spaces`
    /// already holds what the frame declares, and stands at its row; this reads it.
    ///
    /// ## What the filter does NOT touch
    ///
    /// DECLARATIONS are absorbed whatever the filter says, and that is load
    /// bearing rather than an oversight: a `DeclKexpr` binds the id every later
    /// reference resolves through, so skipping the ones a selector rejects
    /// would make the records it ACCEPTS unresolvable. The filter chooses what
    /// is COUNTED, never what is READ.
    ///
    /// Gap counters are likewise unfiltered. A halted batch is traffic nobody
    /// could read, so no predicate over its records can be evaluated — it stays
    /// in [`Self::gaps`], where a reader looking for what is missing will find
    /// it, rather than being quietly attributed to the selector.
    ///
    /// ## The list
    ///
    /// It is half of the token a row records beside its anchor pair: every
    /// [`crate::AnchorSpace::PacketIndex`] list shares one token because a packet
    /// index is global to the capture, while a byte offset is absolute only within
    /// its own list and direction. A caller that passed the same list for two
    /// stream lists would make two coordinate systems look like one.
    pub fn observe_frame_where(
        &mut self,
        frame: &PassiveFrame,
        filter: &Filter,
        ctx: crate::node::ListContext<'_>,
        spaces: &mut KeyexprSpaces,
    ) {
        {
            let list = ctx.list();
            // R2206 (open-debt item 561) — the space comes off the FRAME now.
            // It arrived as an argument, decided by a match over the message
            // lists one crate layer up, and that second opinion is what item
            // 561 was: the serial line's anchors are packet indices and the
            // match said `StreamBytes`, so every row this plane emitted for a
            // serial capture carried the wrong word AND a token that made a
            // capture-global coordinate look list-local.
            let anchors = crate::anchor_space_of(frame);
            self.anchor_space = match anchors {
                crate::AnchorSpace::PacketIndex => 0,
                crate::AnchorSpace::StreamBytes => 1 + list * 2 + dir_index(frame.direction),
            };
            // R311y919 — the KIND beside the token. The token distinguishes two
            // stream directions from each other, which a document does not need
            // and could not read; the kind is what makes the pair a number a
            // reader can act on.
            self.anchor_kind = anchors;
            match &frame.carried {
                Carried::Batch(batch) => self.observe_batch(spaces, frame, batch, filter, ctx),
                #[cfg(feature = "reassembly")]
                Carried::Reassembled { batch, .. } => {
                    // R2211 (item 565) — a chain ENDED here, and this is the
                    // only arm that can say so: the router reports
                    // `IngestOutcome::Reassembled` by filling the observer's
                    // deliver buffer, which is what turns the frame into this
                    // variant rather than `Fragment`.
                    self.chains.completed += 1;
                    self.chains.fold_displaced(frame.carried.displaced());
                    self.observe_batch(spaces, frame, batch, filter, ctx)
                }
                // R311y614 (§1.4i) — the arms that carry traffic this table
                // cannot read are COUNTED. Matched by name rather than left to a
                // catch-all so a new `Carried` variant fails to compile here
                // instead of joining the silent set.
                Carried::Undecompressible => self.gaps.undecompressible_batches += 1,
                // The fragment the router could not place for want of the ring
                // is both: a batch this table lost (the chain it ended never
                // became one) and the chain's ending, which the chain tally
                // names by its reason.
                #[cfg(feature = "reassembly")]
                Carried::FragmentWithoutResolution => {
                    self.gaps.unresolvable_fragments += 1;
                    self.chains.fold(
                        wz_session_core::reassembly_dispatch::IngestOutcome::Aborted(
                            wz_session_core::reassembly_dispatch::AbortReason::Unresolvable,
                        ),
                    );
                }
                // `Nothing` is a handshake / keepalive / unfeatured frame and
                // `Fragment` is a chain still in progress: neither is a batch
                // this table lost, so neither is a gap.
                Carried::Nothing => {}
                // R2211 (open-debt item 565) — still not a gap, and no longer
                // discarded. The outcome names what the chain-boundary markers
                // DID, which the observer computed and nothing carried out.
                // Matched by name for the reason the arms above are: a new
                // `IngestOutcome` variant must fail to compile here rather than
                // join a silent set.
                #[cfg(feature = "reassembly")]
                Carried::Fragment { outcome, displaced } => {
                    self.chains.fold_displaced(*displaced);
                    self.chains.fold(*outcome);
                }
            }
        }
    }

    fn observe_batch(
        &mut self,
        spaces: &mut KeyexprSpaces,
        frame: &PassiveFrame,
        batch: &BatchParse,
        filter: &Filter,
        ctx: crate::node::ListContext<'_>,
    ) {
        if batch.halt.is_some() {
            self.gaps.halted_batches += 1;
            self.gaps.unparsed_bytes += batch.unparsed_bytes;
        }
        // R311y641 (§1.1n) — paired with the bytes each record came from, so
        // this plane can say WHERE a record was and not only that it was.
        let envelope = crate::field_path::envelope_for(filter, frame, ctx);
        for (record, (message, span)) in batch.records().enumerate() {
            let at = crate::field_path::RecordAt::new(frame, record, span, envelope.as_ref());
            spaces.at_record(record);
            self.observe_message(spaces, frame, message, at, filter, ctx);
        }
    }

    fn observe_message(
        &mut self,
        spaces: &KeyexprSpaces,
        frame: &PassiveFrame,
        message: &NetworkMessage,
        at: crate::field_path::RecordAt<'_>,
        filter: &Filter,
        ctx: crate::node::ListContext<'_>,
    ) {
        let span = at.span;
        // R2757 (open debt 790) — read from the FRAME rather than handed down.
        // It used to travel as a parameter, bound once in
        // `observe_frame_where` to exactly this expression and forwarded
        // unchanged through two calls — a second spelling of one field, and
        // the argument that pushed this function past the arity clippy will
        // name. Reading it here makes the frame the only place a record's
        // anchor comes from, which is what the space beside it already does.
        let anchor = frame.stream_offset;
        let direction = frame.direction;
        // A DECLARE is not counted: it declares a keyexpr, which the driver
        // absorbed, and does not carry traffic under one, and counting it would
        // put a row on every topic a session merely named.
        //
        // R311y614 — gated, because `network-codecs` is switchable and the
        // variant does not exist without it. A build with the feature off
        // resolves only `id == 0` literals, which is the honest reach of a
        // decoder that cannot read a DECLARE.
        #[cfg(feature = "network-codecs")]
        if let NetworkMessage::Declare(d) = message {
            use wz_codecs::declare::DeclareOwnedVariant;
            match &d.body {
                DeclareOwnedVariant::CodecZenohDeclKexpr(k) => {
                    self.declarations += 1;
                    // A declaration of an id a reference already missed, in the
                    // same space: the use came before it. The id is minted in
                    // the SENDER's space, as `absorb` binds it.
                    let owner = spaces.side(direction);
                    for alias in self.unresolved.values_mut() {
                        if alias.owner == owner
                            && alias.id == k.id
                            && alias.declared_at_packet.is_none()
                        {
                            alias.declared_at_packet = Some(spaces.here().packet());
                        }
                    }
                }
                DeclareOwnedVariant::CodecZenohUndeclKexpr(_) => self.undeclarations += 1,
                _ => {}
            }
            return;
        }

        let Some((keyexpr_body, counts, kind)) = classify(message, at.unread) else {
            // R311y622 (§1.4h) — the SECOND DENOMINATOR. `classify` answers
            // `None` for every record that is not traffic under a keyexpr — a
            // `ResponseFinal` closing a query, an `Oam`, an `Interest`, and
            // every record at all in a build without the network codecs — and
            // until now each of those left this fold in silence. That made
            // `records()` a numerator with no denominator: a reader could not
            // tell a capture of 40 attributed records from one of 40 attributed
            // and 4000 unattributed, and both report the same rows.
            //
            // NOT a gap: nothing was lost. The record was read, named and
            // understood; it simply belongs in no row. `gaps()` is for traffic
            // this plane could not READ, and conflating the two would make a
            // healthy control-plane look like damage.
            self.unattributed += 1;
            return;
        };
        // R311y644 (§1.1p) — computed BEFORE the filter, since a `delay` term
        // has to be answerable at the same moment every other term is. The
        // clock-offset witness is counted here rather than inside the helper:
        // this is the plane that owns the capture-wide census.
        #[cfg(feature = "network-codecs")]
        let delay = match source_delay_ms(frame.observed_at_ms, source_timestamp(message)) {
            Ok(d) => d,
            Err(SourceAhead) => {
                self.source_ahead_of_observer += 1;
                None
            }
        };
        // Gated exactly as the two helpers are: without the network codecs there
        // is no body this build can read a source stamp out of, so the axis
        // declines for every record -- which is a smaller reach and not a wrong
        // answer.
        #[cfg(not(feature = "network-codecs"))]
        let delay = None;
        let resolved = spaces.resolve(direction, keyexpr_body);

        // R311y616 — the filter is asked AFTER resolution and BEFORE any
        // counter moves, because the answer depends on the resolved keyexpr and
        // because a record it rejects must leave no trace in the totals. An
        // undecidable record leaves no trace either, except in the one counter
        // whose whole job is to say the totals are not the whole answer.
        // Walked only for a selector that names a path: see `Filter::reads_tree`.
        let tree = at.tree(frame);
        let names = crate::filter::MessageNames::of(frame, Some(message.name()));
        let view = RecordView {
            tree: tree.as_ref(),
            row: ctx.row_facts(names.as_slice(), direction),
            direction,
            keyexpr: resolved.as_ref().ok().map(|k| k.as_str()),
            kind: crate::filter::Record::Is(kind),
            payload_bytes: sized_payload(&counts),
            value: payload_content(frame, message, at.unread),
            unit_offset: record_unit_offset(frame, span),
            source_delay_ms: delay,
            // R2757 (open debt 790) — the node plane's answer for THIS
            // direction of this list, not a reading taken here.
            zid: ctx.zid(direction),
            receiver_zid: ctx.zid(direction.peer()),
            observed_at_ns: frame.observed_at_ns,
            elapsed_ms: elapsed_since(self.capture_origin_ms, frame.observed_at_ms),
            // R311y636 (§1.1v) — this plane folds RECORDS, so it has no
            // exchange outcome to offer and says so. An outcome term over it is
            // undecidable, which is what puts the records in
            // `selection().undecided` rather than in an empty answer.
            outcome: None,
            // This plane judges no frame: a published sample's `e2e` terms
            // are undecided here, for the reason the outcome terms are, and
            // every other record carries no frame.
            #[cfg(feature = "network-codecs")]
            e2e: crate::e2e_words::unjudged(message),
            #[cfg(not(feature = "network-codecs"))]
            e2e: Some(crate::e2e_words::E2eWords::NONE),
        };
        let truth = filter.matches(&view);
        self.selection.record(truth);
        if truth != Truth::Yes {
            return;
        }

        self.records += 1;
        // R311y645 (§4.38) — counted off the SAME value the selector was asked
        // about, so the census cannot say a record is locatable while the
        // `offset` term declines to speak about it.
        if view.unit_offset.is_none() {
            self.unlocatable_records += 1;
        }
        // R311y637 (§1.1w) — counted at the TABLE and not only on the row,
        // because a record whose keyexpr did not resolve has no row to carry
        // it and its unmeasured bytes are exactly as absent from
        // `total_payload_bytes` as an attributed one's.
        self.unsized_payloads += counts.unsized_payloads;
        // R311y646 (§4.28 / §4.34) — the same rule for the breakdown and the
        // ceiling: an unattributed record's unmeasured bytes are unmeasured
        // whatever row they failed to reach.
        self.payloads_elsewhere += counts.payloads_elsewhere;
        self.payloads_unresolved += counts.payloads_unresolved;
        self.unresolved_at_most_bytes += counts.unresolved_at_most_bytes;
        match resolved {
            Ok(keyexpr) => {
                let space = self.anchor_space;
                let kind = self.anchor_kind;
                let row = self
                    .rows
                    .entry(keyexpr.clone())
                    .or_insert(KeyexprAggregate {
                        keyexpr,
                        per_direction: [KeyexprCounts::default(); 2],
                        first_anchor: anchor,
                        last_anchor: anchor,
                        anchors_exact: true,
                        anchors: kind,
                        anchor_intervals: Vec::new(),
                        space,
                    });
                row.per_direction[dir_index(direction)].add(&counts);
                // R311y918 — the pair belongs to the space that OPENED it. A
                // record from another space cannot extend an interval it is not
                // in; what it does instead is make the interval partial, which
                // the row says rather than absorbing the number and reporting a
                // span that spans nothing.
                if row.space == space {
                    row.last_anchor = anchor;
                } else {
                    row.anchors_exact = false;
                }
                // R2123 (open-debt item 453) — and the foreign record's anchor
                // is KEPT, in its own space's extent, instead of being dropped
                // on the floor once it had made the flag false. Every record
                // this row folds is in exactly one of these, which is what lets
                // their counts be checked against the row's own total.
                match row
                    .anchor_intervals
                    .iter_mut()
                    .find(|interval| interval.token == space)
                {
                    Some(interval) => {
                        interval.first = interval.first.min(anchor);
                        interval.last = interval.last.max(anchor);
                        interval.records += 1;
                    }
                    None => row.anchor_intervals.push(AnchorInterval {
                        anchors: kind,
                        first: anchor,
                        last: anchor,
                        records: 1,
                        token: space,
                    }),
                }
            }
            Err((space, id)) => {
                // R2457 (open-debt item 702) — the CAUSE is part of the key.
                // Asked of the spaces rather than inferred here, because only
                // they know whether the side is a named session or a lone flow.
                let cause = spaces.cause(spaces.here(), space, id);
                self.unresolved
                    .entry((dir_index(space), id, cause))
                    .or_insert(UnresolvedAlias {
                        space,
                        id,
                        references: 0,
                        cause,
                        first_reference_packet: spaces.here().packet(),
                        declared_at_packet: None,
                        owner: spaces.side(space),
                    })
                    .references += 1;
            }
        }
    }

    /// Every resolved keyexpr, heaviest first.
    ///
    /// Ordered by payload bytes, then by record count, then by the keyexpr
    /// itself — the last tiebreak is what makes the order TOTAL, so two runs
    /// over the same capture cannot disagree.
    /// R311y714 (§1.1f, [REDACTED-REQ]) — this keyexpr's share of the capture's
    /// application bytes, in truncated basis points.
    ///
    /// `None` when the capture carried no sized payload at all, which is a
    /// different statement from 0%: a capture whose payloads this build cannot
    /// SIZE has no denominator, and a zero would read as "this topic carried
    /// nothing" when the truth is "nothing here can be measured".
    ///
    /// The denominator is [`Self::total_payload_bytes`] — the bytes this plane
    /// could size, NOT the ceiling. `payload_bytes_ceiling` includes payloads
    /// that went elsewhere (shared memory) or could not be separated, and a
    /// share over it would shrink every topic's figure by an amount that has
    /// nothing to do with that topic.
    pub fn share_bp(&self, keyexpr: &str) -> Option<u32> {
        let total = self.total_payload_bytes();
        if total == 0 {
            return None;
        }
        let row = self.row(keyexpr)?;
        Some((row.totals().payload_bytes.saturating_mul(10_000) / total) as u32)
    }

    pub fn rows(&self) -> Vec<&KeyexprAggregate> {
        let mut rows: Vec<&KeyexprAggregate> = self.rows.values().collect();
        rows.sort_by(|a, b| {
            let (ta, tb) = (a.totals(), b.totals());
            tb.payload_bytes
                .cmp(&ta.payload_bytes)
                .then_with(|| tb.messages().cmp(&ta.messages()))
                .then_with(|| a.keyexpr.cmp(&b.keyexpr))
        });
        rows
    }

    /// R311y642 (§1.1t) — the rows folded into the HIERARCHY their keyexprs
    /// already are, each node carrying the totals of everything beneath it.
    ///
    /// # The question a flat list cannot answer
    ///
    /// [`Self::rows`] totals per LITERAL keyexpr and orders by weight, which is
    /// the right answer to "which key carried the most" and the wrong one to
    /// "which part of the key space did". A publisher that splits one logical
    /// topic across a key per entity — `robot/1/pose`, `robot/2/pose`, ... , the
    /// ordinary zenoh idiom that `**` exists for — appears as N small rows and
    /// never as one large one. The subtree carrying most of the capture can
    /// therefore be absent from every ranking the report prints, and no amount
    /// of reading that ranking reveals it.
    ///
    /// A reader could group the flat list themselves. What they could not do is
    /// group it the way THIS crate splits a keyexpr, which is the reason the
    /// fold belongs here rather than in each consumer.
    ///
    /// Totals are INCLUSIVE: a node holds its own row (if a record was
    /// published on exactly that key) plus every descendant's. Children are
    /// ordered exactly as [`Self::rows`] is, so a reader moving between the two
    /// views does not have to hold two orderings in mind.
    pub fn subtrees(&self) -> KeyexprSubtree {
        let mut root = KeyexprSubtree::new(String::new());
        for row in self.rows.values() {
            root.insert(&row.keyexpr, &row.totals());
        }
        root.sort();
        root
    }

    /// One resolved keyexpr's row, if it has one.
    pub fn row(&self, keyexpr: &str) -> Option<&KeyexprAggregate> {
        self.rows.get(keyexpr)
    }

    /// References that named an id no space had bound, most-referenced first.
    ///
    /// A NON-EMPTY answer here is not a failure of this table — it is the part
    /// of the capture whose keyexpr genuinely is not in it, reported instead of
    /// guessed. A reader summing [`Self::rows`] and treating the total as the
    /// whole capture must consult this first.
    pub fn unresolved(&self) -> Vec<&UnresolvedAlias> {
        let mut out: Vec<&UnresolvedAlias> = self.unresolved.values().collect();
        out.sort_by(|a, b| {
            b.references
                .cmp(&a.references)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    /// Records that carried a keyexpr but could not be attributed to one.
    pub fn unresolved_records(&self) -> usize {
        self.unresolved.values().map(|u| u.references).sum()
    }

    /// Keyexpr-carrying records seen, attributed or not — the denominator
    /// [`Self::unresolved_records`] is a fraction of.
    ///
    /// Under a filter this counts the SELECTED records: the ones in the rows.
    /// [`Self::selection`] holds the rest.
    pub fn records(&self) -> usize {
        self.records
    }

    /// R311y622 (§1.4h) — records this plane READ and does not attribute: a
    /// `ResponseFinal`, an `Oam`, an `Interest`, and every record at all in a
    /// build whose decoder cannot name the data plane.
    ///
    /// The companion denominator to [`Self::records`], and the reason it
    /// exists: rows summed against `records()` alone answer "of the traffic I
    /// attributed, how much did I attribute", which is a question that cannot
    /// come out badly. [`Self::walked_records`] is the honest whole.
    ///
    /// NOT a member of [`Self::gaps`]. Nothing here was lost — each record was
    /// read and understood and belongs in no row — and counting a healthy
    /// control plane as damage would make `is_clean` useless on every real
    /// capture.
    pub fn unattributed_records(&self) -> usize {
        self.unattributed
    }

    /// Every network record this plane walked: attributed, unattributed, and
    /// the declarations it absorbed.
    ///
    /// The one figure a reader can put under a row total without having to know
    /// which of four counters to add. `the_parts_account_for_every_record_
    /// walked` is what keeps it equal to its parts.
    pub fn walked_records(&self) -> usize {
        self.records + self.unattributed + self.declarations + self.undeclarations
    }

    /// R311y616 — what the filter did to the keyexpr-carrying records this
    /// table was shown.
    ///
    /// All-zero on a table that was never given frames, and
    /// `matched == records()` with nothing else on an unfiltered one — an
    /// identity filter rejects nothing and leaves nothing undecided, so a
    /// non-zero `undecided` always means a selector met a capture that could
    /// not answer it.
    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// `DeclKexpr` / `UndeclKexpr` absorbed — `(declared, undeclared)`.
    pub fn declarations(&self) -> (usize, usize) {
        (self.declarations, self.undeclarations)
    }

    /// R311y637 (§1.1w) — records this table read whose payload it could not
    /// SIZE, so [`Self::total_payload_bytes`] is a floor rather than a total.
    ///
    /// Not a [`ThroughputGaps`] member on purpose: a gap there means traffic
    /// this plane could not READ, and these records were read, named and
    /// attributed. Only their byte contribution is unknown, which is a
    /// qualifier on ONE total rather than on the rows.
    pub fn unsized_payloads(&self) -> usize {
        self.unsized_payloads
    }

    /// R311y646 (§4.28 / §4.34) — WHY those payloads went unmeasured, and how
    /// many bytes the ones that are still in the capture come to at most.
    ///
    /// [`Self::unsized_payloads`] is the sum of the two counts, so a reader who
    /// only wants "is the total whole" keeps asking that. This answers the
    /// question a reader asks NEXT, and until now the report could not: whether
    /// the missing bytes are absent from the file (nothing will recover them
    /// here) or merely unseparated in it (a better decoder, or the bound below).
    pub fn unmeasured_payloads(&self) -> UnmeasuredPayloads {
        UnmeasuredPayloads {
            elsewhere: self.payloads_elsewhere,
            unresolved: self.payloads_unresolved,
            at_most_bytes: self.unresolved_at_most_bytes,
        }
    }

    /// R311y646 (§4.28) — the CEILING on the application bytes this capture
    /// carried, against [`Self::total_payload_bytes`]'s floor.
    ///
    /// Equal to the floor exactly when every payload was measured. The gap
    /// between them is what this reader admits it does not know, expressed in
    /// the same unit as the answer — which a count of records is not.
    ///
    /// Bounded only over the records whose bytes ARE here: an SHM descriptor's
    /// application bytes are on another machine and no ceiling read off this
    /// wire says anything about them, so `elsewhere` records widen neither end.
    pub fn payload_bytes_ceiling(&self) -> u64 {
        self.total_payload_bytes() + self.unresolved_at_most_bytes
    }

    /// R311y644 (§1.1p) — records whose source clock ran ahead of this
    /// observer's. Non-zero means the `delay` axis cannot be trusted for this
    /// capture, and it is the only thing that says so.
    pub fn source_ahead_of_observer(&self) -> usize {
        self.source_ahead_of_observer
    }

    /// R311y645 (§4.38) — records in this table that cannot be pointed at in
    /// the capture file, because their bytes were reassembled or decompressed
    /// rather than read where they lay.
    ///
    /// Not a [`ThroughputGaps`] member, for the reason [`Self::unsized_payloads`]
    /// is not one: nothing was lost. The record was read, named and attributed;
    /// only its LOCATION is absent, which qualifies what a reader can do with it
    /// rather than what the totals are worth.
    pub fn unlocatable_records(&self) -> usize {
        self.unlocatable_records
    }

    /// Application bytes across every resolved keyexpr.
    ///
    /// A FLOOR whenever [`Self::unsized_payloads`] is non-zero — read the two
    /// together, exactly as [`Self::records`] is read against
    /// [`Self::walked_records`].
    pub fn total_payload_bytes(&self) -> u64 {
        self.rows.values().map(|r| r.totals().payload_bytes).sum()
    }

    /// R311y614 (§1.4i) — traffic this table could not READ, and therefore
    /// could not put in any row.
    ///
    /// Consult it before treating [`Self::total_payload_bytes`] as the
    /// capture's total: a clean answer ([`ThroughputGaps::is_clean`]) is what
    /// makes the rows a complete account, and anything else is a short one.
    pub fn gaps(&self) -> ThroughputGaps {
        self.gaps
    }

    /// R2211 (open-debt item 565) — what the fragment chain-boundary markers
    /// did over this table's frames. See [`FragmentChains`].
    pub fn chains(&self) -> FragmentChains {
        self.chains
    }
}

/// Which counter a network record moves, the keyexpr it moves it under, and
/// what a filter should call it.
///
/// `None` for every record that carries no keyexpr — `ResponseFinal` (a pure
/// correlation marker), `Oam`, `Interest`, `Unknown`. They are not silently
/// dropped: they never entered [`ThroughputTable::records`] either, so the
/// unresolved fraction stays a fraction of records that HAVE a keyexpr.
///
/// R311y616 — the [`RecordKind`] is returned rather than re-derived from the
/// counts by the caller. The counts have exactly one field set and a reader
/// could infer the kind from that, but an inference is a second place the
/// classification lives, and the two would disagree the first time a record
/// moved two counters.
#[allow(clippy::type_complexity)]
/// R311y618 (§1.1q) — `pub(crate)` so the exchange and payload planes ask THIS
/// function what a record is instead of re-deriving the partition.
///
/// The kinds and the counters are one classification, and a second spelling of
/// it in another module is the copy that drifts: a reader writing `kind ==
/// reply` against the payload plane must get the same answer the throughput
/// plane would give for the same bytes, and the only way that cannot break is
/// for there to be one function.
/// R311y638 (§1.1r) — one record's capture-relative instant.
///
/// `None` when either end is missing, and the two absences are deliberately not
/// told apart: a record with no clock and a plane with no origin are both
/// "cannot be decided here". A record stamped BEFORE the origin would be a
/// contradiction rather than a negative interval, so it answers `None` too
/// instead of saturating to a confident zero.
pub(crate) fn elapsed_since(origin: Option<u64>, at: Option<u64>) -> Option<u64> {
    at?.checked_sub(origin?)
}

/// R311y637 (§1.1w) — one record's payload size as a filter must see it.
///
/// The single place the two representations meet, so the rule cannot be spelled
/// differently in the three planes that build a [`RecordView`]: a record with
/// an unsizable payload has NO byte figure at all, rather than the `0` that
/// [`KeyexprCounts::payload_bytes`] necessarily holds for it.
pub(crate) fn sized_payload(counts: &KeyexprCounts) -> Option<u64> {
    if counts.unsized_payloads > 0 {
        None
    } else {
        Some(counts.payload_bytes)
    }
}

/// R311y622 (§1.1o) — whether a zenoh-body ext chain carries the SHM marker,
/// meaning the payload slot holds a DESCRIPTOR and not the data.
///
/// Matched on the extension IDENTITY, mandatory bit included
/// (`zextunit!(0x2, true)`), not on the 4-bit id field. The id space is four
/// bits wide and zenoh reuses values across encodings deliberately, so an
/// id-only match would read an unrelated `0x2` entry as an SHM descriptor and
/// silence a payload this crate could have judged — the mirror of the defect
/// R311y505 measured on the establishment space.
///
/// Read through `ext_header`, which is UNCONDITIONAL, rather than through
/// `extshm`, which is gated on `transport-shm`. An observer must recognise ids
/// whose capability its own build cannot perform; that asymmetry is why the id
/// table lives where it does.
///
/// R311y639 (§4.30) — this lives in `agg` now, beside the classification it
/// shares a rule with, and [`crate::payload`] calls it here. It was private to
/// that module while the throughput plane, reading the same four carriers, did
/// not ask the question at all: one plane refusing to judge a descriptor as
/// data and another reporting its slot length as a byte total is two answers to
/// one question, which is exactly what a single function forecloses.
#[cfg(feature = "network-codecs")]
pub(crate) fn carries_shm_marker(
    extensions: Option<&[wz_session_core::wire::parts::ExtEntryOwned]>,
) -> bool {
    use wz_session_core::ext_header::{body_ext_id, ext_eid, EXT_FLAG_M};

    let want = ext_eid(body_ext_id::SHM | EXT_FLAG_M);
    extensions
        .unwrap_or(&[])
        .iter()
        .any(|e| ext_eid(e.header) == want)
}

/// R311y644 (§1.1p) — how long a record took to reach this observer, in ms.
///
/// # A one-way axis from a single tap
///
/// The exchange plane measures a ROUND TRIP: request out, reply back, both seen
/// at the same vantage point, so nothing about it separates the two legs. A
/// one-way figure normally needs two synchronised taps, which is why this axis
/// sat unbuilt.
///
/// It does not, for the records that carry a `Timestamp`. zenoh stamps a `Put`
/// or a `Del` at the SOURCE with an HLC word (`zenoh-protocol-1.5.0`
/// re-exports `uhlc::Timestamp`; the word's layout is
/// [`Ntp64`](wz_session_core::ntp64::Ntp64)), and the capture stamps the packet
/// on arrival. The difference is the time from the publisher stamping the value
/// to this observer seeing it — publisher-to-tap, which is the leg a reader
/// actually asks about when data is late.
///
/// # What it is NOT, and why the contradiction is a separate answer
///
/// The two clocks are DIFFERENT MACHINES and nothing here synchronises them, so
/// the figure carries the publisher-to-observer clock offset. A capture whose
/// publisher runs ahead therefore produces a stamp LATER than the arrival, and
/// that is not a negative delay — it is proof the offset is not zero, which
/// makes every other figure in the same capture suspect. It answers `None` and
/// is counted where a reader can see it
/// ([`ThroughputTable::source_ahead_of_observer`]), rather than saturating to a
/// confident `0`.
#[cfg(feature = "network-codecs")]
pub(crate) fn source_delay_ms(
    observed_at_ms: Option<u64>,
    timestamp: Option<&wz_session_core::wire::parts::TimestampOwned>,
) -> Result<Option<u64>, SourceAhead> {
    let (Some(seen), Some(ts)) = (observed_at_ms, timestamp) else {
        return Ok(None);
    };
    let stamped = wz_session_core::ntp64::Ntp64::from_word(ts.time).to_millis();
    match u128::from(seen).checked_sub(stamped) {
        // The cast cannot lose: `stamped <= seen` and `seen` came from a u64.
        Some(d) => Ok(Some(d as u64)),
        None => Err(SourceAhead),
    }
}

/// R311y644 (§1.1p) — the source stamped a record LATER than this observer saw
/// it, so the two clocks are provably offset.
#[cfg(feature = "network-codecs")]
pub(crate) struct SourceAhead;

/// The bytes of a `Put`'s payload slot, read through the one place that knows
/// the two layouts. A Put that uses the inline layout has them; a sliced Put (the
/// shared-memory layout) has none that this observer can size, so it answers an
/// empty slice and the caller reads [`put_payload_is_elsewhere`] to know the
/// emptiness is not a measurement.
#[cfg(feature = "network-codecs")]
pub(crate) fn put_bytes(put: &wz_session_core::wire::parts::MsgPutOwned) -> &[u8] {
    wz_session_core::put_payload::inline_bytes(put).unwrap_or(&[])
}

/// Whether a `Put`'s application bytes are NOT in its payload slot: the chain
/// carries the shared-memory marker, or the codec read the sliced layout.
///
/// Both are asked because they are two readings of one fact that can part. The
/// marker predicate here matches an extension's IDENTITY, mandatory bit and
/// encoding included; the codec picks the layout by the extension's 4-bit id
/// alone, which is also how upstream's Put decoder dispatches
/// (`commons/zenoh-codec/src/zenoh/put.rs` @ `match iext::eid(ext) {`). On a Put
/// the two agree for every extension upstream would accept, and when they
/// disagree the codec's reading is the one the payload was laid out by, so a
/// sliced Put is never reported as a measured payload of zero bytes.
#[cfg(feature = "network-codecs")]
pub(crate) fn put_payload_is_elsewhere(put: &wz_session_core::wire::parts::MsgPutOwned) -> bool {
    wz_session_core::put_payload::is_sliced(put)
        || carries_shm_marker(Some(wz_session_core::put_payload::chain(put)))
}

/// What one `Put`'s payload slot is worth to the totals: the inline bytes
/// measured, or the shared-memory answer ([`PayloadSize::Elsewhere`]).
#[cfg(feature = "network-codecs")]
fn measured_put(put: &wz_session_core::wire::parts::MsgPutOwned, unread: usize) -> PayloadSize {
    if put_payload_is_elsewhere(put) {
        PayloadSize::Elsewhere
    } else {
        PayloadSize::Measured((put_bytes(put).len() + unread) as u64)
    }
}

/// R311y639 (§4.30) — what one `MsgPut` / `Err` slot is worth to the totals.
///
/// The pair the carrier arms hand to [`KeyexprCounts::record_payload`], so the
/// SHM question is asked once for the four sites that carry a sizable slot
/// (`Push` Put, `Request` Put, `Reply` Put, `Err`) instead of at each of them.
#[cfg(feature = "network-codecs")]
fn measured_payload(
    payload: &[u8],
    unread: usize,
    extensions: Option<&[wz_session_core::wire::parts::ExtEntryOwned]>,
) -> PayloadSize {
    if carries_shm_marker(extensions) {
        // R311y646 (§4.34) — ELSEWHERE and not "unresolved with a bound": the
        // slot's own length bounds nothing about the application's bytes, which
        // never crossed this network. Offering the descriptor's width as a
        // ceiling would be the R311y639 defect in a politer form.
        PayloadSize::Elsewhere
    } else {
        PayloadSize::Measured((payload.len() + unread) as u64)
    }
}

/// R311y640 (§1.1w) — how many application bytes a `Query`'s VALUE ext holds.
///
/// The ext body is not opaque after all, which is what R311y637 recorded and
/// this round measured instead of inheriting. Upstream lays it out as `encoding`
/// then `pl: [u8;z32]` (`zenoh-protocol-1.5.0/src/zenoh/mod.rs:196-210`), so the
/// application payload carries its OWN length prefix inside the ext: the number
/// is literally on the wire, one sub-decode away, and reporting the record as
/// unmeasurable was a limit of this reader rather than of the wire.
///
/// `None` keeps the R311y637 behaviour for every body this cannot resolve — a
/// truncated ext, a declared length that disagrees with the bytes present. The
/// encoding in front of them is the Query's codec's, read with the value's
/// entry, so what reaches here is the payload after it. The last is deliberate and matches
/// [`KeyexprCounts::payload_bytes`]'s own rule: a record whose z32 prefix claims
/// more (or fewer) bytes than follow it is lying or truncated, and a total must
/// not be inflated by a number no bytes back. Unmeasurable is the honest answer
/// there, not the declared figure.
/// R311y646 (§4.28) — every failing arm now carries a BOUND rather than a bare
/// absence. The bytes are in the capture whatever went wrong reading them, and
/// the enclosing structure says how many there are at most: what follows the
/// encoding, whether the length prefix will not read or disagrees with the
/// bytes behind it.
#[cfg(feature = "network-codecs")]
fn query_value_bytes(payload: &[u8]) -> PayloadSize {
    match query_value_payload(payload) {
        Ok(payload) => PayloadSize::Measured(payload.len() as u64),
        Err(unresolved) => unresolved,
    }
}

/// The application bytes of a `Query`'s VALUE ext, or the bound that says why
/// they could not be told. [`query_value_bytes`] is its size and the `value`
/// term reads its content, so the layout is decoded in ONE place and the two
/// cannot disagree about which queries carry a readable payload. `payload` is
/// what follows the value's encoding, which the Query's codec has read.
#[cfg(feature = "network-codecs")]
fn query_value_payload(payload: &[u8]) -> Result<&[u8], PayloadSize> {
    let mut cursor = wz_codecs::SceCursor::new(payload);
    // Snapshotted BEFORE the read: a VLE that runs out of bytes may leave the
    // cursor part-way through its own prefix, and a bound read off a cursor a
    // failed decode moved is a number about this reader's progress rather than
    // about the wire.
    let after_encoding = cursor.remaining() as u64;
    let Ok(declared) = cursor.read_vle_u64() else {
        return Err(PayloadSize::Unresolved {
            at_most: after_encoding,
        });
    };
    let present = cursor.remaining() as u64;
    if declared == present {
        // The payload is what remains: the length prefix was the last thing
        // read, so these are the final `present` bytes of the ext body.
        Ok(&payload[payload.len() - cursor.remaining()..])
    } else {
        Err(PayloadSize::Unresolved { at_most: present })
    }
}

/// A record's payload as the `value` term reads it: the bytes, when this
/// reader can tell them, and [`Content::Unavailable`] when it cannot.
///
/// Asked of the same four carriers [`classify`] sizes, by the same rules: a
/// slot is `Whole` exactly when [`classify`] counts it `Measured`, and every
/// state it counts as unsized (a payload on shared memory, a query value this
/// build cannot open) is `Unavailable`, so `bytes` and `value` cannot disagree
/// about whether a record's payload is known. A `Del` carries none, a `Query`
/// without a value carries none, and a record that is not traffic under a
/// keyexpr has none to speak of.
///
/// `frame` is the row `message` was read from: a payload it let go of is
/// [`Content::Retired`], whose size `bytes` still knows. One the row was read
/// without the last `unread` bytes of is no content to judge: a walk whose
/// selector reads content reads every payload whole
/// ([`crate::filter::Filter::reads_content`]).
#[cfg(feature = "network-codecs")]
pub(crate) fn payload_content<'m>(
    frame: &wz_session_core::passive::PassiveFrame,
    message: &'m NetworkMessage,
    unread: usize,
) -> Content<'m> {
    match carried_content(message) {
        Content::Whole(_) if unread > 0 => Content::Unavailable,
        Content::Whole(bytes) if frame.payload_let_go(bytes.len()) => Content::Retired,
        content => content,
    }
}

/// [`payload_content`] of the message alone, whatever became of its row's body.
#[cfg(feature = "network-codecs")]
fn carried_content(message: &NetworkMessage) -> Content<'_> {
    use wz_codecs::push::PushOwnedVariant;
    use wz_codecs::reply::ReplyOwnedVariant;
    use wz_codecs::request::RequestOwnedVariant;
    use wz_codecs::response::ResponseOwnedVariant;

    match message {
        NetworkMessage::Push(p) => match &p.body {
            PushOwnedVariant::CodecZenohMsgPut(put)
            | PushOwnedVariant::Default { body: put, .. } => put_content(put),
            PushOwnedVariant::CodecZenohMsgDel(_) => Content::Unavailable,
        },
        NetworkMessage::Request(r) => match &r.body {
            RequestOwnedVariant::CodecZenohMsgPut(put) => put_content(put),
            RequestOwnedVariant::CodecZenohQuery(q) => {
                match query_body_bytes(q.extensions.entries()).map(query_value_payload) {
                    Some(Ok(payload)) => Content::Whole(payload),
                    _ => Content::Unavailable,
                }
            }
            RequestOwnedVariant::CodecZenohMsgDel(_)
            | RequestOwnedVariant::Default { .. }
            | RequestOwnedVariant::Crossed(_) => Content::Unavailable,
        },
        NetworkMessage::Response(r) => match &r.body {
            ResponseOwnedVariant::CodecZenohReply(reply)
            | ResponseOwnedVariant::Default { body: reply, .. } => match &reply.body {
                ReplyOwnedVariant::CodecZenohMsgPut(put)
                | ReplyOwnedVariant::Default { body: put, .. } => put_content(put),
                ReplyOwnedVariant::CodecZenohMsgDel(_) => Content::Unavailable,
            },
            ResponseOwnedVariant::CodecZenohErr(err) => {
                if carries_shm_marker(err.extensions.entries()) {
                    Content::Unavailable
                } else {
                    Content::Whole(err.payload.as_slice())
                }
            }
        },
        _ => Content::Unavailable,
    }
}

/// Without the network codecs there is no body this build can read a payload
/// out of, so the axis declines for every record: a smaller reach and not a
/// wrong answer, as for [`source_delay_ms`].
#[cfg(not(feature = "network-codecs"))]
pub(crate) fn payload_content<'m>(
    _frame: &wz_session_core::passive::PassiveFrame,
    _message: &'m NetworkMessage,
    _unread: usize,
) -> Content<'m> {
    Content::Unavailable
}

/// A `Put`'s payload slot as content: the inline bytes, or `Unavailable` when
/// they are elsewhere (shared memory), the same split [`measured_put`] makes.
#[cfg(feature = "network-codecs")]
fn put_content(put: &wz_session_core::wire::parts::MsgPutOwned) -> Content<'_> {
    if put_payload_is_elsewhere(put) {
        Content::Unavailable
    } else {
        Content::Whole(put_bytes(put))
    }
}

/// R311y637 (§1.1w) — does this `Query`'s ext chain carry a VALUE?
///
/// Matched on `(id, ZBUF body)` exactly as
/// [`decode_attachment_ext`](wz_session_core::attachment::decode_attachment_ext)
/// matches its own: the `ExtZbuf` arm IS the decode-time witness that the
/// header carried `ENC_ZBUF`, so no separate encoding test is needed. The id is
/// read from the named constant rather than spelled `0x03` here, because `0x03`
/// in this space is `Attachment` on a `Put` and this is a `Query`.
/// R311y640 — it returns the ext's BODY BYTES now rather than a bool, because
/// the presence and the size are one question asked at one place: a caller
/// holding the body can measure it, and a caller holding only `true` had no
/// choice but to report the record as unmeasurable.
#[cfg(feature = "network-codecs")]
fn query_body_bytes<E: wz_session_core::ext_view::ExtEntryView>(
    extensions: Option<&[E]>,
) -> Option<&[u8]> {
    // R3044 -- generic over the entry, because a Query's chain holds its own kind
    // of entry. A value that arrived as a list of slices after a shared-memory
    // marker has no plain bytes to measure, and answers `None` here as a record
    // that carries no value does: what a capture can say about it is that it is
    // not plain bytes, and the descriptor it holds is not its size.
    // The value is told by its identity, as upstream tells it, and not by the id
    // field an extension that is mandatory shares with it.
    // A repeated value is read by its last entry, as every reader of a received chain picks one
    // (`wz_session_core::ext_view::last_by_eid`).
    wz_session_core::ext_view::last_by_eid(
        extensions?,
        wz_session_core::ext_header::body_eid::QUERY_VALUE,
    )?
    .value_parts()
    .map(|value| value.payload)
}

/// R311y644 (§1.1p) — the SOURCE timestamp a record carries, if it carries one.
///
/// Only `Put` and `Del` do (`out/wz-codecs/msg_put.rs`, `msg_del.rs`; a `Query`,
/// a `Reply` envelope and an `Err` declare no timestamp field at all), and a
/// `Put` carries one only when its `T` flag was set. Extracted HERE rather than
/// in each plane for the reason [`classify`] is: three spellings of "which
/// records have a source clock" is three places for the answer to drift.
#[cfg(feature = "network-codecs")]
pub(crate) fn source_timestamp(
    message: &NetworkMessage,
) -> Option<&wz_session_core::wire::parts::TimestampOwned> {
    use wz_codecs::push::PushOwnedVariant;
    use wz_codecs::reply::ReplyOwnedVariant;
    use wz_codecs::request::RequestOwnedVariant;
    use wz_codecs::response::ResponseOwnedVariant;
    match message {
        NetworkMessage::Push(p) => match &p.body {
            PushOwnedVariant::CodecZenohMsgPut(m) | PushOwnedVariant::Default { body: m, .. } => {
                m.timestamp.as_option()
            }
            PushOwnedVariant::CodecZenohMsgDel(m) => m.timestamp.as_option(),
        },
        NetworkMessage::Request(r) => match &r.body {
            RequestOwnedVariant::CodecZenohMsgPut(m) => m.timestamp.as_option(),
            RequestOwnedVariant::CodecZenohMsgDel(m) => m.timestamp.as_option(),
            _ => None,
        },
        NetworkMessage::Response(r) => match &r.body {
            ResponseOwnedVariant::CodecZenohReply(reply)
            | ResponseOwnedVariant::Default { body: reply, .. } => match &reply.body {
                ReplyOwnedVariant::CodecZenohMsgPut(m)
                | ReplyOwnedVariant::Default { body: m, .. } => m.timestamp.as_option(),
                ReplyOwnedVariant::CodecZenohMsgDel(m) => m.timestamp.as_option(),
            },
            ResponseOwnedVariant::CodecZenohErr(_) => None,
        },
        _ => None,
    }
}

/// `unread` is how many bytes of the record's payload its row was read without
/// ([`crate::field_path::RecordAt::unread`]), which its size counts.
pub(crate) fn classify(
    message: &NetworkMessage,
    unread: usize,
) -> Option<(&WireKeyexpr, KeyexprCounts, RecordKind)> {
    // With `network-codecs` off there is no arm left that can name a record, and
    // the function correctly answers `None` for every one: a decoder that cannot
    // name a Push has no keyexpr to attribute, which is a smaller reach and not
    // a wrong one.
    #[cfg(feature = "network-codecs")]
    {
        let read = read_record(message, unread)?;
        let mut counts = KeyexprCounts::default();
        match read.kind {
            RecordKind::Put => counts.puts = 1,
            RecordKind::Del => counts.dels = 1,
            RecordKind::Query => counts.queries = 1,
            RecordKind::Reply => counts.replies = 1,
            RecordKind::Err => counts.errs = 1,
        }
        if let Some(size) = read.payload {
            counts.record_payload(size);
        }
        Some((read.keyexpr, counts, read.kind))
    }
    #[cfg(not(feature = "network-codecs"))]
    {
        let _ = (message, unread);
        None
    }
}

/// What the census reads off one record before it counts it: the keyexpr it
/// is attributed to, its kind, and what its payload amounts to.
#[cfg(feature = "network-codecs")]
struct ReadRecord<'a> {
    keyexpr: &'a WireKeyexpr,
    kind: RecordKind,
    /// `None` when the record has no payload slot the census sizes: a `Del`, a
    /// `Query` with no VALUE ext, the unknown request variant, a `Reply` that
    /// carries a `Del`.
    payload: Option<PayloadSize>,
}

/// The census's payload size of ONE record, or `None` when it sizes none.
///
/// The answer [`classify`] hands to [`KeyexprCounts::record_payload`], read
/// through the same [`read_record`], so a reader that reports one record's
/// size (the field document's `payload_size`, on a `carried` entry) and the
/// census that sums them cannot apply two rules. Over the records of one
/// capture, the `Measured` sizes attributed to a keyexpr add up to that row's
/// `payload_bytes`, and the records whose answer is `Elsewhere` or
/// `Unresolved` number its `unsized_payloads`.
///
/// Gated with the field document, which is its one reader.
#[cfg(all(feature = "network-codecs", feature = "dissect"))]
pub(crate) fn payload_size(message: &NetworkMessage, unread: usize) -> Option<PayloadSize> {
    read_record(message, unread)?.payload
}

/// The one match over the record carriers, which [`classify`] counts and
/// [`payload_size`] reports.
#[cfg(feature = "network-codecs")]
fn read_record(message: &NetworkMessage, unread: usize) -> Option<ReadRecord<'_>> {
    use wz_codecs::push::PushOwnedVariant;
    use wz_codecs::request::RequestOwnedVariant;
    use wz_codecs::response::ResponseOwnedVariant;

    match message {
        NetworkMessage::Push(p) => {
            let (kind, payload) = match &p.body {
                PushOwnedVariant::CodecZenohMsgPut(put)
                | PushOwnedVariant::Default { body: put, .. } => {
                    (RecordKind::Put, Some(measured_put(put, unread)))
                }
                PushOwnedVariant::CodecZenohMsgDel(_) => (RecordKind::Del, None),
            };
            Some(ReadRecord {
                keyexpr: &p.keyexpr.body,
                kind,
                payload,
            })
        }
        NetworkMessage::Request(r) => {
            let (kind, payload) = match &r.body {
                RequestOwnedVariant::CodecZenohMsgPut(put) => {
                    (RecordKind::Put, Some(measured_put(put, unread)))
                }
                RequestOwnedVariant::CodecZenohMsgDel(_) => (RecordKind::Del, None),
                // R311y637 (§1.1w) — a query's VALUE is not a field of the
                // message, it is an ext. Looking only at the body and
                // reporting `0` was a confident answer to a question this
                // decoder cannot answer; asking the chain separates the
                // query that carries nothing (a real zero) from the one
                // whose payload this build cannot measure.
                // R311y640 (§1.1w) — the ext is asked for its BYTES, and
                // those bytes are then asked for their size. R311y637 could
                // only reach the first half and so reported every valued
                // query as unmeasurable; the payload's own z32 prefix was on
                // the wire inside the ext the whole time.
                RequestOwnedVariant::CodecZenohQuery(q) => (
                    RecordKind::Query,
                    query_body_bytes(q.extensions.entries()).map(query_value_bytes),
                ),
                // The unknown request variant is decoded INTO a `Query` body by
                // the codec's declared default arm, but nothing says the bytes
                // were a query — so its chain is not read for a query body
                // either. It keeps the honest zero it always had.
                RequestOwnedVariant::Default { .. } => (RecordKind::Query, None),
                // A body a build reads past by its framing is one of a tag the codec reads as a
                // Query's, and nothing of it is read to measure.
                RequestOwnedVariant::Crossed(_) => (RecordKind::Query, None),
            };
            Some(ReadRecord {
                keyexpr: &r.keyexpr.body,
                kind,
                payload,
            })
        }
        NetworkMessage::Response(r) => {
            use wz_codecs::reply::ReplyOwnedVariant;
            let (kind, payload) = match &r.body {
                // A reply carrying a `MsgPut` stays a REPLY here, and the
                // choice is deliberate: the kinds partition the records
                // exactly as the counters do, so `kind == reply` and
                // `KeyexprCounts::replies` can never disagree about the
                // same record. A reader after reply payloads writes
                // `kind == reply and bytes > 0`, which is one term longer
                // and never ambiguous.
                ResponseOwnedVariant::CodecZenohReply(reply)
                | ResponseOwnedVariant::Default { body: reply, .. } => match &reply.body {
                    // The marker rides the INNER Put, not the `Reply`
                    // wrapper: upstream's `ReplyBody` IS `PushBody`
                    // (`zenoh-protocol-1.5.0/src/zenoh/reply.rs:53`) and the
                    // `Reply` itself declares no shm ext, so the chain to
                    // ask is the one this arm already holds.
                    ReplyOwnedVariant::CodecZenohMsgPut(put)
                    | ReplyOwnedVariant::Default { body: put, .. } => {
                        (RecordKind::Reply, Some(measured_put(put, unread)))
                    }
                    ReplyOwnedVariant::CodecZenohMsgDel(_) => (RecordKind::Reply, None),
                },
                // An `Err` carries the shm ext in its own right —
                // `zextunit!(0x2, true)`, the same identity on a different
                // carrier (`zenoh-protocol-1.5.0/src/zenoh/err.rs:49-68`).
                ResponseOwnedVariant::CodecZenohErr(err) => (
                    RecordKind::Err,
                    Some(measured_payload(
                        err.payload.as_slice(),
                        unread,
                        err.extensions.entries(),
                    )),
                ),
            };
            Some(ReadRecord {
                keyexpr: &r.keyexpr.body,
                kind,
                payload,
            })
        }
        _ => None,
    }
}

/// Aggregate an entire [`crate::Dissection`] — every stream flow and every
/// datagram flow, each resolved against its own id spaces.
pub fn aggregate(dissection: &crate::Dissection) -> ThroughputTable {
    aggregate_where(dissection, &Filter::any())
}

/// R311y616 (§1.1f) — the same aggregation, over the records a selector picks.
///
/// The production entry point for [`crate::filter`]: a caller holding a
/// selector string parses it once and hands the compiled filter here, and the
/// table it gets back carries [`ThroughputTable::selection`] so the totals are
/// never read without the count of records the selector could not judge.
pub fn aggregate_where(dissection: &crate::Dissection, filter: &Filter) -> ThroughputTable {
    aggregate_grouped(
        dissection,
        filter,
        &crate::node::session_grouping(dissection),
    )
}

/// R2457 (open-debt item 702) — the same aggregation, against a grouping the
/// caller already has.
///
/// # The ORDER this fix costs, named
///
/// The keyexpr fold resolves as it WALKS — a `DeclKexpr` arriving later must
/// not retroactively name an earlier record's alias, which
/// `crate::exchange::ExchangeTable::observe_message` states as the rule for its
/// own resolution and which this plane obeys too. So the session grouping has to
/// be COMPLETE before the first record is folded, and the node census that
/// produces it walks every message list. A caller of [`aggregate_where`] pays
/// for that walk twice over a capture: once in the census, once in the fold.
///
/// Three ways out were weighed and two rejected:
///
/// * a SECOND PASS — this. The census walk is the cheap one: `crate::node`
///   matches handshake message kinds and reads no payload, no keyexpr and no
///   size, where this plane resolves and sizes every record. And a consumer
///   rendering a report already computes the census for its own plane, which is
///   why this entry point exists — hand it in and the second walk is not made
///   at all.
/// * a DEFERRED resolve — buffer the misses and re-resolve once every list is
///   folded. REJECTED: it is precisely the retroactive naming the rule above
///   forbids, and it would arrive silently, as a resolution rate that improved
///   while the meaning of a resolved keyexpr quietly changed.
/// * a live tap answering "not yet" — not an alternative but the FALLBACK. A
///   tap has no completed census, calls no
///   [`KeyexprSpaces::enter_flow`], and gets per-flow spaces plus
///   [`UnresolvedCause::NoSession`] on what it misses, which is the honest
///   answer rather than a deferral.
pub fn aggregate_grouped(
    dissection: &crate::Dissection,
    filter: &Filter,
    grouping: &crate::node::SessionGrouping,
) -> ThroughputTable {
    // R311y721 — EVERY list this capture holds, through the dissection's own
    // enumeration. Naming the two flow tables here is what left this plane
    // blind to a serial line, which is in neither: see
    // `Dissection::message_lists`.
    //
    // R2508 (open-debt item 713) — and in the order the CAPTURE holds them, not
    // list by list. The heading of this module is "One pass, in capture order",
    // and until this round the walk was in LIST order: a session's two links are
    // two lists, so a declaration sent on the second one could not name a
    // reference sent earlier on the first, and the miss was reported as
    // `UnresolvedCause::NoDeclaration` — a statement about the SESSION, made
    // because of where the bytes were rather than when.
    //
    // The rule the heading protects is untouched: the order is the capture's, so
    // a declaration still cannot name a reference that preceded it. What changes
    // is only that "preceded" is now measured on the capture and not on the walk.
    //
    // The fold itself is [`AggFold`], one value that a caller may also keep and
    // continue (see `crate::ordered_fold`), so this walk and a resumed one run the
    // SAME code over the same messages.
    let mut fold = AggFold::begin(dissection, filter, grouping);
    crate::ordered_fold::fold_whole_capture(&mut fold, dissection, grouping);
    fold.table
}

/// The keyexpr plane's fold over the messages of a capture, in capture order, as
/// a value that can be kept and continued.
///
/// Everything [`aggregate_grouped`] used to hold in locals is a field here: the
/// table, the id spaces ONE instance for the capture (per list it was the defect
/// R2457 fixed), and the selector with its `zid` terms already read against THIS
/// capture's zids. That last is why a fold is made against a grouping and is only
/// continued against an equal one: the same selector can be a unique prefix in one
/// capture and an ambiguous one in the next (see `Filter::resolved_against`).
#[derive(Debug, Clone)]
pub(crate) struct AggFold {
    table: ThroughputTable,
    filter: Filter,
}

impl AggFold {
    /// A fold that has taken no message.
    pub(crate) fn begin(
        dissection: &crate::Dissection,
        filter: &Filter,
        grouping: &crate::node::SessionGrouping,
    ) -> Self {
        // A `zid` prefix in the selector is read against THIS capture's zids before
        // any record is judged: the grouping already holds the node census.
        let resolved = grouping.resolve(filter);
        let mut table = ThroughputTable::new();
        // R311y638 (§1.1r) — the origin comes from the DISSECTION, which is the
        // only thing that has seen every packet. Set before the first fold, so no
        // record is judged against a half-known capture.
        table.capture_origin_ms = dissection.capture_origin_ms();
        Self {
            table,
            filter: resolved.filter().clone(),
        }
    }

    /// The table as it stands, for a caller that keeps folding.
    pub(crate) fn table(&self) -> ThroughputTable {
        self.table.clone()
    }
}

impl crate::ordered_fold::OrderedFold for AggFold {
    fn fixed_key_ids(&self) -> Vec<(u64, &str)> {
        Vec::new()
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

    fn relist(&mut self, moves: &ListMoves) {
        let Self { table, filter: _ } = self;
        table.relist(moves);
    }

    fn feed(
        &mut self,
        frame: &crate::messages::Row<'_>,
        ctx: crate::node::ListContext<'_>,
        keys: &mut KeyexprSpaces,
    ) {
        self.table
            .observe_frame_where(frame, &self.filter, ctx, keys);
    }
}

/// R311y621 (§1.1k) — what this plane can still do when the DECODER cannot
/// name the data plane.
///
/// Its own module, and the `not(...)` is the point: the tests below cannot be
/// asked of a build that HAS the network codecs, exactly as the module beside
/// them cannot be asked of a build that lacks them. Between the two, the plane
/// has an assertion in both worlds instead of only the one a default build
/// happens to be in.
#[cfg(all(test, not(feature = "network-codecs")))]
mod no_codec_tests {
    use super::*;
    use crate::datagram_tests::{frame_carrying, push, sender_space, udp_packet};
    use crate::link::LINKTYPE_ETHERNET;
    use crate::Dissection;

    /// THE ANSWER TO §1.1k, and it is not the one the register carried.
    ///
    /// The register said this build "resolves only `id == 0` literals". It
    /// resolves NOTHING: `classify` answers `None` for every record here,
    /// because the variants it matches do not exist without the codecs, so no
    /// keyexpr is ever reached and no row is ever created. The comment beside
    /// `observe_message` describing a literal-only reach is describing a path
    /// the `classify` guard in front of it makes unreachable.
    ///
    /// What the plane DOES do is the half worth gating: it reports the traffic
    /// as UNREAD. A record this build cannot name does not go quietly missing —
    /// it halts the batch walk, and the halt plus its unparsed byte count reach
    /// `gaps()`. So the degradation is a LOSS REPORT and not silence, which is
    /// the difference between a total a reader may trust and one they may not.
    #[test]
    fn a_build_without_the_network_codecs_reports_the_traffic_as_unread() {
        let record = push(sender_space(0, Some("demo/topic")), &[0u8; 12]);
        let wire = frame_carrying(&record);
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet([10, 0, 0, 1], 43210, [10, 0, 0, 2], 7447, &wire),
        );

        let table = aggregate(&d);
        assert_eq!(
            table.records(),
            0,
            "no record can be named, so none may be counted"
        );
        assert!(table.rows().is_empty(), "and no row may be invented");
        assert_eq!(
            table.unresolved_records(),
            0,
            "an unresolved ALIAS is a record read and not attributed; \
             nothing here was read"
        );

        let gaps = table.gaps();
        assert!(
            !gaps.is_clean(),
            "the whole point: the shortfall must be visible"
        );
        assert_eq!(gaps.halted_batches, 1);
        assert!(
            gaps.unparsed_bytes >= record.len(),
            "the halt absorbs the record it could not name: {gaps:?}"
        );
        assert_eq!(gaps.undecompressible_batches, 0);
    }

    /// THE CONTROL: a build that cannot name the data plane still reads the
    /// TRANSPORT around it, so an empty capture is distinguishable from an
    /// unread one. Without this the assertion above would be satisfied by a
    /// plane that reported a halt for every frame ever.
    #[test]
    fn a_frame_carrying_nothing_is_not_reported_as_unread() {
        let wire = frame_carrying(&[]);
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet([10, 0, 0, 1], 43210, [10, 0, 0, 2], 7447, &wire),
        );

        let table = aggregate(&d);
        assert!(
            table.gaps().is_clean(),
            "an empty batch is not a batch that could not be read: {:?}",
            table.gaps()
        );
        assert_eq!(table.records(), 0);
    }
}

// R311y614 — the whole module is gated, on the same rule the `Fragment` census
// entry follows for `reassembly`: these tests assert what a build WITH the
// network codecs does, and a build without them cannot be asked. Gating the
// module rather than each test keeps the two from drifting.
#[cfg(all(test, feature = "network-codecs"))]
pub(crate) mod tests {
    use super::*;
    use crate::datagram_tests::{push, push_stamped, sender_space, udp_packet};
    use crate::link::LINKTYPE_ETHERNET;
    use crate::Dissection;

    use wz_codecs::lent::{Wireexpr, WireexprNonlocal, WireexprVariant};

    mod benches;

    /// The two endpoints. `.1` sorts below `.2`, so `.1 -> .2` is
    /// [`Direction::A`] — asserted rather than assumed by
    /// [`the_directions_are_the_ones_this_module_thinks_they_are`].
    const LOW: [u8; 4] = [10, 0, 0, 1];
    const HIGH: [u8; 4] = [10, 0, 0, 2];

    /// `M=0` — the id lives in the RECEIVER's space. zenoh emits this shape as
    /// soon as the far side has declared anything (`resource.rs:625`).
    fn receiver_space(
        id: wz_session_core::wire_id::ExprId,
        suffix: Option<&'static str>,
    ) -> Wireexpr<'static> {
        Wireexpr {
            body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                id,
                suffix_len: suffix.map(|s| s.len() as u64).into(),
                suffix: suffix.map(|s| wz_codecs::Text::try_from(s).unwrap()).into(),
            }),
        }
    }

    /// A `Push` carrying a `MsgDel` under `keyexpr`.
    ///
    /// The second KIND on this plane, and it exists so a `kind` term has two
    /// answers to tell apart: a fixture of nothing but Puts cannot distinguish
    /// a view that reads the record's kind from one that hardwires it, because
    /// the hardwired guess would be right every time.
    fn push_del(keyexpr: Wireexpr<'static>) -> Vec<u8> {
        let has_suffix = match &keyexpr.body {
            WireexprVariant::WireexprLocal(a) => a.suffix.is_some(),
            WireexprVariant::WireexprNonlocal(a) => a.suffix.is_some(),
        };
        let n_flag = if has_suffix {
            wz_codecs::wire_const::FLAG_N_N
        } else {
            0
        };
        wz_codecs::lent::Push {
            header: wz_codecs::lent::Push::default().header | n_flag,
            keyexpr,
            body: wz_codecs::lent::PushVariant::CodecZenohMsgDel(
                wz_codecs::lent::MsgDel::default(),
            ),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// `DeclKexpr`: bind `id` to the literal `suffix` in the SENDER's space.
    fn declare_kexpr(id: u64, suffix: &'static str) -> Vec<u8> {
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

    /// R2385— a `DeclKexpr` binding `id` to `scope` + `suffix`, as a decoded
    /// message rather than as bytes, so a `KeyexprSpaces` can absorb it
    /// directly.
    ///
    /// The arm is `WireexprLocal` because that is what wz's decoder yields for
    /// EVERY inbound DeclKexpr — the D_KEXPR header has no bit 6 to derive it
    /// from, so the generated `decl_kexpr` decoder passes it as a literal.
    /// The fixture is therefore the wire shape, not a choice.
    fn declared(
        id: u64,
        scope: wz_session_core::wire_id::ExprId,
        suffix: Option<&'static str>,
    ) -> wz_codecs::declare::DeclareOwned<wz_codecs::Heap> {
        wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(
                wz_codecs::lent::DeclKexpr {
                    header: wz_session_core::wire_const::D_MID_KEXPR
                        | wz_session_core::wire_const::FLAG_D_N,
                    id,
                    keyexpr: sender_space(scope, suffix),
                    extensions: Default::default(),
                },
            ),
            ..Default::default()
        }
        .try_into_owned_in::<wz_codecs::Heap>()
        .expect("fixture fits the owned form")
    }

    /// What is given up of an id's history: the names no held row was read under. A
    /// row on each side of the stretch still has its own, and one that turns up
    /// inside it has none, which is not the name the id had before.
    #[test]
    fn a_name_no_held_row_reads_is_unresolved_there_and_never_anothers() {
        let mut spaces = KeyexprSpaces::new();
        for (at, name) in [(10, "a"), (20, "b"), (30, "c"), (40, "d")] {
            spaces.at_row(at, 0, at as u64);
            spaces.absorb(Direction::A, &declared(4, 0, Some(name)));
        }
        // An id of the same space whose only name no held row reads.
        spaces.at_row(15, 0, 15);
        spaces.absorb(Direction::A, &declared(5, 0, Some("e")));
        let owner = SpaceOwner::Flow { list: 0, side: 0 };
        let named = |spaces: &mut KeyexprSpaces, id, at| {
            spaces.at_packet(at);
            spaces
                .resolve_parts(spaces.here(), Direction::A, id, None)
                .ok()
        };
        // The rows held stand in another list the ids are read by, at 19, the last
        // under `a`, and at 30, behind the declaration of `c` in the same packet.
        spaces.forget_unread(&IdReaders {
            lists: BTreeMap::from([(owner, alloc::vec![0, 1])]),
            rows: alloc::vec![Vec::new(), alloc::vec![(19, 0), (30, 1)]],
            from: BTreeMap::new(),
        });
        for (at, name) in [
            (9, None),
            (10, Some("a")),
            (19, Some("a")),
            (20, None),
            (29, None),
            (30, Some("c")),
            (39, Some("c")),
            (40, Some("d")),
            (99, Some("d")),
        ] {
            let name = name.map(String::from);
            assert_eq!(named(&mut spaces, 4, at), name, "at {at}");
        }
        assert_eq!(named(&mut spaces, 5, 99).as_deref(), Some("e"));
        assert_eq!(spaces.superseded(), 3, "a, nothing, c and d");

        // A stream that has read up to 25 still reads what stood there and after.
        let mut spaces = KeyexprSpaces::new();
        for (at, name) in [(10, "a"), (20, "b"), (30, "c"), (40, "d")] {
            spaces.at_row(at, 0, at as u64);
            spaces.absorb(Direction::A, &declared(4, 0, Some(name)));
        }
        spaces.forget_unread(&IdReaders {
            lists: BTreeMap::new(),
            rows: Vec::new(),
            from: BTreeMap::from([(owner, (25, 0, 25))]),
        });
        assert_eq!(named(&mut spaces, 4, 19), None);
        assert_eq!(named(&mut spaces, 4, 20).as_deref(), Some("b"));
        assert_eq!(named(&mut spaces, 4, 30).as_deref(), Some("c"));
    }

    /// Rows of one packet are told apart: a name read only by a row between two
    /// declarations of its packet stays, and one no row stands behind goes, however
    /// many more rows the packet holds.
    #[test]
    fn a_name_is_kept_for_the_row_that_reads_it_and_not_for_its_packet() {
        let owner = SpaceOwner::Flow { list: 0, side: 0 };
        let mut spaces = KeyexprSpaces::new();
        for (row, name) in [(0, "a"), (1, "b"), (3, "c")] {
            spaces.at_row(7, 0, row);
            spaces.absorb(Direction::A, &declared(4, 0, Some(name)));
        }
        spaces.forget_unread(&IdReaders {
            lists: BTreeMap::from([(owner, alloc::vec![0])]),
            rows: alloc::vec![alloc::vec![(7, 2), (7, 4)]],
            from: BTreeMap::new(),
        });
        let mut named = |row| {
            spaces.at_row(7, 0, row);
            spaces
                .resolve_parts(spaces.here(), Direction::A, 4, None)
                .ok()
        };
        assert_eq!(named(0), None, "no held row reads under a");
        assert_eq!(named(2).as_deref(), Some("b"));
        assert_eq!(named(4).as_deref(), Some("c"));
    }

    /// The lists of one packet change their places, and what happened there is put
    /// in the order the lists stand in.
    #[test]
    fn a_history_follows_its_lists_to_where_they_stand() {
        let mut spaces = KeyexprSpaces::new();
        spaces.enter_flow([0, 1].map(SpaceOwner::Session));
        for (list, name) in [(0, "first"), (1, "second")] {
            spaces.at_row(7, list, 0);
            spaces.absorb(Direction::A, &declared(4, 0, Some(name)));
        }
        spaces.relist(&ListMoves::of(&[None, Some(0), Some(1)], 2));
        let mut named = |list| {
            spaces.at_row(7, list, 0);
            spaces
                .resolve_parts(spaces.here(), Direction::A, 4, None)
                .ok()
        };
        assert_eq!(named(0), None, "a list that was not there declared nothing");
        assert_eq!(named(1).as_deref(), Some("first"));
        assert_eq!(named(2).as_deref(), Some("second"));
    }

    /// R2385 — an observer resolves a scoped declaration out of EITHER flow
    /// side, because the D_KEXPR header carries no bit saying which one.
    ///
    /// B declares id 4; A then mints id 9 for "<4>/inner". zenoh reads that
    /// scope in the RECEIVER's space (its decoded `mapping` stays
    /// `Mapping::DEFAULT` = `Receiver`), which for a record travelling A→B is
    /// B's — and before this round the arm sent the lookup to A's own table,
    /// where 4 does not exist, so the observer bound nothing and reported id 9
    /// unresolved for the rest of the capture.
    #[test]
    fn a_declared_scope_resolves_out_of_the_side_that_has_it() {
        let mut spaces = KeyexprSpaces::new();
        spaces.absorb(Direction::B, &declared(4, 0, Some("ours/temp")));
        spaces.absorb(Direction::A, &declared(9, 4, Some("/inner")));
        assert_eq!(
            spaces.resolve(
                Direction::A,
                &sender_space(9, None).try_into_owned().unwrap().body
            ),
            Ok("ours/temp/inner".to_string()),
        );
    }

    /// ANTI-VACUITY: the pico reading — a scope naming an id the DECLARER
    /// itself bound — is unchanged. A swap of the two tables breaks this.
    #[test]
    fn a_declared_scope_the_declarer_itself_bound_still_resolves() {
        let mut spaces = KeyexprSpaces::new();
        spaces.absorb(Direction::A, &declared(5, 0, Some("theirs/temp")));
        spaces.absorb(Direction::A, &declared(9, 5, Some("/inner")));
        assert_eq!(
            spaces.resolve(
                Direction::A,
                &sender_space(9, None).try_into_owned().unwrap().body
            ),
            Ok("theirs/temp/inner".to_string()),
        );
    }

    /// Both sides claiming the scope under different literals binds NOTHING —
    /// the observer must not report a keyexpr the wire cannot pin, and reporting
    /// one is exactly what an analyzer's whole output is made of.
    #[test]
    fn a_declared_scope_both_sides_claim_differently_binds_nothing() {
        let mut spaces = KeyexprSpaces::new();
        spaces.absorb(Direction::A, &declared(4, 0, Some("theirs/temp")));
        spaces.absorb(Direction::B, &declared(4, 0, Some("ours/temp")));
        spaces.absorb(Direction::A, &declared(9, 4, Some("/inner")));
        assert_eq!(
            spaces.resolve(
                Direction::A,
                &sender_space(9, None).try_into_owned().unwrap().body
            ),
            Err((Direction::A, 9)),
            "two candidate bases and no bit to choose: bind nothing",
        );
    }

    /// `UndeclKexpr`: drop `id` from the SENDER's space.
    pub(crate) fn undeclare_kexpr(id: u64) -> Vec<u8> {
        wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohUndeclKexpr(
                wz_codecs::lent::UndeclKexpr {
                    header: wz_session_core::wire_const::D_MID_UNDECL_KEXPR,
                    id,
                    extensions: Default::default(),
                },
            ),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// R311y640 (§1.1w) — the ext body zenoh actually puts on the wire for a
    /// query's value: `encoding` then the payload as `[u8;z32]`
    /// (`zenoh-protocol-1.5.0/src/zenoh/mod.rs:196-210`).
    ///
    /// THE FIXTURE THIS REPLACES AGREED WITH THE DEFECT. R311y637 wrote the raw
    /// value bytes here as one opaque blob, because that round's reading was
    /// that the body could not be decomposed — so the sub-decoder added in
    /// R311y640 could never resolve it, and a test asserting "unmeasurable"
    /// passed for a reason that had nothing to do with the wire. The fixture
    /// must produce the shape the wire produces or the plane is being asked a
    /// different question -> [[feedback_a_fixture_can_make_a_defect_unreachable]].
    ///
    /// The length prefix is written with the runtime's own VLE writer rather
    /// than a hand-rolled byte, so the fixture and the reader cannot agree on a
    /// non-canonical encoding that no sender would emit.
    fn query_value_body(payload: &[u8]) -> alloc::vec::Vec<u8> {
        query_value_body_encoded(payload, None)
    }

    /// The same body with `schema` on its encoding, which makes the encoding
    /// prefix SEVERAL bytes wide.
    ///
    /// It exists because the bare form cannot tell a sub-decode from a guess:
    /// `packed_id: 0` with no schema encodes to exactly ONE byte, so a reader
    /// that skipped a hardcoded byte instead of decoding the encoding would land
    /// on the length prefix anyway and every assertion would hold. Measured, not
    /// argued -- that probe passed against the bare fixture alone
    /// -> [[feedback_a_fixture_can_make_a_defect_unreachable]].
    fn query_value_body_encoded(payload: &[u8], schema: Option<&str>) -> alloc::vec::Vec<u8> {
        use wz_codecs::SceSink;
        let mut body = wz_codecs::encoding::Encoding {
            // `zenoh_bytes` (id 0) when no schema, the encoding a value carries
            // when the application declared none. The LSB is the has-schema
            // flag, so setting it shifts the id and adds the two schema fields.
            packed_id: if schema.is_some() { 1 } else { 0 },
            schema_len: schema.map(|s| s.len() as u64).into(),
            schema: schema
                .map(|s| wz_codecs::Bytes::try_from(s.as_bytes()).unwrap())
                .into(),
        }
        .encode_to_vec();
        wz_codecs::VecSink::new(&mut body)
            .write_vle_u64(payload.len() as u64)
            .expect("a Vec sink cannot overflow");
        body.extend_from_slice(payload);
        body
    }

    /// R311y637 (§1.1w) — a `Request` carrying a `Query`, optionally with the
    /// VALUE ext that carries its payload.
    ///
    /// The ext is built from the named id and the ZBUF arm rather than a
    /// literal `0x03` and a hand-set encoding nibble, so the fixture and the
    /// classifier cannot drift apart by agreeing on a wrong number: if
    /// `QUERY_BODY` were wrong, both would move together and this test would
    /// still pass — which is why the constant's own doc cites
    /// `zenoh-protocol-1.5.0/src/zenoh/query.rs:104` instead of asserting it
    /// here.
    pub(crate) fn request_query_valued(
        rid: wz_session_core::wire_id::RequestId,
        keyexpr: Wireexpr<'static>,
        value: Option<&'static [u8]>,
    ) -> Vec<u8> {
        request_query_ext(rid, keyexpr, value.map(query_value_body))
    }

    /// R311y640 (§1.1w) — a query whose VALUE ext is there and whose body this
    /// reader cannot resolve: the z32 prefix claims more bytes than follow it.
    ///
    /// The control the measurable case needs. Without it the axis would have
    /// collapsed from three-valued back to two: R311y637's `None` has to stay
    /// REACHABLE, or "unmeasurable" becomes a state nothing can produce and the
    /// distinction it exists for stops being tested.
    /// A valued query whose encoding carries a SCHEMA, so the prefix the
    /// sub-decoder must walk is wider than one byte.
    pub(crate) fn request_query_valued_with_schema(
        rid: wz_session_core::wire_id::RequestId,
        keyexpr: Wireexpr<'static>,
        value: &[u8],
    ) -> Vec<u8> {
        request_query_ext(
            rid,
            keyexpr,
            Some(query_value_body_encoded(value, Some("application/json"))),
        )
    }

    /// A query whose VALUE ext body is `encoding || payload` with NOTHING between
    /// the two, which is how upstream writes it.
    ///
    /// `commons/zenoh-codec/src/zenoh/mod.rs` @
    /// `// Don't write the length since it is already included in the header`:
    /// the ext's own length bounds the payload, and the encoding is followed
    /// directly by its bytes. `query_value_body` above writes a length between
    /// them, which the classifier tolerates and the field walker reads as the
    /// first byte of the payload; a fixture that asks the field walker where the
    /// payload IS needs the layout that can only put it one place.
    ///
    /// `dissect`: the field document's tests are its only caller.
    #[cfg(feature = "dissect")]
    pub(crate) fn request_query_valued_as_upstream_writes_it(
        rid: wz_session_core::wire_id::RequestId,
        keyexpr: Wireexpr<'static>,
        payload: &[u8],
    ) -> Vec<u8> {
        let mut body = wz_codecs::encoding::Encoding {
            packed_id: 0,
            schema_len: Default::default(),
            schema: Default::default(),
        }
        .encode_to_vec();
        body.extend_from_slice(payload);
        request_query_ext(rid, keyexpr, Some(body))
    }

    pub(crate) fn request_query_truncated(
        rid: wz_session_core::wire_id::RequestId,
        keyexpr: Wireexpr<'static>,
    ) -> Vec<u8> {
        use wz_codecs::SceSink;
        let mut body = wz_codecs::encoding::Encoding {
            packed_id: 0,
            schema_len: Default::default(),
            schema: Default::default(),
        }
        .encode_to_vec();
        wz_codecs::VecSink::new(&mut body)
            .write_vle_u64(99)
            .expect("a Vec sink cannot overflow");
        body.extend_from_slice(b"abc");
        request_query_ext(rid, keyexpr, Some(body))
    }

    /// A `Request` carrying a `Query`, optionally with `body` on the VALUE ext.
    fn request_query_ext(
        rid: wz_session_core::wire_id::RequestId,
        keyexpr: Wireexpr<'static>,
        value: Option<alloc::vec::Vec<u8>>,
    ) -> Vec<u8> {
        use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
        use wz_session_core::ext_header::{body_ext_id, EXT_ENC_ZBUF};
        let has_suffix = match &keyexpr.body {
            WireexprVariant::WireexprLocal(a) => a.suffix.is_some(),
            WireexprVariant::WireexprNonlocal(a) => a.suffix.is_some(),
        };
        let n_flag = if has_suffix {
            wz_codecs::wire_const::FLAG_N_N
        } else {
            0
        };
        // Built OWNED and projected back to the borrowed form, because the
        // borrowed `Query` holds a bounded (heapless) chain this crate has no
        // direct constructor for. `try_as_borrowed` is the codec's own
        // projection, so the fixture goes through the same narrowing a decode
        // does rather than around it.
        let borrowed_default = wz_codecs::lent::Query::default();
        let mut owned: wz_codecs::query::QueryOwned<wz_codecs::Heap> = borrowed_default
            .try_into_owned_in()
            .expect("an empty query owns trivially");
        if let Some(body) = value {
            // R3044 -- a Query's chain holds its own kind of entry; the plain one
            // is the generic entry's ZBuf body moved across.
            owned.extensions = Some(
                wz_session_core::held_list::lawful(wz_session_core::held_list::one_entry(
                    wz_session_core::ext_view::query_ext_from_generic(ExtEntryOwned {
                        header: body_ext_id::QUERY_BODY | EXT_ENC_ZBUF,
                        body: ExtEntryOwnedVariant::CodecZenohExtZbuf(
                            wz_codecs::ext_zbuf::ExtZbufOwned {
                                value_len: body.len() as u64,
                                value: wz_session_core::codec_owned::owned_bytes(&body)
                                    .expect("the fixture value is within the owned bound"),
                            },
                        ),
                    })
                    .expect("the fixture value is an encoding and a payload"),
                ))
                .expect("a chain of one entry follows its law"),
            )
            .into();
            owned.header |= 0x80;
        }
        // The Request is built owned around the owned query, and borrowed back to
        // encode: the borrowed form is invariant in its lifetime, so a `'static`
        // keyexpr and a query borrowed from a local cannot share one.
        let encoded = wz_codecs::request::RequestOwned::<wz_codecs::Heap> {
            header: wz_codecs::lent::Request::default().header | n_flag,
            rid,
            keyexpr: keyexpr.try_into_owned().expect("the fixture key owns"),
            body: wz_codecs::request::RequestOwnedVariant::CodecZenohQuery(owned),
            ..Default::default()
        }
        .try_as_borrowed()
        .expect("the chain is within bounds")
        .encode_to_vec();
        encoded
    }

    /// ANTI-VACUITY for everything below: the fixture really does put a query
    /// WITH a value and a query WITHOUT one on the wire, and they really are
    /// different bytes. Without this leg a build that dropped the ext on encode
    /// would make "the valued query is unsized" and "the bare query is zero"
    /// both true of the same record.
    #[test]
    fn the_fixture_puts_a_valued_query_and_a_bare_one_on_the_wire() {
        let valued = request_query_valued(1, sender_space(0, Some("demo/q")), Some(b"payload"));
        let bare = request_query_valued(1, sender_space(0, Some("demo/q")), None);
        assert_ne!(valued, bare, "the value ext must reach the wire");
        assert!(valued.len() > bare.len());
        let t = aggregate_datagrams(&[(true, valued)]);
        assert_eq!(t.records(), 1, "the valued query decodes as one record");
        assert_eq!(t.walked_records(), 1);
    }

    /// §1.1w. A query's value rides its ext chain, and R311y637 could see THAT
    /// it was there without seeing HOW BIG it was, so it reported the record as
    /// carrying an unmeasurable payload. R311y640 measures it: the ext body is
    /// `encoding` then the payload as `[u8;z32]`, so the number was on the wire
    /// the whole time, one sub-decode in.
    ///
    /// THREE legs, because the axis is three-valued and each state has to be
    /// reachable. A valued query is MEASURED. A bare query keeps its zero AS A
    /// MEASUREMENT — had the fix been "every query is known now", nothing would
    /// tell that zero from the one below. And a query whose body this reader
    /// cannot resolve stays UNMEASURABLE, which is the state R311y637 added and
    /// this round must not delete.
    #[test]
    fn a_querys_value_is_measured_and_an_unresolvable_body_still_is_not() {
        let valued = aggregate_datagrams(&[(
            true,
            request_query_valued(1, sender_space(0, Some("demo/q")), Some(b"payload")),
        )]);
        assert_eq!(
            valued.unsized_payloads(),
            0,
            "the payload's own length prefix is inside the ext"
        );
        assert_eq!(
            valued.total_payload_bytes(),
            b"payload".len() as u64,
            "and it is the application bytes, not the ext body"
        );
        let row = valued.row("demo/q").expect("the query has a row");
        assert!(row.totals().payload_is_complete());

        // THE LEG THAT SEPARATES A DECODE FROM A GUESS. The encoding here is
        // several bytes wide, so a reader that skipped a fixed width would read
        // the length prefix out of the middle of the schema name.
        let schema_valued = aggregate_datagrams(&[(
            true,
            request_query_valued_with_schema(3, sender_space(0, Some("demo/q")), b"payload"),
        )]);
        assert_eq!(schema_valued.unsized_payloads(), 0);
        assert_eq!(
            schema_valued.total_payload_bytes(),
            b"payload".len() as u64,
            "the encoding prefix is walked, not assumed to be one byte"
        );

        let truncated = aggregate_datagrams(&[(
            true,
            request_query_truncated(2, sender_space(0, Some("demo/q"))),
        )]);
        assert_eq!(
            truncated.unsized_payloads(),
            1,
            "a body claiming more bytes than follow it is not measured from its claim"
        );
        assert_eq!(truncated.total_payload_bytes(), 0);
        assert!(!truncated
            .row("demo/q")
            .expect("row")
            .totals()
            .payload_is_complete());

        let bare = aggregate_datagrams(&[(
            true,
            request_query_valued(2, sender_space(0, Some("demo/q")), None),
        )]);
        assert_eq!(
            bare.unsized_payloads(),
            0,
            "a query with no value carries nothing, and that is measured"
        );
        assert!(bare
            .row("demo/q")
            .expect("row")
            .totals()
            .payload_is_complete());
    }

    /// The consequence for a selector, across all three states of the axis.
    ///
    /// `bytes > 0` over a query carrying seven bytes now decides YES. It said
    /// `no` before R311y637 (a confident wrong answer) and `undecided` after it
    /// (an honest one this reader no longer has to give). The undecided state
    /// stays reachable through a body this reader genuinely cannot resolve, and
    /// the bare query is still decidably `no` — so each of the three is
    /// produced by a different record rather than asserted about the same one.
    #[test]
    fn a_bytes_term_decides_a_measured_query_and_declines_an_unresolvable_one() {
        let filter = Filter::parse("bytes > 0").expect("parses");
        let truncated = {
            let mut d = Dissection::new();
            let wire = crate::datagram_tests::frame_carrying(&request_query_truncated(
                9,
                sender_space(0, Some("demo/q")),
            ));
            d.push_packet(
                LINKTYPE_ETHERNET,
                0,
                &udp_packet(LOW, 43210, HIGH, 7447, &wire),
            );
            aggregate_where(&d, &filter).selection()
        };
        assert_eq!(
            truncated,
            Selection {
                matched: 0,
                rejected: 0,
                undecided: 1
            },
            "a body this reader cannot resolve is still real and unmeasured"
        );

        let valued = {
            let mut d = Dissection::new();
            let wire = crate::datagram_tests::frame_carrying(&request_query_valued(
                1,
                sender_space(0, Some("demo/q")),
                Some(b"payload"),
            ));
            d.push_packet(
                LINKTYPE_ETHERNET,
                0,
                &udp_packet(LOW, 43210, HIGH, 7447, &wire),
            );
            aggregate_where(&d, &filter).selection()
        };
        assert_eq!(
            valued,
            Selection {
                matched: 1,
                rejected: 0,
                undecided: 0
            },
            "seven bytes, and the wire said so"
        );

        let bare = {
            let mut d = Dissection::new();
            let wire = crate::datagram_tests::frame_carrying(&request_query_valued(
                2,
                sender_space(0, Some("demo/q")),
                None,
            ));
            d.push_packet(
                LINKTYPE_ETHERNET,
                0,
                &udp_packet(LOW, 43210, HIGH, 7447, &wire),
            );
            aggregate_where(&d, &filter).selection()
        };
        assert_eq!(bare.rejected, 1, "no value really is no bytes");
        assert!(bare.is_decisive());

        let put = aggregate_where(
            &{
                let mut d = Dissection::new();
                let wire = crate::datagram_tests::frame_carrying(&push(
                    sender_space(0, Some("demo/q")),
                    b"payload",
                ));
                d.push_packet(
                    LINKTYPE_ETHERNET,
                    0,
                    &udp_packet(LOW, 43210, HIGH, 7447, &wire),
                );
                d
            },
            &filter,
        )
        .selection();
        assert_eq!(put.matched, 1, "a sized payload still decides");
        assert!(put.is_decisive());
    }

    /// R311y639 (§4.30) — which body ext, if any, a fixture hangs on its
    /// carrier.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) enum BodyExt {
        /// No chain at all.
        None,
        /// `zextunit!(0x2, true)` — the SHM marker. The payload slot is a
        /// DESCRIPTOR and the data never crossed the network.
        ShmMarker,
        /// A ZBUF at the SAME 4-bit id with NO mandatory bit: a DIFFERENT
        /// extension that an id-only matcher would read as the marker above.
        /// The discriminator, in the R311y505 direction that silences a
        /// payload this crate could have measured.
        ForeignAtTheSameId,
    }

    impl BodyExt {
        fn entry(self) -> Option<wz_codecs::lent::ExtEntry<'static>> {
            use wz_codecs::lent::{ExtEntry, ExtEntryVariant};
            use wz_session_core::ext_header::{body_ext_id, EXT_ENC_ZBUF, EXT_FLAG_M};
            match self {
                BodyExt::None => None,
                BodyExt::ShmMarker => Some(ExtEntry {
                    header: body_ext_id::SHM | EXT_FLAG_M,
                    body: ExtEntryVariant::CodecZenohExtUnit(
                        wz_codecs::ext_unit::ExtUnit::default(),
                    ),
                }),
                BodyExt::ForeignAtTheSameId => Some(ExtEntry {
                    header: body_ext_id::SHM | EXT_ENC_ZBUF,
                    body: ExtEntryVariant::CodecZenohExtZbuf(wz_codecs::lent::ExtZbuf {
                        value_len: 1,
                        value: wz_codecs::Bytes::try_from(&[0xABu8] as &[u8]).unwrap(),
                    }),
                }),
            }
        }
    }

    /// R311y639 (§4.30) — which of the four `classify` arms that hold a sizable
    /// slot is carrying it.
    ///
    /// One fixture across all four, because the defect was not in any one of
    /// them: each wrote its own `payload_bytes = <field>.len()` and each was
    /// equally unable to say "unknown". A per-carrier fixture would have let
    /// three of them stay wrong while the fourth was fixed.
    #[derive(Clone, Copy)]
    pub(crate) enum Carrier {
        Push,
        Request,
        Reply,
        Err,
    }

    /// A record carrying `payload` under `keyexpr`, in `carrier`, with `ext` on
    /// its zenoh-body chain.
    pub(crate) fn record_with_body_ext(
        carrier: Carrier,
        keyexpr: &'static str,
        payload: &'static [u8],
        ext: BodyExt,
    ) -> Vec<u8> {
        use wz_codecs::wire_const::{FLAG_N_N, FLAG_Z_ERR_Z, FLAG_Z_PUT_Z};
        // A Put picks its payload layout by the whole identity of the extensions
        // in its chain (`msg_put.scxml`, `extensions.has(0x12)`), as upstream's
        // decoder does, so an extension at the marker's id that is not the marker
        // leaves it in the plain layout: the `else` arm below builds it, and so
        // it is representable on every carrier.
        let entry = ext.entry();
        let z_put = if entry.is_some() { FLAG_Z_PUT_Z } else { 0 };
        let put = if ext == BodyExt::ShmMarker {
            // The marker makes the payload sliced: one slice of kind SHM_PTR
            // whose bytes stand in for the descriptor, and no inline pair. The
            // marker is the chain's whole content, so the arm holds it by its
            // place and no other entry.
            wz_codecs::lent::MsgPut {
                header: wz_codecs::lent::MsgPut::default().header | z_put,
                slice_count: Some(1).into(),
                extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::Has0x12 {
                    extensions: Default::default(),
                    slices: wz_codecs::Bounded::new(
                        wz_codecs::BoundedList::try_from_iter(core::iter::once(
                            wz_codecs::lent::ZbufSlice {
                                kind: u32::from(wz_session_core::put_payload::SLICE_KIND_SHM_PTR),
                                len: payload.len() as u64,
                                bytes: wz_codecs::Bytes::try_from(payload).unwrap(),
                            },
                        ))
                        .expect("one slice"),
                    )
                    .unwrap(),
                },
                ..Default::default()
            }
        } else {
            wz_codecs::lent::MsgPut {
                header: wz_codecs::lent::MsgPut::default().header | z_put,
                payload_len: Some(payload.len() as u64).into(),
                extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                    extensions: entry.clone().map(|e| {
                        wz_codecs::Chain::new(
                            wz_codecs::BoundedList::try_from_iter(core::iter::once(e))
                                .expect("one entry"),
                        )
                        .expect("an extension other than the marker")
                    }),
                    payload: wz_codecs::Bytes::try_from(payload).unwrap(),
                },
                ..Default::default()
            }
        };
        let kexpr = sender_space(0, Some(keyexpr));
        match carrier {
            Carrier::Push => wz_codecs::lent::Push {
                header: wz_codecs::lent::Push::default().header | FLAG_N_N,
                keyexpr: kexpr,
                body: wz_codecs::lent::PushVariant::CodecZenohMsgPut(put),
                ..Default::default()
            }
            .encode_to_vec(),
            Carrier::Request => wz_codecs::lent::Request {
                header: wz_codecs::lent::Request::default().header | FLAG_N_N,
                rid: 11,
                keyexpr: kexpr,
                body: wz_codecs::lent::RequestVariant::CodecZenohMsgPut(put),
                ..Default::default()
            }
            .encode_to_vec(),
            Carrier::Reply => wz_codecs::lent::Response {
                header: wz_codecs::lent::Response::default().header | FLAG_N_N,
                request_id: 11,
                keyexpr: kexpr,
                body: wz_codecs::lent::ResponseVariant::CodecZenohReply(wz_codecs::lent::Reply {
                    body: wz_codecs::lent::ReplyVariant::CodecZenohMsgPut(put),
                    ..Default::default()
                }),
                ..Default::default()
            }
            .encode_to_vec(),
            // The ERR carrier does NOT wrap a Put: it declares `encoding` and
            // `payload` as its own fields, and its own shm ext beside them.
            Carrier::Err => {
                let z_err = if entry.is_some() { FLAG_Z_ERR_Z } else { 0 };
                wz_codecs::lent::Response {
                    header: wz_codecs::lent::Response::default().header | FLAG_N_N,
                    request_id: 11,
                    keyexpr: kexpr,
                    body: wz_codecs::lent::ResponseVariant::CodecZenohErr(wz_codecs::lent::Err {
                        header: wz_codecs::lent::Err::default().header | z_err,
                        extensions: entry
                            .map(|e| {
                                wz_codecs::Bounded::new(
                                    wz_codecs::BoundedList::try_from_iter(core::iter::once(e))
                                        .expect("one entry"),
                                )
                                .unwrap()
                            })
                            .into(),
                        payload_len: payload.len() as u64,
                        payload: wz_codecs::Bytes::try_from(payload).unwrap(),
                        ..Default::default()
                    }),
                    ..Default::default()
                }
                .encode_to_vec()
            }
        }
    }

    const CARRIERS: [(Carrier, &str); 4] = [
        (Carrier::Push, "push"),
        (Carrier::Request, "request"),
        (Carrier::Reply, "reply"),
        (Carrier::Err, "err"),
    ];

    /// ANTI-VACUITY for everything below. Each carrier really does put three
    /// DIFFERENT byte strings on the wire, and each really decodes as one
    /// record this plane attributes to the keyexpr.
    ///
    /// Without this leg an encoder that dropped the ext chain would make "the
    /// descriptor is unsized" and "the plain payload is measured" both true of
    /// one identical record, and a carrier whose ext broke the decode outright
    /// would look like a carrier that simply reported no bytes.
    #[test]
    fn each_carrier_puts_three_distinct_records_on_the_wire() {
        for (carrier, name) in CARRIERS {
            let shm = record_with_body_ext(carrier, "demo/shm", b"descriptor", BodyExt::ShmMarker);
            let plain = record_with_body_ext(carrier, "demo/shm", b"descriptor", BodyExt::None);
            assert_ne!(shm, plain, "{name}: the marker must reach the wire");
            let mut records = alloc::vec![(&shm, "shm"), (&plain, "plain")];
            // The third record is an extension at the marker's id that is not the
            // marker. Every carrier can hold it: the Put codec tells the marker by
            // its whole identity, as upstream's decoder does, so such an extension
            // leaves a Put in its plain layout.
            let foreign = record_with_body_ext(
                carrier,
                "demo/shm",
                b"descriptor",
                BodyExt::ForeignAtTheSameId,
            );
            assert_ne!(shm, foreign, "{name}: the two exts must differ on the wire");
            records.push((&foreign, "foreign"));
            for (bytes, which) in records {
                let t = aggregate_datagrams(&[(true, bytes.clone())]);
                assert_eq!(t.records(), 1, "{name}/{which}: one record");
                assert!(
                    t.row("demo/shm").is_some(),
                    "{name}/{which}: attributed to the keyexpr"
                );
            }
        }
    }

    /// §4.30, THE DEFECT, on all four carriers that hold a sizable slot.
    ///
    /// The SHM marker means the payload slot holds a DESCRIPTOR and the
    /// application's bytes never traversed the network at all
    /// (`zenoh-protocol-1.5.0/src/zenoh/put.rs:71-75`, `err.rs:49-68` —
    /// `zextunit!(0x2, true)`). This plane was reporting that slot's length as
    /// an application byte total: a confident number for a quantity no length
    /// on this wire holds. The [`crate::payload`] plane had refused to judge
    /// the same bytes since R311y622, so the two planes were answering one
    /// question two ways.
    ///
    /// The control leg is the whole test. A record with NO marker keeps its
    /// number and keeps it as a MEASUREMENT; had the fix been "a Put with any
    /// ext chain is unknown", this leg would fail.
    #[test]
    fn a_descriptor_slot_is_unsized_on_every_carrier_and_a_plain_one_is_measured() {
        for (carrier, name) in CARRIERS {
            let shm = aggregate_datagrams(&[(
                true,
                record_with_body_ext(carrier, "demo/shm", b"descriptor", BodyExt::ShmMarker),
            )]);
            assert_eq!(
                shm.unsized_payloads(),
                1,
                "{name}: the slot is a descriptor"
            );
            assert_eq!(
                shm.total_payload_bytes(),
                0,
                "{name}: a floor, and `unsized_payloads` is what says so"
            );
            assert!(!shm
                .row("demo/shm")
                .expect("row")
                .totals()
                .payload_is_complete());

            let plain = aggregate_datagrams(&[(
                true,
                record_with_body_ext(carrier, "demo/shm", b"descriptor", BodyExt::None),
            )]);
            assert_eq!(
                plain.unsized_payloads(),
                0,
                "{name}: no marker, so the bytes are the bytes"
            );
            assert_eq!(plain.total_payload_bytes(), b"descriptor".len() as u64);
            assert!(plain
                .row("demo/shm")
                .expect("row")
                .totals()
                .payload_is_complete());
        }
    }

    /// R311y646 (§4.28 / §4.34) — THE DEFECT: "unmeasured" was two facts under
    /// one name, and one of them has a number.
    ///
    /// An SHM descriptor and an unresolvable `Query` body both landed in
    /// `unsized_payloads`, and a reader could not tell them apart although what
    /// they should do about each is opposite. The descriptor's application bytes
    /// went through shared memory and are NOT IN THIS FILE at any resolution —
    /// a better decoder recovers nothing. The query's bytes are here, inside the
    /// ext, merely unseparated from the encoding ahead of them — and the ext's
    /// own extent bounds them, so the capture can state a ceiling.
    ///
    /// Both fixtures report ONE unsized payload, which is what makes them
    /// indistinguishable before the split and what this test pins first.
    #[test]
    fn an_absent_payload_and_an_unseparated_one_are_different_facts() {
        let shm = aggregate_datagrams(&[(
            true,
            record_with_body_ext(Carrier::Push, "demo/shm", b"descriptor", BodyExt::ShmMarker),
        )]);
        let unresolved = aggregate_datagrams(&[(
            true,
            request_query_truncated(2, sender_space(0, Some("demo/q"))),
        )]);

        // ANTI-VACUITY, and the shape of the old answer: the count both reports
        // is the same count.
        assert_eq!(shm.unsized_payloads(), 1);
        assert_eq!(unresolved.unsized_payloads(), 1);

        assert_eq!(
            shm.unmeasured_payloads(),
            UnmeasuredPayloads {
                elsewhere: 1,
                unresolved: 0,
                at_most_bytes: 0
            },
            "a descriptor's slot bounds NOTHING about the application's bytes"
        );
        assert_eq!(
            shm.payload_bytes_ceiling(),
            0,
            "so the ceiling is the floor: this capture says nothing about them"
        );

        let u = unresolved.unmeasured_payloads();
        assert_eq!((u.elsewhere, u.unresolved), (0, 1));
        // THE BOUND IS READ OFF THE WIRE, not invented: the fixture's ext body
        // is a one-byte encoding, a length prefix claiming 99, and three bytes
        // behind it. Three is what is present, and three is the ceiling.
        assert_eq!(
            u.at_most_bytes, 3,
            "the bytes behind the prefix, not the 99 the prefix claims"
        );
        assert_eq!(unresolved.total_payload_bytes(), 0, "the floor");
        assert_eq!(unresolved.payload_bytes_ceiling(), 3);

        // AND THE BOUND IS NOT A MEASUREMENT. `bytes == 3` would select this
        // record if the ceiling had been folded into the total; the axis is
        // still undecidable for it.
        let selected = aggregate_datagrams_where(
            &[(
                true,
                request_query_truncated(2, sender_space(0, Some("demo/q"))),
            )],
            "bytes == 3",
        );
        assert_eq!(
            selected.selection(),
            Selection {
                matched: 0,
                rejected: 0,
                undecided: 1
            },
            "a ceiling that answered a `bytes` term would be a measurement"
        );

        // THE CONTROL: a capture with nothing unmeasured reports the empty
        // census, and its ceiling IS its floor.
        let plain = aggregate_datagrams(&[(
            true,
            record_with_body_ext(Carrier::Push, "demo/plain", b"descriptor", BodyExt::None),
        )]);
        assert!(plain.unmeasured_payloads().is_empty());
        assert_eq!(
            plain.payload_bytes_ceiling(),
            plain.total_payload_bytes(),
            "a whole answer has no gap between its two ends"
        );
        assert_eq!(plain.total_payload_bytes(), b"descriptor".len() as u64);
    }

    /// THE DISCRIMINATOR. A body ext sharing the marker's 4-BIT ID FIELD and
    /// differing in its encoding bits is a DIFFERENT extension, and its record's
    /// payload is ordinary data this plane can measure.
    ///
    /// Matching on the id column alone would silence it — the R311y505 defect
    /// aimed the other way, and the leg that reds if this crate ever reaches for
    /// `ext_id` where it means `ext_eid`.
    #[test]
    fn a_body_ext_sharing_the_markers_id_field_leaves_the_payload_measured() {
        // Every carrier holds it. A Put tells the marker by its whole identity
        // (`msg_put.scxml`, `entry-id-except="header.Z"`), as upstream's decoder
        // does, so an extension at the marker's id with no mandatory bit leaves
        // the Put in its plain layout. Until that attribute existed the codec
        // read the 4-bit id alone and this fixture was only representable on
        // the Err carrier, which declares its own extension field.
        for (carrier, name) in CARRIERS {
            let foreign = aggregate_datagrams(&[(
                true,
                record_with_body_ext(
                    carrier,
                    "demo/shm",
                    b"descriptor",
                    BodyExt::ForeignAtTheSameId,
                ),
            )]);
            assert_eq!(
                foreign.unsized_payloads(),
                0,
                "{name}: a ZBUF at 0x2 with no mandatory bit is not the marker"
            );
            assert_eq!(
                foreign.total_payload_bytes(),
                b"descriptor".len() as u64,
                "{name}: and its payload is measurable data"
            );
        }
    }

    /// The consequence for a selector, and the leg that names the failure this
    /// axis ends: `bytes == 10` is the number the plane USED to report for a
    /// descriptor slot ten bytes long — a reader asking for records of exactly
    /// that size got the descriptor back as though it were the data.
    ///
    /// It is now UNDECIDED, not `no`: the record's payload is real and its size
    /// is not on this wire. Both controls matter — the same term over the
    /// foreign-ext record decides `yes`, and over a record whose slot really is
    /// a different length decides `no`, so the unknown is scoped to the record
    /// whose size is genuinely unavailable rather than smeared over the plane.
    #[test]
    fn a_bytes_term_over_a_descriptor_slot_is_undecided_rather_than_its_length() {
        let one = |record: Vec<u8>, selector: &str| {
            let mut d = Dissection::new();
            let wire = crate::datagram_tests::frame_carrying(&record);
            d.push_packet(
                LINKTYPE_ETHERNET,
                0,
                &udp_packet(LOW, 43210, HIGH, 7447, &wire),
            );
            let filter = Filter::parse(selector).expect("parses");
            aggregate_where(&d, &filter).selection()
        };
        for (carrier, name) in CARRIERS {
            assert_eq!(
                one(
                    record_with_body_ext(carrier, "demo/shm", b"descriptor", BodyExt::ShmMarker),
                    "bytes == 10"
                ),
                Selection {
                    matched: 0,
                    rejected: 0,
                    undecided: 1
                },
                "{name}: the descriptor's own length is not the payload's"
            );
            // The control that holds on every carrier: ten real bytes with no
            // marker decide yes. The foreign-extension record that used to stand
            // here cannot be built on a Put (see `record_with_body_ext`), and
            // what this leg guards is that the unknown stays scoped to the one
            // record whose size is unavailable.
            assert_eq!(
                one(
                    record_with_body_ext(carrier, "demo/shm", b"descriptor", BodyExt::None),
                    "bytes == 10"
                )
                .matched,
                1,
                "{name}: ten real bytes still decide yes"
            );
            assert_eq!(
                one(
                    record_with_body_ext(carrier, "demo/shm", b"short", BodyExt::None),
                    "bytes == 10"
                )
                .rejected,
                1,
                "{name}: five real bytes still decide no"
            );
        }
    }

    /// R311y638 (§1.1r) — the capture origin is the EARLIEST instant over every
    /// packet, not the first one handed in and not the first that decoded.
    ///
    /// Both properties are driven, and each has a failure the other would not
    /// catch: an out-of-order earlier packet must move the origin BACK, and a
    /// packet this reader cannot decapsulate at all must still count as part of
    /// the capture's timeline.
    #[test]
    fn the_capture_origin_is_the_earliest_instant_over_every_packet() {
        let record = push(sender_space(0, Some("demo/a")), b"x");
        let wire = crate::datagram_tests::frame_carrying(&record);
        let pkt = udp_packet(LOW, 43210, HIGH, 7447, &wire);

        let mut d = Dissection::new();
        assert_eq!(d.capture_origin_ms(), None, "an empty capture has no start");
        d.push_packet_at(LINKTYPE_ETHERNET, 0, Some(5_000), &pkt);
        d.push_packet_at(LINKTYPE_ETHERNET, 1, Some(5_200), &pkt);
        assert_eq!(d.capture_origin_ms(), Some(5_000));

        // Out of order, which pcapng produces across interfaces: the origin
        // moves BACK. A "first one handed in" origin would leave it at 5000 and
        // one capture would answer `elapsed` two ways depending on read order.
        d.push_packet_at(LINKTYPE_ETHERNET, 2, Some(4_900), &pkt);
        assert_eq!(d.capture_origin_ms(), Some(4_900));

        // A packet that decodes to NOTHING still started the clock. The control
        // is that it really is undecodable: it lands in `skipped`.
        let mut only_garbage = Dissection::new();
        only_garbage.push_packet_at(LINKTYPE_ETHERNET, 0, Some(1_000), &[0u8; 6]);
        assert_eq!(only_garbage.capture_origin_ms(), Some(1_000));
        assert_eq!(only_garbage.skipped().len(), 1, "the control: undecodable");
        assert!(only_garbage.datagram_flows().is_empty());
    }

    /// §1.1r, the point of the axis: `elapsed` is a window a person can type,
    /// and it selects the same records an absolute `time` window would — while
    /// `time` written with the SAME NUMBERS selects nothing.
    #[test]
    fn an_elapsed_window_selects_what_an_absolute_one_would_and_time_does_not() {
        use crate::exchange::tests as fx;
        // Three puts at 0ms, 100ms and 9000ms into a capture that begins at a
        // realistic epoch instant.
        const T0: u64 = 1_700_000_000_000;
        let d = fx::dissect(&[
            (
                true,
                Some(T0),
                push(sender_space(0, Some("demo/early")), b"a"),
            ),
            (
                true,
                Some(T0 + 100),
                push(sender_space(0, Some("demo/soon")), b"b"),
            ),
            (
                true,
                Some(T0 + 9_000),
                push(sender_space(0, Some("demo/late")), b"c"),
            ),
        ]);
        assert_eq!(d.capture_origin_ms(), Some(T0));

        let relative = aggregate_where(&d, &Filter::parse("elapsed < 5000").expect("parses"));
        let mut named: Vec<&str> = relative.rows().iter().map(|r| r.keyexpr.as_str()).collect();
        named.sort_unstable();
        assert_eq!(named, ["demo/early", "demo/soon"]);
        assert!(relative.selection().is_decisive());

        // The absolute window with the same shape picks the same two, which is
        // what makes `elapsed` a spelling of a real question rather than a new
        // one.
        let absolute = aggregate_where(
            &d,
            &Filter::parse(&alloc::format!("time < {}", T0 + 5_000)).expect("parses"),
        );
        assert_eq!(absolute.rows().len(), 2);

        // And the failure `elapsed` exists to end: the same NUMBERS read as an
        // absolute clock select nothing at all, silently.
        let naive = aggregate_where(&d, &Filter::parse("time < 5000").expect("parses"));
        assert_eq!(naive.rows().len(), 0);
        assert_eq!(naive.selection().rejected, 3);
    }

    /// A caller folding flows by hand never said where the capture began, so
    /// the axis is UNDECIDABLE there rather than counted from a guessed zero.
    ///
    /// The control is the same frames through the whole-capture entry point,
    /// which decides them — so this is the plane declining, not the term
    /// failing.
    #[test]
    fn a_hand_folded_plane_cannot_decide_an_elapsed_term() {
        use crate::exchange::tests as fx;
        const T0: u64 = 1_700_000_000_000;
        let d = fx::dissect(&[(
            true,
            Some(T0 + 10),
            push(sender_space(0, Some("demo/a")), b"a"),
        )]);
        let filter = Filter::parse("elapsed < 5000").expect("parses");

        let mut by_hand = ThroughputTable::new();
        // R2457 — a hand-folded plane holds its own spaces and never calls
        // `enter_flow`, so every side is a `SpaceOwner::Flow`. That is the same
        // reach this loop had before the session unit existed, which is what
        // keeps this test about the elapsed term.
        let mut spaces = KeyexprSpaces::new();
        for (list, flow) in d.datagram_flows().iter().enumerate() {
            let ctx = crate::node::ListContext::unattributed(list);
            for frame in flow.frames() {
                by_hand.observe_frame_where(&frame, &filter, ctx, &mut spaces);
            }
        }
        assert_eq!(by_hand.selection().undecided, 1);
        assert_eq!(by_hand.rows().len(), 0);
        // R311y725 (N2) — a plane that could not judge a record reaches the
        // VERDICT under its own name. `verdict_reason_lint` refuses a leg no
        // test names, on R311y715's measurement that an unnamed leg can be
        // severed with every test still green.
        assert_eq!(
            crate::report::CaptureReport::of(&d)
                .with_throughput(&by_hand)
                .reasons(),
            alloc::vec![crate::report::VerdictReason::ThroughputUndecided],
            "the undecided selection is the only shortfall in this fixture"
        );

        let whole = aggregate_where(&d, &filter);
        assert_eq!(whole.selection().matched, 1, "the control");
        assert!(whole.selection().is_decisive());
    }

    /// Push a list of `(from_low, record)` through a real dissection, one
    /// datagram per record, and aggregate the result.
    ///
    /// Deliberately the whole pipeline — packet bytes in, table out. A test
    /// that handed `observe_frame_where` a `PassiveFrame` it built itself would
    /// pass on a build where `Dissection` never produces one.
    fn aggregate_datagrams(records: &[(bool, Vec<u8>)]) -> ThroughputTable {
        let mut d = Dissection::new();
        for (i, (from_low, record)) in records.iter().enumerate() {
            let wire = crate::datagram_tests::frame_carrying(record);
            let pkt = if *from_low {
                udp_packet(LOW, 43210, HIGH, 7447, &wire)
            } else {
                udp_packet(HIGH, 7447, LOW, 43210, &wire)
            };
            d.push_packet(LINKTYPE_ETHERNET, i, &pkt);
        }
        aggregate(&d)
    }

    /// The anchor every direction-sensitive assertion below rests on, asserted
    /// instead of assumed.
    #[test]
    fn the_directions_are_the_ones_this_module_thinks_they_are() {
        let mut d = Dissection::new();
        let wire =
            crate::datagram_tests::frame_carrying(&push(sender_space(0, Some("anchor")), b"x"));
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &udp_packet(LOW, 43210, HIGH, 7447, &wire),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &udp_packet(HIGH, 7447, LOW, 43210, &wire),
        );
        let frames = d.datagram_flows()[0].frames();
        assert_eq!(
            frames.get(0).expect("a message the list holds").direction,
            Direction::A,
            "low -> high is A"
        );
        assert_eq!(
            frames.get(1).expect("a message the list holds").direction,
            Direction::B,
            "high -> low is B"
        );
    }

    /// §1.1f, the plane itself: a capture answers WHICH keyexpr carried the
    /// bytes and HOW MANY, ordered heaviest first.
    #[test]
    fn a_capture_says_which_keyexpr_carried_the_bytes() {
        let table = aggregate_datagrams(&[
            (true, push(sender_space(0, Some("home/temp")), &[0u8; 10])),
            (true, push(sender_space(0, Some("home/temp")), &[0u8; 20])),
            (true, push(sender_space(0, Some("home/light")), &[0u8; 4])),
            (false, push(sender_space(0, Some("home/temp")), &[0u8; 5])),
        ]);

        let rows = table.rows();
        assert_eq!(rows.len(), 2, "two distinct keyexprs");
        assert_eq!(rows[0].keyexpr, "home/temp", "heaviest first");
        assert_eq!(rows[1].keyexpr, "home/light");

        let temp = rows[0].totals();
        assert_eq!(temp.puts, 3);
        assert_eq!(temp.payload_bytes, 35, "10 + 20 + 5");
        assert_eq!(temp.messages(), 3);

        // The split is the point of keeping the two directions apart: one side
        // published 30 bytes and the other 5, and a summed-only view could not
        // say which end is the publisher.
        assert_eq!(rows[0].per_direction[0].payload_bytes, 30, "A->B");
        assert_eq!(rows[0].per_direction[1].payload_bytes, 5, "B->A");

        assert_eq!(table.total_payload_bytes(), 39);
        assert_eq!(table.records(), 4);
        assert_eq!(table.unresolved_records(), 0);
    }

    /// THE DISCRIMINATOR for this module's reason to exist.
    ///
    /// Both sides bind their own id `1`, to DIFFERENT keyexprs — so a resolver
    /// that reads the wrong space does not fail, it answers confidently and
    /// wrongly, which is the failure mode R311y604 named.
    ///
    /// The `M=0` reference is the one a participant cannot resolve at all
    /// (`wireexpr_resolve` returns `None` for it by design, holding only the
    /// peer's table). Here it must resolve, and to the space the bit names —
    /// the RECEIVER's — which for a record travelling B→A is A's.
    ///
    /// Three outcomes are therefore distinguishable, and only one passes:
    /// right space (`a/space/topic`), wrong space (`b/space/other`), no space
    /// (unresolved).
    #[test]
    fn the_mapping_bit_picks_the_space_and_the_observer_holds_both() {
        let table = aggregate_datagrams(&[
            // A binds id 1; B binds id 1 to something else entirely.
            (true, declare_kexpr(1, "a/space/topic")),
            (false, declare_kexpr(1, "b/space/other")),
            // A→B with M=1: the SENDER's space = A's.
            (true, push(sender_space(1, None), &[0u8; 7])),
            // B→A with M=0: the RECEIVER's space = A's, the SAME binding —
            // reached out of the far side's table, which is the thing a
            // participant-side resolver has no way to do.
            (false, push(receiver_space(1, None), &[0u8; 3])),
            // B→A with M=1: the SENDER's space = B's.
            (false, push(sender_space(1, None), &[0u8; 100])),
        ]);

        assert_eq!(
            table.unresolved_records(),
            0,
            "every reference named a space that was bound: {:?}",
            table.unresolved()
        );

        let a_topic = table
            .row("a/space/topic")
            .expect("the M=0 reference resolved out of the receiver's space");
        assert_eq!(a_topic.totals().puts, 2, "one M=1 from A, one M=0 from B");
        assert_eq!(a_topic.totals().payload_bytes, 10, "7 + 3");
        assert_eq!(a_topic.per_direction[0].puts, 1, "the A->B one");
        assert_eq!(a_topic.per_direction[1].puts, 1, "the B->A one");

        let b_other = table
            .row("b/space/other")
            .expect("B's own space still works");
        assert_eq!(b_other.totals().payload_bytes, 100);

        assert_eq!(table.declarations(), (2, 0));
    }

    /// A suffix composes onto the resolved base, on either arm.
    #[test]
    fn a_suffix_composes_onto_whichever_space_resolved() {
        let table = aggregate_datagrams(&[
            (true, declare_kexpr(4, "root")),
            (true, push(sender_space(4, Some("/leaf")), &[0u8; 1])),
            (false, push(receiver_space(4, Some("/leaf")), &[0u8; 1])),
        ]);
        let row = table.row("root/leaf").expect("both references landed here");
        assert_eq!(row.totals().puts, 2);
        assert_eq!(table.rows().len(), 1, "and nowhere else");
    }

    /// A reference to an id nobody bound is REPORTED, never attributed.
    ///
    /// The failure this forbids is not a missing row — it is a row that exists
    /// and is wrong. `records()` still counts it, so a reader can see that the
    /// rows do not cover the capture.
    #[test]
    fn an_unbound_alias_is_reported_rather_than_guessed() {
        let table = aggregate_datagrams(&[
            (true, declare_kexpr(1, "declared/one")),
            // id 9 was never declared by anyone.
            (true, push(sender_space(9, None), &[0u8; 50])),
            (true, push(sender_space(9, None), &[0u8; 50])),
        ]);

        assert_eq!(table.rows().len(), 0, "no row was invented");
        assert_eq!(table.total_payload_bytes(), 0);

        let unresolved = table.unresolved();
        assert_eq!(unresolved.len(), 1);
        assert_eq!(unresolved[0].id, 9);
        assert_eq!(unresolved[0].space, Direction::A);
        assert_eq!(unresolved[0].references, 2);

        assert_eq!(table.records(), 2, "the records were seen");
        assert_eq!(table.unresolved_records(), 2, "and none of them attributed");
    }

    /// An UNDECLARE ends the binding, and a later reference to the freed id is
    /// unresolved rather than stale.
    ///
    /// The stale answer is the dangerous one: ids are reused, so a resolver
    /// that kept the old literal would keep attributing a live topic's traffic
    /// to a dead one, and every total would stay plausible.
    #[test]
    fn an_undeclared_id_stops_resolving_instead_of_going_stale() {
        let table = aggregate_datagrams(&[
            (true, declare_kexpr(2, "before/undeclare")),
            (true, push(sender_space(2, None), &[0u8; 8])),
            (true, undeclare_kexpr(2)),
            (true, push(sender_space(2, None), &[0u8; 8])),
        ]);

        let row = table.row("before/undeclare").expect("the first one landed");
        assert_eq!(row.totals().puts, 1, "and ONLY the first one");
        assert_eq!(row.totals().payload_bytes, 8);
        assert_eq!(table.unresolved_records(), 1, "the second is reported");
        assert_eq!(table.declarations(), (1, 1));
    }

    /// A binding that arrives AFTER the reference does not reach back for it.
    ///
    /// This is the single-pass rule, and it is a decision rather than a
    /// limitation: applying a late binding backwards attributes bytes to a
    /// keyexpr that is not what the id meant when they went past.
    #[test]
    fn a_late_declaration_does_not_resolve_earlier_traffic() {
        let table = aggregate_datagrams(&[
            (true, push(sender_space(3, None), &[0u8; 11])),
            (true, declare_kexpr(3, "late/binding")),
            (true, push(sender_space(3, None), &[0u8; 22])),
        ]);

        let row = table.row("late/binding").expect("the later one resolved");
        assert_eq!(row.totals().payload_bytes, 22);
        assert_eq!(table.unresolved_records(), 1, "the earlier one is reported");
    }

    /// A DECLARE is absorbed, not counted. A session that merely NAMES a
    /// hundred keyexprs must not produce a hundred rows of traffic.
    #[test]
    fn declaring_a_keyexpr_is_not_traffic_on_it() {
        let table = aggregate_datagrams(&[
            (true, declare_kexpr(1, "named/never/used")),
            (true, declare_kexpr(2, "also/never/used")),
        ]);
        assert_eq!(table.rows().len(), 0);
        assert_eq!(table.records(), 0, "a declaration carries no traffic");
        assert_eq!(table.declarations(), (2, 0));
    }

    /// A `DeclKexpr` whose own keyexpr is itself an alias composes against the
    /// table as it stands — zenoh's chained-declaration shape.
    #[test]
    fn a_declaration_may_itself_be_aliased() {
        let chained = wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(
                wz_codecs::lent::DeclKexpr {
                    header: wz_session_core::wire_const::D_MID_KEXPR
                        | wz_session_core::wire_const::FLAG_D_N,
                    id: 2,
                    // id 1's literal, plus a suffix.
                    keyexpr: sender_space(1, Some("/child")),
                    extensions: Default::default(),
                },
            ),
            ..Default::default()
        };
        let table = aggregate_datagrams(&[
            (true, declare_kexpr(1, "parent")),
            (true, chained.encode_to_vec()),
            (true, push(sender_space(2, None), &[0u8; 6])),
        ]);
        let row = table.row("parent/child").expect("the chain composed");
        assert_eq!(row.totals().payload_bytes, 6);
        assert_eq!(table.unresolved_records(), 0);
    }

    /// R311y614 (§1.4i) — a batch whose walk STOPPED is reported, not silently
    /// short.
    ///
    /// The fixture puts a good Push in front of a network MID no build
    /// dispatches, which is exactly the shape R311y613 measured on the whole
    /// data plane: the walk keeps what decoded, absorbs the rest verbatim and
    /// halts. The Push must still land in its row — a gap is not a reason to
    /// discard what WAS read — and the shortfall must be visible.
    #[test]
    fn a_halted_batch_is_reported_rather_than_quietly_short() {
        // `0x18` is outside the network MID space (0x19..=0x1F), so
        // `decode_one_record` cannot name it and the walk halts on it. It is
        // outside the transport ids (0x00..=0x07) too: one of those ends the
        // Frame's records and is read as the batch's next transport message,
        // as upstream's Frame reader rewinds to it
        // (`commons/zenoh-codec/src/transport/frame.rs` @ `reader.rewind(mark);`).
        let mut record = push(sender_space(0, Some("seen/before/the/halt")), &[0u8; 9]);
        let tail = [0x18u8, 0xAA, 0xBB, 0xCC];
        record.extend_from_slice(&tail);
        let table = aggregate_datagrams(&[(true, record)]);

        let row = table
            .row("seen/before/the/halt")
            .expect("what decoded before the halt is still attributed");
        assert_eq!(row.totals().payload_bytes, 9);

        let gaps = table.gaps();
        assert!(!gaps.is_clean(), "the shortfall must be visible at all");
        assert_eq!(gaps.halted_batches, 1);
        assert_eq!(
            gaps.unparsed_bytes,
            tail.len(),
            "the bytes the walk never read, measured off the halt offset"
        );
        assert_eq!(gaps.undecompressible_batches, 0);
        assert_eq!(gaps.unresolvable_fragments, 0);
    }

    /// R311y641 (§1.1n) — THE AXIS. A record's byte offset within its framing
    /// unit reaches the selector, and the SECOND message of a batch carries a
    /// non-zero one.
    ///
    /// The failure this ends: R311y631 taught this crate to walk a unit to its
    /// end, and everything it walked past the front could be told apart only by
    /// an ORDINAL (`batch_index`). A reader holding a record and the packet it
    /// came from still could not point at the bytes, so a finding could name a
    /// keyexpr and never a location. The walk had the number the whole time and
    /// threw it away.
    ///
    /// Driven through the production entry point on real packet bytes, so a
    /// build whose walk never produced a second record would fail the first
    /// assertion rather than quietly agree with the rest.
    ///
    /// R311y645 (§4.37) — the two literals moved and the test got STRONGER, not
    /// weaker. It used to expect the first record at `offset == 0` because the
    /// number was measured from the front of the `Frame`'s PAYLOAD, and this
    /// fixture puts that payload at unit offset 2. Both records are now placed
    /// against the front of the unit, so the assertion says where in the
    /// datagram the bytes are — which is what the term's name always claimed.
    #[test]
    fn a_records_offset_in_its_unit_reaches_the_selector() {
        // Two self-delimiting Pushes in ONE datagram: exactly the batch shape
        // both reference implementations emit and R311y631 taught this reader
        // to walk.
        let first = push(sender_space(0, Some("batch/first")), &[0u8; 4]);
        let second = push(sender_space(0, Some("batch/second")), &[0u8; 4]);
        let boundary = first.len();
        let mut unit = first;
        unit.extend_from_slice(&second);
        // What `aggregate_datagrams` wraps the batch in — read off the helper
        // rather than written as a literal, so a change to the envelope moves
        // this test's expectations with it instead of reddening it.
        let payload_at = crate::datagram_tests::frame_carrying(&[]).len();

        let all = aggregate_datagrams(&[(true, unit.clone())]);
        assert_eq!(all.records(), 2, "the walk must reach the second message");

        // ANTI-VACUITY: the boundary is a real number this test did not invent,
        // and the second message really does begin past the front.
        assert!(boundary > 0);
        assert!(payload_at > 0, "the frame's own header is ahead of them");

        let at_front = aggregate_datagrams_where(&[(true, unit.clone())], "offset == 0");
        assert_eq!(
            at_front.selection(),
            Selection {
                matched: 0,
                rejected: 2,
                undecided: 0
            },
            "byte 0 of the unit is the Frame's header, so NO record begins there"
        );

        let first_at = aggregate_datagrams_where(
            &[(true, unit.clone())],
            &alloc::format!("offset == {payload_at}"),
        );
        assert_eq!(first_at.selection().matched, 1);
        assert!(first_at.row("batch/first").is_some());
        assert!(
            first_at.row("batch/second").is_none(),
            "the second message does not begin where the first does"
        );

        // THE DECISIVE LEG: the offset is the message's own BOUNDARY, not an
        // ordinal wearing a byte's name. `offset == 1` would hold for a field
        // that merely counted messages, and it selects nothing.
        let ordinal = aggregate_datagrams_where(&[(true, unit.clone())], "offset == 1");
        assert_eq!(
            ordinal.selection().matched,
            0,
            "an ordinal would have matched here; a byte offset does not"
        );
        let exact = aggregate_datagrams_where(
            &[(true, unit)],
            &alloc::format!("offset == {}", payload_at + boundary),
        );
        assert_eq!(exact.selection().matched, 1);
        assert!(
            exact.row("batch/second").is_some(),
            "and it is the message that begins there"
        );
    }

    /// R311y642 (§1.1t) — THE DEFECT. A topic split across a key per entity is
    /// invisible to a ranking of literal keys, however heavy it is in total.
    ///
    /// The fixture is the ordinary zenoh idiom `**` exists for: four small keys
    /// under one prefix, and one unrelated key that is individually the biggest
    /// thing in the capture. The flat ranking therefore names the WRONG topic —
    /// not by a bug, but because it is answering "which key" when the reader
    /// asked "which part of the key space". Both numbers are asserted, so the
    /// test says what the two views disagree about rather than only that a tree
    /// exists.
    #[test]
    fn a_topic_split_across_keys_is_invisible_to_the_flat_ranking() {
        let mut records = alloc::vec::Vec::new();
        for i in 0..4u8 {
            let key: &'static str = match i {
                0 => "robot/1/pose",
                1 => "robot/2/pose",
                2 => "robot/3/pose",
                _ => "robot/4/pose",
            };
            records.push((true, push(sender_space(0, Some(key)), &[0u8; 10])));
        }
        records.push((true, push(sender_space(0, Some("logs")), &[0u8; 25])));
        let t = aggregate_datagrams(&records);

        // THE FLAT VIEW, asserted rather than assumed: the heaviest single key
        // is the unrelated one, and every `robot` key is below it.
        assert_eq!(
            t.rows().first().expect("rows").keyexpr,
            "logs",
            "the flat ranking's answer"
        );
        assert_eq!(
            t.row("robot/1/pose").expect("row").totals().payload_bytes,
            10
        );

        // THE HIERARCHY. `robot` carries 40 bytes over four keys, which no row
        // reports and no ordering of rows can surface.
        let tree = t.subtrees();
        let heavy = tree.heaviest_shared().expect("a shared prefix exists");
        assert_eq!(heavy.prefix, "robot");
        assert_eq!(heavy.totals.payload_bytes, 40);
        assert_eq!(heavy.rows, 4, "four literal keys fold into it");
        assert!(
            heavy.totals.payload_bytes > t.rows()[0].totals().payload_bytes,
            "the subtree outweighs the key the flat ranking names"
        );

        // THE ROOT IS THE WHOLE CAPTURE, so a consumer walking down never has to
        // special-case "no common prefix".
        assert_eq!(tree.totals.payload_bytes, 65);
        assert_eq!(tree.rows, 5);

        // A NODE STANDING FOR ONE KEY IS NOT A FINDING: `robot/1` holds exactly
        // one literal key and `heaviest_shared` must not name it, or the answer
        // would be a row the reader already had.
        assert!(
            tree.children.iter().any(|c| c.prefix == "robot"),
            "the prefix node exists"
        );
        let inner = tree
            .children
            .iter()
            .find(|c| c.prefix == "robot")
            .expect("robot node")
            .children
            .iter()
            .find(|c| c.prefix == "robot/1")
            .expect("robot/1 node");
        assert_eq!(inner.rows, 1);
    }

    /// R311y644 (§1.1p) — THE ONE-WAY AXIS. A record stamped at its source and
    /// seen here yields publisher-to-observer time, which no round-trip figure
    /// can be decomposed into.
    ///
    /// THE DECISIVE LEG IS THE THIRD STATE. A source stamp LATER than the
    /// arrival is not a delay of zero and not a negative one: it proves the two
    /// machines' clocks are offset, so the axis declines AND the capture says
    /// why. Clamping it to zero would have made an unsynchronised deployment
    /// report perfect delivery.
    #[test]
    fn a_stamped_record_yields_a_one_way_delay_and_an_ahead_clock_declines() {
        let seen_at = 1_700_000_005_000u64;

        // Stamped 250 ms before this observer saw it.
        let late = aggregate_datagrams_at(&[(
            true,
            Some(seen_at),
            push_stamped(sender_space(0, Some("demo/p")), b"x", seen_at - 250),
        )]);
        assert_eq!(late.source_ahead_of_observer(), 0);
        let picked = aggregate_datagrams_at_where(
            &[(
                true,
                Some(seen_at),
                push_stamped(sender_space(0, Some("demo/p")), b"x", seen_at - 250),
            )],
            "delay == 250",
        );
        assert_eq!(
            picked.selection(),
            Selection {
                matched: 1,
                rejected: 0,
                undecided: 0
            },
            "the axis is the difference between the two clocks' readings"
        );

        // THE CONTROL: an UNSTAMPED record cannot answer the term at all, and
        // that is Unknown rather than a delay of zero.
        let unstamped = aggregate_datagrams_at_where(
            &[(
                true,
                Some(seen_at),
                push(sender_space(0, Some("demo/p")), b"x"),
            )],
            "delay == 0",
        );
        assert_eq!(
            unstamped.selection(),
            Selection {
                matched: 0,
                rejected: 0,
                undecided: 1
            },
            "no source clock is not a delay of zero"
        );

        // THE DECISIVE LEG: the source's clock runs 500 ms AHEAD.
        let ahead_records = alloc::vec![(
            true,
            Some(seen_at),
            push_stamped(sender_space(0, Some("demo/p")), b"x", seen_at + 500),
        )];
        let ahead = aggregate_datagrams_at(&ahead_records);
        assert_eq!(
            ahead.source_ahead_of_observer(),
            1,
            "the offset is WITNESSED, not swallowed"
        );
        let ahead_sel = aggregate_datagrams_at_where(&ahead_records, "delay >= 0");
        assert_eq!(
            ahead_sel.selection().undecided,
            1,
            "and the axis declines rather than reporting a delay of zero"
        );
    }

    /// THE CONTROL for the test above: a FLAT key space has no shared prefix to
    /// report, and must say nothing rather than dress its own root up as one.
    ///
    /// Without this leg a `heaviest_shared` that always answered `Some(root)`
    /// would satisfy every assertion above.
    #[test]
    fn a_flat_key_space_names_no_subtree() {
        let t = aggregate_datagrams(&[
            (true, push(sender_space(0, Some("alpha")), &[0u8; 4])),
            (true, push(sender_space(0, Some("beta")), &[0u8; 4])),
        ]);
        let tree = t.subtrees();
        assert_eq!(tree.rows, 2, "both keys are in the tree");
        assert!(
            tree.heaviest_shared().is_none(),
            "two unrelated keys share no prefix worth reporting"
        );
    }

    /// THE CONTROL for the test above: an intact capture reports NO gap.
    ///
    /// Without it a `gaps()` that counted every batch would satisfy the
    /// assertions there and be useless — the same reason every recovery arm in
    /// this crate carries a control.
    #[test]
    fn an_intact_capture_reports_no_gap_at_all() {
        let table = aggregate_datagrams(&[
            (true, declare_kexpr(1, "intact/topic")),
            (true, push(sender_space(1, None), &[0u8; 5])),
            (
                false,
                push(sender_space(0, Some("intact/other")), &[0u8; 5]),
            ),
        ]);
        assert!(
            table.gaps().is_clean(),
            "a capture with nothing wrong reported {:?}",
            table.gaps()
        );
        assert_eq!(table.total_payload_bytes(), 10);
    }

    /// R311y621 (§1.4i) — a capture this build cannot DECOMPRESS is counted,
    /// not reported as a capture with nothing in it.
    ///
    /// `wz-capture` does not carry `transport-compression`, so every frame of a
    /// compression-negotiated session is a body it cannot open. The rows are
    /// then EMPTY, and empty rows are the one shape that reads identically to a
    /// silent session — which is the failure this whole counter exists to
    /// refuse. `records() == 0` is asserted BESIDE the counter for exactly that
    /// reason: it is the state a reader would otherwise misread.
    ///
    /// One field on the page: the other three gap counters are pinned at zero,
    /// so a plane that incremented the wrong one fails here rather than
    /// satisfying the assertion by accident.
    #[test]
    fn a_batch_this_build_cannot_decompress_is_counted_rather_than_missing() {
        let table = aggregate(&crate::datagram_tests::compressed_session_dissection());

        let gaps = table.gaps();
        assert_eq!(gaps.undecompressible_batches, 1);
        assert_eq!(gaps.halted_batches, 0);
        assert_eq!(gaps.unparsed_bytes, 0);
        assert_eq!(gaps.unresolvable_fragments, 0);
        assert!(!gaps.is_clean(), "the shortfall must be visible at all");
        assert_eq!(
            table.records(),
            0,
            "no record was readable, which is why the counter has to say so"
        );
    }

    /// R311y621 (§1.4i) — a capture that STARTED MID-SESSION reports the
    /// fragments it could never resolve.
    ///
    /// The observer saw no InitAck, so it has no SN resolution and refuses to
    /// pick a mask (one too wide reads a wraparound as a gap, one too narrow the
    /// reverse). The fixture's chain skips a sequence number, the step only a
    /// ring could judge (a chain whose steps are all `+1` is followed without
    /// one), so the chain ends and never becomes a batch. What must not happen
    /// is the table staying CLEAN: a reader summing rows from a capture that
    /// began in the middle would otherwise be told the total is the whole of it.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_fragment_with_no_resolution_is_counted_rather_than_dropped() {
        let table = aggregate(&crate::datagram_tests::midsession_fragment_dissection());

        let gaps = table.gaps();
        assert_eq!(gaps.unresolvable_fragments, 1);
        assert_eq!(gaps.undecompressible_batches, 0);
        assert_eq!(gaps.halted_batches, 0);
        assert_eq!(gaps.unparsed_bytes, 0);
        assert!(!gaps.is_clean(), "the shortfall must be visible at all");
        assert_eq!(table.records(), 0);
    }

    /// R311y622 (§1.4h) — THE SECOND DENOMINATOR. A record this plane read and
    /// does not attribute is COUNTED, so `records()` stops being a numerator
    /// with nothing under it.
    ///
    /// The failure this refuses is not loss, it is proportion. A capture of 2
    /// attributed records among 3 control-plane ones and a capture of 2 among
    /// 2000 produce the SAME rows and the same totals, and a reader summing the
    /// table has no way to tell which they are looking at.
    ///
    /// `gaps().is_clean()` is asserted here and it is the other half of the
    /// claim: an unattributed record is not damage. It was read, named and
    /// understood, and it belongs in no row — so folding it into the loss
    /// counters would make `is_clean` false on every healthy capture and the
    /// gap surface would stop meaning anything.
    #[test]
    fn a_record_that_belongs_in_no_row_is_counted_rather_than_dropped() {
        let table = aggregate_datagrams(&[
            (true, push(sender_space(0, Some("real/traffic")), &[0u8; 8])),
            // Three records that carry no traffic under a keyexpr: a query's
            // closing marker, a control envelope, and a discovery request.
            (
                false,
                wz_codecs::lent::ResponseFinal {
                    request_id: 1,
                    ..Default::default()
                }
                .encode_to_vec(),
            ),
            (true, wz_codecs::lent::Oam::default().encode_to_vec()),
            (
                true,
                wz_codecs::lent::Interest {
                    interest_id: 1,
                    header_c_or_f: None,
                    ..Default::default()
                }
                .encode_to_vec(),
            ),
        ]);

        assert_eq!(table.records(), 1, "one record carried traffic");
        assert_eq!(
            table.unattributed_records(),
            3,
            "and three were read and belong in no row"
        );
        assert!(
            table.gaps().is_clean(),
            "none of that is LOSS: {:?}",
            table.gaps()
        );
        assert_eq!(table.total_payload_bytes(), 8);
    }

    /// THE ACCOUNTING INVARIANT the denominator rests on: every record the plane
    /// walked is in exactly one of its four counters.
    ///
    /// Without it `walked_records` is a fifth number a reader has to trust. The
    /// fixture carries one of each category on purpose — attributed traffic, a
    /// declaration, an undeclaration and a record that belongs in no row — so a
    /// sum that forgot a term cannot come out right by accident.
    #[test]
    fn the_parts_account_for_every_record_walked() {
        let table = aggregate_datagrams(&[
            (true, declare_kexpr(1, "accounted/topic")),
            (true, push(sender_space(1, None), &[0u8; 4])),
            (true, undeclare_kexpr(1)),
            (true, wz_codecs::lent::Oam::default().encode_to_vec()),
        ]);

        let (declared, undeclared) = table.declarations();
        assert_eq!((declared, undeclared), (1, 1));
        assert_eq!(table.records(), 1);
        assert_eq!(table.unattributed_records(), 1);
        assert_eq!(
            table.walked_records(),
            table.records() + table.unattributed_records() + declared + undeclared,
            "the whole must be its parts"
        );
        assert_eq!(table.walked_records(), 4, "and the parts must be the wire");
    }

    /// The rows a stream flow produces are the same ones a datagram flow does,
    /// which is what makes `aggregate` a plane rather than a datagram feature.
    #[test]
    fn the_plane_reaches_a_stream_flow_too() {
        let mut d = Dissection::new();
        let mut stream = Vec::new();
        for record in [
            declare_kexpr(1, "stream/topic"),
            push(sender_space(1, None), &[0u8; 12]),
        ] {
            let wire = crate::datagram_tests::frame_carrying(&record);
            stream.extend_from_slice(&(wire.len() as u16).to_le_bytes());
            stream.extend_from_slice(&wire);
        }
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::tcp_packet(1000, &stream),
        );

        assert_eq!(d.flows().len(), 1, "a stream flow, not a datagram one");
        let table = aggregate(&d);
        let row = table.row("stream/topic").expect("resolved over a stream");
        assert_eq!(row.totals().payload_bytes, 12);
    }

    /// R311y918 (open-debt item 270's prerequisite) — A ROW'S ANCHOR PAIR IS
    /// NEVER AN IMPOSSIBLE INTERVAL.
    ///
    /// # What this is really about
    ///
    /// [`KeyexprAggregate::first_anchor`] and [`KeyexprAggregate::last_anchor`] read as a
    /// span and are emitted as one by both surfaces. They are not: an anchor is
    /// `PassiveFrame::stream_offset`, which is a byte offset ABSOLUTE WITHIN A
    /// DIRECTION on a stream link and a PACKET INDEX on a datagram one — two
    /// coordinate systems, with nothing on a frame saying which. A row is keyed
    /// on the keyexpr alone, so it folds records from every flow and both
    /// directions into one pair.
    ///
    /// The fixture is one TCP flow whose two directions both carry
    /// `shared/topic`. Direction A carries it after 400 bytes of padding, so
    /// its anchor is large; direction B carries it first in ITS stream, so its
    /// anchor is zero. Both land in one row, and `last_anchor` is whichever
    /// arrived last.
    ///
    /// Asserted as the INVARIANT rather than as the defect: a test that pinned
    /// `last < first` would be item 438's shape, a test whose name is a claim
    /// about something being broken.
    #[test]
    fn a_rows_anchor_pair_is_never_an_impossible_interval() {
        fn framed(records: &[Vec<u8>]) -> Vec<u8> {
            let mut out = Vec::new();
            for record in records {
                let wire = crate::datagram_tests::frame_carrying(record);
                out.extend_from_slice(&(wire.len() as u16).to_le_bytes());
                out.extend_from_slice(&wire);
            }
            out
        }
        let mut d = Dissection::new();
        let a = framed(&[
            push(sender_space(0, Some("pad/topic")), &[0u8; 400]),
            push(sender_space(0, Some("shared/topic")), &[0u8; 8]),
        ]);
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::tcp_packet(1000, &a),
        );
        let b = framed(&[push(sender_space(0, Some("shared/topic")), &[0u8; 8])]);
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::tcp_packet_reverse(1000, &b),
        );

        let table = aggregate(&d);
        let row = table
            .row("shared/topic")
            .expect("both directions fold here");
        assert_eq!(
            row.totals().messages(),
            2,
            "the fixture must actually put both directions in one row"
        );
        assert!(
            row.first_anchor <= row.last_anchor,
            "a row that reports [{}, {}] is reporting an interval that cannot \
             exist, which is what folding two coordinate systems into one pair \
             produces",
            row.first_anchor,
            row.last_anchor
        );
        assert!(
            !row.anchors_exact,
            "and it must SAY the interval covers only part of the row -- \
             a valid interval that silently described one direction would be \
             the same defect with better arithmetic"
        );

        // The control arm. Without it, a build that hardwired `anchors_exact`
        // to `false` would pass everything above.
        let single = table.row("pad/topic").expect("one direction only");
        assert!(
            single.anchors_exact,
            "a row every record of which came from one space is exact"
        );
    }

    /// R2123 (open-debt item 453) — A PARTIAL INTERVAL SAYS HOW MUCH IS
    /// OUTSIDE IT AND WHERE THAT PART LIVES.
    ///
    /// # What `anchors_exact: false` did not say
    ///
    /// R311y918 stopped the row reporting `[419, 0]` by giving the pair to the
    /// space that opened it and refusing foreign anchors. That is honest and
    /// it is half an answer: the reader is told the interval covers part of the
    /// row and cannot tell whether the rest is one record or a thousand, or
    /// which coordinate space it is in. A measurement a reader cannot act on
    /// has not finished being a measurement, which is the owner's ruling on
    /// this item and the reason "how many spaces contributed" was refused as a
    /// compromise — it answers half of "how much" and none of "where".
    ///
    /// # Why the record counts are the load-bearing part
    ///
    /// The extents alone would still be a claim this crate makes about itself.
    /// The counts are cross-checked against `totals().messages()`, which is
    /// accumulated on a DIFFERENT path — the five per-kind counters — so a
    /// record dropped from every extent, which is exactly what the old walk did
    /// to foreign anchors, fails here rather than being invisible.
    #[test]
    fn every_record_of_a_row_is_inside_one_of_its_anchor_intervals() {
        fn framed(records: &[Vec<u8>]) -> Vec<u8> {
            let mut out = Vec::new();
            for record in records {
                let wire = crate::datagram_tests::frame_carrying(record);
                out.extend_from_slice(&(wire.len() as u16).to_le_bytes());
                out.extend_from_slice(&wire);
            }
            out
        }
        let mut d = Dissection::new();
        // Direction A carries `shared/topic` TWICE after padding, so its extent
        // is a real span and not a point -- a one-record space would let a
        // build that reported `first == last` unconditionally pass.
        let a = framed(&[
            push(sender_space(0, Some("pad/topic")), &[0u8; 400]),
            push(sender_space(0, Some("shared/topic")), &[0u8; 8]),
            push(sender_space(0, Some("shared/topic")), &[0u8; 8]),
        ]);
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::tcp_packet(1000, &a),
        );
        let b = framed(&[push(sender_space(0, Some("shared/topic")), &[0u8; 8])]);
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::tcp_packet_reverse(1000, &b),
        );

        let table = aggregate(&d);
        let row = table
            .row("shared/topic")
            .expect("both directions fold here");
        assert!(
            !row.anchors_exact,
            "the fixture must actually straddle two spaces, or this proves nothing"
        );
        assert_eq!(
            row.anchor_intervals.len(),
            2,
            "two spaces contributed and the row must offer an extent for each: {:?}",
            row.anchor_intervals
        );

        // THE CROSS-CHECK. `messages()` is the five per-kind counters; the
        // extents are the anchor walk. Two accumulations of one population.
        let counted: usize = row.anchor_intervals.iter().map(|i| i.records).sum();
        assert_eq!(
            counted,
            row.totals().messages(),
            "every record this row folded must be inside exactly one extent; \
             {} are accounted for and the row counted {}. A record in none of \
             them is the old walk's foreign anchor, dropped after it had made \
             the flag false.",
            counted,
            row.totals().messages()
        );
        for interval in &row.anchor_intervals {
            assert!(
                interval.first <= interval.last,
                "an extent is an interval in ONE space: {interval:?}"
            );
            assert!(
                interval.records > 0,
                "an extent nothing landed in is not an extent: {interval:?}"
            );
        }
        // Entry zero repeats the pair, which is what lets the two coexist.
        assert_eq!(row.anchor_intervals[0].first, row.first_anchor);
        assert_eq!(row.anchor_intervals[0].last, row.last_anchor);

        // The control arm, in this same test: an ordinary single-space row
        // carries exactly ONE extent and it accounts for everything. Without
        // it a build that emitted an extent per RECORD would satisfy the sum
        // above and say nothing about spaces.
        let single = table.row("pad/topic").expect("one direction only");
        assert_eq!(
            single.anchor_intervals.len(),
            1,
            "one space contributed, so there is one extent: {:?}",
            single.anchor_intervals
        );
        assert_eq!(
            single.anchor_intervals[0].records,
            single.totals().messages()
        );
    }

    /// Push a list through the whole pipeline under a selector — the same
    /// packets-in / table-out path [`aggregate_datagrams`] drives, with the
    /// production filtered entry point at the end of it.
    fn aggregate_datagrams_where(records: &[(bool, Vec<u8>)], selector: &str) -> ThroughputTable {
        let mut d = Dissection::new();
        for (i, (from_low, record)) in records.iter().enumerate() {
            let wire = crate::datagram_tests::frame_carrying(record);
            let pkt = if *from_low {
                udp_packet(LOW, 43210, HIGH, 7447, &wire)
            } else {
                udp_packet(HIGH, 7447, LOW, 43210, &wire)
            };
            d.push_packet(LINKTYPE_ETHERNET, i, &pkt);
        }
        let filter = crate::filter::Filter::parse(selector).expect("the selector must compile");
        aggregate_where(&d, &filter)
    }

    /// The content axis on the throughput plane, over the payloads the wire
    /// produced: a `Put`'s bytes, a `Query`'s value (found one ext and one
    /// sub-decode in), and the three records whose payload this reader cannot
    /// tell -- a `Del`, a query that carries no value, and one whose value
    /// claims more bytes than follow it. Each of the three states is produced by
    /// a different record, so a plane that hardwired one of them fails here.
    #[test]
    fn a_value_term_reads_the_payload_the_wire_carried() {
        let records = alloc::vec![
            (
                true,
                push(sender_space(0, Some("home/temp")), b"temp=21.5C")
            ),
            (
                true,
                push(sender_space(0, Some("home/temp")), b"temp=30.0C")
            ),
            (true, push_del(sender_space(0, Some("home/temp")))),
            (
                true,
                request_query_valued(1, sender_space(0, Some("home/q")), Some(b"temp=21.5C")),
            ),
            (
                true,
                request_query_valued(2, sender_space(0, Some("home/q")), None),
            ),
            (
                true,
                request_query_truncated(3, sender_space(0, Some("home/q"))),
            ),
        ];
        let said = |selector: &str| aggregate_datagrams_where(&records, selector).selection();
        let expected = Selection {
            matched: 2,
            rejected: 1,
            undecided: 3,
        };
        assert_eq!(said(r#"value contains "21.5""#), expected);
        assert_eq!(said(r#"value == "temp=21.5C""#), expected);
        assert_eq!(said("value == 0x74656d703d32312e3543"), expected);
        // `!=` is the complement among the records that can be judged, and the
        // three that cannot are still the three that cannot.
        assert_eq!(
            said(r#"value != "temp=21.5C""#),
            Selection {
                matched: 1,
                rejected: 2,
                undecided: 3
            }
        );
        // Kleene: a record that fails the other half is out whatever its
        // payload was, so the Del and the queries are decided `no`.
        assert_eq!(
            said(r#"kind == put and value contains "30.0""#),
            Selection {
                matched: 1,
                rejected: 5,
                undecided: 0
            }
        );
    }

    /// The same pipeline over RAW framing units — the bytes of a datagram
    /// exactly as given, with no `Frame` wrapped around them.
    ///
    /// [`aggregate_datagrams_where`] beside it wraps every record in its own
    /// `Frame` and so can only ever produce a unit whose first record sits at a
    /// fixed distance from the front. A unit carrying a transport message
    /// AHEAD of the frame is the shape that tells a payload coordinate apart
    /// from a unit coordinate, and no helper here could build one.
    fn dissect_units(units: &[(bool, Vec<u8>)]) -> Dissection {
        let mut d = Dissection::new();
        for (i, (from_low, unit)) in units.iter().enumerate() {
            let pkt = if *from_low {
                udp_packet(LOW, 43210, HIGH, 7447, unit)
            } else {
                udp_packet(HIGH, 7447, LOW, 43210, unit)
            };
            d.push_packet(LINKTYPE_ETHERNET, i, &pkt);
        }
        d
    }

    fn aggregate_units_where(units: &[(bool, Vec<u8>)], selector: &str) -> ThroughputTable {
        let d = dissect_units(units);
        let filter = crate::filter::Filter::parse(selector).expect("the selector must compile");
        aggregate_where(&d, &filter)
    }

    /// R311y645 (§4.26 / §4.37) — THE THREE PLANES PLACE ONE RECORD AT ONE
    /// BYTE.
    ///
    /// The `offset` term has been in the language since R311y641 and only the
    /// throughput plane ever drove it. The other two build their own
    /// [`RecordView`] and each wrote the coordinate by hand, so a plane left
    /// behind by a change to the composition would keep answering with the old
    /// number and nothing would say so — the failure R311y618 measured on the
    /// selector's three planes and R311y639 measured on `payload_bytes`.
    ///
    /// One record, one capture, one selector, three planes. The record sits
    /// behind a KeepAlive so the unit coordinate and the payload coordinate
    /// differ; a plane still measuring from the front of the `Frame`'s payload
    /// answers `no` here while the others answer `yes`.
    #[test]
    fn the_three_planes_place_one_record_at_one_byte() {
        use crate::exchange::tests as fx;

        // A `Request` carrying a Put: traffic under a keyexpr (the throughput
        // plane), a payload to inspect (the payload plane) and the opening of
        // an exchange (the exchange plane) all in ONE record, so the three
        // answers are about the same bytes rather than about three fixtures.
        let request = fx::request_put(7, fx::sender_space(0, Some("demo/topic")), b"{}");
        let mut unit = alloc::vec![wz_session_core::wire_const::T_MID_KEEP_ALIVE];
        unit.extend_from_slice(&crate::datagram_tests::frame_carrying(&request));
        let front_of_record = unit.len() - request.len();
        assert!(
            front_of_record > 0,
            "ANTI-VACUITY: the record must not begin at the front of the unit"
        );

        let d = dissect_units(&[
            (true, unit),
            (
                false,
                crate::datagram_tests::frame_carrying(&fx::response_final(7)),
            ),
        ]);
        let at = crate::filter::Filter::parse(&alloc::format!("offset == {front_of_record}"))
            .expect("parses");
        // The coordinate a plane measuring from the payload would answer with.
        let payload_relative = crate::filter::Filter::parse("offset == 0").expect("parses");

        let throughput = aggregate_where(&d, &at);
        assert_eq!(throughput.selection().matched, 1);
        assert!(throughput.row("demo/topic").is_some());
        assert_eq!(
            aggregate_where(&d, &payload_relative).selection().matched,
            0
        );

        let payloads = crate::payload::payloads_where(&d, &at);
        assert_eq!(payloads.selection().matched, 1);
        assert_eq!(payloads.payloads(), 1);
        assert_eq!(
            crate::payload::payloads_where(&d, &payload_relative)
                .selection()
                .matched,
            0
        );

        let exchanges = crate::exchange::exchanges_where(&d, &at);
        assert_eq!(exchanges.selection().matched, 1);
        assert_eq!(exchanges.requests(), 1);
        assert_eq!(
            crate::exchange::exchanges_where(&d, &payload_relative)
                .selection()
                .matched,
            0
        );
    }

    /// R311y645 (§1.1n / §4.37) — THE DEFECT: `offset` says "within the
    /// framing unit" and measures "within this `Frame`'s payload".
    ///
    /// The two coincide for every fixture this crate had, because every one of
    /// them puts exactly one `Frame` at the front of its own datagram. They
    /// come apart the moment a unit carries a transport message ahead of the
    /// frame — the `[KeepAlive][Frame]` shape R311y631 taught this reader to
    /// walk, and the one both reference implementations emit.
    ///
    /// What the reader loses is not precision, it is the meaning of the answer:
    /// `offset == 0` reads as "at the front of the unit" and selects every
    /// record that is merely first inside its own frame, however deep into the
    /// unit that frame begins.
    #[test]
    fn a_records_offset_is_measured_from_the_front_of_the_unit() {
        let record = push(sender_space(0, Some("behind/keepalive")), &[0u8; 4]);
        let mut unit = alloc::vec![wz_session_core::wire_const::T_MID_KEEP_ALIVE];
        unit.extend_from_slice(&crate::datagram_tests::frame_carrying(&record));

        // ANTI-VACUITY: the record really does begin past the front, and the
        // distance is read off the fixture rather than asserted as a literal.
        let front_of_record = unit.len() - record.len();
        assert_eq!(
            front_of_record, 3,
            "one KeepAlive byte, then the Frame's header and sn"
        );

        let at_front = aggregate_units_where(&[(true, unit.clone())], "offset == 0");
        assert_eq!(
            at_front.selection().matched,
            0,
            "byte 0 of this unit is the KeepAlive, and a KeepAlive is not a record"
        );

        let exact = aggregate_units_where(
            &[(true, unit)],
            &alloc::format!("offset == {front_of_record}"),
        );
        assert_eq!(exact.selection().matched, 1);
        assert!(
            exact.row("behind/keepalive").is_some(),
            "and it is the record that begins there"
        );
    }

    /// R311y645 (§4.38) — a record REASSEMBLED out of fragments has no offset
    /// into the capture, and the term says so instead of reporting where the
    /// reader's own join buffer put it.
    ///
    /// The record is real, it is counted, and its keyexpr resolves — this is not
    /// a capture the plane failed to read. What does not exist is the
    /// coordinate: its bytes arrived in two pieces at two unrelated places in
    /// two different datagrams, so there is no single offset any of them begins
    /// at. The old field answered `0` here, which is a byte a reader can point
    /// at in a packet that never carried this record.
    ///
    /// THE CONTROL is the same record through the ordinary path, which decides
    /// the same term. Without it a plane that had simply stopped answering
    /// `offset` at all would satisfy every assertion here.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_reassembled_record_declines_the_offset_it_never_had() {
        let record = push(sender_space(0, Some("split/across")), &[0u8; 8]);
        let d = crate::datagram_tests::reassembled_record_dissection(&record);

        // ANTI-VACUITY: the chain really did complete and the record really is
        // in the table. A capture whose fragments never joined would leave the
        // selector nothing to be undecided about.
        let all = aggregate(&d);
        assert_eq!(all.records(), 1, "the fragment chain must complete");
        assert!(all.row("split/across").is_some());
        assert!(
            all.gaps().is_clean(),
            "nothing was lost -- only the coordinate is absent: {:?}",
            all.gaps()
        );

        // Any offset term at all, in either direction, is UNDECIDABLE. Two
        // comparisons that cannot both be false, so a plane answering `no`
        // rather than `unknown` fails one of them.
        for selector in ["offset == 0", "offset >= 0"] {
            let filtered = aggregate_where(&d, &Filter::parse(selector).expect("parses"));
            assert_eq!(
                filtered.selection(),
                Selection {
                    matched: 0,
                    rejected: 0,
                    undecided: 1
                },
                "{selector}: a reassembled record has no offset into the capture"
            );
            assert_eq!(filtered.rows().len(), 0);
        }

        // THE CONTROL: the same record, contiguous on the wire, decides both.
        let control = aggregate_datagrams_where(&[(true, record)], "offset >= 0");
        assert_eq!(control.selection().matched, 1);
        assert!(control.selection().is_decisive());
    }

    /// The same pipeline, with the instant each record was CAPTURED at.
    ///
    /// Deliberately through [`Dissection::push_packet_at`] rather than through
    /// hand-built frames: the clock a `time` term reads is one the packet
    /// source supplies, and a test that stamped `PassiveFrame`s itself would
    /// prove nothing about whether the stamp survives the walk to the filter.
    ///
    /// `None` does NOT mean "this record has no time" — the observer's clock is
    /// sticky, so an unstamped packet behind a stamped one inherits the stamp
    /// (`passive.rs:984`). A capture that must reach the filter with no time at
    /// all is therefore unstamped THROUGHOUT.
    /// The same stamped pipeline, unfiltered.
    fn aggregate_datagrams_at(records: &[(bool, Option<u64>, Vec<u8>)]) -> ThroughputTable {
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
        aggregate(&d)
    }

    fn aggregate_datagrams_at_where(
        records: &[(bool, Option<u64>, Vec<u8>)],
        selector: &str,
    ) -> ThroughputTable {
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
        let filter = crate::filter::Filter::parse(selector).expect("the selector must compile");
        aggregate_where(&d, &filter)
    }

    /// R311y616 (§1.1f), the plane end to end: a selector narrows the table to
    /// the traffic it names, and the records it left out are COUNTED rather
    /// than merely absent.
    ///
    /// Driven through `aggregate_where` on real packets, not through
    /// `Filter::matches` on a hand-built view: the filter unit tests already
    /// prove the language, and what this proves is that the aggregation plane
    /// asks it about the records the wire actually produced.
    #[cfg(feature = "filter-wildcards")]
    #[test]
    fn a_selector_narrows_the_table_and_says_what_it_left_out() {
        let records = alloc::vec![
            (true, push(sender_space(0, Some("home/temp")), &[0u8; 10])),
            (true, push(sender_space(0, Some("home/light")), &[0u8; 20])),
            (true, push(sender_space(0, Some("office/temp")), &[0u8; 40])),
        ];

        let all = aggregate_datagrams_where(&records, "");
        assert_eq!(all.rows().len(), 3, "the unfiltered baseline");
        assert_eq!(all.total_payload_bytes(), 70);
        assert_eq!(
            all.selection(),
            crate::filter::Selection {
                matched: 3,
                rejected: 0,
                undecided: 0
            },
            "an identity filter rejects nothing and leaves nothing undecided"
        );

        let home = aggregate_datagrams_where(&records, "key == home/**");
        assert_eq!(home.rows().len(), 2);
        assert_eq!(home.total_payload_bytes(), 30);
        assert_eq!(home.records(), 2, "records() counts the SELECTED records");
        assert!(home.row("office/temp").is_none(), "excluded");
        assert_eq!(
            home.selection(),
            crate::filter::Selection {
                matched: 2,
                rejected: 1,
                undecided: 0
            }
        );
        assert!(home.selection().is_decisive());

        // A second axis, to show the language reaches past the keyexpr: the
        // heavy records only.
        let heavy = aggregate_datagrams_where(&records, "bytes > 15");
        assert_eq!(heavy.rows().len(), 2);
        assert_eq!(heavy.total_payload_bytes(), 60);
        assert_eq!(heavy.selection().rejected, 1);
    }

    /// THE RULE, through the real pipeline: a record whose keyexpr this capture
    /// never bound is UNDECIDED under a `key` selector — not silently dropped,
    /// and not counted as a rejection either.
    ///
    /// The capture is the one a tap started mid-session produces: a reference
    /// to alias 4 whose `DeclKexpr` went past before the observer arrived.
    #[test]
    fn a_reference_the_capture_never_bound_is_undecided_rather_than_dropped() {
        let table = aggregate_datagrams_where(
            &[
                (true, declare_kexpr(1, "known/topic")),
                (true, push(sender_space(1, None), &[0u8; 10])),
                // Never declared: the capture began after its DeclKexpr.
                (true, push(sender_space(4, None), &[0u8; 99])),
            ],
            "key == known/topic",
        );

        assert_eq!(table.rows().len(), 1);
        assert_eq!(table.total_payload_bytes(), 10);
        let selection = table.selection();
        assert_eq!(selection.matched, 1);
        assert_eq!(
            selection.rejected, 0,
            "it was never judged, so never rejected"
        );
        assert_eq!(selection.undecided, 1);
        assert!(
            !selection.is_decisive(),
            "the reader must be able to see that the filter could not judge everything"
        );

        // And the undecided record is in NO other total either: it is not an
        // unresolved row of the selection, because the selection never took it.
        assert_eq!(table.records(), 1);
        assert_eq!(table.unresolved_records(), 0);
    }

    /// A DECLARE is absorbed whatever the filter says. Without this the filter
    /// would break the resolution the records it ACCEPTS depend on — a
    /// selector for `aliased/topic` would find nothing, because the declaration
    /// that binds the alias does not itself match by any wire keyexpr the
    /// filter can see.
    #[test]
    fn a_declaration_is_absorbed_even_when_the_selector_would_not_pick_it() {
        let table = aggregate_datagrams_where(
            &[
                (true, declare_kexpr(1, "aliased/topic")),
                (true, push(sender_space(1, None), &[0u8; 7])),
            ],
            "key == aliased/topic",
        );
        assert_eq!(
            table.row("aliased/topic").map(|r| r.totals().payload_bytes),
            Some(7),
            "the alias resolved, so the declaration was absorbed under the filter"
        );
        assert_eq!(table.declarations(), (1, 0), "and it was counted");
    }

    /// A gap belongs to the CAPTURE, not to the selection: a halted batch is
    /// traffic nobody could read, so no selector can have an opinion about it
    /// and it must stay visible however narrow the filter is.
    #[test]
    fn a_filter_cannot_hide_a_gap() {
        let mut truncated = push(sender_space(0, Some("gap/topic")), &[0u8; 40]);
        truncated.truncate(truncated.len() - 20);
        let table = aggregate_datagrams_where(
            &[
                (true, push(sender_space(0, Some("kept/topic")), &[0u8; 4])),
                (true, truncated),
            ],
            "key == kept/topic",
        );
        assert_eq!(table.rows().len(), 1, "the selector did narrow");
        assert!(
            table.gaps().halted_batches > 0,
            "the unreadable batch is still reported: {:?}",
            table.gaps()
        );
    }

    // R311y620 (§1.4k) — the fields a selector can name, each DRIVEN FROM THE
    // WIRE on this plane and each on its own page.
    //
    // The four below share one rule and it is why they are four tests and not
    // one: a page carrying several terms at once is satisfied by any of them,
    // so it gates none of them. R311y618 measured exactly that — a leg of
    // `is_complete` was deleted and 229 tests still passed — and the remedy is
    // to put ONE field on the stage at a time.
    //
    // They also do not restate the filter language: `filter.rs` already proves
    // what `kind == del` means against a hand-built `RecordView`. What is
    // unproven until here is that THIS plane hands the language a view built
    // out of the bytes that actually went past.

    /// A `kind` term, against a capture carrying both kinds on one keyexpr.
    ///
    /// One keyexpr deliberately: with the two kinds on different topics a
    /// narrowing by `kind` and a narrowing by `key` produce the same rows, and
    /// the test could not say which one the plane performed.
    #[test]
    fn the_throughput_view_answers_a_kind_term_off_the_wire() {
        let records = alloc::vec![
            (true, push(sender_space(0, Some("mixed/topic")), &[0u8; 30])),
            (true, push_del(sender_space(0, Some("mixed/topic")))),
        ];

        let dels = aggregate_datagrams_where(&records, "kind == del");
        let row = dels
            .row("mixed/topic")
            .expect("the Del is still attributed");
        assert_eq!(row.totals().dels, 1);
        assert_eq!(row.totals().puts, 0, "the Put was not admitted");
        assert_eq!(
            dels.total_payload_bytes(),
            0,
            "and its 30 bytes came with it"
        );
        assert_eq!(dels.selection().rejected, 1);

        // The complementary term, so a view that answered `Del` to everything
        // cannot satisfy the assertions above.
        let puts = aggregate_datagrams_where(&records, "kind == put");
        assert_eq!(
            puts.row("mixed/topic").expect("attributed").totals().puts,
            1
        );
        assert_eq!(puts.total_payload_bytes(), 30);
        assert_eq!(puts.selection().rejected, 1);
    }

    /// A `dir` term, against traffic on ONE keyexpr flowing both ways.
    ///
    /// The per-direction split is what makes this checkable without a second
    /// field: the surviving row must carry its bytes in the arm the term named
    /// and nothing in the other.
    #[test]
    fn the_throughput_view_answers_a_direction_term_off_the_wire() {
        let records = alloc::vec![
            (true, push(sender_space(0, Some("both/ways")), &[0u8; 11])),
            (false, push(sender_space(0, Some("both/ways")), &[0u8; 22])),
        ];

        let from_b = aggregate_datagrams_where(&records, "dir == b");
        let row = from_b.row("both/ways").expect("B's record survived");
        assert_eq!(row.per_direction[1].payload_bytes, 22, "B->A kept");
        assert_eq!(row.per_direction[0].payload_bytes, 0, "A->B dropped");
        assert_eq!(from_b.selection().rejected, 1);

        let from_a = aggregate_datagrams_where(&records, "dir == a");
        let row = from_a.row("both/ways").expect("A's record survived");
        assert_eq!(row.per_direction[0].payload_bytes, 11);
        assert_eq!(row.per_direction[1].payload_bytes, 0);
    }

    /// A `time` term, against a capture whose packets carry capture instants.
    ///
    /// The payload sizes are 1 / 2 / 4 so the surviving TOTAL names the
    /// surviving SUBSET uniquely — with three equal payloads a total of two
    /// records would not say WHICH two, and an off-by-one in the comparison
    /// would read as a pass.
    #[test]
    fn the_throughput_view_answers_a_time_term_off_the_wire() {
        let records = alloc::vec![
            (
                true,
                Some(1_000),
                push(sender_space(0, Some("clocked/topic")), &[0u8; 1])
            ),
            (
                true,
                Some(2_000),
                push(sender_space(0, Some("clocked/topic")), &[0u8; 2])
            ),
            (
                true,
                Some(3_000),
                push(sender_space(0, Some("clocked/topic")), &[0u8; 4])
            ),
        ];

        let late = aggregate_datagrams_at_where(&records, "time >= 2000");
        assert_eq!(late.total_payload_bytes(), 6, "the 2 and the 4, not the 1");
        assert_eq!(late.selection().matched, 2);
        assert_eq!(late.selection().rejected, 1);
        assert_eq!(
            late.selection().undecided,
            0,
            "the capture carried the fact"
        );

        let early = aggregate_datagrams_at_where(&records, "time < 2000");
        assert_eq!(early.total_payload_bytes(), 1, "and only the 1");
    }

    /// A capture with NO clock leaves a `time` term undecided — not false.
    ///
    /// This is the arm that keeps the one above from being free. A plane that
    /// substituted a plausible instant (the flow's `now_ms`, which is `0` until
    /// something advances it) would answer `time > 0` with a confident `No` for
    /// every record, and the reader would read "no traffic after time zero"
    /// off a capture that simply never said when anything happened.
    #[test]
    fn an_unclocked_capture_leaves_a_time_term_undecided() {
        let records = alloc::vec![
            (
                true,
                None,
                push(sender_space(0, Some("dark/topic")), &[0u8; 5])
            ),
            (
                true,
                None,
                push(sender_space(0, Some("dark/topic")), &[0u8; 6])
            ),
        ];

        // ANTI-VACUITY: the fixture does produce records, so an empty answer
        // below is the filter's doing and not the fixture's.
        let all = aggregate_datagrams_at_where(&records, "");
        assert_eq!(all.records(), 2);
        assert_eq!(all.total_payload_bytes(), 11);

        let asked = aggregate_datagrams_at_where(&records, "time > 0");
        assert_eq!(
            asked.selection(),
            crate::filter::Selection {
                matched: 0,
                rejected: 0,
                undecided: 2
            },
            "a question the capture cannot answer is not a No"
        );
        assert!(!asked.selection().is_decisive());
        assert_eq!(asked.rows().len(), 0, "and no row was invented");
    }

    /// R311y714 (§1.1f, [REDACTED-REQ]) — the topic shares are of the capture, and
    /// they add up.
    ///
    /// The occupancy half of [REDACTED-REQ] at the TOPIC axis, and the assertion that
    /// keeps it honest is the SUM: two keyexprs carrying all the traffic must
    /// account for all of it, less the truncation each share loses. A share
    /// computed against a per-row denominator would give every row 100% and
    /// pass any single-row test.
    ///
    /// R311y715 (§C G6) — and the fixture carries a THIRD record whose payload
    /// this build can only bound, because without one the two candidate
    /// denominators are the same number. `total_payload_bytes` is the sized
    /// floor and `payload_bytes_ceiling` adds what is merely unseparated; the
    /// doc above `share_bp` argues at length for the floor, and swapping the
    /// call to the ceiling left all 391 tests green. Three unresolved bytes is
    /// all it takes to make the argument a measurement.
    #[test]
    fn topic_shares_are_of_the_whole_and_sum_to_it() {
        let table = aggregate_datagrams(&[
            (true, push(sender_space(0, Some("home/temp")), &[0u8; 30])),
            (true, push(sender_space(0, Some("home/light")), &[0u8; 10])),
            (
                true,
                request_query_truncated(2, sender_space(0, Some("home/ask"))),
            ),
        ]);
        // ANTI-VACUITY: the two denominators must actually DIFFER here, or the
        // assertions below hold for either and pin neither.
        assert_eq!(table.total_payload_bytes(), 40, "the denominator");
        assert_eq!(
            table.payload_bytes_ceiling(),
            43,
            "and the ceiling this share is deliberately NOT taken against"
        );
        let shares: Vec<u32> = table
            .rows()
            .iter()
            .map(|r| {
                table
                    .share_bp(&r.keyexpr)
                    .expect("a sized capture has a total")
            })
            .collect();
        assert_eq!(
            shares,
            alloc::vec![7_500, 2_500, 0],
            "30 and 10 of 40, and the bounded record sizes nothing"
        );
        let sum: u32 = shares.iter().sum();
        assert!(
            (9_998..=10_000).contains(&sum),
            "the topics are the whole capture, less truncation: {shares:?}"
        );
    }

    // ---------------------------------------------------------------------
    // R2457 (open-debt item 702) — the keyexpr id space is keyed by SESSION.
    // ---------------------------------------------------------------------

    /// The two zids of the session every fixture below builds.
    const ZID_A: [u8; 4] = [0xA1; 4];
    const ZID_B: [u8; 4] = [0xB2; 4];

    /// One UDP packet on the flow `sport <-> dport`, in the named direction.
    ///
    /// The PORTS are what make two links: a session with `max_links: 2` has one
    /// zid pair over two 5-tuples, so the fixture varies the port and holds the
    /// zids fixed. That is the shape `zenoh_multilink_body_foreign_witness`
    /// puts on the wire with `transport/unicast/max_links: 2`.
    fn link_packet(from_low: bool, sport: u16, dport: u16, wire: &[u8]) -> Vec<u8> {
        if from_low {
            udp_packet(LOW, sport, HIGH, dport, wire)
        } else {
            udp_packet(HIGH, dport, LOW, sport, wire)
        }
    }

    /// A two-sided handshake on one link, which is what makes it a LINK: A
    /// names itself, then B does. One INIT proves nothing — see
    /// `crate::node`'s module docs.
    fn handshake(sport: u16, dport: u16) -> Vec<(bool, u16, u16, Vec<u8>)> {
        alloc::vec![
            (true, sport, dport, crate::node::tests::init_wire(&ZID_A)),
            (false, sport, dport, crate::node::tests::init_wire(&ZID_B)),
        ]
    }

    /// Build a capture out of `(from_low, sport, dport, record)` rows, framing
    /// every row that is not already a transport message of its own.
    ///
    /// `handshake` rows go on the wire bare — an INIT is a transport message —
    /// and everything else is wrapped in a `Frame`, which is what carries a
    /// network message.
    ///
    /// R2458 (open-debt item 703) — and the pcap FILE those packets make.
    ///
    /// `crate::fields_json` reads the capture a SECOND time to slice a datagram
    /// message's bytes out, so a `Dissection` alone leaves that document with
    /// `"capture_reread":false` and no datagram rows at all — it could not be
    /// asked to render this fixture. The shape and the reason are
    /// `crate::census_json::fed_tests::every_plane_capture_with_file`'s, one
    /// document over.
    ///
    /// The packet ORDER is the file order and the push index is the position in
    /// it, which is what makes the re-read's `packet_index` agree with the first
    /// pass's — the check `push_datagram_flow` makes on every row.
    fn multilink_capture_with_file(
        rows: &[(bool, u16, u16, Vec<u8>, bool)],
    ) -> (crate::Dissection, Vec<u8>) {
        multilink_capture_in(Dissection::new(), rows)
    }

    /// [`multilink_capture_with_file`], read by `d`.
    fn multilink_capture_in(
        mut d: Dissection,
        rows: &[(bool, u16, u16, Vec<u8>, bool)],
    ) -> (crate::Dissection, Vec<u8>) {
        let mut packets: Vec<Vec<u8>> = Vec::new();
        for (i, (from_low, sport, dport, record, framed)) in rows.iter().enumerate() {
            let wire = if *framed {
                crate::datagram_tests::frame_carrying(record)
            } else {
                record.clone()
            };
            let packet = link_packet(*from_low, *sport, *dport, &wire);
            d.push_packet(LINKTYPE_ETHERNET, i, &packet);
            packets.push(packet);
        }
        d.finish();
        let refs: Vec<(u32, u32, &[u8])> =
            packets.iter().map(|p| (0u32, 0u32, p.as_slice())).collect();
        let file = crate::pcap::write(LINKTYPE_ETHERNET, &refs);
        (d, file)
    }

    /// ONE session over TWO links, both handshaken, then `records` in order:
    /// each `(second_link, from_low, record)`, framed, on the first link
    /// (`43210 <-> 7447`) or the second (`43211 <-> 7447`).
    pub(crate) fn multilink_session_with(records: &[(bool, bool, Vec<u8>)]) -> crate::Dissection {
        multilink_session_in(Dissection::new(), records)
    }

    /// [`multilink_session_with`], read by `d`.
    pub(crate) fn multilink_session_in(
        d: Dissection,
        records: &[(bool, bool, Vec<u8>)],
    ) -> crate::Dissection {
        let links = [(43210u16, 7447u16), (43211u16, 7447u16)];
        let mut rows: Vec<(bool, u16, u16, Vec<u8>, bool)> = Vec::new();
        for link in links {
            for (from_low, sport, dport, wire) in handshake(link.0, link.1) {
                rows.push((from_low, sport, dport, wire, false));
            }
        }
        for (second, from_low, record) in records {
            let (sport, dport) = links[usize::from(*second)];
            rows.push((*from_low, sport, dport, record.clone(), true));
        }
        multilink_capture_in(d, &rows).0
    }

    /// The fixture the acceptance below is graded on: ONE session over TWO
    /// links, declaring on the first and publishing on the second.
    ///
    /// Plus two references that must stay unresolved for DIFFERENT reasons, so
    /// neither arm of the split can be satisfied by an empty population:
    ///
    /// * id 9 on a session link — the session is named and nobody declared 9;
    /// * id 7 on a THIRD flow that never handshook — the same id the session
    ///   declared, deliberately, because a grouping that leaked across sessions
    ///   would resolve it and this is what catches that.
    ///
    /// `pub(crate)` on the precedent `crate::exchange::tests` and
    /// `crate::node::tests` set, and for the reason the carries axis in
    /// `crate::fields_json` gave when it refused this round: `cause` arrived
    /// there with ONE of its two words, and a family measured over one word is
    /// classified on the strength of having looked at one thing. This is the
    /// only fixture in the crate that renders both, because it is the only one
    /// that holds a named session and an unattributed flow at once.
    pub(crate) fn multilink_session() -> crate::Dissection {
        multilink_session_with_file().0
    }

    /// R2458 (open-debt item 703) — the same fixture, plus its capture file.
    ///
    /// `crate::fields_json` needs both, and it needs THIS fixture rather than a
    /// second one: it is the only capture in the crate holding a named session
    /// and an unattributable flow at once, so it is the only one that can render
    /// `no_declaration` and `no_session` together. A family measured over one
    /// word is classified on the strength of having looked at one thing, which
    /// is the verdict the carries axis refused at R2457.
    pub(crate) fn multilink_session_with_file() -> (crate::Dissection, Vec<u8>) {
        let mut rows: Vec<(bool, u16, u16, Vec<u8>, bool)> = Vec::new();
        for link in [(43210u16, 7447u16), (43211u16, 7447u16)] {
            for (from_low, sport, dport, wire) in handshake(link.0, link.1) {
                rows.push((from_low, sport, dport, wire, false));
            }
        }
        // A declares id 7 on the FIRST link.
        rows.push((true, 43210, 7447, declare_kexpr(7, "demo/temp"), true));
        // A publishes under id 7 on the SECOND link. This is the whole item:
        // the declaration and the reference are on different 5-tuples of one
        // session.
        rows.push((
            true,
            43211,
            7447,
            push(sender_space(7, None), &[0u8; 11]),
            true,
        ));
        // A publishes under an id NOBODY declared, on a link of the session.
        rows.push((
            true,
            43210,
            7447,
            push(sender_space(9, None), &[0u8; 5]),
            true,
        ));
        // A third flow with NO handshake at all, referencing the same id 7.
        rows.push((
            true,
            43212,
            7447,
            push(sender_space(7, None), &[0u8; 3]),
            true,
        ));
        multilink_capture_with_file(&rows)
    }

    /// R2508 (open-debt item 713) — the MIRROR of the fixture above: one
    /// session over two links, declaring on the link this crate walks SECOND
    /// and referencing on the one it walks FIRST.
    ///
    /// # Why this is not "the same test with the ports swapped"
    ///
    /// The two facts it separates are the whole item. On the WIRE the
    /// declaration comes FIRST -- it is packet 4 and the reference is packet 5,
    /// so a fold that honours this module's "one pass, in capture order"
    /// heading must resolve it. In the WALK it comes second, because
    /// `Dissection::message_lists` yields the stream lists in `flows()` order
    /// and this session's second link is the second row. The sibling fixture
    /// agrees on both orders at once and so cannot tell them apart; this one
    /// disagrees, which is what makes it a discriminator.
    ///
    /// The flow order is FIXED by the handshakes, which are pushed for both
    /// links before either carries a record -- so the walk order here is a
    /// property of the fixture's construction and not of which port number is
    /// larger.
    ///
    /// The consumer capture this reproduces (item 713) had 300 references on
    /// the earlier flow and their declaration on the later one, and was
    /// reported back as `"cause":"no_declaration"` -- a claim about the SESSION
    /// that the session's own bytes contradict.
    pub(crate) fn multilink_session_declaring_on_the_later_link() -> crate::Dissection {
        multilink_session_declaring_on_the_later_link_carrying(push_for_item_713())
    }

    /// R2510 — the same capture, with the REFERENCE record supplied.
    ///
    /// The two links, the handshakes that fix their walk order, the `id 7 ->
    /// demo/temp` declaration on the later one and the packet order that puts it
    /// first are all properties of item 713 and not of any one plane. Each plane
    /// that grades the item needs its OWN reference record, though -- this
    /// plane's observable is a row keyed by keyexpr, `crate::payload`'s is a
    /// contradiction that names one -- so the record is the parameter and
    /// everything around it is shared. A second builder per plane would be a
    /// second definition of one capture, which is how two fixtures come to
    /// disagree about which link is walked first.
    ///
    /// `reference` must be keyed `sender_space(7, None)` to be the thing under
    /// test. A caller that keys it literally gets a capture that resolves
    /// whatever the walk order is, which is a test that cannot fail.
    pub(crate) fn multilink_session_declaring_on_the_later_link_carrying(
        reference: Vec<u8>,
    ) -> crate::Dissection {
        multilink_session_declaring_on_the_later_link_carrying_with_file(reference).0
    }

    /// R2513 — the fixture above with the two records SWAPPED: the reference
    /// goes out first and its declaration only afterwards.
    ///
    /// This is what grades the ANCHOR. Once a reader absorbs the whole capture
    /// before rendering — which `crate::fields_json` now does, because a
    /// flow-grouped document cannot get the rule from its walk — nothing about
    /// the ORDER of absorbing protects "a declaration must not name a reference
    /// that came before it". Only the anchor does. So this capture must leave
    /// the reference UNRESOLVED, and a build whose `at_packet` did nothing would
    /// resolve it and look like an improvement.
    ///
    /// Both links still handshake, so the session is named and the honest answer
    /// is `no_declaration` rather than `no_session`.
    ///
    /// `dissect`-gated because its only reader is `crate::fields_json`, whose
    /// whole test module is: the anchor it grades is only observable through a
    /// document that renders a resolved keyexpr beside its cause, and that is
    /// the one this crate builds behind that feature.
    #[cfg(feature = "dissect")]
    pub(crate) fn multilink_session_declaring_after_the_reference_with_file(
    ) -> (crate::Dissection, Vec<u8>) {
        multilink_session_declaring_after_the_reference_carrying_with_file(push_for_item_713())
    }

    /// The same capture with a reference record of the caller's choosing, so a
    /// reference that writes a suffix after id 7 can be the one left unresolved.
    /// Gated as its sibling is, for the same only reader.
    #[cfg(feature = "dissect")]
    pub(crate) fn multilink_session_declaring_after_the_reference_carrying_with_file(
        reference: Vec<u8>,
    ) -> (crate::Dissection, Vec<u8>) {
        let mut rows: Vec<(bool, u16, u16, Vec<u8>, bool)> = Vec::new();
        for link in [(43210u16, 7447u16), (43211u16, 7447u16)] {
            for (from_low, sport, dport, wire) in handshake(link.0, link.1) {
                rows.push((from_low, sport, dport, wire, false));
            }
        }
        // A publishes under id 7 on the FIRST link, before anyone has bound it.
        rows.push((true, 43210, 7447, reference, true));
        // A declares id 7 on the SECOND link, AFTER that reference went past.
        rows.push((true, 43211, 7447, declare_kexpr(7, "demo/temp"), true));
        multilink_capture_with_file(&rows)
    }

    /// R2513 — the reference record item 713's fixtures carry by default: a
    /// `Push` naming `id 7` and nothing else, 11 bytes of payload.
    ///
    /// Named so a plane in another module can build the same capture the
    /// no-argument fixture does. It must stay keyed by the ALIAS: a literal
    /// resolves whatever order the walk takes, which is a test that cannot fail.
    pub(crate) fn push_for_item_713() -> Vec<u8> {
        push(sender_space(7, None), &[0u8; 11])
    }

    /// A KEY ID USED BEFORE ITS DECLARATION, across a session's links: the
    /// reference to id 7 goes out on the first link (packet 4) and the
    /// declaration of id 7 on the second (packet 5). The reference stays
    /// unresolved, and its row says where it first missed and where the id was
    /// declared after it. The control is the session that declared first: its
    /// id 9, which nobody ever declared, has no `declared_at_packet`.
    #[cfg(feature = "dissect")]
    #[test]
    fn a_key_id_used_before_its_declaration_says_where_each_went_past() {
        let (d, _) = multilink_session_declaring_after_the_reference_with_file();
        let table = aggregate(&d);
        let unresolved = table.unresolved();
        let late = unresolved
            .iter()
            .find(|u| u.id == 7)
            .unwrap_or_else(|| panic!("id 7 stays unresolved: {unresolved:?}"));
        assert_eq!(late.cause, UnresolvedCause::NoDeclaration);
        assert_eq!(late.first_reference_packet, 4);
        assert_eq!(late.declared_at_packet, Some(5));

        let control = aggregate(&multilink_session());
        let never = control
            .unresolved()
            .into_iter()
            .find(|u| u.id == 9 && u.cause == UnresolvedCause::NoDeclaration)
            .copied()
            .expect("id 9 on a session link");
        assert_eq!(never.declared_at_packet, None);
    }

    /// The same `Push` naming `id 7` with `suffix` written after the id, the
    /// shape a sender with fixed key ids uses to name a resource under one.
    /// `dissect`-gated: its only reader is `crate::fields_json`'s test module.
    #[cfg(feature = "dissect")]
    pub(crate) fn push_for_item_713_with_suffix(suffix: &'static str) -> Vec<u8> {
        push(sender_space(7, Some(suffix)), &[0u8; 11])
    }

    /// A `Push` whose `WireExpr` writes scope `id` (0 names no declared id) and
    /// `suffix`, so each way a key can travel is one call. `dissect`-gated: its
    /// only reader is `crate::fields_json`'s test module.
    #[cfg(feature = "dissect")]
    pub(crate) fn push_naming(
        id: wz_session_core::wire_id::ExprId,
        suffix: Option<&'static str>,
    ) -> Vec<u8> {
        push(sender_space(id, suffix), &[0u8; 11])
    }

    /// R2513 — the same capture, plus the pcap FILE it is made of.
    ///
    /// `crate::fields_json` reads the capture a SECOND time to slice a message's
    /// bytes out, so a `Dissection` alone leaves that document with
    /// `"capture_reread":false` and it cannot be asked to render this fixture at
    /// all. The sibling `multilink_session_with_file` exists for the same reason
    /// and this is its mirror.
    pub(crate) fn multilink_session_declaring_on_the_later_link_carrying_with_file(
        reference: Vec<u8>,
    ) -> (crate::Dissection, Vec<u8>) {
        let mut rows: Vec<(bool, u16, u16, Vec<u8>, bool)> = Vec::new();
        for link in [(43210u16, 7447u16), (43211u16, 7447u16)] {
            for (from_low, sport, dport, wire) in handshake(link.0, link.1) {
                rows.push((from_low, sport, dport, wire, false));
            }
        }
        // A declares id 7 on the SECOND link, and does it BEFORE any reference
        // goes out anywhere.
        rows.push((true, 43211, 7447, declare_kexpr(7, "demo/temp"), true));
        // A publishes under id 7 on the FIRST link, AFTER that declaration.
        rows.push((true, 43210, 7447, reference, true));
        multilink_capture_with_file(&rows)
    }

    /// A single flow that never handshook, declaring an id and then using it.
    ///
    /// The FALLBACK's anti-vacuity fixture: `SessionGrouping` attributes
    /// nothing here, so every space is a `SpaceOwner::Flow` and resolution must
    /// still reach exactly as far as it did before R2457. R2458 gave it a name
    /// and a capture file so `crate::fields_json` can ask the same question of
    /// the field document.
    pub(crate) fn orphan_flow_session_with_file() -> (crate::Dissection, Vec<u8>) {
        multilink_capture_with_file(&[
            (true, 43212, 7447, declare_kexpr(3, "orphan/topic"), true),
            (
                true,
                43212,
                7447,
                push(sender_space(3, None), &[0u8; 6]),
                true,
            ),
        ])
    }

    /// THE ANCHOR: the fixture really is one session over two links.
    ///
    /// Asserted rather than assumed, because every claim below is about what
    /// the grouping does with it — and a fixture whose second link never
    /// handshook would make the acceptance pass by having nothing to group.
    #[test]
    fn the_multilink_fixture_is_one_session_over_two_links() {
        let d = multilink_session();
        let census = crate::node::nodes(&d);
        let grouping = crate::node::SessionGrouping::of(&census);
        assert_eq!(
            census.nodes().len(),
            2,
            "two zids and no more: {:?}",
            census.nodes()
        );
        assert_eq!(
            census.links().len(),
            2,
            "TWO links, or the fixture is not multilink: {:?}",
            census.links()
        );
        assert_eq!(
            grouping.sessions(),
            1,
            "and they are ONE session — that is the reduction under test"
        );
        assert_eq!(
            grouping.grouped_lists(),
            2,
            "both handshaking flows are attributed; the third is not"
        );
    }

    /// R2457 (open-debt item 702) — ACCEPTANCE, as the consumer derived it.
    ///
    /// NOT "multilink resolves", which a build that widened every table into one
    /// would satisfy while cross-resolving two unrelated sessions. The claim is
    /// the PAIR: a reference on the second link of a session resolves, AND an
    /// unresolved reference says WHICH of the two failures it was —
    /// `NoDeclaration` (the session is known and nothing declared this id) or
    /// `NoSession` (this flow's session is unknown, so a sibling link may hold
    /// the declaration). Folded into one count, a reader cannot tell a capture
    /// that started late from a genuine gap, and searches the wrong thing.
    #[test]
    fn a_session_resolves_across_its_links_and_says_why_the_rest_did_not() {
        let table = aggregate(&multilink_session());

        // (1) The declaration on link 1 reaches the reference on link 2.
        let rows = table.rows();
        let row = rows
            .iter()
            .find(|r| r.keyexpr == "demo/temp")
            .unwrap_or_else(|| {
                panic!(
                    "the second link's reference must resolve against the \
                     first link's declaration; rows {:?}, unresolved {:?}",
                    rows.iter().map(|r| &r.keyexpr).collect::<Vec<_>>(),
                    table.unresolved()
                )
            });
        assert_eq!(
            row.per_direction[dir_index(Direction::A)].payload_bytes,
            11,
            "and it is the SECOND LINK's record that landed there — 11 bytes \
             is the push sent on port 43211 and nothing else in the fixture \
             carries that many"
        );

        // (2) Both unresolved arms are present, and they are DISTINGUISHED.
        let unresolved = table.unresolved();
        let no_decl: Vec<_> = unresolved
            .iter()
            .filter(|u| u.cause == UnresolvedCause::NoDeclaration)
            .collect();
        let no_session: Vec<_> = unresolved
            .iter()
            .filter(|u| u.cause == UnresolvedCause::NoSession)
            .collect();
        assert_eq!(
            no_decl.iter().map(|u| u.id).collect::<Vec<_>>(),
            alloc::vec![9],
            "id 9 was referenced on a link of a KNOWN session and nobody \
             declared it: {unresolved:?}"
        );
        assert_eq!(
            no_session.iter().map(|u| u.id).collect::<Vec<_>>(),
            alloc::vec![7],
            "id 7 was referenced on a flow with no handshake — the same id the \
             session bound, which is exactly the reference a grouping that \
             leaked across sessions would have RESOLVED: {unresolved:?}"
        );
    }

    /// R2508 (open-debt item 713) — the acceptance above, on the axis it could
    /// not reach: WHEN a declaration binds, not merely WHERE.
    ///
    /// The sibling declares on the link this crate walks first, so it is
    /// satisfied by a fold that resolves in walk order and by one that resolves
    /// in capture order alike. This fixture pulls the two apart: the
    /// declaration is packet 4 and the reference packet 5, so it precedes the
    /// reference on the WIRE, while the link carrying it is walked SECOND.
    ///
    /// This module's own heading is what is being graded -- "One pass, in
    /// capture order". A fold that walks list by list is in LIST order, and for
    /// a session whose id space spans two links those are not the same order.
    /// The rule the heading protects (no binding applied backwards) is
    /// untouched: nothing here asks a later declaration to name an earlier
    /// reference.
    #[test]
    fn a_declaration_names_a_later_reference_on_either_link_of_its_session() {
        let table = aggregate(&multilink_session_declaring_on_the_later_link());

        let rows = table.rows();
        let row = rows
            .iter()
            .find(|r| r.keyexpr == "demo/temp")
            .unwrap_or_else(|| {
                panic!(
                    "the declaration went out BEFORE this reference, on a link \
                     of the same session, so it names it; rows {:?}, \
                     unresolved {:?}",
                    rows.iter().map(|r| &r.keyexpr).collect::<Vec<_>>(),
                    table.unresolved()
                )
            });
        assert_eq!(
            row.per_direction[dir_index(Direction::A)].payload_bytes,
            11,
            "and it is the FIRST link's record that landed there — 11 bytes is \
             the push sent on port 43210 and nothing else in this fixture \
             carries that many"
        );
        assert!(
            table.unresolved().is_empty(),
            "nothing is left over to be explained away: {:?}",
            table.unresolved()
        );
    }

    /// ANTI-VACUITY for the fallback: a flow whose session is unknown resolves
    /// its OWN declarations exactly as it did before R2457.
    ///
    /// The fallback is not "give up", it is "the pre-R2457 reach". Without this
    /// the `NoSession` arm above would be satisfied by a build that had simply
    /// stopped resolving on unattributed flows, which would be a regression
    /// wearing the new cause as a costume.
    #[test]
    fn a_flow_with_no_handshake_still_resolves_its_own_declarations() {
        let (d, _file) = orphan_flow_session_with_file();
        let grouping = crate::node::SessionGrouping::of(&crate::node::nodes(&d));
        assert_eq!(
            grouping.sessions(),
            0,
            "the fixture must have NO handshake, or it tests the other arm"
        );
        let table = aggregate(&d);
        assert_eq!(
            table.unresolved_records(),
            0,
            "the flow's own declaration still binds its own reference: {:?}",
            table.unresolved()
        );
        assert!(
            table.rows().iter().any(|r| r.keyexpr == "orphan/topic"),
            "and the row is there: {:?}",
            table.rows().iter().map(|r| &r.keyexpr).collect::<Vec<_>>()
        );
    }

    /// R2757 (open debt 790) — A SELECTOR CAN NAME THE NODE A RECORD CAME
    /// FROM, and the answer is the node plane's rather than a second reading.
    ///
    /// The consumer asked for a `zid` term. The term is the visible half; the
    /// half that decides whether it can mean anything is that a `RecordView`
    /// reaches the predicate with an identity on it at all — before this round
    /// the struct carried nine fields and none of them named a node, so adding
    /// the word would have given the grammar a term with nothing to evaluate.
    ///
    /// THE FIXTURE IS CHOSEN FOR ITS SECOND HALF. `multilink_session` is the
    /// only capture in this crate holding a named session AND an
    /// unattributable flow at once, so it grades both answers: records whose
    /// list carries an [`crate::node::ObservedLink`] have a zid, and records on
    /// the orphan flow have NONE. A fixture with only the first half would let
    /// "every record matches" pass as selection.
    ///
    /// ⚠ THE `picked < all` ARM IS THE ONE THAT CANNOT BE FAKED. A predicate
    /// that ignored its operand and answered `Yes` would satisfy `picked > 0`
    /// and the parse; only a strict inequality says the term DIVIDED the
    /// records. `all > 0` is the anti-vacuity arm underneath both: over an
    /// empty capture every count is 0 and every claim here is empty.
    #[test]
    fn a_selector_can_name_the_node_a_record_came_from() {
        let d = multilink_session();

        let all = aggregate(&d).records();
        assert!(
            all > 0,
            "anti-vacuity: this fixture must carry records at all, or every \
             count below is 0 and proves nothing"
        );

        let from_a = Filter::parse("zid == a1a1a1a1")
            .expect("the selector language must name the node axis");
        let picked = aggregate_where(&d, &from_a).records();

        assert!(
            picked > 0,
            "the session's own node must select its records: {picked} of {all}"
        );
        assert!(
            picked < all,
            "and it must DIVIDE them -- the orphan flow has no link, so no zid \
             names its records: {picked} of {all}"
        );

        let nobody = Filter::parse("zid == deadbeef").expect("parses");
        assert_eq!(
            aggregate_where(&d, &nobody).records(),
            0,
            "a zid no node in this capture announced selects nothing"
        );
    }

    /// THE PROPERTY THE PER-FLOW RULE WAS PROTECTING, kept: two SESSIONS'
    /// id 3 are unrelated.
    ///
    /// The consumer drew this line first — the request was never "drop the
    /// per-flow rule", it was "per-flow is a conservative band around the right
    /// property". A grouping that keyed by node alone, or by nothing, would
    /// resolve B's id 3 against C's declaration and report a keyexpr no
    /// participant ever used. Two sessions sharing one endpoint is the shape
    /// that catches it: node A talks to B and to C, and both peers mint id 3.
    #[test]
    fn two_sessions_of_one_node_do_not_share_an_id_space() {
        let mut d = Dissection::new();
        let mut i = 0;
        let mut push_pkt =
            |d: &mut Dissection, peer: [u8; 4], port: u16, wire: Vec<u8>, low: bool| {
                let pkt = if low {
                    udp_packet(LOW, port, peer, 7447, &wire)
                } else {
                    udp_packet(peer, 7447, LOW, port, &wire)
                };
                d.push_packet(LINKTYPE_ETHERNET, i, &pkt);
                i += 1;
            };
        const ZID_C: [u8; 4] = [0xC3; 4];
        const PEER_B: [u8; 4] = [10, 0, 0, 2];
        const PEER_C: [u8; 4] = [10, 0, 0, 3];
        for (peer, port, zid) in [(PEER_B, 43210u16, ZID_B), (PEER_C, 43211u16, ZID_C)] {
            push_pkt(
                &mut d,
                peer,
                port,
                crate::node::tests::init_wire(&ZID_A),
                true,
            );
            push_pkt(
                &mut d,
                peer,
                port,
                crate::node::tests::init_wire(&zid),
                false,
            );
        }
        // Each PEER declares id 3, to a different literal.
        push_pkt(
            &mut d,
            PEER_B,
            43210,
            crate::datagram_tests::frame_carrying(&declare_kexpr(3, "b/only")),
            false,
        );
        // A publishes under the peer's id 3 on the C session (M=0 — the
        // RECEIVER's space, which is C's). C declared nothing, so this must NOT
        // find B's binding.
        push_pkt(
            &mut d,
            PEER_C,
            43211,
            crate::datagram_tests::frame_carrying(&push(receiver_space(3, None), &[0u8; 4])),
            true,
        );
        d.finish();

        let grouping = crate::node::SessionGrouping::of(&crate::node::nodes(&d));
        assert_eq!(
            grouping.sessions(),
            2,
            "the fixture must hold TWO sessions, or it grades nothing"
        );
        let table = aggregate(&d);
        assert!(
            !table.rows().iter().any(|r| r.keyexpr == "b/only"),
            "C's id 3 must NOT resolve against B's declaration — that is the \
             cross-resolution the per-flow rule existed to prevent, and it is \
             still prevented: {:?}",
            table.rows().iter().map(|r| &r.keyexpr).collect::<Vec<_>>()
        );
        assert_eq!(
            table
                .unresolved()
                .iter()
                .map(|u| (u.id, u.cause))
                .collect::<Vec<_>>(),
            alloc::vec![(3, UnresolvedCause::NoDeclaration)],
            "it is refused, and refused as a KNOWN session that never declared \
             it rather than as an unknown flow"
        );
    }
}

// The capture plane sizes a Query's value by the extension upstream reads as the
// value, which is told by its identity and not by the id field
// (`commons/zenoh-codec/src/zenoh/query.rs` @
// `ext::QueryBodyType::SID | ext::QueryBodyType::VID => {`).
#[cfg(all(test, feature = "network-codecs"))]
mod query_body_identity_tests {
    use super::*;
    use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
    use wz_session_core::ext_header::{body_eid, lookalike_headers, EXT_FLAG_Z};

    #[test]
    fn an_extension_of_the_values_id_is_not_the_value() {
        let entry = |header: u8| -> wz_codecs::query_ext_entry::QueryExtEntryOwned {
            wz_session_core::ext_view::query_ext_from_generic(ExtEntryOwned {
                header,
                body: ExtEntryOwnedVariant::CodecZenohExtZbuf(wz_codecs::ext_zbuf::ExtZbufOwned {
                    value_len: 2,
                    value: wz_session_core::codec_owned::owned_bytes(&[0x00u8, 0xAB])
                        .expect("the fixture value is within the owned bound"),
                }),
            })
            .expect("a ZBuf of any identity is an entry of the Query's chain")
        };
        for header in [body_eid::QUERY_VALUE, body_eid::QUERY_VALUE | EXT_FLAG_Z] {
            // The value's encoding (0, no schema) is read by the codec: the payload follows it.
            assert_eq!(
                query_body_bytes(Some(&[entry(header)][..])),
                Some(&[0xABu8][..]),
                "{header:#04x} is the value"
            );
        }
        for header in lookalike_headers(body_eid::QUERY_VALUE).filter(|h| (h >> 5) & 3 == 2) {
            assert_eq!(
                query_body_bytes(Some(&[entry(header)][..])),
                None,
                "{header:#04x} shares only the id with the value"
            );
        }
    }
}
