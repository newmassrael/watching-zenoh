// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y856 — APPLYING a payload declaration to one walked message: find the
//! key expression and the payload it was published under, pick the rule that
//! covers it, decode, and rebase the spans.
//!
//! ## Why this is here and not in the command line
//!
//! Every piece of it was in `wz-analyze` and reachable only by running a
//! terminal. The C ABI — the surface a program LINKS — had
//! [`crate::payload::formats::FormatMap`] in its dependency graph, no decoder
//! to put in one, and no code that would consult it if it had. That is the
//! `analysis_surface_parity.py` OPEN DEBT this round pays, and the shape of the
//! payment is R311y851's: the implementation moves beside the type, and neither
//! consumer owns it.
//!
//! ## What stays in the command line
//!
//! The RENDERING. [`crate::payload_decode::PayloadDecoding`] is the answer; how
//! it is spelled for a
//! person reading a terminal, and which flag a reader should go fix, are
//! properties of that surface and stay there.

use alloc::boxed::Box;
use alloc::collections::BTreeSet;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;

use wz_session_core::dissect::{Field, FieldValue};
use wz_session_core::doc_out::{DocOut, JsonOut};
use wz_session_core::passive::Direction;

use crate::agg::KeyexprSpaces;
use crate::payload::formats::{
    path_depth, path_parent, Declaration, DeclarationId, FormatMap, MatchedRule, MessagePaths,
    PayloadField, PayloadFormat,
};
use crate::payload::Encoding;
use crate::payload_run::{PayloadPieces, PayloadRun, Room, RowEnd};
use crate::transfer_ledger::{At, Begun};

/// R311y726 — THE DECLARATIONS IN FORCE FOR ONE RUN, and which of them applied.
///
/// # Why this is not on the map
///
/// R311y725 answered "which declarations bound nothing" by putting a
/// `Cell<bool>` beside every rule inside [`FormatMap`]. It worked and it put
/// the wrong fact in the wrong place: a `FormatMap` is what the reader
/// DECLARED, which does not change while a capture is walked, and "was this
/// rule ever selected" is a fact about ONE walk. Merged, the two mean a map
/// cannot be consulted twice as if it were fresh, and two analyses sharing
/// declarations would read each other's marks.
///
/// So the map went back to being configuration and this type owns the run. It
/// borrows the map, forwards the two questions the field layer asks, and
/// remembers the handle each answer came back with. `RefCell` and not `&mut`
/// because the field layer's rendering path is threaded with shared borrows
/// several calls deep — a `&mut` would have to be carried through every row
/// renderer, and the row renderers have nothing to do with this.
pub struct Declarations<'a> {
    map: &'a FormatMap<'a>,
    used: RefCell<BTreeSet<DeclarationId>>,
    /// The pieces this walk joins, and how far it has joined each list.
    ///
    /// On the run and not on the map, for the reason `used` is: what a stream
    /// holds is a fact about the pieces THIS walk has met, and a map is
    /// configuration that two analyses may share.
    pieces: RefCell<crate::segment_chain::PieceLedger>,
    /// The judgements of the end-to-end frames this run reads, handed in by a
    /// caller that keeps a judge between calls ([`Self::reading`]).
    ///
    /// A frame is judged by the payload plane alone, in capture order over the
    /// whole capture ([`crate::e2e_plane`]); this run writes what it judged.
    given: Option<crate::e2e_plane::E2eTable>,
    /// The judgements a document made for itself when none were handed in,
    /// over the capture it writes.
    built: RefCell<Option<crate::e2e_plane::E2eTable>>,
    /// The list the pieces being joined now came from, which keys their
    /// stream. See [`Self::enter_list`].
    list: core::cell::Cell<usize>,
    /// The position of the list the rows being written now are of, in the
    /// capture's enumeration of lists: half of the key a frame's judgement is
    /// kept under. See [`Self::enter_judged_list`].
    judged_list: core::cell::Cell<Option<usize>>,
    /// The row being written now, when the walker says which row it is: the
    /// other half of that key, and where a transfer a piece of it begins
    /// begins. See [`Self::at_row`].
    row: core::cell::Cell<Option<WalkedRow>>,
    /// Whether a row of the list entered went by whose pieces no walk read,
    /// for a list that has no number to keep that under.
    row_unread: core::cell::Cell<bool>,
    /// The produced-index of the row whose pieces are being joined now, and how
    /// many of them have been, when the walker says which row it is: the key a
    /// piece's verdict is kept under.
    segment_row: core::cell::Cell<Option<(u64, u32)>>,
    /// R311y875 — the rules that bound the WRONG thing, tallied by the triple
    /// that identifies one misbinding. See [`Self::misbindings`].
    misbound: RefCell<alloc::collections::BTreeMap<MisbindingKey, (usize, MatchedRule)>>,
    /// Round 2031 (item 300) — THE THIRD FINDING: a decoder that was actually
    /// applied and then REFUSED the bytes, tallied by the pair that identifies
    /// one refusal plus what the publisher had said.
    ///
    /// `misbound` above answers the two cases where one side is caught out by
    /// the other. This answers the case where the decode itself failed, which
    /// went out per message and reached no plane at all — in the listing a
    /// reader bounds precisely because it is that long. See [`Self::refusals`].
    refused: RefCell<alloc::collections::BTreeMap<RefusalKey, (usize, String, MatchedRule)>>,
    /// Round 2026 (item 289) — WHAT THE SECOND SCAN COST: how many payloads
    /// [`crate::payload::inspect`] re-walked, and how many bytes it walked.
    ///
    /// R311y874 made the veto rest on the bytes rather than on the label, which
    /// is right and is not free: every sample whose declared encoding
    /// contradicts its rule is read a SECOND time. That is precisely the
    /// traffic a reader may have a lot of — one wrong rule on a busy topic is
    /// every sample on it — and until this round nothing said how much work it
    /// was.
    ///
    /// A COUNT and not a cap. The scan is bounded by the payload's own length,
    /// which the message bounds and the capture's limits bound above that, so
    /// the second pass is a constant factor on work already being done rather
    /// than an open-ended cost. Inventing a ceiling here would bound something
    /// that is already bounded and would make the veto's honesty depend on a
    /// number nobody chose.
    rescans: RefCell<(usize, usize)>,
    /// Round 2029 (item 298) — messages a listing CAP kept this run from
    /// walking at all.
    ///
    /// The misbinding verdict is reached during the walk, so a message the cap
    /// held back is a message no rule was ever applied to. The SET of
    /// misbindings stays complete over the range that WAS walked; the per-key
    /// sample counts become a floor, and until this round no row said so.
    ///
    /// ⚠ It is the counts that go soft, not the findings. A rule bound to the
    /// wrong thing on a busy topic shows up in the first few samples, so the
    /// list is the durable half — which is exactly why quietly truncating the
    /// numbers beside it was the dangerous shape rather than a harmless one.
    unwalked: RefCell<usize>,
}

/// The row a walker is at.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WalkedRow {
    /// Its produced-index in its list.
    pub(crate) produced: u64,
    /// The packet that completed it, where the walk knows it.
    pub(crate) packet: Option<usize>,
    /// The packet its place in capture order is named by.
    pub(crate) order_packet: usize,
    /// The capture's instant for it, in nanoseconds.
    pub(crate) observed_at_ns: Option<u64>,
    /// Its sequence number, as [`Begun::seq`](crate::transfer_ledger::Begun::seq)
    /// has it.
    pub(crate) seq: Option<Option<u64>>,
}

/// What [`Declarations::judge_e2e`] found for one sample: the profile rule that
/// governs its key, the profile and body schema it names, and the outcome of
/// judging the payload under it.
pub struct E2eJudged<'a> {
    /// Which rule won for the key.
    pub rule: MatchedRule,
    /// The profile, and the body schema the rule names.
    pub format: &'a crate::e2e_rule::E2eFormat,
    /// What the payload turned out to be.
    pub outcome: crate::e2e_slots::Outcome,
}

/// What [`Declarations::judge_transfer`] found for one sample: the transfer rule
/// that covers its key, the channel it names, and what the sample is of a
/// transfer.
pub struct TransferJudged<'a> {
    /// Which transfer rule covered the key.
    pub rule: MatchedRule,
    /// The channel, and its protocol.
    pub binding: &'a crate::payload::formats::TransferBinding,
    /// What the sample is.
    pub message: alloc::sync::Arc<crate::transfer_ledger::TransferMessage>,
    /// Where the transfer it is of began; `None` for a sample of none.
    pub begun: Option<crate::transfer_ledger::Begun>,
    /// The `transfer_row` of the transfers document's row for that transfer,
    /// while there is one.
    pub transfer_row: Option<u64>,
}

/// What [`Declarations::judge_segment`] found for one sample: the segment rule
/// that covers its key, the profile it names, and the ledger's verdict on the
/// piece.
pub struct SegmentJudged<'a> {
    /// Which segment rule covered the key.
    pub rule: MatchedRule,
    /// The profile that recognised the payload as a piece.
    pub profile: &'a crate::segment_profile::SegmentProfile,
    /// What the ledger made of the piece.
    pub verdict: crate::segment_chain::Verdict,
    /// Where the transfer it joined began; `None` for a piece that joined none.
    pub begun: Option<crate::transfer_ledger::Begun>,
}

/// R311y875 — what one misbinding IS, as a key: the topic, the rule's decoder,
/// the publisher's label, and which of the two is wrong.
///
/// A tuple and not a struct because it is a `BTreeMap` key and nothing else;
/// [`Misbinding`] is the value a reader is handed.
type MisbindingKey = (String, String, String, Misbound, Option<String>);

/// Round 2031 (item 300) — what one REFUSAL is, as a key: the topic, the rule's
/// decoder, and what the publisher had said about the bytes.
///
/// The decoder's own reason is deliberately NOT in the key. It is unbounded
/// text off a scanner — "unexpected byte at offset 17" and the same failure at
/// offset 43 are one thing to go look at — and keying on it would make a busy
/// topic render one row per sample, which is the very shape this plane exists
/// to collapse. One reason rides along as an EXAMPLE instead.
type RefusalKey = (String, String, RefusedUnder);

impl<'a> Declarations<'a> {
    /// A fresh ledger over `map`, with nothing applied yet.
    pub fn new(map: &'a FormatMap<'a>) -> Self {
        Self::with_ledger(map, crate::segment_chain::PieceLedger::new())
    }

    /// A ledger over `map` that joins pieces against the streams `ledger` holds,
    /// the ones an earlier walk left, instead of against none. What a walk that
    /// goes on from where the last one stopped is begun with.
    pub fn with_ledger(map: &'a FormatMap<'a>, ledger: crate::segment_chain::PieceLedger) -> Self {
        Self {
            map,
            used: RefCell::new(BTreeSet::new()),
            pieces: RefCell::new(ledger),
            given: None,
            built: RefCell::new(None),
            list: core::cell::Cell::new(0),
            judged_list: core::cell::Cell::new(None),
            row: core::cell::Cell::new(None),
            row_unread: core::cell::Cell::new(false),
            segment_row: core::cell::Cell::new(None),
            misbound: RefCell::new(alloc::collections::BTreeMap::new()),
            refused: RefCell::new(alloc::collections::BTreeMap::new()),
            rescans: RefCell::new((0, 0)),
            unwalked: RefCell::new(0),
        }
    }

    /// Read this run's payloads through `buffer` ([`FormatMap::lend_buffer`]).
    pub fn lend_buffer(&self, buffer: Vec<u8>) {
        self.map.lend_buffer(buffer);
    }

    /// The buffer back, for the next run.
    pub fn take_buffer(&self) -> Vec<u8> {
        self.map.take_buffer()
    }

    /// This run writes the end-to-end verdicts `judged` holds: the judgements a
    /// judge of the whole capture kept under the same declarations
    /// ([`crate::E2eMemory`]), which a caller that keeps one between calls
    /// hands in so the document reads them instead of judging again.
    pub fn reading(mut self, judged: crate::e2e_plane::E2eTable) -> Self {
        self.given = Some(judged);
        self
    }

    /// Make the judgements of `dissection`'s frames, under the session
    /// `grouping` the document reads senders by, when a profile or a transfer
    /// rule binds a key and none were handed in: one walk of the payload plane in capture
    /// order ([`crate::e2e_plane`]). Made for each document, so a run handed
    /// two captures reads each by its own. `ids` is the numbering of the rows,
    /// for a document of a live handle.
    pub(crate) fn judge_capture(
        &self,
        dissection: &crate::Dissection,
        grouping: &crate::node::SessionGrouping,
        ids: Option<&dyn crate::fields_json::RowCoordinates>,
    ) {
        if self.given.is_none() && self.map.judges_samples() {
            *self.built.borrow_mut() = Some(crate::e2e_plane::judge_capture(
                dissection, grouping, self.map, ids,
            ));
        }
    }

    /// How many samples the judgements this run reads hold a judgement for.
    pub fn e2e_judgements(&self) -> usize {
        match &self.given {
            Some(given) => given.len(),
            None => self.built.borrow().as_ref().map_or(0, |built| built.len()),
        }
    }

    /// The pieces joined from here on come from the list numbered `list`, which
    /// keys their stream. Called by the walker at the start of each list.
    pub fn enter_list(&self, list: usize) {
        self.list.set(list);
        self.row_unread.set(false);
        self.row.set(None);
        self.segment_row.set(None);
    }

    /// The rows written from here on are of the list at `list` in the
    /// capture's enumeration of lists (`None` for a list it does not name):
    /// what the judgement of a frame is looked up by, with the row and the
    /// record's place in it.
    pub(crate) fn enter_judged_list(&self, list: Option<usize>) {
        self.judged_list.set(list);
    }

    /// The row being written from now on is `row` of the list entered
    /// (open-debt item 924, D9): its frames' judgements are looked up under it,
    /// a transfer one of its pieces begins begins there, and a row the ledger
    /// has joined the pieces of before, behind the list's frontier, is read back
    /// from what it kept and joins nothing a second time.
    pub(crate) fn at_row(&self, row: WalkedRow) {
        self.row.set(Some(row));
        self.segment_row.set(Some((row.produced, 0)));
    }

    /// The bytes of the row the walker is at were not to be had, so no piece it
    /// carried is read.
    pub(crate) fn pieces_unread(&self) {
        let Some(row) = self.row.get() else {
            return;
        };
        match self.list.get() {
            usize::MAX => self.row_unread.set(true),
            list => self.pieces.borrow_mut().row_unread(list, row.produced),
        }
    }

    /// The list entered, which has no number, let go of every row older than
    /// `first_held` before this walk came to it.
    pub(crate) fn pieces_begin_at(&self, first_held: u64) {
        self.row_unread.set(first_held > 0);
    }

    /// How far the list at `list` has been joined in order.
    pub(crate) fn pieces_frontier(&self, list: usize) -> u64 {
        self.pieces.borrow().frontier(list)
    }

    /// A walk joined the list at `list` in order up to the row `produced`.
    pub(crate) fn pieces_walked_up_to(&self, list: usize, produced: u64) {
        self.pieces.borrow_mut().walked_up_to(list, produced);
    }

    /// Let go of what was joined of the rows of `list` older than `first_held`.
    pub(crate) fn pieces_forget_before(&self, list: usize, first_held: u64) {
        self.pieces.borrow_mut().forget_before(list, first_held);
    }

    /// The pieces this run leaves joined, for a walk that goes on from it.
    pub fn into_ledger(self) -> crate::segment_chain::PieceLedger {
        self.pieces.into_inner()
    }

    /// Round 2029 (item 298) — record that a listing cap held one message back,
    /// so no rule was applied to it.
    ///
    /// Called by the WALKER rather than by this module: the cap lives in the
    /// listing and this type cannot see it. That is the coupling item 298
    /// named — two surfaces each emitting their own `omitted` with nothing
    /// joining them — and this is the join.
    pub fn note_unwalked(&self) {
        *self.unwalked.borrow_mut() += 1;
    }

    /// [`Self::note_unwalked`] for `n` messages at once: what a walk that does
    /// not visit rows it knows the cursor passes records for them, so the tally
    /// is the one a walk that visited each would have written.
    pub fn note_unwalked_n(&self, n: usize) {
        *self.unwalked.borrow_mut() += n;
    }

    /// How many messages a cap kept this run from walking.
    pub fn unwalked(&self) -> usize {
        *self.unwalked.borrow()
    }

    /// Round 2029 (item 298) — whether [`Self::misbindings`]'s SAMPLE COUNTS
    /// are the whole answer rather than a floor.
    ///
    /// `false` when a cap held any message back. Named for the same question
    /// [`crate::interest::Coverage::unclaimed_exact`] and
    /// [`crate::agg::KeyexprAggregate::anchors_exact`] answer, and deliberately the
    /// same word: a reader who has learned what `_exact` means on one plane
    /// should not have to learn it again here.
    pub fn counts_are_exact(&self) -> bool {
        self.unwalked() == 0
    }

    /// Round 2026 (item 289) — how many payloads the claim check re-walked, and
    /// over how many bytes.
    ///
    /// Read it beside [`Self::misbindings`]: a capture with one wrong rule on a
    /// busy topic pays this on every sample of that topic, and the two numbers
    /// together are what says whether a slow run is the mapping's fault.
    pub fn rescans(&self) -> (usize, usize) {
        *self.rescans.borrow()
    }

    /// Record one second scan. Called by [`judge_claim`] at the one place that
    /// performs one.
    fn note_rescan(&self, bytes: usize) {
        let mut at = self.rescans.borrow_mut();
        at.0 += 1;
        at.1 += bytes;
    }

    /// Whether any rule was installed — the map's own question, forwarded so a
    /// caller holding this type does not have to reach past it.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Whether any field NAME was declared, forwarded for the same reason.
    pub fn has_names(&self) -> bool {
        self.map.has_names()
    }

    /// The format for this keyexpr, RECORDING that the rule applied.
    pub fn for_keyexpr(&self, keyexpr: &str) -> Option<&'a dyn PayloadFormat> {
        let (id, format) = self.map.for_keyexpr(keyexpr)?;
        self.record_applied(id);
        Some(format)
    }

    /// [`Self::for_keyexpr`], saying WHICH rule won.
    ///
    /// The rule comes out of the same comparison that picked the format
    /// ([`FormatMap::matching_rule`]), and the ledger is marked exactly as
    /// `for_keyexpr` marks it, so a row that names a rule and the list of
    /// declarations this run never applied cannot disagree about whether it
    /// fired.
    pub fn rule_for_keyexpr(&self, keyexpr: &str) -> Option<(MatchedRule, &'a dyn PayloadFormat)> {
        // Copied out of `self` so the format keeps the map's lifetime, which a
        // borrow through `self` would shorten to this call's.
        let map: &'a FormatMap<'a> = self.map;
        let matched = map.matching_rule(keyexpr)?;
        self.record_applied(matched.id);
        Some((matched.rule, matched.format))
    }

    /// The format a sample is read with when no rule covers its key and an
    /// ENCODING RULE does ([`FormatMap::encoding_rule_for`]): the built-in its
    /// `declared` encoding names, with the encoding rule as the rule that won.
    /// `None` when no encoding rule covers the key, and when the sample
    /// declared no encoding, an id this build cannot name, or one no built-in
    /// reads (`zenoh/bytes`, `application/cdr`): the rule then chose nothing
    /// and is not marked applied for it.
    pub fn encoding_rule_for_keyexpr(
        &self,
        keyexpr: &str,
        declared: Encoding<'_>,
    ) -> Option<(MatchedRule, &'a dyn PayloadFormat)> {
        let Encoding::Known { name, .. } = declared else {
            return None;
        };
        let matched = self.map.encoding_rule_for(keyexpr)?;
        let format = crate::payload::formats::chosen_by_encoding(name)?;
        self.record_applied(matched.id);
        Some((matched.rule, format))
    }

    /// The declarations this run reads by, for a plane that reads the capture
    /// by them without keeping this run's ledger (the selector's verdicts).
    pub(crate) fn map(&self) -> &'a FormatMap<'a> {
        self.map
    }

    /// Whether any rule binds a key to an end-to-end profile.
    ///
    /// The question a walker asks before it does the work of finding the frames:
    /// a run with no profile rule judges nothing and must cost nothing.
    pub fn has_e2e_rules(&self) -> bool {
        self.map.has_e2e_rules()
    }

    /// Whether any rule binds a key to a segment profile: the question a walker
    /// asks before it looks for pieces, for the reason [`Self::has_e2e_rules`]
    /// is asked before it looks for frames.
    pub fn has_segment_rules(&self) -> bool {
        self.map.has_segment_rules()
    }

    /// How much of one value these declarations write
    /// ([`FormatMap::limit_values`](crate::payload::formats::FormatMap::limit_values)).
    pub(crate) fn value_limit(&self) -> crate::value_limit::ValueLimit {
        self.map.value_limit()
    }

    /// Whether a sample's verdict is a fact about the samples before it:
    /// end-to-end counters, pieces being joined, or the messages of transfers.
    pub fn has_stateful_rules(&self) -> bool {
        self.map.judges_samples() || self.has_segment_rules()
    }

    /// Hand the key ids these declarations fix to the tables a walk resolves
    /// against, so a reference the wire does not answer is read under the
    /// declared key ([`crate::agg::KeyexprSpaces::fix_key_ids`]). Every walk
    /// that reads payloads by these declarations calls it once, before its
    /// first row, so one declaration text reads one key on every surface.
    pub fn fix_key_ids(&self, spaces: &mut crate::agg::KeyexprSpaces) {
        spaces.fix_key_ids(self.map.key_bindings());
    }

    /// Mark the binding of the key id `id` used: a message was read under the
    /// key it fixed.
    pub fn record_key_binding(&self, id: u64) {
        if let Some(binding) = self.map.key_binding_of(id) {
            self.used.borrow_mut().insert(binding);
        }
    }

    /// How many open transfers the bound on held bytes ended in this run.
    pub fn segments_evicted(&self) -> usize {
        self.pieces.borrow().segments().evicted()
    }

    /// Judge ONE sample as a piece under the segment rule that covers its key,
    /// or say that none does or that the payload is not a piece.
    ///
    /// `None` is "no segment rule covers this key, or its profile does not
    /// recognise the payload": every other payload on a key a segment rule
    /// covers is an ordinary message. `key` is the resolved key or the id and
    /// suffix of an unresolved reference (see [`crate::payload::formats::SegmentKey`]
    /// for which rules cover that), `carrier` what carried the sample (which
    /// with the key and the sender names its stream), `from_low` the direction
    /// the sample travelled, which with the list names the sender, and `record`
    /// its place in the row's batch.
    ///
    /// The rule is matched against `key` as the wire wrote it, whatever carried
    /// the sample: a reply is covered by a rule whose pattern covers the
    /// reply's own key, and no part of that key is stripped or read.
    ///
    /// Joined in the order the caller hands pieces in: a row behind the list's
    /// frontier is answered from what was kept and joins nothing a second time.
    pub fn judge_segment(
        &self,
        key: crate::segment_chain::KeyRef,
        carrier: crate::segment_chain::Carrier,
        payload: &[u8],
        from_low: Option<bool>,
        record: u32,
    ) -> Option<SegmentJudged<'a>> {
        let map: &'a FormatMap<'a> = self.map;
        if !map.has_segment_rules() {
            return None;
        }
        let covering = match &key {
            crate::segment_chain::KeyRef::Resolved(keyexpr) => {
                crate::payload::formats::SegmentKey::Resolved(keyexpr)
            }
            crate::segment_chain::KeyRef::Unresolved { .. } => {
                crate::payload::formats::SegmentKey::Unresolved
            }
        };
        let matched = map.segment_for(covering)?;
        let piece = crate::segment_profile::recognise(matched.profile, payload)?;
        self.record_applied(matched.id);
        let list = self.list.get();
        let at = self.segment_row.get().map(|(produced, ordinal)| {
            self.segment_row.set(Some((produced, ordinal + 1)));
            (produced, ordinal)
        });
        let mut ledger = self.pieces.borrow_mut();
        let behind = at.filter(|(produced, _)| *produced < ledger.frontier(list));
        let kept = behind
            .and_then(|(produced, ordinal)| ledger.segments().recall(list, produced, ordinal));
        let (verdict, begun) = match kept {
            Some(judged) => judged,
            None => {
                let whole = !self.row_unread.get() && ledger.read_whole(list);
                let verdict = ledger.segments_mut().receive(
                    matched.profile,
                    &piece,
                    list,
                    from_low,
                    key,
                    carrier,
                );
                // The piece at the front of the message is the one a transfer
                // begins with. One met first by another, after rows nobody
                // read, may have begun in them.
                let known = whole || verdict.missing.is_empty();
                let row = self.row.get();
                if let Some(row) = row {
                    ledger.joined_at(list, from_low, (row.order_packet, row.produced));
                }
                let begun = ledger.segments_mut().began(&verdict, || Begun {
                    at: row.filter(|_| known).map(|row| At {
                        produced: row.produced,
                        record,
                        packet: row.packet,
                        observed_at_ns: row.observed_at_ns,
                    }),
                    seq: row.and_then(|row| row.seq),
                });
                let judged = (verdict, begun);
                if let Some((produced, ordinal)) = at {
                    ledger
                        .segments_mut()
                        .remember(list, produced, ordinal, &judged);
                }
                judged
            }
        };
        Some(SegmentJudged {
            rule: matched.rule,
            profile: matched.profile,
            verdict,
            begun,
        })
    }

    /// Close the replies to the query `request` at its `ResponseFinal`, which
    /// travelled in the direction `from_low` says
    /// ([`crate::segment_chain::SegmentLedger::close`]), and answer the
    /// transfers that were still open; `None` when no segment rule is
    /// declared, so no stream was ever kept.
    ///
    /// Counted among the row's pieces, in the order the caller hands records
    /// in, so a row behind the list's frontier is answered from what was kept
    /// and closes nothing a second time.
    pub fn close_replies(
        &self,
        request: u64,
        from_low: Option<bool>,
    ) -> Option<Vec<crate::segment_chain::Ended>> {
        if !self.map.has_segment_rules() {
            return None;
        }
        let list = self.list.get();
        let at = self.segment_row.get().map(|(produced, ordinal)| {
            self.segment_row.set(Some((produced, ordinal + 1)));
            (produced, ordinal)
        });
        let mut ledger = self.pieces.borrow_mut();
        let behind = at.filter(|(produced, _)| *produced < ledger.frontier(list));
        if let Some(kept) = behind
            .and_then(|(produced, ordinal)| ledger.segments().recall_close(list, produced, ordinal))
        {
            return Some(kept);
        }
        let ended = ledger.segments_mut().close(list, from_low, request);
        if let Some(row) = self.row.get() {
            ledger.joined_at(list, from_low, (row.order_packet, row.produced));
        }
        if let Some((produced, ordinal)) = at {
            ledger
                .segments_mut()
                .remember_close(list, produced, ordinal, &ended);
        }
        Some(ended)
    }

    /// The end-to-end verdict of the frame the record at place `record` of the
    /// row being written carried, under the profile rule that governs `keyexpr`,
    /// or `None` when no profile rule governs it or the payload plane judged no
    /// frame there.
    ///
    /// NOTHING IS JUDGED HERE. A frame's verdict is a fact about the frames of
    /// its slot before it, so it is judged once, by the payload plane, in
    /// capture order over the whole capture ([`crate::E2eMemory`] keeps that
    /// judge for a live handle), and every document reads that judgement: this
    /// looks it up by the record's list, its row and its place in the row's
    /// batch, which the walker named before it asked. A frame the plane met in a
    /// reply was read and not judged for its counter, as the block says.
    ///
    /// The rule is marked used exactly as [`Self::rule_for_keyexpr`] marks it,
    /// so a profile rule that governed a hundred frames is not reported as
    /// "bound nothing".
    pub fn judge_e2e(&self, keyexpr: &str, record: u32) -> Option<E2eJudged<'a>> {
        let matched = self.e2e_rule(keyexpr)?;
        let outcome = self.judged_outcome(record)?;
        Some(E2eJudged {
            rule: matched.rule,
            format: matched.format,
            outcome,
        })
    }

    /// What the record at place `record` of the row being written is of a
    /// transfer, under the transfer rule that covers `keyexpr`; `None` when none
    /// does or the payload plane read no message of one there. Judged by that
    /// plane, once, for the reason [`Self::judge_e2e`] gives.
    pub fn judge_transfer(&self, keyexpr: &str, record: u32) -> Option<TransferJudged<'a>> {
        let map: &'a FormatMap<'a> = self.map;
        if !map.has_transfer_rules() {
            return None;
        }
        let matched = map.transfer_for(keyexpr)?;
        let (message, met) = self.judged(record, |judged, table| {
            let message = judged.transfer.clone()?;
            let met = message.transfer.and_then(|number| table.begun(number));
            Some((message, met))
        })?;
        self.record_applied(matched.id);
        Some(TransferJudged {
            rule: matched.rule,
            binding: matched.binding,
            message,
            begun: met.map(|(begun, _)| begun),
            transfer_row: met.and_then(|(_, row)| row),
        })
    }

    /// The block of `outcome` under the profile rule that governs `keyexpr`,
    /// for a test that renders an outcome no capture can make.
    #[cfg(test)]
    pub(crate) fn e2e_block(
        &self,
        keyexpr: &str,
        outcome: crate::e2e_slots::Outcome,
    ) -> Option<E2eJudged<'a>> {
        let matched = self.e2e_rule(keyexpr)?;
        Some(E2eJudged {
            rule: matched.rule,
            format: matched.format,
            outcome,
        })
    }

    /// The profile rule that governs `keyexpr`, marked used.
    fn e2e_rule(&self, keyexpr: &str) -> Option<crate::payload::formats::E2eRuleMatch<'a>> {
        // Copied out of `self` so the format keeps the map's lifetime, as
        // `rule_for_keyexpr` does.
        let map: &'a FormatMap<'a> = self.map;
        // Asked first, so a run whose rules name no profile pays nothing here
        // for the question of which rule covers a key.
        if !map.has_e2e_rules() {
            return None;
        }
        let matched = map.e2e_for_keyexpr(keyexpr)?;
        self.record_applied(matched.id);
        Some(matched)
    }

    /// The outcome the payload plane judged for the record at place `record`
    /// of the row being written, when it judged a frame there.
    fn judged_outcome(&self, record: u32) -> Option<crate::e2e_slots::Outcome> {
        self.judged(record, |judged, _| judged.outcome.clone())
    }

    /// What `part` takes of the payload plane's judgement of the record at
    /// place `record` of the row being written.
    fn judged<T>(
        &self,
        record: u32,
        part: impl FnOnce(&crate::e2e_plane::Judged, &crate::e2e_plane::E2eJudgements) -> Option<T>,
    ) -> Option<T> {
        let (list, produced) = (self.judged_list.get()?, self.row.get()?.produced);
        let built = self.built.borrow();
        let judged = self.given.as_ref().or(built.as_ref())?;
        part(judged.get(list, produced, record)?, judged)
    }

    /// Mark a rule used.
    fn record_applied(&self, id: DeclarationId) {
        self.used.borrow_mut().insert(id);
        // R2114 (open-debt item 237) — and the DEFINITION the rule resolved
        // through, where there was one. Marking only the rule was measurably
        // wrong: the first capture decoded by a described format reported the
        // definition as "installed and BOUND NOTHING" in the same breath as the
        // fields it had just produced, which sends a reader to delete the thing
        // that decoded their payload.
        if let Some(definition) = self.map.definition_of(id) {
            self.used.borrow_mut().insert(definition);
        }
        // A segment rule's profile, for the same reason.
        if let Some(profile) = self.map.segment_profile_of(id) {
            self.used.borrow_mut().insert(profile);
        }
        // A transfer rule's protocol and key table, for the same reason.
        self.used
            .borrow_mut()
            .extend(self.map.transfer_definitions_of(id));
        // And every schema file of the kind the rule read its payload by: the
        // files of a kind are read together, so a rule that read one applied
        // them all, and reporting an imported file as unused would send a
        // reader to delete what the message it read was built from.
        self.used
            .borrow_mut()
            .extend(self.map.schema_files_read_by(id));
    }

    /// The declared name for this path, RECORDING that the declaration applied.
    pub fn field_name(&self, keyexpr: &str, path: &str) -> Option<String> {
        let (id, name) = self.map.field_name(keyexpr, path)?;
        self.used.borrow_mut().insert(id);
        Some(name.to_string())
    }

    /// Whether a field is declared UNDER this path, so the field at the path holds
    /// a message ([`FormatMap::declares_under`]).
    ///
    /// NOT recorded as applying: asking what a field is does not apply any
    /// declaration, and one that names `7.5` is applied when `7.5` is named.
    pub fn declares_under(&self, keyexpr: &str, path: &str) -> bool {
        self.map.declares_under(keyexpr, path)
    }

    /// The declarations this run never applied.
    ///
    /// Answerable only after a walk, and that is a property of the question
    /// rather than a caveat: before one, nothing has applied and the honest
    /// answer is "all of them".
    pub fn unused(&self) -> Vec<Declaration> {
        let used = self.used.borrow();
        self.map
            .declarations()
            .into_iter()
            .filter(|d| !used.contains(&d.id))
            .collect()
    }

    /// R311y875 — one sample whose rule and whose label disagreed, TALLIED.
    ///
    /// Called from [`decode_payload`] at the moment the disagreement is decided,
    /// which is the only place holding all four halves of the key at once. On
    /// this type and not beside the render for the reason [`Self::unused`] is
    /// here: what a run MET is a fact about the run, and a `FormatMap` is
    /// configuration that does not change while a capture is walked.
    /// R2062 (open-debt item 478) — `publisher` is part of the key for
    /// [`Misbound::Publisher`] AND ONLY FOR IT.
    ///
    /// The two verdicts do not want the same identity, which is why "put the
    /// publisher in the key" was not the obvious answer the item warned against
    /// taking. `PUBLISHER MISLABELLING` ends "Fix the publisher" and a reader
    /// holding a topic with two of them cannot act on it — measured in R2034,
    /// where a fixture with publishers at two addresses on one keyexpr rendered
    /// a row naming neither. `MAPPING WRONG` ends "Fix the --payload-format
    /// rule": the subject is the rule, the publisher is noise, and splitting
    /// that row per sender would fragment one finding into several that all say
    /// the same thing about the same rule.
    ///
    /// `rule` is the rule that won for `keyexpr`. It is NOT part of the key and
    /// cannot split a finding: a rule is a function of the key expression (the
    /// first that covers it), so every sample under one key reports the same
    /// one. It rides in the value so the finding can say which rule to fix.
    fn record_misbinding(
        &self,
        keyexpr: &str,
        format: &str,
        declared: &str,
        wrong: Misbound,
        publisher: Option<&str>,
        rule: &MatchedRule,
    ) {
        let publisher = match wrong {
            Misbound::Publisher => publisher.map(String::from),
            Misbound::Rule => None,
        };
        self.misbound
            .borrow_mut()
            .entry((
                String::from(keyexpr),
                String::from(format),
                String::from(declared),
                wrong,
                publisher,
            ))
            .or_insert_with(|| (0, rule.clone()))
            .0 += 1;
    }

    /// Round 2031 (item 300) — one sample a decoder was APPLIED to and refused,
    /// TALLIED.
    ///
    /// Called from [`decode_payload`] at the decoder's own `Err` arm, which is
    /// the only place holding the topic, the rule and the claim the decode ran
    /// under at once. The first reason seen for a key is kept as the example:
    /// deterministic, cheap, and honest about being ONE sample's reason rather
    /// than a summary of them all.
    fn record_refusal(
        &self,
        keyexpr: &str,
        format: &str,
        under: RefusedUnder,
        why: &str,
        rule: &MatchedRule,
    ) {
        let mut refused = self.refused.borrow_mut();
        let row = refused
            .entry((String::from(keyexpr), String::from(format), under))
            .or_insert_with(|| (0, String::from(why), rule.clone()));
        row.0 += 1;
    }

    /// Round 2031 (item 300) — THE RULES THAT WERE APPLIED AND REFUSED, which
    /// is the third question this plane can be asked and the last one it could
    /// not answer.
    ///
    /// # The silence this ends
    ///
    /// [`Self::misbindings`] ended it for the two findings where one side is
    /// caught out by the other, and stopped exactly there. The decode that ran
    /// and failed still went out ONE MESSAGE AT A TIME: a capture whose rule
    /// cannot read a topic said so once per row, in a listing a reader bounds
    /// with `--max-messages` because it is that long. Two of the three findings
    /// reached a plane and the third did not, and the asymmetry was itself
    /// invisible — a reader shown "the publisher is mislabelling" was never
    /// told the rule had not read the bytes either.
    ///
    /// # Why the unit is (topic, rule, claim) and not the sample
    ///
    /// A reader's remedy is per topic and rule: every sample on `demo/a` that a
    /// `protobuf` rule refuses is ONE thing to go look at. The claim it ran
    /// under belongs in the key rather than beside it because it is what
    /// decides WHERE to look — see [`RefusedUnder`] — and two samples on one
    /// topic can genuinely differ in it, one publisher labelling and another
    /// not.
    ///
    /// # What bounds this answer, stated rather than hidden
    ///
    /// The same bound [`Self::misbindings`] carries and for the same reason:
    /// the verdict is reached during the walk, so a caller that bounded the
    /// listing bounded this too. [`Self::counts_are_exact`] covers both tallies
    /// — it is a property of the walk, not of either finding.
    ///
    /// Most samples first, ties broken on the key, so the order is total and
    /// two runs over one capture render identically.
    pub fn refusals(&self) -> Vec<Refusal> {
        let mut found: Vec<Refusal> = self
            .refused
            .borrow()
            .iter()
            .map(
                |((keyexpr, format, under), (samples, example, rule))| Refusal {
                    keyexpr: keyexpr.clone(),
                    format: format.clone(),
                    under: *under,
                    samples: *samples,
                    example: example.clone(),
                    rule: rule.clone(),
                },
            )
            .collect();
        found.sort_by(|a, b| {
            b.samples
                .cmp(&a.samples)
                .then_with(|| a.keyexpr.cmp(&b.keyexpr))
                .then_with(|| a.format.cmp(&b.format))
                .then_with(|| a.under.cmp(&b.under))
        });
        found
    }

    /// R311y875 — THE RULES THAT BOUND THE WRONG THING, which is the question
    /// [`Self::unused`] is the other half of.
    ///
    /// # The silence this ends
    ///
    /// R311y873 taught the field layer to weigh a publisher's declaration
    /// against the rule covering it, and R311y874 taught it to weigh that
    /// declaration against the bytes. Both findings then went out ONE MESSAGE AT
    /// A TIME and reached no plane at all: a capture in which a rule is wrong for
    /// ten thousand samples said so ten thousand times, in a listing a reader
    /// bounds with `--max-messages` precisely because it is that long, and
    /// nothing anywhere said "this mapping is wrong" or "this topic's publisher
    /// is mislabelling". On a tool whose whole output is findings, a finding
    /// that only exists per-row is a finding a reader has to already suspect.
    ///
    /// `unused` answers the rule that bound NOTHING — the pattern missed. This
    /// answers the rule that bound the wrong thing — the pattern HIT and the
    /// traffic under it says the mapping and the wire disagree. The two failures
    /// send a reader to opposite places, which is why they are separate
    /// questions rather than one list of "bad rules".
    ///
    /// # The unit is the triple, not the sample
    ///
    /// A reader's remedy is per (topic, rule, label): every sample on `demo/a`
    /// declaring `application/json` under a `protobuf` rule is ONE thing to go
    /// fix, and ten thousand rows of it is the same one thing said ten thousand
    /// times. The count rides along because the difference between one
    /// mislabelled sample and every sample on a topic is the difference between
    /// a stray publisher and a broken deployment.
    ///
    /// # What bounds this answer, stated rather than hidden
    ///
    /// The tally counts the messages a listing WALKED. A caller that bounded the
    /// listing bounded this too, because the disagreement is decided during the
    /// walk and a message that was not walked was not judged. Both surfaces
    /// report that bound beside this — the command line as its `... N more not
    /// listed` note, the C ABI as each flow's `omitted` — so the undercount is
    /// legible rather than silent. The SET is complete for what was walked; the
    /// counts are lower bounds when a bound bit.
    ///
    /// Most samples first, so the topic with the most traffic behind it is the
    /// row a reader reads first. Ties break on the triple itself, so the order
    /// is total and two runs over one capture render identically.
    pub fn misbindings(&self) -> Vec<Misbinding> {
        let mut found: Vec<Misbinding> = self
            .misbound
            .borrow()
            .iter()
            .map(
                |((keyexpr, format, declared, wrong, publisher), (samples, rule))| Misbinding {
                    keyexpr: keyexpr.clone(),
                    format: format.clone(),
                    declared: declared.clone(),
                    wrong: *wrong,
                    publisher: publisher.clone(),
                    samples: *samples,
                    rule: rule.clone(),
                },
            )
            .collect();
        found.sort_by(|a, b| {
            b.samples
                .cmp(&a.samples)
                .then_with(|| a.keyexpr.cmp(&b.keyexpr))
                .then_with(|| a.declared.cmp(&b.declared))
                .then_with(|| a.wrong.cmp(&b.wrong))
                // R2062 (item 478) — the publisher is part of the identity, so
                // it has to be part of the total order too, or two rows that
                // differ only by sender would tie and render in map order.
                .then_with(|| a.publisher.cmp(&b.publisher))
        });
        found
    }
}

/// Round 2031 (item 300) — WHAT THE PUBLISHER HAD SAID when a decoder that was
/// actually applied then refused the bytes.
///
/// # Why this is a separate vocabulary from [`Misbound`]
///
/// `Misbound` answers "which side is wrong", and a refusal is the case where
/// NEITHER side is caught out by the other: the rule was applied, so it was not
/// vetoed, and the label did not lose either. What failed is the decode, and the
/// remedy is somewhere else again — the capture, or the publisher's actual
/// bytes. Folding a third word into `Misbound` would make a consumer branching
/// on "which side to go fix" receive a row where the answer is "neither".
///
/// # Why three words and not one
///
/// The three send a reader to three different places, which is this plane's own
/// standing argument for splitting a finding rather than merging it:
///
/// - [`Self::Corroborated`] — the operator's rule and the publisher's label
///   name the same encoding and the bytes are still not it. Both claims agree
///   and the WIRE is the odd one out; this is the arm where a reader's capture
///   is genuinely the thing to go look at.
/// - [`Self::Unclaimed`] — nothing was declared that this reader could weigh,
///   so the rule is the only claim in the room and the traffic contradicts it.
///   The rule is the first suspect.
/// - [`Self::Refuted`] — the publisher declared something else, its own bytes
///   refuted that label, the rule was applied over it, and the rule refused
///   too. BOTH claims are now wrong about this traffic.
///
/// Counting only two of the three — which is what shipping without this type
/// did, by tallying `Refuted` as a misbinding and losing the refusal beside it
/// — hides that asymmetry: a reader sees "the publisher is mislabelling" and is
/// never told the rule did not read the bytes either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RefusedUnder {
    /// The publisher named an encoding this decoder claims, and the bytes are
    /// still not that format.
    Corroborated,
    /// Nothing was declared that this reader could weigh.
    Unclaimed,
    /// The publisher named something else, its own bytes refuted that, and the
    /// rule applied over the label then refused as well.
    Refuted,
}

impl RefusedUnder {
    /// The word a consumer branches on, written ONCE.
    ///
    /// Literals rather than an index into a list — R311y926 (item 461) measured
    /// what indexing costs on the sibling vocabulary: a variant added with
    /// someone else's number compiled, shipped, and silently shared that
    /// variant's word.
    pub fn name(self) -> &'static str {
        match self {
            Self::Corroborated => "corroborated",
            Self::Unclaimed => "unclaimed",
            Self::Refuted => "refuted",
        }
    }

    /// Every word [`Self::name`] can return, WALKED rather than written down.
    ///
    /// The shape [`Misbound::names`] arrived at: a shipping caller for the
    /// chain, so an arm added later is forced at `cargo build` and not only at
    /// `cargo test`. `wz-capi-dissect` asserts its header names each of these,
    /// which is the half a compiler cannot hold.
    pub fn names() -> alloc::vec::Vec<&'static str> {
        let mut out = alloc::vec::Vec::new();
        let mut cur = Some(Self::Corroborated);
        while let Some(v) = cur {
            out.push(v.name());
            cur = v.next();
        }
        out
    }

    /// The next word, so the walk above visits every arm without a list.
    fn next(self) -> Option<Self> {
        Some(match self {
            Self::Corroborated => Self::Unclaimed,
            Self::Unclaimed => Self::Refuted,
            Self::Refuted => return None,
        })
    }
}

/// R311y875 — WHICH SIDE of a misbinding is the wrong one.
///
/// Named for the thing to go fix and not for the mechanism, because that is the
/// whole value of separating them: a reader who cannot tell these apart edits
/// their command line when the deployment is broken, or files a deployment bug
/// when their own pattern is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Misbound {
    /// THE RULE. The publisher declared an encoding this decoder is not for, and
    /// its own bytes bear that declaration out — so the mapping is what is
    /// wrong, and nothing was decoded.
    Rule,
    /// THE PUBLISHER. Its declaration contradicts the rule and its OWN BYTES
    /// REFUTE THE DECLARATION, so the rule won and the sample was decoded over
    /// the label. The fields are trustworthy; the topic is mislabelled.
    Publisher,
}

impl Misbound {
    /// The word a consumer branches on, written ONCE.
    ///
    /// R311y873's rule for [`PayloadDecoding::state`], applied to this
    /// vocabulary from the round it is introduced rather than after a prose copy
    /// of it has drifted: the match is exhaustive, so a third answer added later
    /// cannot reach a consumer without choosing a word.
    /// R311y926 (item 461) — the word is written HERE rather than looked up by
    /// index in a second list. The index was a third place to get it wrong: a
    /// variant added with someone else's number compiled, shipped, and shared
    /// that variant's word, which a measurement confirmed before this changed.
    pub fn name(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Publisher => "publisher",
        }
    }

    /// Every word [`Self::name`] can return, for the consumers that document
    /// this vocabulary in prose a compiler cannot read.
    ///
    /// R311y926 (item 461) — WALKED rather than written down, and no longer
    /// `cfg(test)`. It used to be a hand-written array, which made the private
    /// `next` chain a test-only method: nothing shipping walked the variants,
    /// and a method with no production caller is dead code this workspace
    /// refuses. That put the chain's forcing at TEST-compile time, so an author
    /// who added a variant and only ran `cargo build` was the one case it did
    /// not reach.
    ///
    /// Deriving the list gives the chain a shipping caller, which moves that
    /// forcing to `cargo build`. What it does not do -- and cannot, in this
    /// language -- is make two variants sharing a word a compile error; that
    /// stays a test, and it is one the walk now guarantees will VISIT the new
    /// variant.
    pub fn names() -> alloc::vec::Vec<&'static str> {
        Self::all().into_iter().map(Self::name).collect()
    }

    /// R311y925 (open-debt item 301) — the NEXT variant, so a caller can walk
    /// every one of them without writing the list down.
    ///
    /// # Why a chain and not an array
    ///
    /// The totality test used to open with `let all = [Rule, Publisher]`, a
    /// hand-written list. `name`'s match is exhaustive, so a third variant
    /// cannot reach a consumer unnamed — but it CAN reach one untested: leave
    /// the list alone and the new variant is simply never visited, and the
    /// duplicate-word check that is the point of the test never sees it.
    ///
    /// This match is exhaustive too, so a third variant forces an arm HERE.
    /// R311y926 (item 461) made that arm a SHIPPING requirement rather than a
    /// test one: [`Self::names`] walks the chain, so a variant with no arm
    /// fails `cargo build`. Between the two matches, a variant cannot be added
    /// and go unvisited — and the word it chooses is then checked for being its
    /// own by the totality test, which is the one claim no compiler can make.
    ///
    /// `None` from the last variant is the end of the walk, not an absence.
    ///
    /// R311y926 (item 461) — no longer `cfg(test)`. [`Self::names`] walks the
    /// chain in a shipping build, so a variant added without an arm here fails
    /// `cargo build` rather than only `cargo test`.
    fn next(self) -> Option<Self> {
        match self {
            Self::Rule => Some(Self::Publisher),
            Self::Publisher => None,
        }
    }

    /// Every variant, walked rather than listed.
    ///
    /// `Rule` is the head because it is the first arm of [`Self::name`]; the
    /// walk's ORDER is not a contract, only its completeness.
    fn all() -> alloc::vec::Vec<Self> {
        let mut out = alloc::vec::Vec::new();
        let mut cur = Some(Self::Rule);
        while let Some(v) = cur {
            out.push(v);
            cur = v.next();
        }
        out
    }
}

/// R311y875 — one topic, one rule, one label, and how many samples met them.
///
/// The value [`Declarations::misbindings`] hands back; see that method for why
/// the triple rather than the sample is the unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misbinding {
    /// The key expression the rule was matched against.
    pub keyexpr: String,
    /// The decoder the rule named.
    pub format: String,
    /// What the publisher said these payloads are.
    pub declared: String,
    /// Which side is wrong.
    pub wrong: Misbound,
    /// R2062 (item 478) — WHO published these samples, for the verdict that
    /// sends a reader to a publisher.
    ///
    /// `Some` only for [`Misbound::Publisher`], and only when the caller named
    /// an endpoint. `None` on [`Misbound::Rule`] BY CONSTRUCTION, not by
    /// accident: that verdict's sentence sends a reader to the rule, so a
    /// sender here would be noise and would fragment one finding per publisher.
    pub publisher: Option<String>,
    /// How many WALKED samples carried this triple. A lower bound where a
    /// listing bound bit; see [`Declarations::misbindings`].
    pub samples: usize,
    /// The rule that decided these samples: the one a `Misbound::Rule` finding
    /// tells the reader to fix, and the one a `Misbound::Publisher` finding
    /// applied over the label. The same value every row of this finding reports
    /// as its `payload_decode.matched_rule`, so overlapping rules of one format
    /// are told apart here as they are on the rows.
    pub rule: MatchedRule,
}

impl Misbinding {
    /// The prose BOTH surfaces carry, written ONCE.
    ///
    /// The same rule [`crate::report::VerdictReason`] and `wz-analyze`'s
    /// `FieldNote::sentence` follow: a sentence written twice is two sentences
    /// to keep true, and this one has to be true on a terminal and inside a JSON
    /// document a program reads.
    ///
    /// Each half names the flag to go change, because a finding a reader cannot
    /// act on is a finding they will learn to skip.
    pub fn sentence(&self) -> String {
        let Self {
            keyexpr,
            format,
            declared,
            samples,
            wrong,
            publisher,
            // The sentence is the one the command line prints, and it names the
            // flag to go change; which rule is carried beside it, as data.
            rule: _,
        } = self;
        // R2062 (item 478) — the sender, when this verdict has one to name.
        //
        // Rendered as a clause rather than folded into the sentence, so that a
        // capture whose publisher the caller could not name reads exactly as it
        // did before instead of carrying an empty pair of backticks.
        let by = match publisher {
            Some(p) => alloc::format!(" at `{p}`"),
            None => String::new(),
        };
        match wrong {
            Misbound::Rule => alloc::format!(
                "MAPPING WRONG -- {samples} sample(s) on `{keyexpr}` declare `{declared}`, \
                 which the `{format}` rule is not for, and their bytes bear that out; \
                 nothing was decoded. Fix the --payload-format rule, not the wire"
            ),
            Misbound::Publisher => alloc::format!(
                "PUBLISHER MISLABELLING -- {samples} sample(s) on `{keyexpr}`{by} declare \
                 `{declared}` and carry bytes that refute it; the `{format}` rule was \
                 applied over the label and the fields are good. Fix the publisher{by}"
            ),
        }
    }
}

/// Round 2031 (item 300) — one rule that WAS applied and refused, as a row.
///
/// The sibling of [`Misbinding`] on the third finding. Separate rather than a
/// variant of it because the two answer different questions and send a reader
/// to different places; see [`RefusedUnder`] for why the claim it ran under is
/// part of the identity rather than a detail beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The key expression the rule was matched against.
    pub keyexpr: String,
    /// The decoder that refused.
    pub format: String,
    /// What the publisher had said about these payloads.
    pub under: RefusedUnder,
    /// How many WALKED samples refused this way. A lower bound where a listing
    /// bound bit; see [`Declarations::refusals`].
    pub samples: usize,
    /// ONE sample's reason, kept as an example rather than as a summary.
    ///
    /// The first seen for this key. A scanner's reason carries an offset, so
    /// the reasons across a topic's samples differ in ways a reader does not
    /// need and a tally must not fragment on — which is why it is here and not
    /// in the key.
    pub example: String,
    /// The rule whose decoder refused: the same value every row of this finding
    /// reports as its `payload_decode.matched_rule`. See [`Misbinding::rule`].
    pub rule: MatchedRule,
}

impl Refusal {
    /// The prose BOTH surfaces carry, written ONCE — [`Misbinding::sentence`]'s
    /// rule, applied to this finding from the round it is introduced.
    ///
    /// Each arm names WHERE TO LOOK, because that is the whole value of telling
    /// the three apart.
    pub fn sentence(&self) -> String {
        let Self {
            keyexpr,
            format,
            under,
            samples,
            example,
            // As for `Misbinding::sentence`: carried beside the sentence.
            rule: _,
        } = self;
        match under {
            RefusedUnder::Corroborated => alloc::format!(
                "WIRE DISAGREES WITH BOTH -- {samples} sample(s) on `{keyexpr}` declare an \
                 encoding the `{format}` rule is for, and the `{format}` decoder still \
                 refused them ({example}). Your rule and the publisher agree; look at \
                 the capture"
            ),
            RefusedUnder::Unclaimed => alloc::format!(
                "RULE REFUSED -- {samples} sample(s) on `{keyexpr}` declare nothing this \
                 reader can weigh, and the `{format}` decoder refused them ({example}). \
                 The rule is the only claim there is; check the --payload-format rule"
            ),
            RefusedUnder::Refuted => alloc::format!(
                "NEITHER CLAIM HOLDS -- {samples} sample(s) on `{keyexpr}` carry a label \
                 their own bytes refute, and the `{format}` rule applied over that label \
                 refused them too ({example}). The publisher and the rule are both wrong \
                 about this traffic"
            ),
        }
    }
}

/// Round 2031 (item 300) — the machine-readable rendering of one refusal,
/// written ONCE, for the reason [`push_misbinding`] is written once.
pub fn push_refusal(refusal: &Refusal, out: &mut String) {
    JsonOut::value_onto(out, |w| write_refusal(refusal, w));
}

/// [`push_refusal`] through any [`DocOut`].
pub fn write_refusal<W: DocOut>(refusal: &Refusal, out: &mut W) {
    out.open_map();
    out.key("keyexpr");
    out.text(&refusal.keyexpr);
    out.key("format");
    out.text(&refusal.format);
    out.key("matched_rule");
    write_matched_rule(&refusal.rule, out);
    out.key("under");
    out.text(refusal.under.name());
    out.key("samples");
    out.uint(refusal.samples as u64);
    out.key("example");
    out.text(&refusal.example);
    out.key("note");
    out.text(&refusal.sentence());
    out.close_map();
}

/// R311y875 — the machine-readable rendering of one misbinding, written ONCE.
///
/// Both surfaces emit this array — `wz-analyze`'s `--fields --json` and the C
/// ABI's `fields_json` — and they emit it through this function for the reason
/// [`push_decoding`] exists: the field layer already carries TWO JSON emitters
/// for its rows (`debt-census-emit-two-renderings`), and a finding whose object
/// shape differed between the surface a person reads and the surface a program
/// links would be a contract that disagrees with itself.
pub fn push_misbinding(misbinding: &Misbinding, out: &mut String) {
    JsonOut::value_onto(out, |w| write_misbinding(misbinding, w));
}

/// [`push_misbinding`] through any [`DocOut`].
pub fn write_misbinding<W: DocOut>(misbinding: &Misbinding, out: &mut W) {
    out.open_map();
    out.key("keyexpr");
    out.text(&misbinding.keyexpr);
    out.key("format");
    out.text(&misbinding.format);
    out.key("matched_rule");
    write_matched_rule(&misbinding.rule, out);
    out.key("declared");
    out.text(&misbinding.declared);
    out.key("wrong");
    out.text(misbinding.wrong.name());
    out.key("samples");
    out.uint(misbinding.samples as u64);
    out.key("note");
    out.text(&misbinding.sentence());
    out.close_map();
}

/// R311y875 — the whole `payload_mapping` array, empty or not.
///
/// ALWAYS rendered by every caller, never omitted when empty — R311y720's
/// standing rule. A consumer that had to test for the key would read its absence
/// as "no rule is misbound", which is exactly the assumption this plane exists
/// to stop being made for free.
///
/// # Round 2031 (item 300) — and `payload_refusals` beside it, under this name
///
/// The name undersells what this emits and has since R311y875's own
/// `payload_mapping_counts_exact`, which is not a misbinding either. Stated
/// rather than quietly widened: this function renders THE PAYLOAD MAPPING
/// PLANE, and the third finding is emitted here rather than through a sibling
/// for two reasons a rename would not buy back.
///
/// The exactness flag covers BOTH tallies — it is a property of the walk, not
/// of either finding — and a consumer must not have to look beside a different
/// array to learn whether these numbers are a floor. And there are two callers,
/// `wz-analyze` and the C ABI; a second function is a second thing each of them
/// can forget, which is the shape this module refuses one doc-comment up.
///
/// The text ends where the first member goes, after the comma that separates
/// it from the member before: the first key is written with no separator.
pub fn push_misbindings(declarations: Option<&Declarations<'_>>, out: &mut String) {
    JsonOut::value_onto(out, |w| write_misbindings(declarations, w));
}

/// [`push_misbindings`] through any [`DocOut`]: the three members, into a map
/// the caller has open.
pub fn write_misbindings<W: DocOut>(declarations: Option<&Declarations<'_>>, out: &mut W) {
    out.key("payload_mapping");
    out.open_array();
    if let Some(declarations) = declarations {
        for misbinding in declarations.misbindings().iter() {
            write_misbinding(misbinding, out);
        }
    }
    out.close_array();
    // Round 2031 (item 300) — THE THIRD FINDING, which until this round existed
    // only per message. Same rule as the array above: always rendered, empty or
    // not, so an absent key can never be read as "nothing refused".
    out.key("payload_refusals");
    out.open_array();
    if let Some(declarations) = declarations {
        for refusal in declarations.refusals().iter() {
            write_refusal(refusal, out);
        }
    }
    out.close_array();
    // Round 2029 (item 298) — AND WHETHER THOSE SAMPLE COUNTS ARE THE WHOLE
    // ANSWER. The verdict is reached during the walk, so a listing cap
    // truncates the tally as well as the listing; both surfaces already
    // reported their own `omitted` and nothing joined the two.
    //
    // STRUCTURAL, and `true` when no ledger is present at all: with no rules
    // there are no counts, and a consumer must not have to test for the key to
    // learn whether the numbers beside it are a floor.
    let exact = declarations.is_none_or(Declarations::counts_are_exact);
    out.key("payload_mapping_counts_exact");
    out.bool(exact);
}

/// R311y701 (PF2) — what a keyexpr id is resolved AGAINST.
///
/// The two halves a `WireExpr` needs and a field tree alone does not carry:
/// which side sent this message, and what that flow has declared so far.
#[derive(Clone, Copy)]
pub struct KeyexprAt<'a> {
    direction: Direction,
    spaces: &'a KeyexprSpaces,
    /// Where the row, or the record of it being read, stands among the
    /// declarations.
    place: crate::key_place::KeyPlace,
    /// R2062 (open-debt item 478) — WHO sent this row, when the caller knows.
    ///
    /// `None` by default and set with [`Self::published_by`], so a caller that
    /// has no endpoint to name (every unit fixture in this module) is unchanged
    /// and a capture reader opts in. The identity is the SOURCE endpoint for
    /// this direction, which is what `wz-analyze` already renders beside the
    /// row and what item 478's evidence names its two publishers by.
    publisher: Option<&'a str>,
}

impl<'a> KeyexprAt<'a> {
    /// A row travelling `direction`, resolved against `spaces` where that
    /// stands. A record of the row's batch is read where it stands in the batch.
    ///
    /// A constructor rather than public fields, because the pair is one fact:
    /// a caller that could supply one without the other could hand over a
    /// direction with nothing to resolve against.
    pub fn new(direction: Direction, spaces: &'a KeyexprSpaces) -> Self {
        Self {
            direction,
            spaces,
            place: spaces.here(),
            publisher: None,
        }
    }

    /// This, for record `record` of the row.
    pub(crate) fn at_record(self, record: usize) -> Self {
        Self {
            place: self.place.at_record(record),
            ..self
        }
    }

    /// R2062 (item 478) — name the endpoint this row came from.
    ///
    /// A builder rather than a third argument to [`Self::new`], and that is not
    /// convenience: the pair in `new` is one fact (a direction is meaningless
    /// without something to resolve against), while the publisher is a fact the
    /// caller may simply not have. A capture reader knows the flow's endpoints;
    /// a fixture handing one message to the decoder does not, and forcing it to
    /// invent one would put a fabricated identity into a finding.
    pub fn published_by(mut self, publisher: &'a str) -> Self {
        self.publisher = Some(publisher);
        self
    }
}

/// How the format a payload was read with was chosen: the `chosen_by` word
/// of a decoding that names a `format`.
///
/// A CLOSED pair, bound to [`Self::word`]'s exhaustive match and walked by
/// [`Self::ALL`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChosenBy {
    /// A rule covering the key named the format.
    Rule,
    /// No rule covered the key, an encoding rule did, and the sample's own
    /// declared encoding named the built-in that read it.
    Encoding,
}

impl ChosenBy {
    /// Every word, in declaration order.
    pub const ALL: [Self; 2] = [Self::Rule, Self::Encoding];

    /// The word the documents write.
    pub fn word(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Encoding => "encoding",
        }
    }

    /// Every word, for a test that holds the declared vocabulary to it.
    pub fn names() -> alloc::vec::Vec<&'static str> {
        Self::ALL.iter().map(|chosen| chosen.word()).collect()
    }
}

/// What became of one message's payload under the declarations in force.
///
/// # Why every non-decode is a named answer rather than silence
///
/// A rule that did not fire and a rule that fired and found nothing look
/// identical in an empty listing, and they send a reader to opposite places:
/// one is a mapping to fix, the other is traffic to look at. The keyexpr that
/// was TESTED is carried for the same reason — a reader whose rule covers
/// `demo/**` needs to see that this message's keyexpr was `other/thing` before
/// they start doubting the decoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadDecoding {
    /// No rules at all. Renders nothing: a reader who declared no format is not
    /// told about payloads they did not ask about.
    NoRules,
    /// This message carries no payload field. Not every zenoh message does.
    NoPayload,
    /// The keyexpr is a numeric id with no suffix on the wire, so no rule can
    /// be tested against it at all.
    ///
    /// Said rather than skipped: this is the ordinary shape of a capture that
    /// began after the declarations, and a reader whose rules silently cover
    /// nothing would blame the rules.
    KeyexprUnresolved,
    /// A keyexpr, and no rule covers it.
    NoRule(String),
    /// Decoded, and the fields with spans in the MESSAGE's coordinates.
    Decoded {
        /// The key expression the rule was matched against.
        keyexpr: String,
        /// Which rule won for it. See [`MatchedRule`] for what its index counts.
        rule: MatchedRule,
        /// The decoder that read it.
        format: String,
        /// The fields, rebased into the message's coordinate space.
        fields: Vec<PayloadField>,
        /// R311y874 — the encoding this sample DECLARED, when the rule was
        /// applied over that declaration rather than in agreement with it.
        ///
        /// `Some` only where the publisher's own bytes refute its own label, so
        /// the field names a deployment bug the reader is otherwise not told
        /// about on this plane: their rule was right and the topic is
        /// mislabelled. `None` is the ordinary decode.
        ///
        /// An `Option` that is always RENDERED, never omitted — R311y720's rule
        /// for `name`, which the rest of this document follows: a consumer must
        /// never have to test for a key to learn that a fact is unknown.
        ///
        /// Carries the NAME and not the reason. `Mismatch` already has two
        /// renderings (`report.rs` for text, `census_json.rs` for JSON) and a
        /// third spelling of one value is the standing drift this workspace
        /// keeps paying for; the reason belongs to the payload plane, which is
        /// where that finding is produced.
        despite_encoding: Option<String>,
        /// Whether the fields carry their TYPE
        /// ([`PayloadField::typed`]): read by a body schema the declarations
        /// carry the files of, or by a described record. `false` for a walk of
        /// the wire, which is what a consumer is told by this and not by
        /// testing every field.
        typed: bool,
        /// The body schema the rule names (`protobuf@pkg.Pose`,
        /// `demo-a@pkg.Pose`), or `None`. With `typed` it tells the three cases
        /// apart: no schema named, a schema named and read, and a schema named
        /// whose files the declarations do not carry.
        schema: Option<String>,
        /// The body schema's type hash where the format computes one
        /// ([`crate::payload::formats::PayloadFormat::type_hash`]): the
        /// `RIHS01_<hex>` of a `cdr` rule's ROS type, and `None` for every
        /// other reading.
        type_hash: Option<String>,
        /// How the format was chosen: by the rule that covers the key, or by
        /// the sample's declared encoding under an encoding rule.
        chosen_by: ChosenBy,
        /// The schema suffix of the encoding the sample declared (what follows
        /// its `;`), when it is UTF-8: what a publisher names its message type
        /// by. `None` when the sample declared no schema, or one that is not
        /// UTF-8 (the row's carried entry spells that one in hex).
        encoding_schema: Option<String>,
        /// Whether the payload was read under a limit
        /// ([`crate::payload::formats::FormatMap::limit_values`]), and so
        /// whether each field is written with its size
        /// ([`PayloadField::size`]).
        sized: bool,
    },
    /// R311y873 — the sample's OWN declared encoding contradicts the rule, so
    /// the format was never applied.
    ///
    /// Distinct from [`Self::Refused`] and that distinction is the whole
    /// finding: `Refused` says the BYTES are not this format and sends a reader
    /// to their capture, which in this case is exactly right. Here the rule is
    /// what is wrong — a publisher stated what it sent and the mapping
    /// disagreed — and a reader who cannot tell the two apart will go looking
    /// at a wire that has nothing to answer for.
    EncodingMismatch {
        /// The key expression the rule was matched against.
        keyexpr: String,
        /// Which rule won for it, and was then vetoed by the label.
        rule: MatchedRule,
        /// The decoder the rule named.
        format: String,
        /// What the publisher said this payload is.
        declared: String,
        /// Round 2025 (item 285) — WAS THE LABEL THIS VETO RESTS ON ACTUALLY
        /// CHECKED?
        ///
        /// `true` when [`crate::payload::inspect`] looked at the bytes and
        /// they bear the declaration out, so the publisher is corroborated and
        /// the operator's rule is the thing that is wrong. `false` when
        /// `inspect` could not say — a `Shape::Binary` or unknown declaration
        /// comes back [`crate::payload::Verdict::Opaque`], nothing contradicts
        /// it, and the veto stands on a claim NOBODY MEASURED.
        ///
        /// # Why this is a field and not a second state word
        ///
        /// A `state` string is what a C consumer branches on, and a new word
        /// makes every existing branch fall through on traffic it used to
        /// handle. This ABI's contract permits ADDED KEYS, which is the same
        /// reasoning R311y919 gave for putting `offset_space` beside
        /// `first_packet` rather than renaming it.
        ///
        /// # The deployment this is about
        ///
        /// `application/cdr` — what every ROS 2 publisher declares. It is
        /// binary, so no shape check can refute it, and under a protobuf rule
        /// its traffic is hidden on the authority of a label this reader never
        /// weighed. That the answer is still to withhold the decode is a
        /// defensible default; that a reader could not tell it from a MEASURED
        /// veto was not.
        checked: bool,
    },
    /// The format was applied and refused.
    Refused {
        /// The key expression the rule was matched against.
        keyexpr: String,
        /// Which rule won for it, whose decoder then refused.
        rule: MatchedRule,
        /// The decoder that refused.
        format: String,
        /// What it said.
        why: String,
        /// How the format was chosen, as on [`Self::Decoded`].
        chosen_by: ChosenBy,
        /// The declared encoding's schema suffix, as on [`Self::Decoded`].
        encoding_schema: Option<String>,
    },
    /// R2170 (open-debt item 546) — THE PAYLOAD SLOT HELD AN SHM DESCRIPTOR, so
    /// the data this record refers to never crossed this wire.
    ///
    /// # Why this is a state and not a silence
    ///
    /// Before this variant the answer was [`Self::NoPayload`], which is FALSE
    /// about such a record: it carries a payload slot, and what the slot holds
    /// is a reference to memory shared out of band. `payload.rs`'s
    /// `Verdict::NotOnTheWire` doc already forbade exactly that answer, calling
    /// it worse than silence because it is confident — and the field layer was
    /// giving it anyway, because its finder looked for a field NAMED `payload`
    /// holding `Bytes` while the dissector names this one `shm_descriptor` and
    /// makes it `Opaque`.
    ///
    /// # Why it is answered before the rules are consulted
    ///
    /// This fact does not depend on the reader's declarations, so
    /// [`decode_payload`] answers it BEFORE its empty-map return. A reader who
    /// declared no format still learns that a record's data was elsewhere,
    /// which is the difference between adding a word to a vocabulary and
    /// letting a fact out from behind a gate it never belonged behind.
    ///
    /// # What it does NOT claim
    ///
    /// Nothing about the data. This plane never saw it, so there is no decode,
    /// no corroboration and no refutation to report — only the length of the
    /// descriptor, which is what the capture DOES hold.
    /// The payload is a PIECE of a message its application split over several
    /// samples ([`crate::segment_profile`]): a segment rule covers the key and
    /// its profile recognised the header. The key's format rule is not applied,
    /// because these bytes are not the message it describes; the message is
    /// read once its pieces are joined, on the entry of the piece that
    /// completed it (the field document's `segment.joined`).
    SegmentPiece {
        /// The key expression the segment rule was matched against.
        keyexpr: String,
        /// Which segment rule covered it, its index counting the segment rules;
        /// or which transfer rule did, counting those.
        rule: MatchedRule,
        /// The segment profile that recognised the header, or the transfer
        /// protocol.
        profile: String,
    },
    NotOnTheWire {
        /// The descriptor's own length in bytes, from the walked field's SPAN.
        ///
        /// The span and not the value: the dissector builds this slot with
        /// `SpanCursor::opaque`, so the `Field` carries `FieldValue::Opaque`
        /// and holds no bytes at all. A reader wanting the descriptor's bytes
        /// has the span to fetch them with.
        descriptor_bytes: usize,
    },
}

impl PayloadDecoding {
    /// R311y873 — the `state` word a consumer branches on, written ONCE.
    ///
    /// # Why the emit does not spell these itself any more
    ///
    /// It did, and this round measured what that cost. The vocabulary is
    /// enumerated by hand in three places — this enum, the C ABI's rustdoc, and
    /// `wz_dissect.h` — and adding a sixth state left BOTH prose lists saying
    /// "one of five", each naming a set that no longer existed. The strings
    /// themselves were the only part a compiler could have held, so they are
    /// held here: `push_decoding` asks, and a variant added later cannot reach
    /// the wire without a word, because this match is exhaustive.
    ///
    /// What a compiler still cannot hold is the PROSE. That is why
    /// `wz-capi-dissect` carries a test asserting the header names every word
    /// this returns — the gate for the half that is not a type.
    pub fn state(&self) -> &'static str {
        Self::STATES[match self {
            Self::NoRules => 0,
            Self::NoPayload => 1,
            Self::KeyexprUnresolved => 2,
            Self::NoRule(_) => 3,
            Self::EncodingMismatch { .. } => 4,
            Self::Refused { .. } => 5,
            Self::Decoded { .. } => 6,
            Self::NotOnTheWire { .. } => 7,
            Self::SegmentPiece { .. } => 8,
        }]
    }

    /// R311y873 — EVERY `state` word, for the consumers that document the
    /// vocabulary in prose a compiler cannot read.
    ///
    /// # Why an indexed array rather than seven string literals
    ///
    /// The list has to be reachable as a SET — `wz-capi-dissect` asserts its
    /// header names each one — and a set assembled by hand beside a match is a
    /// second enumeration, which is the shape that just failed. Indexing joins
    /// them: a variant added to [`Self::state`] must choose an index, a word
    /// added here changes this array's LENGTH, and the length is written in the
    /// type. Neither half can move alone.
    ///
    /// The residue, stated rather than hidden: an author who points a new
    /// variant at an EXISTING index gets two variants sharing one word and no
    /// compiler complains. That is a narrower hole than the one it replaces,
    /// and it is a deliberate act rather than an omission.
    pub const STATES: [&'static str; 9] = [
        "no_rules",
        "no_payload",
        "keyexpr_unresolved",
        "no_rule",
        "encoding_mismatch",
        "refused",
        "decoded",
        // R2170 (open-debt item 546) — the eighth word. The array's LENGTH is
        // in the type, so this line and the `state` arm above could not move
        // apart, which is the property that doc paragraph claims and this is
        // the first round to exercise it.
        "not_on_the_wire",
        // Field document 59 — a piece of a message its application split.
        "segment_piece",
    ];

    /// R311y926 (open-debt item 283) — the NEXT variant, so a test can visit
    /// every one of them without writing the list down.
    ///
    /// # The hole this closes, which the doc above named and left open
    ///
    /// `STATES` is indexed, so a variant added to [`Self::state`] must choose
    /// an index and a new word changes the array's length, which is written in
    /// the type. What neither holds is an author who points the new variant at
    /// an EXISTING index: two variants then render one word and the compiler
    /// says nothing. That residue is the whole of item 283, and until R311y926
    /// nothing in the workspace asserted the map from variant to word is
    /// injective — `wz-capi-dissect`'s test checks the HEADER names each word,
    /// which is a different claim.
    ///
    /// # Why a chain, on an enum whose variants carry data
    ///
    /// The walk is about the DISCRIMINANT, so each arm builds the next variant
    /// with empty payloads; the data is furniture here and is not asserted on.
    /// The match is exhaustive, so an eighth variant forces an arm, and an
    /// author who ends the chain early leaves the walk shorter than `STATES` —
    /// which the test compares. Item 301 settled this shape on `Misbound` one
    /// round earlier.
    #[cfg(test)]
    fn next(&self) -> Option<Self> {
        Some(match self {
            Self::NoRules => Self::NoPayload,
            Self::NoPayload => Self::KeyexprUnresolved,
            Self::KeyexprUnresolved => Self::NoRule(String::new()),
            Self::NoRule(_) => Self::EncodingMismatch {
                keyexpr: String::new(),
                rule: Self::placeholder_rule(),
                format: String::new(),
                declared: String::new(),
                checked: false,
            },
            Self::EncodingMismatch { .. } => Self::Refused {
                keyexpr: String::new(),
                rule: Self::placeholder_rule(),
                format: String::new(),
                why: String::new(),
                chosen_by: ChosenBy::Rule,
                encoding_schema: None,
            },
            Self::Refused { .. } => Self::Decoded {
                keyexpr: String::new(),
                rule: Self::placeholder_rule(),
                format: String::new(),
                fields: Vec::new(),
                despite_encoding: None,
                typed: false,
                schema: None,
                type_hash: None,
                chosen_by: ChosenBy::Rule,
                encoding_schema: None,
                sized: false,
            },
            // R2170 (open-debt item 546) — the chain grew by one, and it had
            // to: the walk's length is compared against `STATES`, so an eighth
            // word with a seven-long walk reds. That is the residue the doc
            // above names being held.
            Self::Decoded { .. } => Self::NotOnTheWire {
                descriptor_bytes: 0,
            },
            Self::NotOnTheWire { .. } => Self::SegmentPiece {
                keyexpr: String::new(),
                rule: Self::placeholder_rule(),
                profile: String::new(),
            },
            Self::SegmentPiece { .. } => return None,
        })
    }

    /// A rule to fill the field of a variant [`Self::next`] builds: the walk is
    /// about the discriminant, so the data is furniture, as for the strings.
    #[cfg(test)]
    fn placeholder_rule() -> MatchedRule {
        MatchedRule {
            index: 0,
            pattern: String::new(),
        }
    }

    /// Every variant, walked rather than listed. The ORDER is not a contract,
    /// only the completeness.
    ///
    /// R2175 (open-debt item 552) — `pub(crate)`, because the document pin in
    /// `fields_json` builds its key set and its value vocabulary by RENDERING
    /// every variant rather than by hoping a capture reaches them. Measured
    /// there: the fixture the pin used reached two of the eight states, so six
    /// arms' keys — `descriptor_bytes` among them — were emitted to consumers
    /// and pinned by nothing.
    #[cfg(test)]
    pub(crate) fn all() -> Vec<Self> {
        let mut out = Vec::new();
        let mut cur = Some(Self::NoRules);
        while let Some(v) = cur {
            cur = v.next();
            out.push(v);
        }
        out
    }
}

/// The keyexpr of the `WireExpr` under `field`, RESOLVED.
///
/// # R311y701 (PF2) — why the suffix alone was not the answer
///
/// This read the `suffix` text and stopped, on the note that the id-to-path
/// table lived in another plane. Two things were wrong with that.
///
/// The first is a silence: a capture that began AFTER the declarations names
/// every keyexpr by id alone, which is the ordinary shape of a capture taken
/// from a running system. Every rule then matched nothing and the listing said
/// `keyexpr_unresolved` for each message — honest, and useless.
///
/// The second is worse and was not noticed when that note was written: a
/// message carrying BOTH an id and a suffix has the id's base PREPENDED to the
/// suffix, so reading the suffix alone reported `/temp` for a record published
/// under `demo/sensor/temp`. That is a wrong keyexpr rather than a missing one,
/// and a rule keyed on `demo/**` silently did not fire on traffic it covers.
///
/// The resolution itself is [`KeyexprSpaces::resolve_parts`], never a second
/// copy of the rule.
///
/// A reference the wire's tables did not answer is read under the key a
/// declaration fixed for its id, when one did ([`UnresolvedRef::bound`]): this
/// is the key a message is READ under, so every rule applies to it.
pub fn subtree_keyexpr(field: &Field, at: KeyexprAt<'_>) -> Option<String> {
    subtree_key_read(field, at).map(|(keyexpr, _)| keyexpr)
}

/// [`subtree_keyexpr`], answering also the fixed id the key was read through,
/// when it was: the id a reader marks used.
fn subtree_key_read(field: &Field, at: KeyexprAt<'_>) -> Option<(String, Option<u64>)> {
    match subtree_keyexpr_outcome(field, at)? {
        Ok(keyexpr) => Some((keyexpr, None)),
        Err(miss) => miss.bound.map(|bound| (String::from(bound), Some(miss.id))),
    }
}

/// One keyexpr reference the tables could not answer: WHY, and WHICH id.
///
/// The cause is [`crate::agg::UnresolvedCause`], the split the census and the field
/// document already carry. The id is the numeric id of the `WireExpr` as the message
/// wrote it: not remapped between the sender's table and the receiver's, and without
/// the suffix a `WireExpr` may add after it, because the id is what a reader has to
/// look up and a suffix is not part of that lookup's key. A reader showing an
/// unresolved reference prints this id where a resolved one prints its keyexpr.
///
/// The suffix rides beside the id rather than inside it, as the wire wrote it and
/// unread: `None` when the `WireExpr` carried none. A sender whose key ids are
/// fixed in advance (no declaration on the wire) appends a suffix to an id to
/// name a different resource under it, `<id>/@sidecar` beside `<id>`, and with
/// the id alone the two references read as one. The suffix is NOT resolved
/// against anything: a reader that maps ids to names maps the id and appends
/// this text, the same concatenation a resolved reference has already had done
/// for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvedRef {
    /// Why the tables could not answer.
    pub cause: crate::agg::UnresolvedCause,
    /// The numeric id the message referenced.
    pub id: u64,
    /// The suffix the `WireExpr` wrote after the id, verbatim, or `None` when it
    /// wrote none.
    pub suffix: Option<Box<str>>,
    /// The key a declaration FIXED for the id, with the suffix appended
    /// ([`crate::agg::KeyexprSpaces::fixed_binding`]), or `None` when none did.
    ///
    /// The reference is still unresolved, which is what the three fields above
    /// say: the wire's tables did not answer it. This is the key the analysis
    /// reads it under instead, because the operator said what the id means;
    /// [`UnresolvedRef::read_as`] is the key a reader of the message uses.
    pub bound: Option<Box<str>>,
}

impl UnresolvedRef {
    /// The key the message is read under: the fixed id's, when a declaration
    /// fixed one.
    pub fn read_as(&self) -> Option<&str> {
        self.bound.as_deref()
    }
}

/// The key a reader reads a message under, from what [`subtree_keyexpr_outcome`]
/// answered: the wire's key, or the key a declaration fixed for an id the wire
/// did not answer. `None` when neither names one.
pub fn key_read_as(outcome: &Result<String, UnresolvedRef>) -> Option<&str> {
    match outcome {
        Ok(keyexpr) => Some(keyexpr),
        Err(miss) => miss.read_as(),
    }
}

/// Where the key a message is read under came from: the word a document's
/// `keyexpr_source` carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    /// The wire's tables answered the reference.
    Wire,
    /// They did not, and a declaration fixed the id
    /// (`crate::payload::formats::DeclarationKind::KeyBinding`).
    FixedId,
}

impl KeySource {
    /// Every source, so a document's vocabulary and a test's walk are one list.
    pub const ALL: [Self; 2] = [Self::Wire, Self::FixedId];

    /// The word a machine reads for this source.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Wire => "wire",
            Self::FixedId => "fixed_id",
        }
    }

    /// The source of the key [`key_read_as`] answers for `outcome`, or `None`
    /// when it answers none.
    pub fn of(outcome: &Result<String, UnresolvedRef>) -> Option<Self> {
        match outcome {
            Ok(_) => Some(Self::Wire),
            Err(miss) => miss.bound.as_ref().map(|_| Self::FixedId),
        }
    }
}

/// How a message's `WireExpr` carried its key: the word a document's
/// `keyexpr_carriage` carries.
///
/// A fact of the reference as the wire wrote it, read off the same `keyexpr`
/// node the key is resolved from, so it is the same whether the tables answered
/// or not. A reader that has the resolved key and not the tree cannot recover it:
/// `demo/sensor/temp` reads the same whether the sender wrote it whole, as an id
/// it had declared, or as an id and the suffix `/temp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCarriage {
    /// Scope 0: the suffix is the whole key and no declared id was used.
    WholeKey,
    /// A declared id alone, with no suffix.
    Id,
    /// A declared id with a suffix appended after its key.
    IdAndSuffix,
}

impl KeyCarriage {
    /// Every carriage, so a document's vocabulary and a test's walk are one list.
    pub const ALL: [Self; 3] = [Self::WholeKey, Self::Id, Self::IdAndSuffix];

    /// The word a machine reads for this carriage.
    pub const fn word(self) -> &'static str {
        match self {
            Self::WholeKey => "whole_key",
            Self::Id => "id",
            Self::IdAndSuffix => "id_and_suffix",
        }
    }

    /// The carriage of a `WireExpr` with scope `id` and `suffix`. An empty
    /// suffix is no suffix, as [`UnresolvedRef::suffix`] reads it.
    pub fn of(id: u64, suffix: Option<&str>) -> Self {
        match (id, suffix.is_some_and(|s| !s.is_empty())) {
            (0, _) => Self::WholeKey,
            (_, false) => Self::Id,
            (_, true) => Self::IdAndSuffix,
        }
    }
}

/// Which side's table a `WireExpr`'s id is an entry of: the `M` flag of the
/// header that carries it, the word a document's `keyexpr_mapping` carries.
///
/// The words are zenoh's own names for the two values (`Mapping::Sender` and
/// `Mapping::Receiver` in `zenoh-protocol`'s `network` module): `1` names
/// the table of the side that SENT the message, `0` the table of the side it
/// was sent to. A reader of a resolved key cannot recover it: the same id names
/// different keys in the two tables, and the key already says only which one
/// answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyMapping {
    /// `M = 1`: the id is one the sending side declared.
    Sender,
    /// `M = 0`: the id is one the receiving side declared.
    Receiver,
}

impl KeyMapping {
    /// Every mapping, so a document's vocabulary and a test's walk are one list.
    pub const ALL: [Self; 2] = [Self::Sender, Self::Receiver];

    /// The word a machine reads for this mapping.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Sender => "sender",
            Self::Receiver => "receiver",
        }
    }

    /// The mapping the walk's `mapping` bit names: `1` is the sender's.
    pub const fn of_bit(bit: u64) -> Self {
        if bit == 1 {
            Self::Sender
        } else {
            Self::Receiver
        }
    }
}

/// A `WireExpr` as the wire wrote it, read off the `keyexpr` node and against
/// no table: the scope id, the suffix and the `M` flag.
///
/// It borrows the suffix from the walked tree, so a caller that keeps only the
/// outcome ([`subtree_keyexpr_outcome`]) pays nothing for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireKey<'f> {
    /// The scope id, `0` when the reference names no declared id.
    pub id: u64,
    /// The suffix, verbatim; `None` when the reference wrote none or an empty
    /// one, as [`UnresolvedRef::suffix`] reads it.
    pub suffix: Option<&'f str>,
    /// The `M` flag, or `None` when the header that carries the reference has
    /// none: the key expression a `DeclareKeyExpr` declares, whose table the
    /// wire does not place.
    pub mapping: Option<KeyMapping>,
}

impl WireKey<'_> {
    /// How the reference carried its key.
    pub fn carriage(&self) -> KeyCarriage {
        KeyCarriage::of(self.id, self.suffix)
    }

    /// The declared id the reference named, or `None` for scope `0`, where the
    /// suffix is the whole key and no id was used.
    pub fn declared_id(&self) -> Option<u64> {
        (self.id != 0).then_some(self.id)
    }

    /// Whose table [`Self::declared_id`] is an entry of, or `None` when there
    /// is no id to place or the header carries no `M` flag. A scope-0 reference
    /// still has an `M` bit on the wire, and it places nothing.
    pub fn id_mapping(&self) -> Option<KeyMapping> {
        self.declared_id().and(self.mapping)
    }
}

/// One keyexpr reference as [`subtree_keyexpr_reference`] read it: what the
/// tables made of it, and what the wire wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyReference<'f> {
    /// The resolved key, or why the tables could not answer.
    pub outcome: Result<String, UnresolvedRef>,
    /// The `WireExpr` as written, whatever the tables answered.
    pub wire: WireKey<'f>,
}

impl KeyReference<'_> {
    /// How the `WireExpr` carried the key, whatever the tables answered.
    pub fn carriage(&self) -> KeyCarriage {
        self.wire.carriage()
    }
}

/// R2458 (open-debt item 703) — the same walk, answering WHY when it does not
/// resolve.
///
/// `None` when this subtree references no keyexpr id at all: a `KeepAlive`
/// carries none, and a `WireExpr` whose id is `0` with an empty suffix names
/// none. `Some(Ok(literal))` when it resolved. `Some(Err(cause))` when a
/// reference WAS made and the tables could not answer it, which is the state
/// the consumer that filed item 702 asked to have split in two.
///
/// # Why the cause and not just the miss
///
/// [`crate::agg::UnresolvedCause`] carries the argument: folded into one
/// silence, "this capture began mid-session" and "a declaration is genuinely
/// missing" send a reader to opposite places. The census document has said
/// which since R2457; this is the same fact on the FIELD document, which is
/// the one a consumer walking messages reads.
///
/// # The traversal rule is [`subtree_keyexpr`]'s, unchanged
///
/// A `keyexpr` node that does not resolve does NOT stop the search: the
/// siblings are still walked and a resolved one still wins. The cause reported
/// is the FIRST miss, and only when no sibling resolved. That is what makes
/// `subtree_keyexpr` an exact projection of this rather than a walk with
/// different stopping behaviour — a quiet change to which keyexpr a batched
/// record reports would be a WRONG key rather than a missing one, which is the
/// defect this function's neighbours were written to end.
///
/// # Which id, and why it rides with the cause
///
/// A miss names the numeric id the message referenced, in [`UnresolvedRef::id`].
/// It is read off the same `keyexpr` node as the cause and returned from the same
/// step of the same walk, so the id a reader is shown is the id whose lookup
/// failed. Reconstructing it afterwards by a second walk would be a second
/// opinion on which of several unresolved references in one batched record
/// counts as the first.
pub fn subtree_keyexpr_outcome(
    field: &Field,
    at: KeyexprAt<'_>,
) -> Option<Result<String, UnresolvedRef>> {
    subtree_keyexpr_reference(field, at).map(|reference| reference.outcome)
}

/// [`subtree_keyexpr_outcome`], answering also what the wire wrote
/// ([`KeyReference::wire`]): the id, the suffix and the `M` flag the key is
/// resolved from. The same walk and the same node, so the two always describe
/// one reference and the `WireExpr` is read once.
pub fn subtree_keyexpr_reference<'f>(
    field: &'f Field,
    at: KeyexprAt<'_>,
) -> Option<KeyReference<'f>> {
    if field.name == "keyexpr" {
        if let FieldValue::Nested(parts) = &field.value {
            let mut id = 0u64;
            let mut mapping: Option<u64> = None;
            let mut suffix: Option<&str> = None;
            for part in parts {
                match (part.name.as_ref(), &part.value) {
                    ("id", FieldValue::Uint(v)) => id = *v,
                    ("mapping", FieldValue::Bits(v)) => mapping = Some(*v),
                    ("suffix", FieldValue::Text(text)) => suffix = Some(text),
                    _ => {}
                }
            }
            let resolved = match mapping {
                // The `M` bit names the table: 1 is the SENDER's space, which
                // for a message travelling this way is this direction's own,
                // and 0 is the receiver's. `KeyexprSpaces::resolve` derives the
                // same choice from the codec variant; this derives it from the
                // bit the walk records, and both hand the same question to one
                // resolver.
                Some(bit) => {
                    let space = if bit == 1 {
                        at.direction
                    } else {
                        at.direction.peer()
                    };
                    at.spaces.resolve_parts(at.place, space, id, suffix)
                }
                // No `mapping` node: the walk records one only where the
                // header has an M bit, and this is the key expression a
                // `DeclareKeyExpr` DECLARES, whose scope the wire does not
                // place. It resolves the way the table binds that declaration,
                // so a row and the references to the id it mints cannot
                // disagree. Defaulting to `0` here would have read the
                // receiver's table alone.
                None => at
                    .spaces
                    .resolve_declared_parts(at.place, at.direction, id, suffix),
            };
            let outcome = match resolved {
                Ok(keyexpr) if !keyexpr.is_empty() => Ok(keyexpr),
                // Resolved to NOTHING: `id == 0` with no suffix names no
                // keyexpr, so there is no reference here to explain. The
                // pre-R2458 `.filter(|k| !k.is_empty())` said exactly this and
                // this arm is where it lives now.
                Ok(_) => return None,
                // R2457's rule, read off the OWNER rather than off the tables:
                // see `KeyexprSpaces::cause`.
                Err((space, _)) => Err(UnresolvedRef {
                    cause: at.spaces.cause(at.place, space, id),
                    id,
                    suffix: suffix.filter(|s| !s.is_empty()).map(Box::from),
                    bound: at.spaces.fixed_binding(id, suffix).map(Box::from),
                }),
            };
            return Some(KeyReference {
                outcome,
                wire: WireKey {
                    id,
                    suffix: suffix.filter(|s| !s.is_empty()),
                    mapping: mapping.map(KeyMapping::of_bit),
                },
            });
        }
    }
    if let FieldValue::Nested(children) = &field.value {
        let mut first_miss = None;
        for (child, at) in each_where_it_reads(field, children, at) {
            match subtree_keyexpr_reference(child, at) {
                Some(found @ KeyReference { outcome: Ok(_), .. }) => return Some(found),
                Some(miss) => first_miss = first_miss.or(Some(miss)),
                None => {}
            }
        }
        return first_miss;
    }
    None
}

/// The `children` of `field`, each with where it reads its keys: a record of a
/// batch behind the records before it, and any other child where `field` does. The
/// batch of a `Frame` is the one nested group the walkers name `payload`.
fn each_where_it_reads<'f, 'a>(
    field: &'f Field,
    children: &'f [Field],
    at: KeyexprAt<'a>,
) -> impl Iterator<Item = (&'f Field, KeyexprAt<'a>)> {
    let batch = field.name == "payload";
    children.iter().enumerate().map(move |(record, child)| {
        let at = if batch { at.at_record(record) } else { at };
        (child, at)
    })
}

/// The payload BYTES anywhere under `field`.
///
/// Bytes and not a group: a `Frame`'s `payload` is a walked sub-structure and a
/// message's is the application's own bytes, and only the second is something a
/// format decodes.
pub fn subtree_payload_bytes(field: &Field) -> Option<&Field> {
    if field.name == "payload" && matches!(field.value, FieldValue::Bytes(_)) {
        return Some(field);
    }
    if let FieldValue::Nested(children) = &field.value {
        return children.iter().find_map(subtree_payload_bytes);
    }
    None
}

/// R311y699 — the keyexpr and the payload OF ONE MESSAGE.
///
/// # Why this is not two `find` calls
///
/// `Field::find` is first-match-by-name over the whole tree, and its own doc
/// warns that a group sharing a leaf's name SHADOWS it. Both names collide
/// here: a `Frame`'s body is a group called `payload`, so `find("payload")`
/// returns the whole batch rather than the `MsgPut`'s bytes. MEASURED — the
/// first version of this function decoded a Frame's payload group and the rule
/// never fired.
///
/// Worse than the shadowing is what two independent lookups would MEAN. A
/// batch carries several messages; taking the first keyexpr and the first
/// payload bytes anywhere under it would pair a keyexpr with a payload the
/// sender never put under it, and the rule would decode the wrong bytes while
/// naming the right topic. So the pair is found INNERMOST-FIRST inside one
/// subtree: the node returned is the smallest one holding both.
pub fn keyexpr_and_payload<'a>(field: &'a Field, at: KeyexprAt<'_>) -> Option<(String, &'a Field)> {
    message_node(field, at).map(|found| (found.keyexpr, found.payload))
}

/// What [`message_node`] found: the smallest node holding one message's key
/// and payload, the key it is read under, the payload, and the fixed key id
/// the key was read through when a declaration's binding supplied it.
struct MessageNode<'a> {
    node: &'a Field,
    keyexpr: String,
    payload: &'a Field,
    fixed: Option<u64>,
}

/// R311y873 — the same search, answering with the NODE it stopped at.
///
/// The innermost-first rule above is subtle and was arrived at by measurement,
/// so the encoding lookup does not get a second copy of it: this is the one
/// walk, and [`keyexpr_and_payload`] is a projection of its answer. The node is
/// what a sibling field has to be read out of — an encoding is not under the
/// payload, it is beside it — and taking the first `encoding` anywhere in the
/// whole tree would pair a batch's second message's claim with this one's
/// bytes, which is exactly the defect that doc warns about for `payload`.
fn message_node<'a>(field: &'a Field, at: KeyexprAt<'_>) -> Option<MessageNode<'a>> {
    if let FieldValue::Nested(children) = &field.value {
        for (child, at) in each_where_it_reads(field, children, at) {
            if let Some(found) = message_node(child, at) {
                return Some(found);
            }
        }
    }
    let (keyexpr, fixed) = subtree_key_read(field, at)?;
    let payload = subtree_payload_bytes(field)?;
    Some(MessageNode {
        node: field,
        keyexpr,
        payload,
        fixed,
    })
}

/// R311y873 — the encoding ONE message declared, read off its walked group.
///
/// [`Encoding::Absent`] when the record carried no `encoding` group, which is
/// what the type already means and what the wire already means: the default,
/// `zenoh/bytes`. The packed word is handed over unshifted because
/// [`Encoding::from_packed`] owns that packing — a caller that shifted it here
/// would be a second reader of the same wire word.
fn declared_encoding(node: &Field) -> Encoding<'_> {
    fn group(field: &Field) -> Option<&Field> {
        if field.name == "encoding" && matches!(field.value, FieldValue::Nested(_)) {
            return Some(field);
        }
        if let FieldValue::Nested(children) = &field.value {
            return children.iter().find_map(group);
        }
        None
    }
    let Some(FieldValue::Nested(parts)) = group(node).map(|f| &f.value) else {
        return Encoding::Absent;
    };
    let mut packed: Option<u32> = None;
    let mut schema: Option<&[u8]> = None;
    for part in parts {
        match (part.name.as_ref(), &part.value) {
            ("packed_id", FieldValue::Uint(v)) => packed = Some(*v as u32),
            // The walker writes a UTF-8 schema as `schema` text and any other as
            // `schema_bytes`.
            ("schema", FieldValue::Text(text)) => schema = Some(text.as_bytes()),
            ("schema_bytes", FieldValue::Bytes(raw)) => schema = Some(raw.as_slice()),
            _ => {}
        }
    }
    match packed {
        Some(packed) => Encoding::from_packed(packed, schema),
        None => Encoding::Absent,
    }
}

/// R311y874 — what one sample's DECLARATION does to the rule that covers it.
#[derive(Debug, PartialEq, Eq)]
enum Claim {
    /// Nothing stands in the rule's way: the format named no encodings, the
    /// publisher named none, or the two agree.
    ///
    /// Round 2031 (item 300) — the `bool` says WHICH of those, because a
    /// refusal downstream means opposite things under them. `true` when the
    /// publisher named an encoding this decoder claims, so the operator and
    /// the publisher AGREE and only the bytes are the odd one out. `false`
    /// when nobody claimed anything this reader could weigh — the format
    /// opted out, the record carried no encoding, the id was `zenoh/bytes`,
    /// or this build cannot read the id — and then the rule is the only
    /// claim there is.
    ///
    /// Carried rather than recomputed at the refusal, which would be a second
    /// spelling of the judgement this function exists to make once. The shape
    /// is [`Self::Vetoes`]'s own: a verdict word plus the measurement it
    /// rests on.
    Agrees(bool),
    /// The declaration contradicts the rule and the rule loses. Carries the
    /// declared name and whether anything CHECKED that name.
    ///
    /// Round 2025 (item 285) — the `bool` is the correction. This variant's
    /// doc used to read "AND its own bytes bear it out, so the rule is the
    /// thing that is wrong", and that was true of only one of the two ways to
    /// get here. `inspect` corroborating a text or JSON label is a measurement;
    /// `inspect` returning `Opaque` on a binary one is silence, and the veto
    /// then rests on exactly the unchecked claim R311y874 removed from the
    /// OTHER direction. Both still veto — that is a defensible default — and
    /// they are no longer the same answer on the page.
    Vetoes(String, bool),
    /// The declaration contradicts the rule and ITS OWN BYTES REFUTE IT, so the
    /// rule wins and the reader is told whose label was overridden.
    Refuted(String),
}

#[cfg(test)]
impl Claim {
    /// Round 2027 (item 293) — WHAT THIS ARM DOES TO THE ROW, as one word.
    ///
    /// # The gate this is half of
    ///
    /// `Claim` had three arms and nothing outside `decode_payload`'s match
    /// holding them. The compiler holds EXHAUSTIVENESS — a fourth arm without
    /// a match arm does not build — and item 293 is about what it cannot hold:
    /// an author who points a new arm at an EXISTING outcome. Two claims then
    /// do one thing and nothing says so. That is item 283's finding, which
    /// `PayloadDecoding::state` already carries a walk for, arriving one enum
    /// over.
    ///
    /// ⚠ `cfg(test)`, UNLIKE `Misbound`'s walk, and the difference is worth
    /// stating rather than copying. R311y926 took that one out of `cfg(test)`
    /// because `Misbound::names` walks it in a SHIPPING build — a real
    /// consumer existed. `Claim` is internal and nothing shipping asks it what
    /// its arms are, so the same move here would mean inventing a caller to
    /// justify a gate. The first draft did it anyway and `cargo doc` refused
    /// the crate with `associated items are never used`.
    ///
    /// What is lost by the gate being test-only is stated plainly: an arm
    /// added with no entry here fails `cargo test`, not `cargo build`. The
    /// EXHAUSTIVENESS half still fails the build, because `decode_payload`'s
    /// match is not test-only — so what escapes a shipping build is only the
    /// distinctness question, which is the one this test asks.
    ///
    /// The words are what the arm CAUSES, not what it is called — `applies`,
    /// `withholds`, `overrides` — because that is the property two arms must
    /// not share. Naming them after the variants would make the distinctness
    /// test compare the variant set with itself.
    fn outcome(&self) -> &'static str {
        match self {
            Self::Agrees(_) => "applies",
            Self::Vetoes(..) => "withholds",
            Self::Refuted(_) => "overrides",
        }
    }

    /// The next arm, so a test visits every one without writing the list down.
    ///
    /// `None` from the last is the end of the walk, not an absence. The
    /// payloads are the cheapest values that construct: this chain is about
    /// which arms EXIST, and an arm's contents are the business of the tests
    /// that drive real traffic through it.
    fn next(&self) -> Option<Self> {
        Some(match self {
            Self::Agrees(_) => Self::Vetoes(String::new(), false),
            Self::Vetoes(..) => Self::Refuted(String::new()),
            Self::Refuted(_) => return None,
        })
    }

    /// Every arm, walked rather than listed.
    fn all() -> alloc::vec::Vec<Self> {
        let mut out = alloc::vec::Vec::new();
        let mut cur = Some(Self::Agrees(false));
        while let Some(v) = cur {
            cur = v.next();
            out.push(v);
        }
        out
    }
}

/// R311y873 — the publisher's claim, weighed against `format`'s rule and, since
/// R311y874, against the bytes the claim is about.
///
/// # The three answers that are not contradictions
///
/// A format that named no encodings has opted out and is applied as before. An
/// [`Encoding::Absent`] record and the default id 0 are the same fact — the
/// publisher claimed nothing — and silence must never be read as disagreement,
/// or the nanopb captures this decoder exists for would all be refused. An
/// [`Encoding::Unknown`] id is a claim this BUILD cannot read; calling it a
/// contradiction would blame a capture for a table this binary is behind on.
///
/// # R311y874 — and then the claim is CHECKED, which is the point of the rule
///
/// R311y873 stopped at "the publisher named something else" and vetoed. That
/// believed a label nobody had held against the bytes it labels, which is
/// exactly the credulity this crate's opening rule is about — pointed the other
/// way. A publisher that declares `application/json` and ships protobuf makes
/// the operator's rule RIGHT and its own label WRONG, and vetoing there hides
/// the data on the authority of a statement this reader can refute in one call.
///
/// So the veto now rests on [`crate::payload::inspect`], the same judgement the
/// payload plane publishes, rather than on a second opinion invented here.
///
/// The residue is stated rather than hidden: `inspect` can only refute a
/// declaration whose shape says something checkable — text and JSON. A binary
/// or unknown declaration comes back [`crate::payload::Verdict::Opaque`], so
/// nothing contradicts it and the veto stands. That is the honest limit of what
/// bytes can say about a label, not a gap in the check.
fn judge_claim(
    format: &dyn PayloadFormat,
    declared: Encoding<'_>,
    payload: &PayloadRun<'_>,
    // Round 2026 (item 289) — the run, so the SECOND SCAN below is counted at
    // the one place that performs one. Threaded in rather than returned,
    // because a caller that had to remember to tally is a caller that
    // eventually does not.
    run: &Declarations<'_>,
) -> Claim {
    // Round 2031 (item 300) — `false`: the format opted out of the question,
    // so no label was weighed and the rule stands unopposed.
    let Some(accepted) = format.encodings() else {
        return Claim::Agrees(false);
    };
    // `false` again, and for the same reason from a reader's side: the record
    // carried no encoding, or carried an id this build's table does not have.
    let Encoding::Known { id, name, .. } = declared else {
        return Claim::Agrees(false);
    };
    // Id 0 is `zenoh/bytes`, which a publisher gets by saying nothing at all.
    // Told apart from the other table entries HERE rather than by leaving it
    // out of the table: it is a real encoding a publisher may also name
    // deliberately, and this reader cannot distinguish the two — so the
    // benefit of the doubt goes to the traffic.
    //
    // Round 2031 (item 300) — and the two halves of this condition are now
    // told apart, because they are not the same fact. `accepted.contains` is
    // a publisher CORROBORATING the rule; id 0 is a publisher saying nothing
    // and being given the benefit of the doubt. Both let the decoder run and
    // only one of them is evidence, which is exactly the distinction a
    // refusal downstream needs.
    if accepted.contains(&name) {
        return Claim::Agrees(true);
    }
    if id == 0 {
        return Claim::Agrees(false);
    }
    // Round 2026 (item 289) — THE SECOND SCAN, counted at the line that starts
    // it. Everything above this returns without re-reading the payload; from
    // here the bytes are walked again.
    run.note_rescan(payload.len());
    // A label that says nothing of its bytes is not weighed against them, so
    // they are not put together for it.
    if !payload.is_empty()
        && matches!(
            declared.shape(),
            crate::payload::Shape::Binary | crate::payload::Shape::Unclaimed
        )
    {
        return Claim::Vetoes(String::from(name), false);
    }
    // The scan is of every byte, and what is not there to scan refutes nothing.
    let weighed = payload.with_whole(|bytes| match crate::payload::inspect(declared, bytes) {
        crate::payload::Verdict::NotAsDeclared { .. } => Claim::Refuted(String::from(name)),
        // Round 2025 (item 285) — `Opaque` is SILENCE, not corroboration. The
        // bytes were looked at and the shape had nothing to say about them, so
        // the veto that follows is a default rather than a finding. Told apart
        // here because this is the only place that knows.
        crate::payload::Verdict::Opaque { .. } => Claim::Vetoes(String::from(name), false),
        // `NotOnTheWire` joins it: the payload slot holds an SHM descriptor, so
        // there are no data bytes to weigh the label against at all. Reading
        // that as corroboration would be the confident wrong answer that
        // variant's own doc is written against.
        // A payload let go of is weighed against nothing either.
        crate::payload::Verdict::NotOnTheWire { .. } | crate::payload::Verdict::Retired { .. } => {
            Claim::Vetoes(String::from(name), false)
        }
        _ => Claim::Vetoes(String::from(name), true),
    });
    weighed.unwrap_or_else(|| Claim::Vetoes(String::from(name), false))
}

/// The SHM DESCRIPTOR slot anywhere under `field`, if the walk built one.
///
/// R2170 (open-debt item 546) — a sibling of [`subtree_payload_bytes`] rather
/// than a widening of it, because the two find different things and only one of
/// them is something a format decodes. That function's contract is "the payload
/// BYTES", and a descriptor is not bytes this capture holds; folding the two
/// would have made every caller of the older one start receiving a field whose
/// value it cannot read.
///
/// Matches on BOTH halves the dissector sets, because the old finder missed on
/// both: `payload_or_shm_descriptor` names this slot `shm_descriptor` (not
/// `payload`) and builds it with `SpanCursor::opaque`, so its value is
/// `FieldValue::Opaque` (not `Bytes`).
pub fn subtree_shm_descriptor(field: &Field) -> Option<&Field> {
    if field.name == "shm_descriptor" && matches!(field.value, FieldValue::Opaque) {
        return Some(field);
    }
    if let FieldValue::Nested(children) = &field.value {
        return children.iter().find_map(subtree_shm_descriptor);
    }
    None
}

/// R2209 (open-debt item 563) — THE WIRE QUESTION, asked WITHOUT A MAPPING.
///
/// `Some` exactly when this message's payload slot holds an SHM descriptor, so
/// the data it names never crossed the wire this reader is reading.
///
/// # Why it is its own door
///
/// R2170 moved this question ahead of the declaration check inside
/// [`decode_payload`], on the argument that whether a record's data crossed the
/// wire has nothing to do with what formats the reader declared. That argument
/// is right and it stopped at the function boundary: the EMITTER
/// (`fields_json`) asks for a decoding only when a caller supplied a mapping,
/// so a consumer who declared no format got no `payload_decode` object and
/// therefore no marker — the fact was still trapped behind the declarations,
/// one level up.
///
/// So the question gets a door a caller can ask WITHOUT a mapping, and
/// `decode_payload` is its first caller rather than a second implementation.
/// There is one place that decides what an SHM descriptor means.
pub fn shm_decoding(field: &Field) -> Option<PayloadDecoding> {
    subtree_shm_descriptor(field).map(|descriptor| PayloadDecoding::NotOnTheWire {
        descriptor_bytes: descriptor.span.end.saturating_sub(descriptor.span.start),
    })
}

/// What one network message says about its payload slot, WHATEVER THE READER
/// DECLARED.
///
/// # The gap this fills
///
/// `payload_decode` exists only for a reader that declared a format, and then
/// only for the first message of the row that has both a resolved key and
/// payload bytes. A reader that declared nothing had the payload's byte range
/// in the field tree and nowhere on the row, and the encoding the sample
/// carried only inside the tree's `encoding` group, so a payload editor had to
/// walk the tree to find where to put its cursor. This is the row's own
/// statement, from the same finders `decode_payload` uses, so the two cannot
/// disagree about where the payload is.
///
/// # What it is asked of
///
/// ONE network message: a batched record, or a record of a reassembled chain. A
/// transport message is not asked: a `Frame` batches several and would be
/// answered with whichever came first, and a `Fragment`'s `payload` is a piece
/// of a batch and not application data. The row's `carried` array has an entry
/// for each message, which is where this is written.
///
/// # What the slot is
///
/// In order: the `payload` bytes of a message that carries them inline; else, for
/// the layout a message takes when it names shared memory, the `slices` the
/// payload is split into (the span of the first SHM descriptor among them when
/// there is one, the span of all the slices otherwise); else a bare
/// `shm_descriptor`. `None` for a message with no payload slot at all: a
/// `Del`, a `Query` with no body, a `Declare`, an `Interest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadSlot {
    /// The first byte of the slot, in the same coordinate space as the message's
    /// own span.
    pub start: usize,
    /// One past its last byte.
    pub end: usize,
    /// The encoding the sample itself carried, spelled the way zenoh prints one
    /// (`application/json`, or `application/protobuf;pkg.Msg` with a schema),
    /// or `None` when the message carried none, which on the wire means the
    /// default `zenoh/bytes`. An id this build's table does not hold is
    /// `unknown(N)`, as upstream prints it, and is NOT `None`: a publisher said
    /// something and calling that "nothing" would erase it.
    ///
    /// A schema that is not UTF-8 is left out of this string, and is
    /// [`Self::schema_hex`] instead.
    pub encoding: Option<String>,
    /// The schema's bytes in lower-case hex, when the sample's encoding carries
    /// a schema that is not UTF-8 (upstream accepts one); `None` otherwise.
    pub schema_hex: Option<String>,
    /// Which node of the message's tree the range is the span of.
    pub span_of: SlotSpan,
}

impl PayloadSlot {
    /// Whether the slot holds an SHM descriptor, so the data it stands for is
    /// elsewhere and the range is an address and not content.
    pub fn shm_descriptor(&self) -> bool {
        self.span_of == SlotSpan::ShmDescriptor
    }
}

/// The node of a message's tree a [`PayloadSlot`]'s range is the span of.
///
/// A CLOSED set, because a reader builds on the range only when it knows what
/// the range covers: the payload's bytes, a sliced payload's slices (their
/// kinds and lengths between the bytes), or an SHM descriptor (an address).
/// Without the word the slices and the payload are both ranges that are not a
/// descriptor, and a reader that reads one as the other lays a payload's
/// structure over slice headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotSpan {
    /// The body's `payload` leaf: the payload's bytes and nothing else.
    Payload,
    /// The `slices` group of a payload a shared-memory marker made sliced,
    /// none of whose slices is an SHM descriptor: each slice's kind and
    /// length lie between the bytes.
    Slices,
    /// An `shm_descriptor` leaf: the first SHM slice of a sliced payload, or
    /// the descriptor an `Err` carries in place of its payload.
    ShmDescriptor,
}

impl SlotSpan {
    /// Every word, in declaration order.
    pub const ALL: [SlotSpan; 3] = [Self::Payload, Self::Slices, Self::ShmDescriptor];

    /// The word the document writes, which is the tree node's own name.
    pub fn word(self) -> &'static str {
        match self {
            Self::Payload => "payload",
            Self::Slices => "slices",
            Self::ShmDescriptor => "shm_descriptor",
        }
    }
}

/// [`PayloadSlot`] of one network message, or `None` when it has no slot.
pub fn payload_slot(message: &Field) -> Option<PayloadSlot> {
    let (span, span_of) = if let Some(slices) = subtree_group(message, "slices") {
        match subtree_shm_descriptor(slices) {
            Some(descriptor) => (&descriptor.span, SlotSpan::ShmDescriptor),
            None => (&slices.span, SlotSpan::Slices),
        }
    } else if let Some(payload) = subtree_payload_bytes(message) {
        (&payload.span, SlotSpan::Payload)
    } else {
        let descriptor = subtree_shm_descriptor(message)?;
        (&descriptor.span, SlotSpan::ShmDescriptor)
    };
    let declared = declared_encoding(message);
    Some(PayloadSlot {
        start: span.start,
        end: span.end,
        encoding: encoding_text(declared),
        schema_hex: schema_hex(declared),
        span_of,
    })
}

/// The first nested GROUP called `name` anywhere under `field`.
fn subtree_group<'a>(field: &'a Field, name: &str) -> Option<&'a Field> {
    if field.name == name && matches!(field.value, FieldValue::Nested(_)) {
        return Some(field);
    }
    if let FieldValue::Nested(children) = &field.value {
        return children.iter().find_map(|c| subtree_group(c, name));
    }
    None
}

/// A declared encoding as zenoh PRINTS one.
///
/// Upstream's spelling is `zenoh/src/api/encoding.rs` @
/// `impl From<&Encoding> for Cow<'static, str> {`: the table name, `;` and the
/// schema when there is one, and `unknown(N)` for an id the table lacks.
/// [`Encoding::Absent`] is `None` and not `zenoh/bytes`: the sample carried no
/// encoding, and that is a different fact from carrying the default.
///
/// A schema that is not UTF-8 is not written into the string, which has no
/// faithful spelling of it; [`schema_hex`] carries it.
fn encoding_text(declared: Encoding<'_>) -> Option<String> {
    match declared {
        Encoding::Absent => None,
        Encoding::Known {
            name,
            schema: Some(schema),
            ..
        } => match core::str::from_utf8(schema) {
            Ok(schema) => Some(alloc::format!("{name};{schema}")),
            Err(_) => Some(String::from(name)),
        },
        Encoding::Known { name, .. } => Some(String::from(name)),
        Encoding::Unknown { id } => Some(alloc::format!("unknown({id})")),
    }
}

/// The schema's bytes in lower-case hex when they are not UTF-8, and `None`
/// for every other declaration, whose schema [`encoding_text`] spells.
fn schema_hex(declared: Encoding<'_>) -> Option<String> {
    let Encoding::Known {
        schema: Some(schema),
        ..
    } = declared
    else {
        return None;
    };
    if core::str::from_utf8(schema).is_ok() {
        return None;
    }
    let mut hex = String::new();
    wz_session_core::doc_out::hex_onto(schema, &mut hex);
    Some(hex)
}

/// The schema suffix of a declared encoding when it is UTF-8, and `None` for
/// every other declaration: what a decoding reports as `encoding_schema`.
fn encoding_schema(declared: Encoding<'_>) -> Option<String> {
    let Encoding::Known {
        schema: Some(schema),
        ..
    } = declared
    else {
        return None;
    };
    core::str::from_utf8(schema).ok().map(String::from)
}

/// Apply the mapping to the MESSAGE a split transfer joined, whose last piece
/// `record` carried: the key's own rule over `joined`, with spans relative to
/// the joined message (it is in no other coordinate space), under the encoding
/// that piece's sample declared.
///
/// `KeyexprUnresolved` when the record's key did not resolve: the joined bytes
/// exist, and no rule can be tested against a key nobody knows.
pub fn decode_joined(
    record: &Field,
    joined: &[u8],
    map: &Declarations<'_>,
    at: KeyexprAt<'_>,
) -> PayloadDecoding {
    if map.is_empty() {
        return PayloadDecoding::NoRules;
    }
    let Some(found) = message_node(record, at) else {
        return PayloadDecoding::KeyexprUnresolved;
    };
    if let Some(id) = found.fixed {
        map.record_key_binding(id);
    }
    decode_payload_parts(
        PayloadParts {
            keyexpr: found.keyexpr,
            payload: PayloadRun::together(joined),
            declared: declared_encoding(found.node),
            base: 0,
            publisher: at.publisher,
        },
        map,
    )
}

/// Apply the mapping to the message `whole` a transfer moved: the rule of the
/// key it is read under, over its bytes, with spans relative to it. What put it
/// together declared no encoding for it.
///
/// `KeyexprUnresolved` when that key is not known.
pub fn decode_whole(
    whole: &crate::transfer_ledger::Whole,
    map: &Declarations<'_>,
    at: KeyexprAt<'_>,
) -> PayloadDecoding {
    let Ok(key) = &whole.key else {
        return PayloadDecoding::KeyexprUnresolved;
    };
    decode_payload_parts(
        PayloadParts {
            keyexpr: key.clone(),
            payload: PayloadRun::together(&whole.bytes),
            declared: Encoding::Absent,
            base: 0,
            publisher: at.publisher,
        },
        map,
    )
}

/// Apply the mapping to one walked message.
pub fn decode_payload(field: &Field, map: &Declarations<'_>, at: KeyexprAt<'_>) -> PayloadDecoding {
    decode_payload_at_the_end_of(None, field, map, at)
}

/// [`decode_payload`] of a message that may have been walked by its front: `end`
/// is the row it ends, where the rest of its payload is read from.
pub(crate) fn decode_payload_at_the_end_of(
    end: Option<RowEnd<'_>>,
    field: &Field,
    map: &Declarations<'_>,
    at: KeyexprAt<'_>,
) -> PayloadDecoding {
    // R2170 (open-debt item 546) — ASKED BEFORE THE RULES, and the ORDER is the
    // fix rather than the new state word.
    //
    // Whether a record's data crossed this wire has nothing to do with what
    // formats the reader declared. Below this line the function returns
    // `NoRules` for an empty map, so a fact that was independent of the
    // declarations had been trapped behind them: adding an eighth word alone
    // would have left a reader who declared nothing exactly as misinformed as
    // the `no_payload` answer left everyone else. Two tests hold this ordering
    // — one with a rule and one with an empty map — and swapping these blocks
    // reds the second.
    //
    // R2209 (open-debt item 563) — and it is `shm_decoding` now, because the
    // EMITTER needs the same question and asking it there in a second place is
    // how two answers to one fact begin.
    if let Some(decoding) = shm_decoding(field) {
        return decoding;
    }
    if map.is_empty() {
        return PayloadDecoding::NoRules;
    }
    let Some(found) = message_node(field, at) else {
        // Either there is no payload under any keyexpr, or the only keyexpr is
        // a numeric id. The two are told apart by asking again for each half.
        return if subtree_payload_bytes(field).is_none() {
            PayloadDecoding::NoPayload
        } else {
            PayloadDecoding::KeyexprUnresolved
        };
    };
    let FieldValue::Bytes(bytes) = &found.payload.value else {
        return PayloadDecoding::NoPayload;
    };
    // Read under a key a declaration fixed: that binding applied.
    if let Some(id) = found.fixed {
        map.record_key_binding(id);
    }
    let payload = found.payload;
    // The leaf's span is the payload's, whatever was read of it; a tree made by
    // hand may give its leaf none.
    let len = payload.span.len().max(bytes.len());
    let rest = end
        .filter(|_| bytes.len() < len)
        .and_then(|end| end.payload(len));
    decode_payload_parts(
        PayloadParts {
            keyexpr: found.keyexpr,
            payload: PayloadRun::in_pieces(
                bytes,
                len,
                rest.as_ref().map(|rest| rest as &dyn PayloadPieces),
            ),
            declared: declared_encoding(found.node),
            base: payload.span.start,
            publisher: at.publisher,
        },
        map,
    )
}

/// One payload as the RECORD PLANE holds it, without the walked tree: what
/// [`decode_payload_parts`] reads. The tree walk finds these in a message; a
/// plane that already resolved the keyexpr and holds the bytes hands them over
/// as they are, so the two read one payload through one function.
pub struct PayloadParts<'p> {
    /// The resolved key expression the rules are matched against.
    pub keyexpr: String,
    /// The payload.
    pub payload: PayloadRun<'p>,
    /// The encoding the sample declared, [`Encoding::Absent`] when none.
    pub declared: Encoding<'p>,
    /// Where the payload starts in the coordinate space the fields' spans are
    /// to be in: the message's, for a row of the field document; 0 for spans
    /// relative to the payload.
    pub base: usize,
    /// Who published it, for a misbinding the publisher is blamed for.
    pub publisher: Option<&'p str>,
}

/// Apply the mapping to one payload given as its parts: the rule that covers
/// the key, the claim of its declared encoding, the decode, and the declared
/// names, exactly as [`decode_payload`] does once it has found them in a tree.
pub fn decode_payload_parts(parts: PayloadParts<'_>, map: &Declarations<'_>) -> PayloadDecoding {
    // Taken for this payload and given back after it, so the room is this
    // payload's alone while its readers hold it.
    let room = Room::of(map.map.take_buffer());
    let payload = parts.payload.in_room(&room);
    let decoding = decode_in_room(PayloadParts { payload, ..parts }, map);
    map.map.lend_buffer(room.into_buffer());
    decoding
}

fn decode_in_room(parts: PayloadParts<'_>, map: &Declarations<'_>) -> PayloadDecoding {
    let PayloadParts {
        keyexpr,
        payload,
        declared,
        base,
        publisher,
    } = parts;
    if map.is_empty() {
        return PayloadDecoding::NoRules;
    }
    // A PIECE is answered before any format rule is tried: its bytes are a
    // header and a chunk, not the message the key's rule describes, and
    // reading them as that message would report a refusal (or worse, a
    // decode) of bytes nobody sent as one. Recognising a piece needs no state,
    // so this answer is the same wherever the row is read.
    if let Some(matched) = map
        .map
        .segment_for(crate::payload::formats::SegmentKey::Resolved(&keyexpr))
    {
        if payload
            .with_whole(|bytes| crate::segment_profile::recognise(matched.profile, bytes).is_some())
            == Some(true)
        {
            map.record_applied(matched.id);
            return PayloadDecoding::SegmentPiece {
                keyexpr,
                rule: matched.rule,
                profile: String::from(matched.profile.name()),
            };
        }
    }
    // A piece of a transfer, for the same reason.
    if let Some(matched) = map.map.transfer_for(&keyexpr) {
        if payload.with_whole(|bytes| crate::transfer_ledger::is_piece(matched.binding, bytes))
            == Some(true)
        {
            map.record_applied(matched.id);
            return PayloadDecoding::SegmentPiece {
                keyexpr,
                rule: matched.rule,
                profile: String::from(matched.binding.protocol.name()),
            };
        }
    }
    // The rule that won comes out of the comparison that picked the format, so
    // what the row reports and what decoded it cannot be two different rules.
    // A key no rule covers is read by its own declared encoding where an
    // encoding rule covers it; the judgement below then finds the label agrees
    // with the format, because the label chose it.
    let (rule, format, chosen_by) = match map.rule_for_keyexpr(&keyexpr) {
        Some((rule, format)) => (rule, format, ChosenBy::Rule),
        None => match map.encoding_rule_for_keyexpr(&keyexpr, declared) {
            Some((rule, format)) => (rule, format, ChosenBy::Encoding),
            None => return PayloadDecoding::NoRule(keyexpr),
        },
    };
    let encoding_schema = encoding_schema(declared);
    // R311y873 — the sender's claim is checked BEFORE the decoder runs, which
    // is this crate's own rule (`payload.rs`'s opening) finally reaching the
    // field layer. Before the decode and not after it, because a decoder that
    // walked contradicting bytes and happened to SUCCEED is the half of the
    // defect a refusal never shows: `{"a":1}` opens a valid protobuf tag, and
    // the reader is handed fields no publisher sent.
    // R311y874 — and the claim is itself checked, so a label its own bytes
    // refute cannot hide the data behind it.
    // R311y875 — and either disagreement is TALLIED here, at the one point that
    // holds the topic, the rule and the label together. Both findings went out
    // per message until this round and reached no plane at all, so a capture
    // where a mapping is wrong for every sample on a topic said so once per row
    // — in the listing a reader bounds precisely because it is that long.
    // Round 2031 (item 300) — and the claim the decoder ends up running UNDER
    // is carried down to its `Err` arm, because a refusal means opposite things
    // under the three of them. Derived from the judgement already made rather
    // than asked again below, which would be a second spelling of it.
    let mut under = RefusedUnder::Unclaimed;
    let despite_encoding = match judge_claim(format, declared, &payload, map) {
        Claim::Agrees(corroborated) => {
            if corroborated {
                under = RefusedUnder::Corroborated;
            }
            None
        }
        Claim::Vetoes(declared, checked) => {
            map.record_misbinding(
                &keyexpr,
                format.name(),
                &declared,
                Misbound::Rule,
                publisher,
                &rule,
            );
            return PayloadDecoding::EncodingMismatch {
                keyexpr,
                rule,
                format: String::from(format.name()),
                declared,
                checked,
            };
        }
        Claim::Refuted(declared) => {
            map.record_misbinding(
                &keyexpr,
                format.name(),
                &declared,
                Misbound::Publisher,
                publisher,
                &rule,
            );
            // Round 2031 (item 300) — a refusal AFTER this is the arm where
            // both claims are wrong, and until this round the misbinding above
            // was tallied while the refusal beside it was dropped. A reader was
            // told the publisher was mislabelling and never told the rule did
            // not read the bytes either.
            under = RefusedUnder::Refuted;
            Some(declared)
        }
    };
    // The paths the declarations say hold a message: asked of the map for THIS
    // keyexpr, so a format that cannot tell a message from a string by its bytes
    // is told by the declarations instead.
    let holds_a_message = |path: &str| map.declares_under(&keyexpr, path);
    let limit = map.map.value_limit();
    match format.decode_run(&payload, &MessagePaths::new(&holds_a_message), limit) {
        Ok(mut fields) => {
            // The spans arrive PAYLOAD-relative and every other span in this
            // listing is MESSAGE-relative (R311y677). Rebasing here is the only
            // place that knows the payload's own offset, and leaving the two
            // spaces mixed in one listing is the defect R311y677 measured.
            for f in &mut fields {
                f.start += base;
                f.end += base;
                // R311y720 (PF4) — and the DECLARED name, where the deployment
                // gave one for this path under this keyexpr. Attached here
                // because this is the one place that holds both the resolved
                // keyexpr and the decoded paths; the decoder has the paths and
                // no keyexpr, and the map has neither until now.
                //
                // A decoder that READ A SCHEMA returns the schema's name for
                // the field, which is a source as honest as a declaration: a
                // declared name still wins, so an operator's rename means what
                // it says whichever reader ran.
                if let Some(declared) = map.field_name(&keyexpr, &f.path) {
                    f.name = Some(declared);
                }
            }
            PayloadDecoding::Decoded {
                keyexpr,
                rule,
                format: format.name().to_string(),
                fields,
                despite_encoding,
                typed: format.reads_types(),
                schema: format
                    .body_schema()
                    .map(|schema| String::from(schema.message)),
                type_hash: format.type_hash().map(String::from),
                chosen_by,
                encoding_schema,
                sized: limit.is_set(),
            }
        }
        Err(why) => {
            let why = why.to_string();
            // Round 2031 (item 300) — TALLIED, at the one point that holds the
            // topic, the rule, and the claim the decode ran under. The finding
            // went out per message until this round and reached no plane at
            // all, which on a busy topic is one row per sample in a listing a
            // reader bounds precisely because it is that long.
            map.record_refusal(&keyexpr, format.name(), under, &why, &rule);
            PayloadDecoding::Refused {
                keyexpr,
                rule,
                format: format.name().to_string(),
                why,
                chosen_by,
                encoding_schema,
            }
        }
    }
}

/// R311y856 — the machine-readable rendering of one decoding, written ONCE.
///
/// # Why this is not left to each surface
///
/// It already had been. `wz-analyze` spelled these five states into JSON and
/// the C ABI had no payload block at all, so the moment the ABI grew one there
/// would have been two renderings of one value -- which is the standing
/// `debt-census-emit-two-renderings` and exactly what R311y851 refused to add a
/// third case of. The state vocabulary is a contract with a consumer that
/// branches on it; a second copy is a second contract that drifts.
///
/// The TEXT rendering stays in the command line. How a person reading a
/// terminal is told which flag to go fix is a property of that surface.
pub fn push_decoding(decoding: &PayloadDecoding, out: &mut String) {
    JsonOut::value_onto(out, |w| write_decoding(decoding, w));
}

/// [`push_decoding`] through any [`DocOut`].
pub fn write_decoding<W: DocOut>(decoding: &PayloadDecoding, out: &mut W) {
    // R311y873 — the word comes from `PayloadDecoding::state`, so this function
    // renders SHAPE and the vocabulary lives on the type. Opened here rather
    // than repeated in seven arms, which is how the arms and the prose lists
    // came to disagree in the first place.
    out.open_map();
    out.key("state");
    out.text(decoding.state());
    match decoding {
        // A caller is expected to skip the block entirely for this state -- a
        // reader who declared nothing is not told about payloads they did not
        // ask about. Rendered rather than unreachable so this function is total
        // over the type: an `unreachable!` here would make a caller's ordering
        // mistake a panic in a library a C consumer links.
        PayloadDecoding::NoRules | PayloadDecoding::NoPayload => {}
        PayloadDecoding::KeyexprUnresolved => {}
        // R2170 (open-debt item 546) — RENDERED, with the one number this plane
        // actually holds. The compiler required this arm, which is the property
        // the vocabulary doc claims: an eighth word cannot reach a consumer
        // without a rendering. `descriptor_bytes` is an ADDED KEY, which this
        // ABI's contract permits, and it is what tells a reader the difference
        // between "no payload" and "the payload is somewhere this capture
        // cannot see".
        PayloadDecoding::NotOnTheWire { descriptor_bytes } => {
            out.key("descriptor_bytes");
            out.uint(*descriptor_bytes as u64);
        }
        PayloadDecoding::NoRule(keyexpr) => {
            out.key("keyexpr");
            out.text(keyexpr);
            // `null`, and not an absent key: this is the one state that asked
            // the rules and got no answer, and "no rule won" is a fact the
            // consumer is owed in the same place it reads the winner from.
            out.key("matched_rule");
            out.null();
        }
        // The rule that covered the key is the SEGMENT rule, under the key a
        // winner is read from, and the profile under its own key: the format
        // the key's rule names was not applied, so there is no `format`.
        PayloadDecoding::SegmentPiece {
            keyexpr,
            rule,
            profile,
        } => {
            out.key("keyexpr");
            out.text(keyexpr);
            out.key("matched_rule");
            write_matched_rule(rule, out);
            out.key("profile");
            out.text(profile);
        }
        PayloadDecoding::EncodingMismatch {
            keyexpr,
            rule,
            format,
            declared,
            checked,
        } => {
            out.key("keyexpr");
            out.text(keyexpr);
            out.key("matched_rule");
            write_matched_rule(rule, out);
            out.key("format");
            out.text(format);
            out.key("declared");
            out.text(declared);
            // Round 2025 (item 285) — an ADDED key, which this ABI's contract
            // permits where a renamed or removed one would break a linking
            // consumer. `false` is the answer for every binary declaration,
            // `application/cdr` above all, and it says the veto rests on a
            // label nothing weighed.
            out.key("declaration_checked");
            out.bool(*checked);
        }
        PayloadDecoding::Refused {
            keyexpr,
            rule,
            format,
            why,
            chosen_by,
            encoding_schema,
        } => {
            out.key("keyexpr");
            out.text(keyexpr);
            out.key("matched_rule");
            write_matched_rule(rule, out);
            out.key("format");
            out.text(format);
            out.key("why");
            out.text(why);
            write_choice(*chosen_by, encoding_schema.as_deref(), out);
        }
        PayloadDecoding::Decoded {
            keyexpr,
            rule,
            format,
            fields,
            despite_encoding,
            typed,
            schema,
            type_hash,
            chosen_by,
            encoding_schema,
            sized,
        } => {
            out.key("keyexpr");
            out.text(keyexpr);
            out.key("matched_rule");
            write_matched_rule(rule, out);
            // Whether the fields carry their type, and the body schema the rule
            // names: both always written, on the rule `despite_encoding`
            // states just below.
            out.key("typed");
            out.bool(*typed);
            out.key("schema");
            out.opt_text(schema.as_deref());
            // The schema's type hash, `null` where none is computed, on the
            // same rule.
            out.key("type_hash");
            out.opt_text(type_hash.as_deref());
            // R311y874 — present with a `null` rather than absent, R311y720's
            // rule: a consumer must never have to test for a key to learn that
            // a fact is unknown. Here the fact is "was this decoded over the
            // publisher's own label", and a missing key would read as "no",
            // which is the answer this field exists to stop being assumed.
            out.key("despite_encoding");
            out.opt_text(despite_encoding.as_deref());
            out.key("format");
            out.text(format);
            out.key("fields");
            out.open_array();
            for f in fields {
                out.open_map();
                out.key("path");
                out.text(&f.path);
                // R311y720 (PF4) — `name` is present with a `null` rather than
                // absent when no declaration covers the path, on the structural
                // rule the rest of this JSON follows: a consumer must never have
                // to test for a key to learn that a fact is unknown.
                out.key("name");
                out.opt_text(f.name.as_deref());
                out.key("value");
                out.text(&f.value);
                out.key("start");
                out.uint(f.start as u64);
                out.key("end");
                out.uint(f.end as u64);
                // How deeply the field is nested and which field it is nested
                // in, so a consumer drawing a tree never reads the path grammar
                // to indent one. `parent` is `null` at depth 0, structurally,
                // on `name`'s rule just above: every entry has the same keys.
                out.key("depth");
                out.uint(path_depth(&f.path) as u64);
                out.key("parent");
                out.opt_text(path_parent(&f.path));
                // The field as its type reads it (`PayloadField::typed`), in
                // three keys every entry carries: `type`, `typed_value` (JSON in
                // protobuf's mapping, written as `proto_decode_json` writes it)
                // and `enum_number`. `null` where a member does not apply or no
                // type is known, so a row walked by the wire has the same keys.
                let typed = f.typed.as_ref();
                out.key("type");
                out.opt_text(typed.and_then(|t| t.ty.as_deref()));
                out.key("typed_value");
                // Held as its JSON text (`TypedValue::json`, written by
                // `proto_decode_json`), and written as the value it spells: the
                // text in JSON, the mapping of it in CBOR.
                match typed.and_then(|t| t.json.as_deref()) {
                    Some(json) => out.json_value(json),
                    None => out.null(),
                }
                out.key("enum_number");
                match typed.and_then(|t| t.enum_number) {
                    Some(number) => out.int(i64::from(number)),
                    None => out.null(),
                }
                // How much of the value is here, in a document asked for under a
                // limit and in no other, so a document without one keeps its
                // text. Written of every field there, on `name`'s rule.
                if *sized {
                    out.key("whole_bytes");
                    match f.size {
                        Some(size) => out.uint(size.whole_bytes),
                        None => out.null(),
                    }
                    out.key("cut");
                    out.bool(f.size.is_some_and(|size| size.cut));
                }
                out.close_map();
            }
            out.close_array();
            write_choice(*chosen_by, encoding_schema.as_deref(), out);
        }
    }
    out.close_map();
}

/// The two keys that close a decoding which applied a format: `chosen_by`,
/// the [`ChosenBy`] word, and `encoding_schema`, the declared encoding's
/// schema suffix or `null`. After every other key, so the keys a reader
/// already reads keep their places.
fn write_choice<W: DocOut>(chosen_by: ChosenBy, encoding_schema: Option<&str>, out: &mut W) {
    out.key("chosen_by");
    out.text(chosen_by.word());
    out.key("encoding_schema");
    out.opt_text(encoding_schema);
}

/// The rule that won, as the object every place that names one writes: the
/// position among the format rules, and the key expression the rule covers.
///
/// Written once, so a row's `matched_rule` and the same rule inside a
/// `payload_mapping` or `payload_refusals` entry cannot be two spellings.
pub(crate) fn write_matched_rule<W: DocOut>(rule: &MatchedRule, out: &mut W) {
    out.open_map();
    out.key("index");
    out.uint(rule.index as u64);
    out.key("pattern");
    out.text(&rule.pattern);
    out.close_map();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::formats::FormatMap;
    use alloc::vec;

    /// The rule the fixtures below declare: the first and only `demo/**` one.
    fn demo_rule() -> MatchedRule {
        MatchedRule {
            index: 0,
            pattern: String::from("demo/**"),
        }
    }

    /// A walked `MsgPut` on `demo/a` declaring `encoding_id`, carrying `bytes`.
    ///
    /// Shaped exactly as `wz_session_core::dissect::walk_msg_put` shapes one —
    /// the `encoding` group holds the PACKED word the wire carries, because
    /// `Encoding::from_packed` is the only reader of it and a test that handed
    /// it a pre-shifted id would be proving something the wire never says.
    fn put_declaring(encoding_id: u16, bytes: &[u8]) -> Field {
        use wz_session_core::dissect::Span;
        let f = |name: &'static str, value: FieldValue| Field {
            name: name.into(),
            span: Span { start: 0, end: 0 },
            value,
        };
        f(
            "msg_put",
            FieldValue::Nested(vec![
                f(
                    "keyexpr",
                    FieldValue::Nested(vec![
                        f("id", FieldValue::Uint(0)),
                        f("mapping", FieldValue::Bits(1)),
                        f("suffix", FieldValue::Text(String::from("demo/a"))),
                    ]),
                ),
                f(
                    "encoding",
                    FieldValue::Nested(vec![
                        f("packed_id", FieldValue::Uint(u64::from(encoding_id) << 1)),
                        f("has_schema", FieldValue::Flag(false)),
                        f("id", FieldValue::Bits(u64::from(encoding_id))),
                    ]),
                ),
                f("payload", FieldValue::Bytes(bytes.to_vec())),
            ]),
        )
    }

    /// The same walked `MsgPut`, except its payload slot is the one the
    /// dissector builds when the extension chain carried an SHM marker.
    ///
    /// Shaped from `wz_session_core::dissect::payload_or_shm_descriptor` rather
    /// than invented: on the SHM side that function calls `SpanCursor::opaque`,
    /// so the field is named `shm_descriptor` and its value is
    /// `FieldValue::Opaque` — NOT `Bytes`. Both halves matter to item 546,
    /// because the field-layer finder missed on both: it looked for the name
    /// `payload` AND for a `Bytes` value. The descriptor's length is carried by
    /// the SPAN, because an opaque field holds no bytes at all.
    fn put_with_shm_descriptor(encoding_id: u16, descriptor_len: usize) -> Field {
        use wz_session_core::dissect::Span;
        let f = |name: &'static str, value: FieldValue| Field {
            name: name.into(),
            span: Span { start: 0, end: 0 },
            value,
        };
        f(
            "msg_put",
            FieldValue::Nested(vec![
                f(
                    "keyexpr",
                    FieldValue::Nested(vec![
                        f("id", FieldValue::Uint(0)),
                        f("mapping", FieldValue::Bits(1)),
                        f("suffix", FieldValue::Text(String::from("demo/a"))),
                    ]),
                ),
                f(
                    "encoding",
                    FieldValue::Nested(vec![
                        f("packed_id", FieldValue::Uint(u64::from(encoding_id) << 1)),
                        f("has_schema", FieldValue::Flag(false)),
                        f("id", FieldValue::Bits(u64::from(encoding_id))),
                    ]),
                ),
                Field {
                    name: "shm_descriptor".into(),
                    span: Span {
                        start: 0,
                        end: descriptor_len,
                    },
                    value: FieldValue::Opaque,
                },
            ]),
        )
    }

    /// The three encoding ids this test file names, by their table position in
    /// `wz_codecs::encoding_ids::ENCODING_ID_TO_STR`. Asserted rather than
    /// hard-coded blind: an upstream insertion that shifted the table would
    /// otherwise silently retarget every assertion below.
    const ENC_ZENOH_BYTES: u16 = 0;
    const ENC_TEXT_PLAIN: u16 = 4;
    const ENC_JSON: u16 = 5;
    const ENC_PROTOBUF: u16 = 13;

    /// R2170 (open-debt item 546) — A RECORD CARRYING AN SHM DESCRIPTOR IS NOT
    /// A RECORD WITH NO PAYLOAD.
    ///
    /// The door existed and gave the wrong answer, which the `NotOnTheWire`
    /// doc in `payload.rs` calls out by name as worse than silence because it
    /// is confident. `subtree_payload_bytes` looked for a field named `payload`
    /// holding `Bytes`; the dissector names the SHM slot `shm_descriptor` and
    /// makes it `Opaque`, so the finder missed and `decode_payload` reported
    /// `no_payload` — of a record whose payload is precisely what was elsewhere.
    #[test]
    fn a_record_carrying_an_shm_descriptor_is_not_called_no_payload() {
        let mut map = FormatMap::new();
        map.declare("demo/**=json").expect("a keyexpr pattern");
        let run = Declarations::new(&map);
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);

        let shm = put_with_shm_descriptor(ENC_JSON, 24);
        let got = decode_payload(&shm, &run, at);
        assert_ne!(
            got.state(),
            "no_payload",
            "the record carries a descriptor, so `no payload` is a false \
             statement about it, not a silence"
        );
        assert_eq!(
            got.state(),
            "not_on_the_wire",
            "and the answer has to NAME what happened: the data was not on \
             this wire"
        );
        assert_eq!(
            got,
            PayloadDecoding::NotOnTheWire {
                descriptor_bytes: 24
            },
            "the descriptor's length comes from the SPAN, because an opaque \
             field holds no bytes"
        );
    }

    /// R2170 (open-debt item 546) — AND A CONSUMER WHO DECLARED NO RULES IS
    /// TOLD, because the fact does not depend on their declaration.
    ///
    /// This is the seam the item names: `decode_payload` returns `NoRules` on
    /// its first line when the map is empty, so a fact that has nothing to do
    /// with rules was trapped behind the rules. Adding a state word alone would
    /// have left this reader exactly as uninformed. The SHM question is
    /// therefore asked BEFORE the empty-map return, and this test is what holds
    /// that ordering in place — reorder those two and it reds.
    #[test]
    fn an_shm_descriptor_reaches_a_consumer_that_declared_no_rules() {
        let map = FormatMap::new();
        let run = Declarations::new(&map);
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        assert!(run.is_empty(), "the point of this test is an empty map");

        let shm = put_with_shm_descriptor(ENC_JSON, 8);
        assert_eq!(
            decode_payload(&shm, &run, at).state(),
            "not_on_the_wire",
            "a reader who declared nothing still learns the data was not here"
        );

        // The CONTRAST that keeps the line above from being vacuous: with no
        // rules and no descriptor, `NoRules` is still the right answer. A fix
        // that answered `NotOnTheWire` for everything would pass the assertion
        // above and be wrong.
        let ordinary = put_declaring(ENC_JSON, br#"{"a":1}"#);
        assert_eq!(
            decode_payload(&ordinary, &run, at),
            PayloadDecoding::NoRules,
            "and a reader who declared nothing is still not lectured about an \
             ordinary payload"
        );
    }

    /// R2170 (open-debt item 546) — THE `NotOnTheWire` ARM IN [`judge_claim`] IS
    /// DEAD, and that is now a MEASUREMENT rather than a comment.
    ///
    /// # Why the arm is kept rather than deleted
    ///
    /// `judge_claim` matches the result of [`crate::payload::inspect`], and
    /// `inspect` does not construct `NotOnTheWire` — the only place that does is
    /// the capture plane's own `if shm` branch, which never calls `judge_claim`.
    /// So the arm cannot be reached today. Deleting it would send that verdict
    /// to the `_` arm, which returns `Claim::Vetoes(name, true)` — a MEASURED
    /// finding against a publisher who did nothing wrong, which is precisely
    /// the confident wrong answer `Verdict::NotOnTheWire`'s own doc is written
    /// against. Keeping it costs nothing and is correct if it ever becomes
    /// reachable.
    ///
    /// # Why this is a test and not that paragraph
    ///
    /// A comment claiming "unreachable" is a claim nobody re-measures, and this
    /// file has just paid for one of those. This test derives the population and
    /// asserts the claim, so the day `inspect` gains that verdict, THIS fails
    /// and the arm's status becomes a decision again instead of a stale note.
    #[test]
    fn inspect_never_yields_not_on_the_wire_so_that_claim_arm_stays_dead() {
        use wz_codecs::encoding_ids::ENCODING_ID_TO_STR;

        // The bodies are DECLARED here, one per shape `inspect` can take, so
        // the population is derived from the two axes rather than from whatever
        // a loop happened to visit. `Empty` is included because `inspect`
        // returns it before looking at the encoding at all.
        let bodies: [&[u8]; 6] = [
            b"",
            br#"{"a":1}"#,
            &[0xa1, 0x61, 0x61, 0x01],
            b"plain text",
            &[0x00, 0x01, 0x02, 0xff],
            &[0xff, 0xfe, 0xfd],
        ];

        let mut calls = 0usize;
        let mut not_on_the_wire = 0usize;
        for id in 0..ENCODING_ID_TO_STR.len() {
            // `packed_id` is the WIRE word, so the id is shifted left by one --
            // the same shape `payload.rs` passes and the reason its own tests
            // write `5 << 1` rather than `5`.
            let enc = crate::payload::Encoding::from_packed((id as u32) << 1, None);
            for body in bodies {
                calls += 1;
                if matches!(
                    crate::payload::inspect(enc, body),
                    crate::payload::Verdict::NotOnTheWire { .. }
                ) {
                    not_on_the_wire += 1;
                }
            }
        }

        // POPULATION FIRST. Zero calls would make the assertion below pass
        // while measuring nothing, which is this repository's most-repeated
        // failure and the one the item's own text warns about.
        assert_eq!(
            calls,
            ENCODING_ID_TO_STR.len() * bodies.len(),
            "the population is the two axes multiplied, and it is not zero"
        );
        assert!(calls > 0, "a zero population would report green");
        assert_eq!(
            not_on_the_wire, 0,
            "`inspect` produced NotOnTheWire {not_on_the_wire} time(s) out of \
             {calls}: the arm in judge_claim is reachable now, so decide what \
             it should do instead of leaving this test asserting it cannot be"
        );
    }

    #[test]
    fn the_encoding_ids_this_file_names_are_the_ones_upstream_holds() {
        use wz_codecs::encoding_ids::ENCODING_ID_TO_STR;
        assert_eq!(ENCODING_ID_TO_STR[ENC_ZENOH_BYTES as usize], "zenoh/bytes");
        assert_eq!(ENCODING_ID_TO_STR[ENC_JSON as usize], "application/json");
        assert_eq!(
            ENCODING_ID_TO_STR[ENC_PROTOBUF as usize],
            "application/protobuf"
        );
    }

    /// R311y873 — A RULE IS NOT DECODED AGAINST A SAMPLE THAT CONTRADICTS IT.
    ///
    /// `payload.rs` opens by stating this crate's own rule — the encoding is
    /// the SENDER'S CLAIM, and a claim is checked before it is believed — and
    /// the payload PLANE checks it. The FIELD layer did not: `decode_payload`
    /// selected a format by key expression alone and applied it to whatever
    /// bytes were under one.
    ///
    /// A key expression is not the unit the claim travels in. Zenoh carries
    /// `encoding` on every sample, so one keyexpr legitimately carries two of
    /// them, and `--payload-format demo/**=protobuf` then walks a JSON body
    /// with a varint reader. What that produced is the worse half of the
    /// defect: not a refusal, but FIELDS — `{"a":1}` opens `0x7b`, a valid tag
    /// for field 15 wire type 3, and the reader is shown a structure no
    /// publisher ever sent.
    ///
    /// The verdict names the RULE, because the rule is the thing that is
    /// wrong. `Refused` would send a reader to their capture, and the capture
    /// is exactly right.
    #[test]
    fn a_sample_whose_declared_encoding_contradicts_the_rule_is_not_decoded() {
        let mut map = FormatMap::new();
        map.declare("demo/**=protobuf").expect("a keyexpr pattern");
        let run = Declarations::new(&map);
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);

        let json = put_declaring(ENC_JSON, br#"{"a":1}"#);
        assert_eq!(
            decode_payload(&json, &run, at),
            PayloadDecoding::EncodingMismatch {
                keyexpr: String::from("demo/a"),
                rule: demo_rule(),
                format: String::from("protobuf"),
                declared: String::from("application/json"),
                // Round 2025 (item 285) — CHECKED. The bytes are JSON and the
                // label says JSON, so `inspect` corroborated the publisher and
                // this veto is a measurement.
                checked: true,
            },
            "a publisher that said application/json is not decoded by a \
             protobuf rule, and the report names the rule"
        );
    }

    /// R311y909 — A JSON RULE OVER A JSON PUBLISHER DECODES ITS FIELDS.
    ///
    /// # Why this test is the round and not a corollary of the decoder's own
    ///
    /// Every mechanism on this seam was built around JSON and none of them
    /// could reach it. The test directly above is the proof: the encodings set,
    /// the claim adjudication and the misbinding tally all exist because a
    /// `protobuf` rule walked a JSON body, and the only thing a reader whose
    /// fleet publishes JSON could be told was which rule NOT to apply. A unit
    /// test of the decoder would not have shown that, because the decoder is
    /// not where the gap was — the REGISTRY was.
    #[test]
    fn a_json_rule_over_a_publisher_that_declared_json_decodes_its_fields() {
        let mut map = FormatMap::new();
        map.declare("demo/**=json").expect("a keyexpr pattern");
        let run = Declarations::new(&map);
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);

        let sample = put_declaring(ENC_JSON, br#"{"temp":21.5}"#);
        match decode_payload(&sample, &run, at) {
            PayloadDecoding::Decoded {
                keyexpr,
                rule,
                format,
                fields,
                despite_encoding,
                typed,
                schema,
                type_hash,
                chosen_by,
                encoding_schema,
                sized,
            } => {
                assert!(!sized, "no limit was asked for");
                assert_eq!(keyexpr, "demo/a");
                assert_eq!(type_hash, None, "JSON has no type hash");
                assert_eq!(rule, demo_rule(), "the one rule declared won");
                assert_eq!(format, "json");
                assert!(typed, "JSON says each value's kind");
                assert_eq!(schema, None);
                assert_eq!(chosen_by, ChosenBy::Rule);
                assert_eq!(encoding_schema, None);
                assert_eq!(
                    despite_encoding, None,
                    "the label and the bytes agree, so nothing was overridden"
                );
                let seen: Vec<(&str, &str)> = fields
                    .iter()
                    .map(|f| (f.path.as_str(), f.value.as_str()))
                    .collect();
                assert_eq!(
                    seen,
                    vec![("$", "object 1 member(s)"), ("$.temp", "number 21.5")],
                    "and the document's own member name is the path to it"
                );
            }
            other => panic!("a JSON rule over a JSON publisher must decode: {other:?}"),
        }
    }

    /// An ENCODING RULE reads a key no rule covers by the built-in the sample's
    /// own encoding names and says so; a refusal there is placed at the byte
    /// the encoding broke. It chooses nothing for an encoding no built-in reads,
    /// and is then not marked applied. A key rule that covers the key wins, and
    /// a label that vetoes it is not rescued by the encoding rule.
    #[test]
    fn an_encoding_rule_reads_by_the_samples_encoding_only_where_no_rule_covers() {
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        let mut map = FormatMap::new();
        map.declare("**=encoding").expect("an encoding rule");

        let run = Declarations::new(&map);
        match decode_payload(&put_declaring(ENC_PROTOBUF, &[0x08, 0x2a]), &run, at) {
            PayloadDecoding::Decoded {
                format,
                chosen_by,
                rule,
                ..
            } => {
                assert_eq!(format, "protobuf");
                assert_eq!(chosen_by, ChosenBy::Encoding);
                assert_eq!(rule.pattern, "**");
            }
            other => panic!("a protobuf label chooses the protobuf walk: {other:?}"),
        }
        match decode_payload(&put_declaring(ENC_TEXT_PLAIN, b"ok\xffno"), &run, at) {
            PayloadDecoding::Refused {
                format,
                why,
                chosen_by,
                encoding_schema,
                ..
            } => {
                assert_eq!(format, "text");
                assert_eq!(why, "byte 2: not UTF-8, which the text encoding requires");
                assert_eq!(chosen_by, ChosenBy::Encoding);
                assert_eq!(encoding_schema, None);
            }
            other => panic!("a text label over bytes that are not UTF-8 is refused: {other:?}"),
        }
        assert!(run.unused().is_empty(), "the rule chose a format");

        let run = Declarations::new(&map);
        assert_eq!(
            decode_payload(&put_declaring(ENC_ZENOH_BYTES, b"x"), &run, at),
            PayloadDecoding::NoRule(String::from("demo/a"))
        );
        assert_eq!(run.unused().len(), 1, "the rule chose nothing");

        let mut ruled = FormatMap::new();
        ruled
            .declare_all("**=encoding\ndemo/**=json")
            .expect("two rules");
        let run = Declarations::new(&ruled);
        match decode_payload(&put_declaring(ENC_TEXT_PLAIN, br#"{"a":1}"#), &run, at) {
            PayloadDecoding::EncodingMismatch { format, rule, .. } => {
                assert_eq!(format, "json");
                assert_eq!(rule.pattern, "demo/**");
            }
            other => panic!("the key rule wins and its veto stands: {other:?}"),
        }
    }

    /// A message field the schema declares is walked into its own fields, even
    /// when the bytes of that message are printable and would otherwise read as
    /// a string.
    ///
    /// The declarations are the ones `declarations_from_proto` writes from the
    /// consumer's `pose.proto`, so this is the path the consumer takes, not a
    /// hand-written one. The body is the 126 bytes it captured.
    #[test]
    fn a_proto_declared_message_field_is_walked_into_its_fields() {
        use crate::proto_schema::{declarations_from_proto, ProtoFile};

        let schema = "syntax = \"proto3\";\npackage demo;\n\
             message Point { uint32 x_cm = 5; uint32 y_cm = 6; string frame = 7; }\n\
             message Pose { string robot = 4; uint32 seq = 5; uint32 heading_deg = 6; \
             Point position = 7; string status = 9; }\n";
        let files = [ProtoFile {
            name: "pose.proto",
            text: schema.as_bytes(),
        }];
        let declared = declarations_from_proto("demo/**", "demo.Pose", &files, 0)
            .expect("the consumer's schema");

        let mut map = FormatMap::new();
        map.declare_all(&declared.text)
            .expect("its own declarations");
        let run = Declarations::new(&map);
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);

        let hex = "2223726f626f742d3031202f2066726f6e742063616d65726120756e69742c206c616220412841305a3a2a287d30323a246d6170206672616d653a206c616220666c6f6f7220706c616e2c2076657273696f6e20324a276d6f76696e6720746f20646f636b20332c20626174746572792061742038312070657263656e74";
        let body: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
            .collect();
        assert_eq!(body.len(), 126);

        let sample = put_declaring(ENC_ZENOH_BYTES, &body);
        let PayloadDecoding::Decoded { fields, .. } = decode_payload(&sample, &run, at) else {
            panic!("the rule covers the key and the body is a message");
        };
        let rows: Vec<(&str, Option<&str>, usize)> = fields
            .iter()
            .map(|f| (f.path.as_str(), f.name.as_deref(), path_depth(&f.path)))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("4", Some("robot"), 0),
                ("5", Some("seq"), 0),
                ("6", Some("heading_deg"), 0),
                ("7", Some("position"), 0),
                ("7.5", Some("x_cm"), 1),
                ("7.6", Some("y_cm"), 1),
                ("7.7", Some("frame"), 1),
                ("9", Some("status"), 0),
            ],
            "position is a depth-0 row with its three fields under it, all named"
        );
    }

    /// R311y909 — and the veto works in the OTHER direction now that there are
    /// two formats to point it in.
    ///
    /// Until this round the encodings check had exactly one member, so every
    /// witness for it was `protobuf` rule versus JSON label. A rule that is
    /// wrong the other way round — a `json` rule over a topic whose publisher
    /// says protobuf — had no way to be written, and a check with one direction
    /// is a check that has never been asked the general question.
    #[test]
    fn a_json_rule_over_a_protobuf_publisher_is_vetoed_and_names_the_rule() {
        let mut map = FormatMap::new();
        map.declare("demo/**=json").expect("a keyexpr pattern");
        let run = Declarations::new(&map);
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);

        // field 1, varint, value 42 -- real protobuf, and not JSON at byte 0.
        let sample = put_declaring(ENC_PROTOBUF, &[0x08, 0x2a]);
        assert_eq!(
            decode_payload(&sample, &run, at),
            PayloadDecoding::EncodingMismatch {
                keyexpr: String::from("demo/a"),
                rule: demo_rule(),
                format: String::from("json"),
                declared: String::from("application/protobuf"),
                // Round 2025 (item 285) — UNCHECKED, and this leg is where the
                // item is visible without looking for it: protobuf is binary,
                // `inspect` answers `Opaque`, and the veto that follows rests
                // on a label nothing weighed. The verdict is unchanged; what it
                // now says about itself is not.
                checked: false,
            },
            "the rule is what is wrong, so the verdict names the rule"
        );
    }

    /// R311y909 — a publisher that declared NOTHING is decoded by a JSON rule,
    /// the same rule `protobuf` answers to.
    ///
    /// Id 0 is `zenoh/bytes`, which is what a publisher gets by saying nothing,
    /// and silence must never be read as disagreement. Written for `json` too
    /// because the branch is per-format only in the sense that each format's
    /// encodings set is consulted — a format whose set accidentally CONTAINED
    /// the default would silently claim every unlabelled payload in a capture.
    #[test]
    fn a_json_rule_decodes_a_publisher_that_declared_no_encoding_at_all() {
        use wz_codecs::encoding_ids::ENCODING_ID_TO_STR;
        let mut map = FormatMap::new();
        map.declare("demo/**=json").expect("a keyexpr pattern");
        let run = Declarations::new(&map);
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);

        let sample = put_declaring(ENC_ZENOH_BYTES, br#"[1,2]"#);
        match decode_payload(&sample, &run, at) {
            PayloadDecoding::Decoded { format, fields, .. } => {
                assert_eq!(format, "json");
                assert_eq!(
                    fields.first().map(|f| f.value.as_str()),
                    Some("array 2 element(s)"),
                    "an unlabelled payload the rule covers is read: {fields:?}"
                );
            }
            other => panic!("silence is not disagreement: {other:?}"),
        }
        // And the default is not in the claimed set, which is what keeps the
        // branch above a decision about SILENCE rather than a claim about it.
        assert!(
            !crate::payload::formats::Json
                .encodings()
                .expect("json names its encodings")
                .contains(&ENCODING_ID_TO_STR[ENC_ZENOH_BYTES as usize]),
            "`zenoh/bytes` must not be a claimed encoding"
        );
    }

    /// ITEM 293 — EVERY `Claim` ARM DOES ITS OWN THING, AND REAL TRAFFIC
    /// REACHES EACH ONE.
    ///
    /// # What the compiler already holds, and what it cannot
    ///
    /// Exhaustiveness: a fourth arm without a match arm in `decode_payload`
    /// does not build. What no compiler can hold is an author pointing a new
    /// arm at an EXISTING outcome — two claims then do one thing and nothing
    /// says so. That is item 283's finding, which `PayloadDecoding::state`
    /// carries a walk for, arriving one enum over.
    ///
    /// # Two halves, and the second is the one that would have been skipped
    ///
    /// The walk asserts the outcomes are DISTINCT. On its own that is a claim
    /// about a `match` in this file agreeing with another `match` in this file,
    /// which is worth little. So the second half drives REAL TRAFFIC through
    /// `decode_payload` — one fixture per arm — and asserts the row that comes
    /// back is the one the arm's word names. An arm whose word says
    /// `withholds` and whose traffic decodes fails here.
    #[test]
    fn every_claim_arm_has_its_own_outcome_and_traffic_that_reaches_it() {
        let all = Claim::all();
        assert!(
            !all.is_empty(),
            "the walk visited no arm at all, so nothing below was measured"
        );
        let mut words: Vec<&str> = all.iter().map(Claim::outcome).collect();
        let visited = words.len();
        words.sort_unstable();
        words.dedup();
        assert_eq!(
            words.len(),
            visited,
            "two arms share an outcome word, so one of them does something \
             nothing distinguishes: {:?}",
            all.iter().map(Claim::outcome).collect::<Vec<_>>()
        );

        // THE OTHER HALF. Each arm, reached by traffic, judged by what the row
        // turns out to be — so the words above are about behaviour rather than
        // about a second `match` beside the first.
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        let json: &[u8] = br#"{"a":1}"#;
        let protobuf: &[u8] = &[0x08, 0x2a];

        let mut json_rule = FormatMap::new();
        json_rule
            .declare("demo/**=json")
            .expect("a keyexpr pattern");
        let mut pb_rule = FormatMap::new();
        pb_rule
            .declare("demo/**=protobuf")
            .expect("a keyexpr pattern");

        // `applies` — the label and the rule agree.
        let run = Declarations::new(&json_rule);
        let applies = decode_payload(&put_declaring(ENC_JSON, json), &run, at);
        // `withholds` — a label the bytes bear out, against a rule that is not
        // for it.
        let run2 = Declarations::new(&pb_rule);
        let withholds = decode_payload(&put_declaring(ENC_JSON, json), &run2, at);
        // `overrides` — a label the bytes REFUTE, so the rule wins and the row
        // says whose label was overridden.
        let run3 = Declarations::new(&pb_rule);
        let overrides = decode_payload(&put_declaring(ENC_JSON, protobuf), &run3, at);

        let word = |d: &PayloadDecoding| match d {
            PayloadDecoding::Decoded {
                despite_encoding: None,
                ..
            } => "applies",
            PayloadDecoding::Decoded {
                despite_encoding: Some(_),
                ..
            } => "overrides",
            PayloadDecoding::EncodingMismatch { .. } => "withholds",
            other => panic!("no claim arm produces this row: {other:?}"),
        };
        assert_eq!(
            (word(&applies), word(&withholds), word(&overrides)),
            ("applies", "withholds", "overrides"),
            "each arm's word must be what its traffic actually does:\n  \
             {applies:?}\n  {withholds:?}\n  {overrides:?}"
        );
        // And every word the walk holds was reached by one of those three. A
        // fourth arm added with a fourth word fails here until traffic for it
        // exists — which is the point: an unreachable answer is not an answer.
        let reached = [word(&applies), word(&withholds), word(&overrides)];
        for arm in &all {
            assert!(
                reached.contains(&arm.outcome()),
                "no traffic in this test reaches the `{}` arm, so the walk \
                 holds a word nothing produces",
                arm.outcome()
            );
        }
    }

    /// ITEM 289 — THE SECOND SCAN IS COUNTED, AND ONLY WHERE IT HAPPENS.
    ///
    /// # The item
    ///
    /// R311y874 made the veto rest on the bytes rather than on the label. That
    /// is right and it is not free: every sample whose declared encoding
    /// contradicts its rule has its payload walked a SECOND time. One wrong
    /// rule on a busy topic is every sample on that topic — the traffic a
    /// reader is likeliest to have a lot of — and nothing measured it.
    ///
    /// # What is asserted, and why not a ceiling
    ///
    /// The count and the byte total, and that both are ZERO on the paths that
    /// do not rescan. A cap is deliberately not added: the scan is bounded by
    /// the payload's own length, which the message bounds and the capture's
    /// limits bound above that, so this is a constant factor on work already
    /// being done. A ceiling here would bound something already bounded and
    /// make the veto's honesty depend on a number nobody chose.
    ///
    /// # The three no-rescan paths are the discriminator
    ///
    /// A sample the rule AGREES with, one whose publisher declared nothing, and
    /// one under a format that names no encodings. Each returns before the
    /// inspect call. Without them a counter that simply incremented per sample
    /// would pass the first leg and measure nothing.
    #[test]
    fn the_second_scan_is_counted_and_only_the_contradicting_samples_pay_it() {
        let mut map = FormatMap::new();
        map.declare("demo/**=protobuf").expect("a keyexpr pattern");
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        let body: &[u8] = br#"{"a":1}"#;

        // ONE contradicting sample: declared JSON, rule says protobuf.
        let run = Declarations::new(&map);
        assert_eq!(
            run.rescans(),
            (0, 0),
            "nothing walked before the first call"
        );
        let _ = decode_payload(&put_declaring(ENC_JSON, body), &run, at);
        assert_eq!(
            run.rescans(),
            (1, body.len()),
            "one contradicting sample is one second scan, over its own bytes"
        );
        // And it ACCUMULATES, which is the whole point on a busy topic.
        let _ = decode_payload(&put_declaring(ENC_JSON, body), &run, at);
        assert_eq!(run.rescans(), (2, body.len() * 2));

        // PATH 1 — the publisher declared nothing. Id 0 returns `Agrees`
        // before the inspect call.
        let silent = Declarations::new(&map);
        let _ = decode_payload(&put_declaring(ENC_ZENOH_BYTES, body), &silent, at);
        assert_eq!(
            silent.rescans(),
            (0, 0),
            "silence is not disagreement, so nothing is re-walked"
        );

        // PATH 2 — the rule and the label agree.
        let mut agreeing = FormatMap::new();
        agreeing.declare("demo/**=json").expect("a keyexpr pattern");
        let agreed = Declarations::new(&agreeing);
        let _ = decode_payload(&put_declaring(ENC_JSON, body), &agreed, at);
        assert_eq!(agreed.rescans(), (0, 0), "an agreeing label costs nothing");

        // PATH 3 — a format that names no encodings opts out entirely.
        let acme = Proprietary;
        let mut opted = FormatMap::new();
        opted.insert("demo/**", &acme).expect("a keyexpr pattern");
        let out = Declarations::new(&opted);
        let _ = decode_payload(&put_declaring(ENC_JSON, body), &out, at);
        assert_eq!(
            out.rescans(),
            (0, 0),
            "the opt-out returns before the claim is weighed at all"
        );
    }

    /// ITEM 285 — A BINARY LABEL VETOES A RULE ON A CLAIM NOBODY CHECKED, AND
    /// THE PAGE NOW SAYS SO.
    ///
    /// # The defect
    ///
    /// R311y874 stopped the veto resting on an unchecked claim — for the
    /// declarations `payload::inspect` can judge. Its own carry named the
    /// residue: `inspect` refutes only what a shape says something about, so
    /// text and JSON. A `Shape::Binary` or unknown declaration comes back
    /// `Verdict::Opaque`, nothing contradicts it, and the veto stands with
    /// nothing behind it.
    ///
    /// `application/cdr` is inside that set, and it is what EVERY ROS 2
    /// publisher declares. Under a protobuf rule its traffic was withheld on
    /// the authority of a label this reader never weighed — and the verdict was
    /// indistinguishable from one where the label had been corroborated.
    ///
    /// # What changed, and what deliberately did not
    ///
    /// Not the outcome: withholding the decode is still a defensible default,
    /// and reversing it would be this crate believing the OPERATOR's claim
    /// instead of the publisher's, which is the same credulity facing the other
    /// way. What changed is that the verdict now carries whether anything
    /// measured the label.
    ///
    /// # The pairing is the test
    ///
    /// Both legs are the SAME shape — a declaration the rule refuses, bytes the
    /// rule would decode — and differ only in whether the declaration is
    /// checkable. A single leg would show a `false` that could equally be a
    /// field nothing ever sets.
    #[test]
    fn a_binary_label_vetoes_unchecked_and_a_text_one_does_not() {
        // Derived from the shipped table rather than transcribed, on the rule
        // `the_encoding_ids_this_file_names_are_the_ones_upstream_holds`
        // already applies to its neighbours.
        const ENC_CDR: u16 = 7;
        assert_eq!(
            wz_codecs::encoding_ids::ENCODING_ID_TO_STR[ENC_CDR as usize],
            "application/cdr",
            "the id this leg is about must still be the one ROS 2 declares"
        );

        let mut map = FormatMap::new();
        map.declare("demo/**=protobuf").expect("a keyexpr pattern");
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        let run = Declarations::new(&map);
        // Valid protobuf, so the RULE would have decoded these bytes happily.
        // What stops it either way is the label.
        let bytes: &[u8] = &[0x08, 0x2a];

        match decode_payload(&put_declaring(ENC_CDR, bytes), &run, at) {
            PayloadDecoding::EncodingMismatch {
                ref declared,
                checked,
                ..
            } => {
                assert_eq!(declared, "application/cdr");
                assert!(
                    !checked,
                    "`application/cdr` is binary: `inspect` returns Opaque, so \
                     nothing weighed this label and the veto is a default -- \
                     THIS IS ITEM 285"
                );
            }
            other => panic!("the label still vetoes; only its warrant changed: {other:?}"),
        }

        // THE PAIR. A JSON label over JSON bytes vetoes too, and there the
        // publisher WAS corroborated.
        match decode_payload(&put_declaring(ENC_JSON, br#"{"a":1}"#), &run, at) {
            PayloadDecoding::EncodingMismatch { checked, .. } => assert!(
                checked,
                "a text-shaped label over bytes that bear it out IS measured, \
                 so `false` above is a decision and not an unset field"
            ),
            other => panic!("{other:?}"),
        }

        // AND IT REACHES THE DOCUMENT, because a fact only a Rust caller can
        // read is not what this plane ships.
        let mut out = String::new();
        push_decoding(
            &decode_payload(&put_declaring(ENC_CDR, bytes), &run, at),
            &mut out,
        );
        assert!(
            out.contains("\"declaration_checked\":false"),
            "the C consumer hiding ROS 2 traffic behind a protobuf rule must be \
             able to see the veto was never measured: {out}"
        );
    }

    /// A THIRD-PARTY FORMAT: the shape this trait is an extension point FOR.
    ///
    /// Item 280 — it does NOT override `encodings()`, which is the whole
    /// subject. Every built-in names its own, so the default arm has users
    /// (anyone implementing this trait for a proprietary format) and, until
    /// Round 2023, no witness.
    ///
    /// The decoder is deliberately trivial and self-identifying: one field
    /// whose value is the byte count. What is under test is the CLAIM
    /// arbitration, not a parser.
    struct Proprietary;

    impl crate::payload::formats::PayloadFormat for Proprietary {
        fn name(&self) -> &str {
            "acme-telemetry"
        }
        fn decode(
            &self,
            payload: &[u8],
        ) -> Result<
            alloc::vec::Vec<crate::payload::formats::PayloadField>,
            crate::payload::formats::PayloadFormatError,
        > {
            Ok(vec![crate::payload::formats::PayloadField {
                path: String::from("len"),
                // `None` as a decoder returns it, which is the invariant
                // `PayloadField::name` states: a name comes from a
                // declaration, never from a decoder.
                name: None,
                value: alloc::format!("{} byte(s)", payload.len()),
                start: 0,
                end: payload.len(),
                typed: None,
                size: None,
            }])
        }
        // `encodings()` NOT overridden — see the struct doc.
    }

    /// ITEM 280 — A FORMAT THAT DECLINES TO NAME ITS ENCODINGS IS APPLIED
    /// WHATEVER THE PUBLISHER DECLARED.
    ///
    /// # The arm
    ///
    /// `judge_claim` returns `Claim::Agrees` the moment `encodings()` is
    /// `None`, before it looks at the declaration at all. That is the
    /// documented meaning — the opt-out restores the behaviour that existed
    /// before encodings were checked — and it is the arm a third-party format
    /// actually takes, because only a format that knows its own MIME names can
    /// name them.
    ///
    /// Nothing drove it. Every built-in overrides `encodings()`, so every
    /// existing test enters `judge_claim` past that line.
    ///
    /// # The three declarations, and why the third is not optional
    ///
    /// A publisher saying nothing (`zenoh/bytes`), one declaring a MIME the
    /// format has never heard of, and one declaring a MIME whose bytes ITSELF
    /// contradicts. The third is the discriminator: for a format that DOES name
    /// its encodings that case ends in `Claim::Refuted` and the rule still
    /// applies but the report says `despite_encoding`. For a format that
    /// declines, there is no claim to refute and no qualification to print —
    /// and a fix that routed the opt-out through `inspect` anyway would pass
    /// the first two legs and fail this one.
    #[test]
    fn a_format_that_names_no_encodings_is_applied_whatever_was_declared() {
        let acme = Proprietary;
        let mut map = FormatMap::new();
        map.insert("demo/**", &acme).expect("a keyexpr pattern");
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        let run = Declarations::new(&map);

        // JSON bytes, so the `ENC_JSON` leg is a declaration its own bytes
        // AGREE with — the case a naive opt-out is likeliest to get wrong by
        // deferring to `inspect` and finding nothing to refute.
        let body: &[u8] = b"{\"a\":1}";

        for (what, encoding) in [
            ("said nothing", ENC_ZENOH_BYTES),
            ("declared JSON, and meant it", ENC_JSON),
        ] {
            match decode_payload(&put_declaring(encoding, body), &run, at) {
                PayloadDecoding::Decoded {
                    ref fields,
                    ref despite_encoding,
                    ..
                } => {
                    assert_eq!(
                        fields.first().map(|f| f.value.as_str()),
                        Some("7 byte(s)"),
                        "{what}: the third-party format ran: {fields:?}"
                    );
                    assert_eq!(
                        despite_encoding.as_deref(),
                        None,
                        "{what}: a format that names no encodings has no claim \
                         to be acting DESPITE -- printing one would tell the \
                         reader this decode overrode something"
                    );
                }
                other => panic!("{what}: the rule must apply: {other:?}"),
            }
        }

        // THE DISCRIMINATOR. Bytes that are NOT JSON under a `application/json`
        // label: for a format that names its encodings this is
        // `Claim::Refuted` and the report says so. Here there is no claim, so
        // the decode is unqualified — same as the two legs above, which is
        // exactly the point.
        let protobuf: &[u8] = &[0x08, 0x2a];
        match decode_payload(&put_declaring(ENC_JSON, protobuf), &run, at) {
            PayloadDecoding::Decoded {
                ref fields,
                ref despite_encoding,
                ..
            } => {
                assert_eq!(fields.first().map(|f| f.value.as_str()), Some("2 byte(s)"));
                assert_eq!(
                    despite_encoding.as_deref(),
                    None,
                    "there is no claim here to be acting despite: the format \
                     declined to name encodings, so nothing was contradicted"
                );
            }
            other => panic!("the rule must apply here too: {other:?}"),
        }

        // THE CONTROL, and the reason this test is not just describing itself:
        // a format that DOES name its encodings reports the same declaration
        // differently. Without this leg, `despite_encoding == None` above could
        // mean the field is never populated by anything.
        //
        // ⚠ The pairing is the REFUTED one and not any mismatch. A format that
        // names its encodings meeting a declaration it does not accept has two
        // outcomes: `Claim::Refuted` when `inspect` can prove the label false —
        // which decodes, qualified — and `Claim::Vetoes` when it cannot, which
        // returns `EncodingMismatch` and decodes nothing. The first draft of
        // this control picked the second (JSON bytes labelled protobuf, which
        // `inspect` cannot refute because protobuf is opaque) and failed for a
        // reason that had nothing to do with item 280.
        let mut named = FormatMap::new();
        named
            .declare("demo/**=protobuf")
            .expect("a keyexpr pattern");
        let named_run = Declarations::new(&named);
        match decode_payload(&put_declaring(ENC_JSON, protobuf), &named_run, at) {
            PayloadDecoding::Decoded {
                ref despite_encoding,
                ..
            } => assert!(
                despite_encoding.is_some(),
                "a format that NAMES its encodings does qualify its decode, so \
                 `None` above is a decision and not an empty field"
            ),
            other => panic!("the control must decode: {other:?}"),
        }
    }

    /// R311y874 — A DECLARATION ITS OWN BYTES CONTRADICT DOES NOT GET TO VETO
    /// THE RULE.
    ///
    /// # The defect this closes was made by the round before it
    ///
    /// R311y873 taught the field layer to check the sender's claim, on this
    /// crate's own rule that a claim is checked before it is believed. It then
    /// BELIEVED the claim — the veto fired on the strength of a declaration
    /// nobody had checked against the bytes it labels, which is the very thing
    /// `payload::inspect` exists to do.
    ///
    /// So the case that matters is the one where BOTH are wrong at once and
    /// only one of them is the reader's: a publisher that declares
    /// `application/json` and ships protobuf. The operator's rule is RIGHT, the
    /// publisher's label is WRONG, and R311y873 answered by hiding the data on
    /// the authority of the label. `inspect` can prove that label false in one
    /// call, and a veto resting on a claim this reader can refute is not a
    /// check — it is the same credulity the round was written against, pointed
    /// the other way.
    ///
    /// Both arms, because either alone passes on a wrong build. Severing the
    /// credibility question reds the first; deleting the veto outright reds the
    /// second, which is R311y873's own case and must still refuse.
    #[test]
    fn a_declaration_its_own_bytes_refute_does_not_veto_the_rule() {
        let mut map = FormatMap::new();
        map.declare("demo/**=protobuf").expect("a keyexpr pattern");
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        // field 1, varint, value 42 — valid protobuf, and not JSON at byte 0.
        let protobuf: &[u8] = &[0x08, 0x2a];

        let mislabelled = put_declaring(ENC_JSON, protobuf);
        let run = Declarations::new(&map);
        match decode_payload(&mislabelled, &run, at) {
            PayloadDecoding::Decoded {
                ref fields,
                ref despite_encoding,
                ..
            } => {
                assert_eq!(fields.len(), 1, "the operator's rule was the right one");
                assert_eq!(
                    despite_encoding.as_deref(),
                    Some("application/json"),
                    "decoding over a publisher's label is not the same fact as \
                     decoding under one, and a reader must be told which"
                );
            }
            other => panic!("a refuted label must not hide the data: {other:?}"),
        }

        // The vehicle for the veto itself: a label the bytes AGREE with still
        // wins, because there the rule is the thing that is wrong.
        let honest = put_declaring(ENC_JSON, br#"{"a":1}"#);
        let run = Declarations::new(&map);
        assert_eq!(
            decode_payload(&honest, &run, at),
            PayloadDecoding::EncodingMismatch {
                keyexpr: String::from("demo/a"),
                rule: demo_rule(),
                format: String::from("protobuf"),
                declared: String::from("application/json"),
                // Round 2025 (item 285) — CHECKED, and this leg's own sentence
                // says why: "a publisher whose bytes MATCH ITS OWN LABEL is
                // believed". That match is the measurement, and until this
                // round the verdict could not distinguish it from a veto where
                // nothing matched anything.
                checked: true,
            },
            "a publisher whose bytes match its own label is believed"
        );
    }

    /// R311y875 — THE RUN COUNTS ITS MISBOUND RULES, keyed on WHO IS WRONG.
    ///
    /// # Why this is a separate question from `unused`
    ///
    /// `unused` answers the rule that bound NOTHING: the pattern missed every
    /// topic. There was no answer at all for the rule that bound the WRONG
    /// thing — the pattern hit, and the traffic under it says the mapping and
    /// the wire disagree. Until this round both of those findings existed only
    /// per message, in a listing whose whole purpose is to be bounded.
    ///
    /// # Why the fixture is one topic and one label
    ///
    /// Three samples on `demo/a`, all declaring `application/json` under one
    /// `protobuf` rule, differing ONLY in the bytes: two the label refutes and
    /// one it bears out. So the two rows differ in `wrong` alone, which is what
    /// proves the tally is keyed on the verdict — a build keyed on the triple
    /// that produced it reports a single row of 3. The two counts differ, so
    /// neither can pass by being hard-coded, and the order is asserted because
    /// "most samples first" is what puts the larger finding where a reader
    /// looks.
    #[test]
    fn the_run_counts_which_rules_bound_the_wrong_thing() {
        let mut map = FormatMap::new();
        map.declare("demo/**=protobuf").expect("a keyexpr pattern");
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        // field 1, varint, value 42 — valid protobuf, and not JSON at byte 0.
        let refutes: &[u8] = &[0x08, 0x2a];
        let bears_out: &[u8] = br#"{"a":1}"#;

        let run = Declarations::new(&map);
        assert!(
            run.misbindings().is_empty(),
            "a run that has walked nothing has met no misbinding"
        );
        for bytes in [refutes, bears_out, refutes] {
            decode_payload(&put_declaring(ENC_JSON, bytes), &run, at);
        }

        assert_eq!(
            run.misbindings(),
            vec![
                Misbinding {
                    keyexpr: String::from("demo/a"),
                    format: String::from("protobuf"),
                    declared: String::from("application/json"),
                    wrong: Misbound::Publisher,
                    // R2062 (item 478) — this caller named no endpoint, so
                    // neither verdict carries one and the rows read as before.
                    publisher: None,
                    samples: 2,
                    rule: demo_rule(),
                },
                Misbinding {
                    keyexpr: String::from("demo/a"),
                    format: String::from("protobuf"),
                    declared: String::from("application/json"),
                    wrong: Misbound::Rule,
                    publisher: None,
                    samples: 1,
                    rule: demo_rule(),
                },
            ],
            "two samples the label refutes are the PUBLISHER's finding and one \
             it bears out is the RULE's, counted apart and larger first"
        );

        // The ledger belongs to the RUN, on R311y726's rule for `unused`: a
        // second ledger over the same map has met nothing.
        assert!(
            Declarations::new(&map).misbindings().is_empty(),
            "a second run must not inherit the first run's findings"
        );
    }

    /// R2062 (open-debt item 478) — "Fix the publisher" NAMES WHICH ONE, and
    /// "Fix the rule" still does not.
    ///
    /// # The finding a reader could not act on
    ///
    /// R2034 built a deployment fixture with TWO publishers on `demo/a` and the
    /// analyzer rendered `PUBLISHER MISLABELLING -- 3 sample(s) on `demo/a`
    /// declare `application/json` ... Fix the publisher`. Which one? The row
    /// carried keyexpr, format, declared, verdict and a count, and no sender at
    /// all. And a topic with several publishers is not an edge case — it is the
    /// ordinary shape of pub/sub, which is what item 304 settled.
    ///
    /// # Why the publisher is not simply "part of the key"
    ///
    /// Item 478 warned against exactly that, and this test is the assertion of
    /// the warning: the two verdicts do not want the same identity.
    /// `MAPPING WRONG` ends "Fix the --payload-format rule" — the subject is a
    /// line the reader typed, the sender is noise, and keying on it would split
    /// one finding into one per publisher that all say the same thing. So the
    /// Publisher rows below are SPLIT by sender and the Rule row is not, from
    /// the same three samples.
    #[test]
    fn a_publisher_verdict_names_its_sender_and_a_rule_verdict_does_not() {
        let mut map = FormatMap::new();
        map.declare("demo/**=protobuf").expect("a keyexpr pattern");
        let spaces = KeyexprSpaces::new();
        let refutes: &[u8] = &[0x08, 0x2a];
        let bears_out: &[u8] = br#"{"a":1}"#;

        // Item 478's own fixture: one keyexpr, two senders.
        let from_2 = KeyexprAt::new(Direction::A, &spaces).published_by("10.0.0.2");
        let from_3 = KeyexprAt::new(Direction::A, &spaces).published_by("10.0.0.3");

        let run = Declarations::new(&map);
        decode_payload(&put_declaring(ENC_JSON, refutes), &run, from_2);
        decode_payload(&put_declaring(ENC_JSON, refutes), &run, from_3);
        // The RULE verdict, from a third sender, to show it does not split.
        decode_payload(&put_declaring(ENC_JSON, bears_out), &run, from_3);

        let found = run.misbindings();
        assert_eq!(
            found.len(),
            3,
            "two publisher rows, one per sender, and one rule row: {found:?}"
        );

        let publisher_rows: Vec<&Misbinding> = found
            .iter()
            .filter(|m| m.wrong == Misbound::Publisher)
            .collect();
        let senders: Vec<Option<&str>> = publisher_rows
            .iter()
            .map(|m| m.publisher.as_deref())
            .collect();
        assert_eq!(
            senders,
            vec![Some("10.0.0.2"), Some("10.0.0.3")],
            "each mislabelling is attributed to the endpoint that sent it"
        );

        let rule_rows: Vec<&Misbinding> =
            found.iter().filter(|m| m.wrong == Misbound::Rule).collect();
        assert_eq!(rule_rows.len(), 1, "the rule finding is ONE: {rule_rows:?}");
        assert_eq!(
            rule_rows[0].publisher, None,
            "a rule finding sends the reader to the rule, so naming a sender \
             would be noise and would fragment it"
        );

        // ── THE SENTENCE, which is what a reader actually gets ────────────
        let said = publisher_rows[0].sentence();
        assert!(
            said.contains("Fix the publisher at `10.0.0.2`"),
            "the instruction must name its subject: {said}"
        );
        assert!(
            !rule_rows[0].sentence().contains("10.0.0."),
            "and the rule sentence must not: {}",
            rule_rows[0].sentence()
        );
    }

    /// R311y926 (open-debt item 283) — THE `state` VOCABULARY IS TOTAL AND EACH
    /// WORD IS DISTINCT.
    ///
    /// The residue `PayloadDecoding::STATES`' own doc records: an author who
    /// points a new variant at an EXISTING index gets two variants rendering
    /// one word, and no compiler complains. Nothing asserted otherwise —
    /// `wz-capi-dissect` checks that the HEADER names every word, which says
    /// nothing about whether two variants share one.
    ///
    /// Asserted on the WALK rather than on a list, for the reason item 301
    /// settled a round earlier: a list is a second statement of the variant
    /// set, and a variant left out of it is not tested at all.
    #[test]
    fn every_decoding_state_has_its_own_word() {
        let all = PayloadDecoding::all();
        assert_eq!(
            all.len(),
            PayloadDecoding::STATES.len(),
            "every variant must have a word and every word a variant -- a walk \
             shorter than STATES means a variant is not linked into `next`"
        );
        let mut seen = BTreeSet::new();
        for decoding in &all {
            assert!(
                PayloadDecoding::STATES.contains(&decoding.state()),
                "{} names a word outside STATES",
                decoding.state()
            );
            assert!(
                seen.insert(decoding.state()),
                "two variants render the word `{}` -- an index was reused",
                decoding.state()
            );
        }
    }

    /// R311y875 — the `wrong` vocabulary is TOTAL and each word is distinct.
    ///
    /// `NAMES` is what `wz_dissect.h` documents in prose, and prose is the half
    /// no compiler holds.
    #[test]
    fn every_misbound_verdict_has_its_own_word() {
        // R311y925 (item 301) — WALKED, not written down. The list this opened
        // with was a second statement of the variant set, and a third variant
        // added without touching it was never visited by anything below.
        //
        // R311y926 (item 461) — what this asserts NARROWED, and deliberately.
        // It used to compare the walk against a hand-written `NAMES`, and that
        // comparison is gone because `NAMES` is gone: the list is now derived
        // from this same walk, so comparing them would be the walk agreeing
        // with itself. What was bought for it is worth more -- the chain is no
        // longer `cfg(test)`, so a variant missing an arm fails `cargo build`
        // rather than only a test build, which is exactly what item 461 asked
        // for.
        //
        // The claim left here is the one no compiler can make: two variants
        // must not SHARE a word. The other half of the old assertion moved to
        // `the_header_names_every_misbound_verdict`, which now iterates the
        // walk, so a new variant demands an entry in `wz_dissect.h` too.
        let all = Misbound::all();
        assert!(
            !all.is_empty(),
            "the walk visited no variant at all, so nothing below was measured"
        );
        let mut seen = BTreeSet::new();
        for verdict in all {
            assert!(
                seen.insert(verdict.name()),
                "{verdict:?} shares its word with another variant"
            );
        }
    }

    /// The vehicle, proved in the same round: the check must not cost the
    /// decode it guards.
    ///
    /// Two arms, and the second is the one that would break every capture
    /// already taken. `zenoh/bytes` is id 0 — what a publisher that set no
    /// encoding gets, which is the nanopb deployment this format exists for.
    /// Treating the DEFAULT as a contradiction would refuse the traffic the
    /// rule was written for, so silence is not a claim and does not veto.
    #[test]
    fn the_claim_the_rule_agrees_with_and_the_silence_that_is_no_claim_both_decode() {
        let mut map = FormatMap::new();
        map.declare("demo/**=protobuf").expect("a keyexpr pattern");
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        // field 1, varint, value 42.
        let body: &[u8] = &[0x08, 0x2a];

        for (encoding, why) in [
            (ENC_PROTOBUF, "the publisher's claim agrees with the rule"),
            (ENC_ZENOH_BYTES, "the publisher made no claim at all"),
        ] {
            let run = Declarations::new(&map);
            let decoded = decode_payload(&put_declaring(encoding, body), &run, at);
            match decoded {
                PayloadDecoding::Decoded { ref fields, .. } => {
                    assert_eq!(fields.len(), 1, "{why}: one field was sent");
                }
                other => panic!("{why}: expected a decode, got {other:?}"),
            }
        }
    }

    /// R311y856 — A DECLARATION THAT BOUND NOTHING IS STILL REPORTED, and the
    /// ledger belongs to the RUN rather than to the map.
    ///
    /// Both halves, because either alone passes on a wrong build. A ledger that
    /// recorded nothing would report both rules unused and look right on the
    /// first assertion's sibling; a ledger that lived on the map would report
    /// the second run's `other/b` correctly and quietly carry the first run's
    /// mark for `demo/a` — which is precisely the defect R311y726 moved this
    /// type out of `FormatMap` to end, and the reason a map must be consultable
    /// twice as if it were fresh.
    #[test]
    fn a_declaration_that_binds_nothing_is_still_reported() {
        let mut map = FormatMap::new();
        map.declare("demo/a=protobuf").expect("a literal pattern");
        map.declare("other/b=protobuf").expect("a literal pattern");

        let run = Declarations::new(&map);
        assert!(run.for_keyexpr("demo/a").is_some(), "the rule covers it");
        let left = run.unused();
        let unused: Vec<&str> = left.iter().map(|d| d.text.as_str()).collect();
        // R311y884 — `other/b=protobuf`, which is the line `declare` was given
        // three statements above. It used to read `other/b`: the ledger dropped
        // the half after the `=`, so the reported declaration was not one the
        // reader could have written (open-debt item 235).
        assert_eq!(
            unused,
            vec!["other/b=protobuf"],
            "the rule that met no traffic is the one a reader must be told about"
        );

        // The SAME map, a second run: nothing has applied yet.
        let fresh = Declarations::new(&map);
        assert_eq!(
            fresh.unused().len(),
            2,
            "a map is configuration and does not remember a previous walk"
        );
    }

    /// Round 2031 (item 300) — THE RUN COUNTS ITS REFUSALS, keyed on the claim
    /// the decoder ran under.
    ///
    /// # The harm this round measured before changing anything
    ///
    /// A probe drove all three arms and asserted what the plane said: for the
    /// first two, `misbindings()` was EMPTY — a decode that ran and failed
    /// reached nothing at all — and for the third the publisher's label was
    /// tallied while the refusal beside it was dropped on the floor. So a
    /// reader of that capture was told "the publisher is mislabelling" and was
    /// never told the rule had not read the bytes either. That probe passed,
    /// which is what made it a harm and not a hypothesis.
    ///
    /// # Why all three arms and not just the one the item names
    ///
    /// Item 300 is about the CORROBORATED arm, where the operator and the
    /// publisher agree and the reader's capture is genuinely the thing to look
    /// at. It is only distinguishable if the other two exist beside it: a plane
    /// that lumped "both agreed" together with "nobody claimed anything" would
    /// send a reader to their capture over traffic whose rule is a guess.
    ///
    /// Each arm is a separate leg with its own traffic, so no arm can pass by
    /// another arm's work — the class this session has paid for four times.
    #[test]
    fn the_run_counts_the_rules_it_applied_and_that_refused() {
        let mut map = FormatMap::new();
        map.declare("demo/**=json").expect("a keyexpr pattern");
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);

        // CORROBORATED: the publisher declares this decoder's own encoding and
        // the bytes are still not it. TWICE, so the count cannot pass by being
        // hard-coded to the one-sample answer.
        let run = Declarations::new(&map);
        let truncated = put_declaring(ENC_JSON, br#"{"a":"#);
        for _ in 0..2 {
            let seen = decode_payload(&truncated, &run, at);
            assert!(
                matches!(seen, PayloadDecoding::Refused { .. }),
                "the bytes are not JSON: {seen:?}"
            );
        }
        assert!(
            run.misbindings().is_empty(),
            "nothing is MISBOUND here -- neither side was caught out by the \
             other, which is why this is a third finding and not a third word \
             in that vocabulary"
        );
        let found = run.refusals();
        assert_eq!(found.len(), 1, "one topic, one rule, one claim: {found:?}");
        assert_eq!(found[0].under, RefusedUnder::Corroborated);
        assert_eq!(found[0].samples, 2, "both samples: {found:?}");
        assert_eq!(found[0].keyexpr, "demo/a");
        assert_eq!(found[0].format, "json");
        assert!(
            !found[0].example.is_empty(),
            "and ONE reason rides along: {found:?}"
        );
        assert!(
            found[0].sentence().contains("look at the capture"),
            "this arm's whole value is where it sends a reader: {}",
            found[0].sentence()
        );

        // UNCLAIMED: id 0 is a publisher saying nothing, so the rule is the
        // only claim there is and the traffic contradicts it.
        let run = Declarations::new(&map);
        let bare = put_declaring(ENC_ZENOH_BYTES, br#"{"a":"#);
        let seen = decode_payload(&bare, &run, at);
        assert!(
            matches!(seen, PayloadDecoding::Refused { .. }),
            "the bytes are not JSON: {seen:?}"
        );
        let found = run.refusals();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            found[0].under,
            RefusedUnder::Unclaimed,
            "`zenoh/bytes` is SILENCE, not corroboration -- a build that read \
             the benefit of the doubt as evidence would send this reader to \
             their capture over a rule that is only a guess: {found:?}"
        );
        assert!(
            found[0].sentence().contains("--payload-format"),
            "and this arm names the flag instead: {}",
            found[0].sentence()
        );

        // REFUTED: the label says text, its own bytes refute that, the rule is
        // applied over the label -- and refuses too.
        let run = Declarations::new(&map);
        let both_wrong = put_declaring(ENC_TEXT_PLAIN, &[0xFF, 0xFE]);
        let seen = decode_payload(&both_wrong, &run, at);
        assert!(
            matches!(seen, PayloadDecoding::Refused { .. }),
            "neither claim reads these bytes: {seen:?}"
        );
        assert_eq!(
            run.misbindings().len(),
            1,
            "the label is still a misbinding: {seen:?}"
        );
        let found = run.refusals();
        assert_eq!(
            found.len(),
            1,
            "AND the refusal beside it is a finding of its own -- this is the \
             asymmetry item 300 names: {found:?}"
        );
        assert_eq!(found[0].under, RefusedUnder::Refuted);
        assert!(
            found[0].sentence().contains("both wrong"),
            "so the sentence says both: {}",
            found[0].sentence()
        );

        // A map is configuration: a second run over it remembers nothing.
        let fresh = Declarations::new(&map);
        assert!(fresh.refusals().is_empty());
    }

    /// Round 2032 (item 302) — THE PLANE IS BOUNDED BY THE DEPLOYMENT, NOT BY
    /// THE CAPTURE, which is what makes its prose affordable.
    ///
    /// # The measurement this holds in place
    ///
    /// Item 302 asked what the `note` costs and answered "unmeasured". It was
    /// measured this round, on realistic rows: a misbinding row is 326 bytes
    /// with 206 of them prose, a refusal row is 400 with 253 — so the sentence
    /// is roughly 1.7x the machine fields it repeats, and the item's "twice the
    /// bytes" is if anything an understatement. The refusal's `example` is
    /// carried verbatim TWICE, once as a field and once inside its own
    /// sentence.
    ///
    /// That price is paid on purpose: a consumer that only forwards findings
    /// must not have to compose prose, and the `note` key cannot be withdrawn
    /// from an ABI whose contract permits ADDED keys and nothing else. What
    /// makes it affordable is not the ratio but the DENOMINATOR — the plane
    /// holds one row per (topic, rule, verdict), while the `fields` listing
    /// beside it holds one per message. The plane is the small half by
    /// construction, and stays small on exactly the capture it exists for.
    ///
    /// # What this gate actually catches
    ///
    /// A finding keyed on something PER-SAMPLE. This round nearly shipped one:
    /// the obvious key for a refusal includes the decoder's reason, and a
    /// scanner's reason carries a byte offset, so `demo/a` refusing 10,000
    /// samples at 10,000 offsets would have rendered 10,000 rows — the very
    /// shape this plane exists to collapse, at 400 bytes and 63% prose each.
    /// That was avoided by hand and nothing held it. Now something does: ten
    /// times the traffic on one topic must still be ONE row, and the document
    /// may grow only by the digits of the count.
    #[test]
    fn ten_times_the_traffic_is_the_same_finding_and_almost_the_same_bytes() {
        let mut map = FormatMap::new();
        map.declare("demo/**=json").expect("a keyexpr pattern");
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        // One topic, one rule, and BOTH tallies populated so neither can pass
        // by being empty. Truncated JSON under a JSON label is applied and
        // refuses; a `application/protobuf` label under the same JSON rule is
        // a contradiction the bytes cannot refute (binary shapes come back
        // `Opaque`), so it vetoes and is tallied as a misbinding instead.
        //
        // ⚠ AND THE REFUSING SAMPLES ARE NOT IDENTICAL. The first draft sent
        // one payload ten times, which made the per-sample mutation below
        // SURVIVE: a key that carries the decoder's reason cannot fragment
        // when every sample fails at the same byte. A busy topic does not look
        // like that, so each document is truncated one byte further along and
        // the reasons really differ.
        let misbinds = put_declaring(ENC_PROTOBUF, &[0x08, 0x2a]);
        let truncated = |i: usize| {
            let mut doc = alloc::vec::Vec::from(&b"{\""[..]);
            doc.resize(doc.len() + i + 1, b'a');
            doc.extend_from_slice(b"\":");
            doc
        };

        let render = |samples: usize| {
            let run = Declarations::new(&map);
            for i in 0..samples {
                let refuses = put_declaring(ENC_JSON, &truncated(i));
                decode_payload(&refuses, &run, at);
                decode_payload(&misbinds, &run, at);
            }
            let mut out = String::new();
            push_misbindings(Some(&run), &mut out);
            (run.misbindings().len() + run.refusals().len(), out)
        };

        let (rows_1, small) = render(1);
        let (rows_10, large) = render(10);
        // ANTI-VACUITY: there is something to be bounded. Without this the two
        // equalities below are true of a plane that found nothing at all.
        assert_eq!(rows_1, 2, "one misbinding and one refusal: {small}");
        assert_eq!(
            rows_10, rows_1,
            "ten times the traffic on one topic is the SAME finding -- a key \
             that carried anything per-sample would render ten times the rows \
             here, at 400 bytes and 63% prose each: {large}"
        );
        // AND THE BYTES SAY SO TOO, which the row count alone does not: a row
        // that grew a per-sample LIST would keep the count at 2 and blow the
        // document up anyway.
        let grew = large.len() - small.len();
        assert!(
            grew <= 4 * rows_1,
            "the plane may grow only by the digits of its counts ({} -> {} is \
             +{grew} for {rows_1} row(s)): {large}",
            small.len(),
            large.len()
        );
        // And the counts really did move, so the two documents are not the
        // same document by accident.
        assert!(
            small.contains("\"samples\":1") && large.contains("\"samples\":10"),
            "the tally must have counted: {small} / {large}"
        );
    }

    /// Round 2031 (item 300) — EVERY refusal word is distinct, and the walk
    /// visits every arm without a list to keep true.
    ///
    /// [`Misbound`]'s own gate, on the vocabulary introduced this round rather
    /// than after a prose copy of it has drifted — R311y926's lesson applied
    /// forwards: an arm added later that reuses another arm's word compiles and
    /// ships, and only a distinctness test catches it.
    #[test]
    fn every_refusal_claim_has_its_own_word() {
        let words = RefusedUnder::names();
        assert_eq!(words.len(), 3, "the walk visits every arm: {words:?}");
        let unique: alloc::collections::BTreeSet<_> = words.iter().collect();
        assert_eq!(
            unique.len(),
            words.len(),
            "two claims sharing a word makes a C consumer's branch silently \
             wrong on real traffic: {words:?}"
        );
    }

    /// R311y856 — the emit is TOTAL over the type, including the state a caller
    /// is expected to skip.
    ///
    /// `NoRules` renders rather than panicking: an `unreachable!` here would
    /// turn a caller's ordering mistake into a panic inside a library a C
    /// consumer links, which is a worse failure than an odd-looking document.
    #[test]
    fn every_state_renders_and_none_of_them_panics() {
        let states = [
            PayloadDecoding::NoRules,
            PayloadDecoding::NoPayload,
            PayloadDecoding::KeyexprUnresolved,
            PayloadDecoding::NoRule(String::from("demo/\"quoted\"")),
            PayloadDecoding::Refused {
                keyexpr: String::from("demo/a"),
                rule: demo_rule(),
                format: String::from("protobuf"),
                why: String::from("these bytes are not this format"),
                chosen_by: ChosenBy::Rule,
                encoding_schema: None,
            },
            PayloadDecoding::EncodingMismatch {
                keyexpr: String::from("demo/\"quoted\""),
                rule: demo_rule(),
                format: String::from("protobuf"),
                declared: String::from("application/json"),
                checked: true,
            },
        ];
        for state in &states {
            let mut out = String::new();
            push_decoding(state, &mut out);
            assert!(
                out.starts_with("{\"state\":\"") && out.ends_with('}'),
                "every state renders one object: {out}"
            );
        }
        // And the keyexpr is ESCAPED rather than pasted: it is text off the
        // wire, and a quote in it would end the JSON string early.
        let mut out = String::new();
        push_decoding(&states[3], &mut out);
        assert!(
            out.contains(r#""demo/\"quoted\"""#),
            "a keyexpr carrying a quote must be escaped: {out}"
        );
    }

    /// The `matched_rule` a decode of `demo/a` under `rules`, one rule per
    /// line of `rules`, reports; `None` for a state that carries none.
    fn rule_that_won(rules: &str, encoding_id: u16, bytes: &[u8]) -> Option<MatchedRule> {
        let mut map = FormatMap::new();
        map.declare_all(rules).expect("rules that install");
        let run = Declarations::new(&map);
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        match decode_payload(&put_declaring(encoding_id, bytes), &run, at) {
            PayloadDecoding::Decoded { rule, .. }
            | PayloadDecoding::Refused { rule, .. }
            | PayloadDecoding::EncodingMismatch { rule, .. } => Some(rule),
            _ => None,
        }
    }

    /// THE ROW SAYS WHICH RULE WON, and the order the rules were declared in
    /// decides it.
    ///
    /// Two overlapping rules of ONE format gave byte-identical rows in either
    /// order, so a consumer could not tell which had decided a row. Here the pair
    /// sits behind an unrelated rule so neither index is 0 by accident, and is
    /// declared in both orders: the decoded fields are the same, which is the
    /// consumer's observation, and the rule is not, which is the fix.
    #[test]
    fn overlapping_rules_of_one_format_are_told_apart_by_the_rule_that_won() {
        let bytes = [0x08, 0x2a];
        let wide_first = "other/**=protobuf\ndemo/**=protobuf\ndemo/a=protobuf";
        let exact_first = "other/**=protobuf\ndemo/a=protobuf\ndemo/**=protobuf";
        assert_eq!(
            rule_that_won(wide_first, ENC_PROTOBUF, &bytes),
            Some(MatchedRule {
                index: 1,
                pattern: String::from("demo/**")
            }),
            "the wide rule was declared first, so it wins, and it is the SECOND rule"
        );
        assert_eq!(
            rule_that_won(exact_first, ENC_PROTOBUF, &bytes),
            Some(MatchedRule {
                index: 1,
                pattern: String::from("demo/a")
            }),
            "reversed, the exact rule wins and is also the second rule"
        );
        // The observation that made the field necessary: nothing else differs.
        let render = |rules: &str| {
            let mut map = FormatMap::new();
            map.declare_all(rules).expect("rules that install");
            let run = Declarations::new(&map);
            let spaces = KeyexprSpaces::new();
            let at = KeyexprAt::new(Direction::A, &spaces);
            match decode_payload(&put_declaring(ENC_PROTOBUF, &bytes), &run, at) {
                PayloadDecoding::Decoded { fields, format, .. } => (format, fields),
                other => panic!("expected a decode: {other:?}"),
            }
        };
        assert_eq!(
            render(wide_first),
            render(exact_first),
            "the two orders decode alike -- only the rule tells them apart"
        );
    }

    /// The rule that won is the one that decoded: the ledger of what was used
    /// marks the SAME rule the row names, and the one behind it stays unused.
    #[test]
    fn the_rule_a_row_names_is_the_rule_the_ledger_marks_used() {
        let mut map = FormatMap::new();
        map.declare_all("demo/**=protobuf\ndemo/a=protobuf")
            .expect("rules that install");
        let run = Declarations::new(&map);
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        let got = decode_payload(&put_declaring(ENC_PROTOBUF, &[0x08, 0x2a]), &run, at);
        let PayloadDecoding::Decoded { rule, .. } = got else {
            panic!("expected a decode: {got:?}");
        };
        assert_eq!((rule.index, rule.pattern.as_str()), (0, "demo/**"));
        let unused: Vec<String> = run.unused().into_iter().map(|d| d.text).collect();
        assert_eq!(
            unused,
            ["demo/a=protobuf"],
            "the shadowed rule is the one this run never applied"
        );
    }

    /// A finding names the rule it blames, and it is the rule the rows name.
    ///
    /// The tallies key on (topic, format, label), so the rule rides in the
    /// value. It cannot split a finding, since a rule is a function of the topic;
    /// what it adds is which of several overlapping rules to go and fix.
    #[test]
    fn a_finding_names_the_rule_the_rows_name() {
        let rules = "other/**=json\ndemo/**=protobuf";
        let mut map = FormatMap::new();
        map.declare_all(rules).expect("rules that install");
        let run = Declarations::new(&map);
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);

        // A JSON publisher under the protobuf rule: the label vetoes the rule.
        let vetoed = decode_payload(&put_declaring(ENC_JSON, br#"{"a":1}"#), &run, at);
        let PayloadDecoding::EncodingMismatch { rule: row, .. } = vetoed else {
            panic!("expected a veto: {vetoed:?}");
        };
        let found = run.misbindings();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].rule, row, "the finding blames the row's rule");
        assert_eq!((row.index, row.pattern.as_str()), (1, "demo/**"));
        let mut json = String::new();
        push_misbinding(&found[0], &mut json);
        assert!(
            json.contains(r#""matched_rule":{"index":1,"pattern":"demo/**"}"#),
            "the finding carries it as the rows do: {json}"
        );

        // A rule whose decoder refuses: the JSON rule over bytes that are not.
        let rules = "other/**=protobuf\ndemo/**=json";
        let mut map = FormatMap::new();
        map.declare_all(rules).expect("rules that install");
        let run = Declarations::new(&map);
        let refused = decode_payload(&put_declaring(ENC_ZENOH_BYTES, b"not json"), &run, at);
        let PayloadDecoding::Refused { rule: row, .. } = refused else {
            panic!("expected a refusal: {refused:?}");
        };
        let found = run.refusals();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].rule, row);
        assert_eq!((row.index, row.pattern.as_str()), (1, "demo/**"));
        let mut json = String::new();
        push_refusal(&found[0], &mut json);
        assert!(
            json.contains(r#""matched_rule":{"index":1,"pattern":"demo/**"}"#),
            "{json}"
        );
    }

    /// `matched_rule` is carried by the five states that asked the rules, as an
    /// object in four and as `null` in `no_rule`, and by no other.
    /// `segment_piece` asked them too: its rule is the segment rule that
    /// covered the key.
    #[test]
    fn matched_rule_is_carried_by_exactly_the_states_that_asked_the_rules() {
        for state in PayloadDecoding::all() {
            let mut out = String::new();
            push_decoding(&state, &mut out);
            let asked = matches!(
                state.state(),
                "decoded" | "refused" | "encoding_mismatch" | "no_rule" | "segment_piece"
            );
            assert_eq!(
                out.contains("\"matched_rule\":"),
                asked,
                "{}: {out}",
                state.state()
            );
            if state.state() == "no_rule" {
                assert!(out.contains("\"matched_rule\":null"), "{out}");
            } else if asked {
                assert!(out.contains("\"matched_rule\":{\"index\":0"), "{out}");
            }
        }
    }

    /// A payload with a message inside a message, a repeated one, and a map
    /// entry: `1` a varint, `3` a message holding a varint `1` and a message `2`
    /// of two varints, `3` again with one varint, and `4` a map entry (key
    /// string, value varint) as protobuf spells a `map<string, int32>`.
    ///
    /// Tags are `field << 3 | 2` for a length-delimited field: `3` is `0x1a`,
    /// `2` is `0x12`, `4` is `0x22`. The protobuf reader is schemaless and knows
    /// no maps: an entry is just the repeated message it is encoded as.
    const NESTED: [u8; 29] = [
        0x08, 0x07, // 1: varint 7
        0x1a, 0x08, // 3: message, 8 bytes
        0x08, 0x01, //   3.1: varint 1
        0x12, 0x04, //   3.2: message, 4 bytes
        0x08, 0x05, //     3.2.1: varint 5
        0x10, 0x06, //     3.2.2: varint 6
        0x1a, 0x02, // 3 again: message, 2 bytes
        0x08, 0x09, //   3.1: varint 9
        0x22, 0x05, // 4: a map entry, 5 bytes
        0x0a, 0x01, 0x6b, //   4.1: the key "k"
        0x10, 0x03, //   4.2: the value 3
        0x2a, 0x04, // 5: message, 4 bytes
        0x1a, 0x02, //   5.3: message, 2 bytes
        0x08, 0x01, //     5.3.1: varint 1
    ];

    /// NESTED PATHS CARRY THEIR DEPTH AND THEIR PARENT, and the consumer never
    /// reads the path grammar to get either.
    ///
    /// The consumer could only test a flat repeated field (`15` thousands of
    /// times) and so never saw `3.2`. This pins the triple for every row of a
    /// payload that nests three deep, repeats a message, and carries a map entry.
    #[test]
    fn nested_fields_report_their_depth_and_their_parent() {
        let mut map = FormatMap::new();
        map.declare("demo/**=protobuf").expect("a rule");
        let run = Declarations::new(&map);
        let spaces = KeyexprSpaces::new();
        let at = KeyexprAt::new(Direction::A, &spaces);
        let got = decode_payload(&put_declaring(ENC_PROTOBUF, &NESTED), &run, at);
        let PayloadDecoding::Decoded { fields, .. } = &got else {
            panic!("expected a decode: {got:?}");
        };
        let mut json = String::new();
        push_decoding(&got, &mut json);
        let seen: Vec<(&str, usize, Option<&str>)> = fields
            .iter()
            .map(|f| (f.path.as_str(), path_depth(&f.path), path_parent(&f.path)))
            .collect();
        assert_eq!(
            seen,
            [
                ("1", 0, None),
                ("3", 0, None),
                ("3.1", 1, Some("3")),
                ("3.2", 1, Some("3")),
                ("3.2.1", 2, Some("3.2")),
                ("3.2.2", 2, Some("3.2")),
                ("3", 0, None),
                ("3.1", 1, Some("3")),
                ("4", 0, None),
                ("4.1", 1, Some("4")),
                ("4.2", 1, Some("4")),
                ("5", 0, None),
                ("5.3", 1, Some("5")),
                ("5.3.1", 2, Some("5.3")),
            ]
        );
        // And the same two cells are in the DOCUMENT, in the entry's own object.
        assert!(
            json.contains(
                r#"{"path":"3.2.1","name":null,"value":"varint 5","start":8,"end":10,"depth":2,"parent":"3.2","type":null,"typed_value":null,"enum_number":null}"#
            ),
            "{json}"
        );
        assert!(
            json.contains(
                r#"{"path":"1","name":null,"value":"varint 7","start":0,"end":2,"depth":0,"parent":null,"type":null,"typed_value":null,"enum_number":null}"#
            ),
            "{json}"
        );
    }

    /// Every field's parent is a row that comes BEFORE it, one level up, for
    /// every shipped decoder -- so the pair is a tree and not two numbers.
    ///
    /// The JSON and CBOR walks write a dotted KEY with a `\` before the dot, and
    /// reading the separator without that quoting would put `a.b` two levels deep.
    /// Both are walked here with a key that carries a dot and a backslash.
    #[test]
    fn path_depth_and_parent_hold_for_real_json_and_cbor_walks() {
        use crate::payload::formats::builtin;

        // {"a.b": {"c": [1, 2]}, "d\\e": 1}
        let json = br#"{"a.b":{"c":[1,2]},"d\\e":1}"#;
        // {"a.b": [1], "x": {"y": 2}}
        let cbor: [u8; 13] = [
            0xa2, // map(2)
            0x63, b'a', b'.', b'b', // "a.b"
            0x81, 0x01, // [1]
            0x61, b'x', // "x"
            0xa1, 0x61, b'y', 0x02, // {"y": 2}
        ];

        for (name, bytes) in [("json", &json[..]), ("cbor", &cbor[..])] {
            let fields = builtin(name)
                .expect("a shipped format")
                .decode(bytes)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(fields.len() >= 5, "{name}: {fields:?}");
            for (at, f) in fields.iter().enumerate() {
                let depth = path_depth(&f.path);
                match path_parent(&f.path) {
                    None => assert_eq!(depth, 0, "{name} {:?}", f.path),
                    Some(parent) => {
                        let up = fields[..at]
                            .iter()
                            .rev()
                            .find(|p| p.path == parent)
                            .unwrap_or_else(|| {
                                panic!("{name}: {:?} has no parent row {parent:?}", f.path)
                            });
                        assert_eq!(depth, path_depth(&up.path) + 1, "{name} {:?}", f.path);
                    }
                }
            }
        }

        // The dotted key specifically: one level under the document, not two.
        let fields = builtin("json").unwrap().decode(&json[..]).unwrap();
        let dotted = fields
            .iter()
            .find(|f| f.path.ends_with("a\\.b"))
            .expect("the dotted key's row");
        assert_eq!(path_depth(&dotted.path), 1, "{:?}", dotted.path);
        assert_eq!(path_parent(&dotted.path), Some("$"), "{:?}", dotted.path);
    }

    /// The slot a message reports is the one the field finders already use.
    #[test]
    fn a_payload_slot_is_the_bytes_the_decode_would_read() {
        let put = put_declaring(ENC_JSON, br#"{"a":1}"#);
        let slot = payload_slot(&put).expect("a Put has a payload slot");
        assert_eq!(slot.encoding.as_deref(), Some("application/json"));
        assert!(!slot.shm_descriptor());
        assert_eq!(slot.span_of, SlotSpan::Payload);
        let leaf = subtree_payload_bytes(&put).expect("the payload leaf");
        assert_eq!((slot.start, slot.end), (leaf.span.start, leaf.span.end));
        let none = payload_slot(&Field {
            name: "msg_del".into(),
            span: wz_session_core::dissect::Span { start: 0, end: 1 },
            value: FieldValue::Nested(vec![]),
        });
        assert_eq!(none, None, "a message with no payload slot has none");
        let shm = payload_slot(&put_with_shm_descriptor(ENC_JSON, 24)).expect("a descriptor");
        assert!(shm.shm_descriptor());
        assert_eq!(shm.span_of, SlotSpan::ShmDescriptor);
        assert_eq!((shm.start, shm.end), (0, 24));
    }

    /// A sliced payload with no SHM slice is spanned by its `slices` group,
    /// and says so: the range covers each slice's kind and length as well as
    /// its bytes, so it must not read as the payload's bytes.
    #[test]
    fn a_sliced_payload_without_a_descriptor_says_its_range_is_the_slices() {
        use wz_session_core::dissect::Span;
        let leaf = |name: &'static str, start, end, value| Field {
            name: name.into(),
            span: Span { start, end },
            value,
        };
        let entry = leaf(
            "slice_entry",
            1,
            6,
            FieldValue::Nested(vec![
                leaf("kind", 1, 2, FieldValue::Uint(0)),
                leaf("len", 2, 3, FieldValue::Uint(3)),
                leaf("bytes", 3, 6, FieldValue::Bytes(vec![1, 2, 3])),
            ]),
        );
        let put = leaf(
            "Put",
            0,
            6,
            FieldValue::Nested(vec![
                leaf("slice_count", 0, 1, FieldValue::Uint(1)),
                leaf("slices", 1, 6, FieldValue::Nested(vec![entry])),
            ]),
        );
        let slot = payload_slot(&put).expect("a sliced payload has a slot");
        assert_eq!(slot.span_of, SlotSpan::Slices);
        assert_eq!((slot.start, slot.end), (1, 6));
        assert!(!slot.shm_descriptor());
        let words: Vec<_> = SlotSpan::ALL.iter().map(|s| s.word()).collect();
        assert_eq!(words, ["payload", "slices", "shm_descriptor"]);
    }
}
