// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The end-to-end judge on the PAYLOAD PLANE: the one place a published
//! sample's frame is judged, which a selector's `e2e` terms and the field
//! document's `e2e` block both read.
//!
//! # Why the plane judges, and in capture order
//!
//! A selector's verdict on a `Push` is the payload plane's
//! ([`crate::payload::PayloadFold`]), and a frame's verdict is a fact about the
//! frames of its slot BEFORE it ([`crate::e2e_slots`]). So the plane judges
//! every sample a profile rule covers as it walks, in the order it walks:
//! capture order over the whole capture, the order the frames reached the tap.
//! A slot whose frames are spread over two flows (one sender and key over two
//! connections, or a slot that pools its senders over two connections) is
//! therefore judged in the order a receiver meeting them would judge them, and
//! not one flow and then the other.
//!
//! # One judgement, read by every document
//!
//! The judge keeps what it made of each sample ([`Judged`]) by the record that
//! carried it: its list, its row's produced-index and its place in the row's
//! batch ([`E2eJudgements`]). That key is the record's own coordinate, the one
//! the exchange plane and the field document already pair a record by, so a
//! reader finds the judgement of a record it is writing without a counter of
//! its own. The field document writes its block from the outcome kept there;
//! a selector reads the words. A live handle keeps one judge per declaration
//! text (`E2eMemory`) and hands its judgements to both; a document read once
//! makes its own over the whole capture (`judge_capture`).
//!
//! # The rules are copied, and kept with the fold
//!
//! A fold is kept between calls, and the declarations a call reads are text of
//! that call. The plane therefore keeps an owned copy of what judging needs
//! ([`JudgingRules`]): every rule's pattern in the order a key is tried, with
//! the profile of each profile rule, and the segment rules. The rule a key
//! falls to is found by the same list the declarations find it by
//! ([`crate::rule_list::RuleList`]), so the copy cannot win a key for another
//! rule.
//!
//! # A piece first, then a frame
//!
//! As the field document reads a payload: a payload a segment rule's profile
//! recognises is a piece of a message and never a frame. A piece that completes
//! its message hands the joined message to the judge under the key, at the
//! piece's instant; a piece that completes none carries no frame, and reads
//! `none`.
//!
//! # A reply as the field document reads it
//!
//! A `Reply` carrying a `put` is read too, by the rule its own key falls to:
//! its pieces join a stream of their own per query, its frame's CRC and length
//! are judged and its counter and timeout are not (they read `unjudged`, the
//! block's `unjudged_reason` `reply`), and no slot moves for it. A query's
//! `ResponseFinal` lets go of its reply streams (`E2eJudging::close`).
//!
//! # A message of a transfer, read the same way
//!
//! A sample under a key bound to a channel of a transfer protocol is read by
//! the transfers met before it ([`crate::transfer_ledger`]), here because it is
//! the same kind of fact: one of capture order, judged once and read by every
//! document. A piece of a transfer is no frame. The one that completes its
//! message hands that message to the judge, under the key the message is read
//! under, at the piece's instant.

use alloc::boxed::Box;
use alloc::collections::BTreeSet;
#[cfg(feature = "dissect")]
use alloc::string::String;
use alloc::sync::Arc;
#[cfg(feature = "dissect")]
use alloc::vec::Vec;

use crate::overlay_map::OverlayMap;

use crate::e2e_profile::Profile;
use crate::e2e_slots::{
    read_unjudged, Outcome, Reception, SlotLedger, Unjudged, UNREADABLE_PAYLOAD,
};
use crate::e2e_words::E2eWords;
use crate::list_moves::ListMoves;
use crate::payload::formats::{first_segment_covering, SegmentKey, TransferBinding};
use crate::rule_list::RuleList;
use crate::segment_chain::{Carrier, KeyRef, SegmentLedger};
use crate::segment_profile::SegmentProfile;
use crate::transfer_ledger::{self, TransferLedger, TransferMessage};
use record_key::RecordKey;

/// The key a judgement is kept under.
pub(crate) mod record_key {
    use core::cmp::Ordering;

    /// The record that carried a sample: its list, its row's produced-index and
    /// its place in the row's batch, ordered in that order, so the records of a
    /// list are one run of keys and its oldest rows begin it.
    ///
    /// The parts are private to this module: whoever holds keys can only
    /// compare them, so a test that counts the comparisons counts every entry
    /// the judgements look at, whichever way they look.
    #[derive(Debug, Clone, Copy)]
    pub(crate) struct RecordKey {
        list: usize,
        produced: u64,
        record: u32,
    }

    impl RecordKey {
        pub(super) const fn new(list: usize, produced: u64, record: u32) -> Self {
            Self {
                list,
                produced,
                record,
            }
        }

        /// The key of the same record, its list where `moves` says it stands.
        pub(super) fn relisted(self, moves: &crate::list_moves::ListMoves) -> Self {
            Self {
                list: moves.list(self.list),
                ..self
            }
        }
    }

    impl Ord for RecordKey {
        fn cmp(&self, other: &Self) -> Ordering {
            #[cfg(all(test, feature = "dissect"))]
            compared::one_more();
            (self.list, self.produced, self.record).cmp(&(other.list, other.produced, other.record))
        }
    }

    impl PartialOrd for RecordKey {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }

    impl PartialEq for RecordKey {
        fn eq(&self, other: &Self) -> bool {
            self.cmp(other) == Ordering::Equal
        }
    }

    impl Eq for RecordKey {}

    /// How many keys this thread has compared.
    #[cfg(all(test, feature = "dissect"))]
    pub(crate) mod compared {
        use core::cell::Cell;

        std::thread_local! {
            static COMPARED: Cell<u64> = const { Cell::new(0) };
        }

        pub(super) fn one_more() {
            COMPARED.set(COMPARED.get() + 1);
        }

        /// The comparisons `work` made.
        pub(crate) fn during(work: impl FnOnce()) -> u64 {
            let before = COMPARED.get();
            work();
            COMPARED.get() - before
        }
    }
}

/// What judging a sample end to end needs of a declaration text, owned: see
/// the module's note. Made by
/// [`FormatMap::judging_rules`](crate::payload::formats::FormatMap::judging_rules).
#[derive(Debug, Clone, Default)]
pub(crate) struct JudgingRules {
    /// Every format rule's pattern, in the order a key is tried, and the
    /// profile of each one whose target is a profile.
    rules: RuleList<Option<Profile>>,
    /// The segment rules' patterns and profiles, in the order declared.
    segments: RuleList<SegmentProfile>,
    /// The transfer rules' patterns and channels, in the order declared.
    transfers: RuleList<TransferBinding>,
}

impl JudgingRules {
    pub(crate) fn new(
        rules: RuleList<Option<Profile>>,
        segments: RuleList<SegmentProfile>,
        transfers: RuleList<TransferBinding>,
    ) -> Self {
        Self {
            rules,
            segments,
            transfers,
        }
    }

    /// The channel of the transfer rule that covers `keyexpr`.
    fn transfer_for(&self, keyexpr: &str) -> Option<&TransferBinding> {
        let at = self.transfers.first_covering(keyexpr, |_| true)?;
        Some(&self.transfers[at].1)
    }

    /// The profile of the rule `keyexpr` falls to, or `None` when that rule is
    /// not a profile rule or no rule covers the key.
    fn profile_for(&self, keyexpr: &str) -> Option<&Profile> {
        let at = self.rules.first_covering(keyexpr, |_| true)?;
        self.rules[at].1.as_ref()
    }

    /// The profile of the segment rule that covers `key`.
    fn segment_for(&self, key: SegmentKey<'_>) -> Option<&SegmentProfile> {
        let at = first_segment_covering(&self.segments, key)?;
        Some(&self.segments[at].1)
    }

    /// Whether any rule binds a key to a profile.
    fn judges_frames(&self) -> bool {
        self.rules.iter().any(|(_, profile)| profile.is_some())
    }
}

/// One published sample, as the plane hands it to the judge.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample<'a> {
    /// The message list it came from, which keys a piece's stream.
    pub(crate) list: usize,
    /// The produced-index of the row that carried it in that list.
    pub(crate) produced: u64,
    /// Its place in that row's batch, from 0.
    pub(crate) record: u32,
    /// The packet that completed that row, where the walk knows it.
    pub(crate) packet: Option<usize>,
    /// The key it is read under: the wire's, or the key a declaration fixed for
    /// an id the wire did not answer; `None` when neither did.
    pub(crate) keyexpr: Option<&'a str>,
    /// The id and suffix of a reference neither answered.
    pub(crate) missed: Option<(u64, Option<&'a str>)>,
    /// The bytes of the payload's slot.
    pub(crate) payload: &'a [u8],
    /// Whether they are the sample.
    pub(crate) slot: crate::payload::Slot,
    /// The zid of the direction it travelled, when the capture named it.
    pub(crate) sender: Option<&'a [u8]>,
    /// The capture's instant for its packet, in nanoseconds.
    pub(crate) observed_at_ns: Option<u64>,
    /// How long a message takes from the capture to the end that sent it and one
    /// back, in nanoseconds, where the flow's opening says.
    pub(crate) round_trip_ns: Option<u64>,
    /// Whether it travelled from the half of its list named first.
    pub(crate) from_low: bool,
    /// What carried it: a published sample, judged against its slot, or a
    /// reply to a query, whose frame is read and whose counter is not judged.
    pub(crate) carrier: Carrier,
}

/// What the judge made of one sample.
///
/// The outcome is read by the field document, which only a build with the
/// field layer has.
#[derive(Debug, Clone)]
pub(crate) struct Judged {
    /// The words a selector's `e2e` terms read; `None` where whether a profile
    /// rule covers the sample cannot be decided (its key did not resolve).
    pub(crate) words: Option<E2eWords>,
    /// The frame's outcome, which the field document writes its block from;
    /// `None` for a sample that carried no frame a profile rule covers (no such
    /// rule, a piece that completed nothing, a key that did not resolve).
    #[cfg(feature = "dissect")]
    pub(crate) outcome: Option<Outcome>,
    /// What it is of a transfer, for a sample on a channel of one.
    #[cfg(feature = "dissect")]
    pub(crate) transfer: Option<Arc<TransferMessage>>,
}

impl Judged {
    /// A sample no profile rule judges.
    const NONE: Self = Self {
        words: Some(E2eWords::NONE),
        #[cfg(feature = "dissect")]
        outcome: None,
        #[cfg(feature = "dissect")]
        transfer: None,
    };

    /// A sample whose key did not resolve, so no rule can be said to cover it, or
    /// whose frame was let go of before the judge read it.
    const UNDECIDED: Self = Self {
        words: None,
        #[cfg(feature = "dissect")]
        outcome: None,
        #[cfg(feature = "dissect")]
        transfer: None,
    };

    /// A frame the judge read, and its outcome, which only the field document reads.
    fn frame(outcome: Outcome) -> Self {
        Self {
            words: Some(E2eWords::of(&outcome)),
            #[cfg(feature = "dissect")]
            outcome: Some(outcome),
            #[cfg(feature = "dissect")]
            transfer: None,
        }
    }

    /// Bytes it owns on the heap, allocated.
    #[cfg(feature = "dissect")]
    fn heap_bytes(&self) -> usize {
        use wz_session_core::heap_account::vec_bytes;
        let transfer = self.transfer.as_ref().map_or(0, |message| {
            core::mem::size_of::<TransferMessage>()
                + vec_bytes(&message.roles)
                + vec_bytes(&message.taken.missing)
                + vec_bytes(&message.taken.ended)
                + message.whole.as_ref().map_or(0, |whole| whole.bytes.len())
        });
        transfer + self.outcome_heap_bytes()
    }

    /// Bytes the outcome owns on the heap, allocated: the opened frame's box,
    /// its header fields and its slot. The names of a slot's message fields are
    /// the profile's and are not counted, so this is a lower bound.
    #[cfg(feature = "dissect")]
    fn outcome_heap_bytes(&self) -> usize {
        use crate::e2e_slots::SlotSender;
        use wz_session_core::heap_account::vec_bytes;
        let Some(Outcome::Opened(opened)) = &self.outcome else {
            return 0;
        };
        let sender = match &opened.slot.sender {
            SlotSender::Zid(zid) => vec_bytes(zid),
            SlotSender::Pooled | SlotSender::Unknown => 0,
        };
        core::mem::size_of::<crate::e2e_slots::Opened>()
            + vec_bytes(&opened.frame.fields)
            + opened.slot.keyexpr.capacity()
            + vec_bytes(&opened.slot.identity)
            + sender
    }
}

/// Where one transfer the plane met began, as it is kept.
#[cfg(feature = "dissect")]
#[derive(Debug, Clone, Copy)]
struct Met {
    list: usize,
    begun: crate::transfer_ledger::Begun,
    /// Whether its first message is one a transfer begins with.
    opens: bool,
    /// Whether the ledger keeps it, and so a table of transfers has its row.
    kept: bool,
    /// The produced-index of the newest row a judgement of it is kept for.
    last: u64,
}

/// Every judgement the plane made, by the record that carried it: its list,
/// its row's produced-index and its place in the row's batch.
#[derive(Debug, Clone, Default)]
pub struct E2eJudgements {
    /// Whether a profile rule binds any key. With none, every sample reads
    /// `none` and nothing is kept.
    judges_frames: bool,
    ///
    /// Its copies share what was written before them, as `begun`'s do: a judge
    /// that keeps copies of itself from call to call
    /// ([`crate::ordered_fold::Resumable`]) copies the recent writes.
    kept: OverlayMap<RecordKey, Judged>,
    /// Where each transfer a kept judgement is of began, by its number.
    #[cfg(feature = "dissect")]
    begun: OverlayMap<u64, Met>,
    /// The oldest row held of each list that let go of rows while a copy still
    /// shared the maps: what they keep of the rows before it goes when they are
    /// next written whole ([`Self::write_whole`]).
    #[cfg(feature = "dissect")]
    held_from: alloc::collections::BTreeMap<usize, u64>,
    /// The ones among them whose first row has not been asked its number.
    #[cfg(feature = "dissect")]
    unnumbered: Vec<u64>,
    /// The lists a ceiling had taken rows of before a judge that keeps nothing
    /// between documents came to read them.
    #[cfg(feature = "dissect")]
    cut: Vec<usize>,
    /// The transfers of `begun` the ledger let go of, by their list, the row of
    /// their last kept judgement and their number: each leaves when its list
    /// lets go of that row, so a trim costs only what leaves.
    #[cfg(feature = "dissect")]
    ending: alloc::collections::BTreeSet<(usize, u64, u64)>,
}

/// The judgements a judge keeps, shared with the readers of one call.
///
/// Shared and not copied: a reader holds it for the call that reads it and lets
/// go, so the judge is its only holder when it next grows and adds to it in
/// place.
pub type E2eTable = Arc<E2eJudgements>;

// What a handle reports and trims is read by the field layer's builds only.
impl E2eJudgements {
    /// What was judged of the record at place `record` of the row `produced` of
    /// the list at `list`, when the judge met it.
    pub(crate) fn get(&self, list: usize, produced: u64, record: u32) -> Option<&Judged> {
        self.kept.get(&RecordKey::new(list, produced, record))
    }

    /// The words of that record's sample; `none` when no profile rule binds
    /// any key, and undecided when the judge kept nothing for it.
    pub(crate) fn words(&self, list: usize, produced: u64, record: u32) -> Option<E2eWords> {
        if !self.judges_frames {
            return Some(E2eWords::NONE);
        }
        self.get(list, produced, record)
            .and_then(|judged| judged.words)
    }

    /// How many samples have a judgement kept.
    #[cfg(feature = "dissect")]
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    /// Whether no sample has a judgement kept.
    #[cfg(feature = "dissect")]
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// Bytes the judgements hold, allocated: the sorted chunks they are kept in
    /// and what each outcome owns. It follows the samples a profile rule covers
    /// in the rows the lists hold.
    #[cfg(feature = "dissect")]
    pub fn memory(&self) -> usize {
        use wz_session_core::heap_account::vec_bytes;
        self.kept.memory(Judged::heap_bytes)
            + self.begun.memory(|_| 0)
            + vec_bytes(&self.unnumbered)
            + vec_bytes(&self.cut)
            + self.ending.len() * core::mem::size_of::<(usize, u64, u64)>()
    }

    /// How many transfers it keeps where they began.
    #[cfg(all(test, feature = "dissect"))]
    pub(crate) fn transfers_met(&self) -> usize {
        self.begun.len()
    }

    /// Where the transfer `number` began, and the number itself while a table
    /// of transfers has a row under it.
    ///
    /// A judge of a live handle goes on from call to call and has met every
    /// message. One made for a single document met the rows the lists hold: of a
    /// list whose front is gone, a transfer met first by a message none begins
    /// with began before them, and the numbers count from another beginning than
    /// the handle's table does.
    #[cfg(feature = "dissect")]
    pub(crate) fn begun(
        &self,
        number: u64,
    ) -> Option<(crate::transfer_ledger::Begun, Option<u64>)> {
        let met = self.begun.get(&number)?;
        let mut begun = met.begun;
        if !met.opens && self.cut.contains(&met.list) {
            begun.at = None;
        }
        let row = (met.kept && self.cut.is_empty()).then_some(number);
        Some((begun, row))
    }

    /// Keep where the transfer `message` is of began, when it is the first
    /// message of it, and that the ledger let go of the one it displaced.
    #[cfg(feature = "dissect")]
    fn meet(&mut self, message: &TransferMessage, ledger: &TransferLedger) {
        if let Some(gone) = ledger.displaced() {
            if let Some(met) = self.begun.get_mut(&gone) {
                met.kept = false;
                let _ = self.ending.insert((met.list, met.last, gone));
            }
        }
        let Some(transfer) = message.transfer.and_then(|number| ledger.get(number)) else {
            return;
        };
        if self.begun.get(&transfer.number).is_some() {
            return;
        }
        let met = Met {
            list: transfer.key.list,
            begun: crate::transfer_ledger::Begun {
                at: Some(transfer.begun),
                seq: None,
            },
            opens: message.opens(),
            kept: true,
            last: 0,
        };
        self.begun.insert(transfer.number, met);
        self.unnumbered.push(transfer.number);
    }

    /// Ask `ids` the number of the first row of every transfer met since the
    /// last call, while the lists hold those rows.
    #[cfg(feature = "dissect")]
    fn number_rows(&mut self, ids: &dyn crate::fields_json::RowCoordinates) {
        for number in self.unnumbered.drain(..) {
            if let Some(met) = self.begun.get_mut(&number) {
                met.begun.seq = met.begun.at.map(|at| ids.row_seq(met.list, at.produced));
            }
        }
    }

    fn keep(&mut self, sample: &Sample<'_>, judged: Judged) {
        #[cfg(feature = "dissect")]
        if let Some(met) = judged
            .transfer
            .as_ref()
            .and_then(|message| message.transfer)
            .and_then(|number| self.begun.get_mut(&number))
        {
            met.last = met.last.max(sample.produced);
        }
        self.kept.insert(
            RecordKey::new(sample.list, sample.produced, sample.record),
            judged,
        );
    }

    /// Name every judged record and every transfer's beginning by where `moves`
    /// says its list stands now.
    fn relist(&mut self, moves: &ListMoves) {
        let Self {
            judges_frames: _,
            kept,
            #[cfg(feature = "dissect")]
            begun,
            #[cfg(feature = "dissect")]
            held_from,
            #[cfg(feature = "dissect")]
                unnumbered: _,
            #[cfg(feature = "dissect")]
            cut,
            #[cfg(feature = "dissect")]
            ending,
        } = self;
        kept.rewrite_in_order(|record, _| *record = record.relisted(moves));
        #[cfg(feature = "dissect")]
        {
            begun.rewrite_in_order(|_, met| met.list = moves.list(met.list));
            for list in cut {
                *list = moves.list(*list);
            }
            *held_from = core::mem::take(held_from)
                .into_iter()
                .map(|(list, first)| (moves.list(list), first))
                .collect();
            *ending = core::mem::take(ending)
                .into_iter()
                .map(|(list, last, number)| (moves.list(list), last, number))
                .collect();
        }
    }

    /// Whether the recent writes of a map are due to be folded in.
    #[cfg(feature = "dissect")]
    fn due(&self) -> bool {
        self.kept.due() || self.begun.due()
    }

    /// Write both maps whole, without what they keep of the rows let go of
    /// since a copy shared them.
    #[cfg(feature = "dissect")]
    fn write_whole(&mut self) {
        self.kept.write_whole();
        self.begun.write_whole();
        for (list, first_held) in core::mem::take(&mut self.held_from) {
            self.forget_before(list, first_held);
        }
    }

    /// Let go of the judgements of the rows of the list at `list` older than
    /// `first_held`, which no reader can ask for again: now, at the cost of
    /// what goes, or while a copy shares them when they are next written whole.
    #[cfg(feature = "dissect")]
    fn forget_before(&mut self, list: usize, first_held: u64) {
        if !self.kept.holds_its_own() || !self.begun.holds_its_own() {
            self.held_from.insert(list, first_held);
            return;
        }
        let from = RecordKey::new(list, 0, 0);
        let to = RecordKey::new(list, first_held, 0);
        self.kept.remove_range(&from..&to);
        // A transfer the ledger let go of, none of whose judgements is kept,
        // has nothing left to say where it began to.
        while let Some(&(at, last, number)) = self
            .ending
            .range((list, 0, 0)..(list, first_held, 0))
            .next()
        {
            let _ = self.ending.remove(&(at, last, number));
            self.begun.remove(&number);
        }
    }
}

/// Where a walk's `e2e` terms read a sample's verdict.
pub(crate) enum E2eReading<'j> {
    /// From the judge, which the walk hands every sample in the order it
    /// meets it.
    Judge(&'j mut E2eJudging),
    /// From the judge, by a walk that counts nothing else.
    JudgeOnly(&'j mut E2eJudging),
    /// From the judgements a judge of the whole capture already made.
    Read(&'j E2eJudgements),
}

impl<'j> E2eReading<'j> {
    /// The same reading, for one record of a batch: each arm hands on a
    /// reborrow of what `self` holds for the borrow of `self`, which the
    /// coercion of `&mut &mut` to `&mut` makes, so `self` keeps its reference.
    pub(crate) fn reborrow(&mut self) -> E2eReading<'_> {
        match self {
            Self::Judge(judge) => E2eReading::Judge(judge),
            Self::JudgeOnly(judge) => E2eReading::JudgeOnly(judge),
            Self::Read(table) => E2eReading::Read(table),
        }
    }

    /// Whether the walk counts nothing but the judgement.
    pub(crate) fn judges_only(&self) -> bool {
        matches!(self, Self::JudgeOnly(_))
    }

    /// The judge, when this reading is one: what lets go of a query's replies
    /// at its final.
    pub(crate) fn judge(self) -> Option<&'j mut E2eJudging> {
        match self {
            Self::Judge(judge) | Self::JudgeOnly(judge) => Some(judge),
            Self::Read(_) => None,
        }
    }

    /// The words of `sample`: judged now, or read from what was judged.
    pub(crate) fn read(self, sample: Sample<'_>) -> Option<E2eWords> {
        match self {
            Self::Judge(judge) | Self::JudgeOnly(judge) => judge.judge(sample),
            Self::Read(table) => table.words(sample.list, sample.produced, sample.record),
        }
    }
}

/// The judging a payload plane keeps while it folds: the rules, the state of
/// every slot and every stream of pieces it has met, and what it made of
/// every sample.
#[derive(Debug, Clone)]
pub(crate) struct E2eJudging {
    rules: JudgingRules,
    frames: SlotLedger,
    pieces: SegmentLedger,
    transfers: TransferLedger,
    kept: E2eTable,
    /// The lists a ceiling took messages or payloads of before this judge read
    /// them.
    trimmed: BTreeSet<usize>,
}

impl E2eJudging {
    /// Name every list the judging keeps something of by where `moves` says it
    /// stands now.
    pub(crate) fn relist(&mut self, moves: &ListMoves) {
        let Self {
            rules: _,
            frames,
            pieces,
            transfers,
            kept,
            trimmed,
        } = self;
        frames.relist(moves);
        *trimmed = trimmed.iter().map(|list| moves.list(*list)).collect();
        pieces.renumber_lists(|list| moves.list(list));
        transfers.relist(moves);
        Arc::make_mut(kept).relist(moves);
    }

    /// A judging that has met no sample.
    pub(crate) fn new(rules: JudgingRules) -> Self {
        let judges_frames = rules.judges_frames();
        Self {
            rules,
            frames: SlotLedger::new(),
            pieces: SegmentLedger::new(),
            transfers: TransferLedger::new(),
            kept: Arc::new(E2eJudgements {
                judges_frames,
                ..E2eJudgements::default()
            }),
            trimmed: BTreeSet::new(),
        }
    }

    /// A ceiling took messages of the list at `list` before this judge read them.
    pub(crate) fn let_go(&mut self, list: usize) {
        self.trimmed.insert(list);
    }

    /// What it made of every sample it met, by record.
    #[cfg(feature = "dissect")]
    pub(crate) fn judgements(&self) -> &E2eTable {
        &self.kept
    }

    /// The transfers it met.
    #[cfg(feature = "dissect")]
    pub(crate) fn transfers(&self) -> &TransferLedger {
        &self.transfers
    }

    /// Fold in what the judgements were written since they were last written
    /// whole, once it is a fraction of them.
    #[cfg(feature = "dissect")]
    pub(crate) fn settle(&mut self) {
        if self.kept.due() {
            Arc::make_mut(&mut self.kept).write_whole();
        }
    }

    /// Let go of the judgements of the rows no list of `dissection` holds any
    /// more. It costs the lists and the judgements that go, never the ones that
    /// stay, so it is done at every call and what is kept is what can be asked
    /// for.
    #[cfg(feature = "dissect")]
    pub(crate) fn forget_not_held(&mut self, dissection: &crate::Dissection) {
        for (at, (_, _, list)) in dissection.message_lists_with_origin().enumerate() {
            let first_held = list.produced() - list.len() as u64;
            if first_held > 0 {
                Arc::make_mut(&mut self.kept).forget_before(at, first_held);
            }
        }
    }

    /// Ask `ids` the numbers of the rows the transfers met since the last call
    /// began on: what a row says of its transfer stands when that row is gone.
    #[cfg(feature = "dissect")]
    pub(crate) fn number_rows(&mut self, ids: &dyn crate::fields_json::RowCoordinates) {
        if !self.kept.unnumbered.is_empty() {
            Arc::make_mut(&mut self.kept).number_rows(ids);
        }
    }

    /// Let go of the streams of the replies to the query `request` on `list`,
    /// at its `ResponseFinal`, which travelled as `from_low` says. What it ends
    /// unfinished is the field document's to state; here nothing is said of it.
    pub(crate) fn close(&mut self, list: usize, from_low: bool, request: u64) {
        let _ = self.pieces.close(list, Some(from_low), request);
    }

    /// Judge one sample (a `Push` or a `Reply` carrying a `put`), in the order
    /// the plane meets them, keep what it made of it, and say what the selector
    /// reads of it; `None` where whether a rule covers it cannot be decided
    /// (its key did not resolve).
    pub(crate) fn judge(&mut self, sample: Sample<'_>) -> Option<E2eWords> {
        let frames = self.rules.judges_frames();
        if !frames && self.rules.transfers.is_empty() {
            return Some(E2eWords::NONE);
        }
        self.transfers.tick(sample.observed_at_ns);
        let judged = self.judged(&sample);
        // With no profile rule, no sample is a frame, whatever its key.
        let words = if frames {
            judged.words
        } else {
            Some(E2eWords::NONE)
        };
        #[cfg(feature = "dissect")]
        let frames = frames || judged.transfer.is_some();
        if frames {
            Arc::make_mut(&mut self.kept).keep(&sample, judged);
        }
        words
    }

    /// What one sample comes to: a piece, a frame, or neither.
    fn judged(&mut self, sample: &Sample<'_>) -> Judged {
        if sample.slot == crate::payload::Slot::Retired {
            // What a rule would have made of it is not known; that none covers
            // its key is.
            let covered = sample.keyexpr.is_none_or(|key| {
                self.rules.profile_for(key).is_some()
                    || self.rules.transfer_for(key).is_some()
                    || self.rules.segment_for(SegmentKey::Resolved(key)).is_some()
            });
            return if covered {
                self.let_go(sample.list);
                Judged::UNDECIDED
            } else {
                Judged::NONE
            };
        }
        if let Some(piece) = self.piece(sample) {
            return piece;
        }
        let Some(keyexpr) = sample.keyexpr else {
            return Judged::UNDECIDED;
        };
        let Some(mut message) = self.transfer(keyexpr, sample) else {
            let payload = sample.slot.is_here().then_some(sample.payload);
            return self.frame(keyexpr, payload, sample);
        };
        message.front_trimmed = message.misses_its_front() && self.trimmed.contains(&sample.list);
        let whole = message.whole.as_ref();
        let judged = match whole.and_then(|whole| Some((whole.key.as_ref().ok()?, &whole.bytes))) {
            Some((key, bytes)) => self.frame(key, Some(bytes), sample),
            None if message.is_piece() => Judged::NONE,
            None => self.frame(keyexpr, Some(sample.payload), sample),
        };
        #[cfg(feature = "dissect")]
        let judged = {
            Arc::make_mut(&mut self.kept).meet(&message, &self.transfers);
            Judged {
                transfer: Some(Arc::new(message)),
                ..judged
            }
        };
        judged
    }

    /// What a sample under `keyexpr` is of a transfer, when its key is bound to
    /// a channel of one.
    fn transfer(&mut self, keyexpr: &str, sample: &Sample<'_>) -> Option<TransferMessage> {
        if !sample.slot.is_here() || sample.carrier != Carrier::Push {
            return None;
        }
        let binding = self.rules.transfer_for(keyexpr)?;
        self.transfers.receive(
            binding,
            &transfer_ledger::Sighting {
                list: sample.list,
                from_low: sample.from_low,
                keyexpr,
                payload: sample.payload,
                round_trip_ns: sample.round_trip_ns,
                at: transfer_ledger::At {
                    produced: sample.produced,
                    record: sample.record,
                    packet: sample.packet,
                    observed_at_ns: sample.observed_at_ns,
                },
            },
        )
    }

    /// The judgement of a sample a segment rule's profile recognises as a
    /// piece, or `None` for one that is not a piece.
    fn piece(&mut self, sample: &Sample<'_>) -> Option<Judged> {
        if self.rules.segments.is_empty() || !sample.slot.is_here() {
            return None;
        }
        let (covering, key) = match (sample.keyexpr, sample.missed) {
            (Some(keyexpr), _) => (
                SegmentKey::Resolved(keyexpr),
                KeyRef::Resolved(keyexpr.into()),
            ),
            (None, Some((id, suffix))) => (
                SegmentKey::Unresolved,
                KeyRef::Unresolved {
                    id,
                    suffix: suffix.map(Box::from),
                },
            ),
            (None, None) => return None,
        };
        let profile = self.rules.segment_for(covering)?;
        let piece = crate::segment_profile::recognise(profile, sample.payload)?;
        let verdict = self.pieces.receive(
            profile,
            &piece,
            sample.list,
            Some(sample.from_low),
            key,
            sample.carrier,
        );
        Some(match (verdict.taken.joined, sample.keyexpr) {
            // The message it completed, judged at this piece's instant.
            (Some(joined), Some(keyexpr)) => self.frame(keyexpr, Some(&*joined), sample),
            // A message completed under a key that did not resolve: whether a
            // profile rule covers it is not known.
            (Some(_), None) => Judged::UNDECIDED,
            // A piece that completes nothing carries no frame.
            (None, _) => Judged::NONE,
        })
    }

    /// Judge one frame under the rule `keyexpr` falls to.
    fn frame(&mut self, keyexpr: &str, payload: Option<&[u8]>, sample: &Sample<'_>) -> Judged {
        let Some(profile) = self.rules.profile_for(keyexpr) else {
            return Judged::NONE;
        };
        let outcome = match payload {
            Some(payload) => {
                let reception = Reception {
                    profile,
                    keyexpr,
                    payload,
                    sender: sample.sender,
                    observed_at_ns: sample.observed_at_ns,
                };
                match sample.carrier {
                    Carrier::Push => self.frames.receive_from(sample.list, &reception),
                    // As the field document reads a reply: no slot moves.
                    Carrier::Reply { .. } => read_unjudged(&reception, Unjudged::Reply),
                }
            }
            None => Outcome::Unreadable {
                why: UNREADABLE_PAYLOAD,
            },
        };
        Judged::frame(outcome)
    }
}

/// The judgements of every frame of `dissection` under `map`, for a document
/// read once: one walk of the payload plane in capture order, judging and
/// counting nothing else. `grouping` is the session grouping the document reads
/// senders by, and `ids` the numbering of its rows, for a document of a live
/// handle.
#[cfg(feature = "dissect")]
pub(crate) fn judge_capture(
    dissection: &crate::Dissection,
    grouping: &crate::node::SessionGrouping,
    map: &crate::payload::formats::FormatMap<'_>,
    ids: Option<&dyn crate::fields_json::RowCoordinates>,
) -> E2eTable {
    let mut fold = crate::payload::PayloadFold::judging_everything(dissection, grouping, map);
    crate::ordered_fold::fold_whole_capture(&mut fold, dissection, grouping);
    if let Some(ids) = ids {
        fold.number_transfers(ids);
    }
    let mut judged = fold.judgements().cloned().unwrap_or_default();
    drop(fold);
    // Only a live handle has another table of these transfers than the one a
    // document of the same capture would make.
    if ids.is_some() && !judged.begun.is_empty() {
        Arc::make_mut(&mut judged).cut = dissection
            .message_lists_with_origin()
            .enumerate()
            .filter(|(_, (_, _, list))| list.produced() > list.len() as u64)
            .map(|(at, _)| at)
            .collect();
    }
    judged
}

/// THE JUDGE OF A LIVE HANDLE'S FRAMES, kept between calls for one declaration
/// text, whose judgements every door of the handle that shows a verdict reads:
/// the field documents' blocks and the selection documents' `e2e` terms.
///
/// It is the payload plane's walk in capture order, continued as the capture
/// grows and going on across a front trim, because a
/// counter is a fact about every frame before it and a frame a ceiling has
/// since taken was still met. It counts nothing but the judgement. Another
/// declaration text begins it again.
#[cfg(feature = "dissect")]
#[derive(Debug, Default)]
pub struct E2eMemory {
    /// The declaration text the judgements are for.
    key: Option<String>,
    fold: crate::ordered_fold::Resumable<crate::payload::PayloadFold>,
    nodes: crate::node::NodeMemory,
    stats: crate::FoldStats,
}

#[cfg(feature = "dissect")]
impl E2eMemory {
    /// A judge that has met nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// The judgements of every frame of `dissection` under `map`, declared from
    /// `text`, judging only the messages that arrived since the last call when
    /// it may. `None` when `progress` stopped the walk; the next call begins it
    /// again. `ids` is the handle's numbering of its rows, every one the lists
    /// hold numbered.
    ///
    /// A text with no profile rule and no transfer rule judges nothing and
    /// keeps nothing.
    pub fn advance(
        &mut self,
        dissection: &crate::Dissection,
        map: &crate::payload::formats::FormatMap<'_>,
        text: &str,
        ids: &dyn crate::fields_json::RowCoordinates,
        progress: Option<&crate::Progress<'_>>,
    ) -> Option<E2eTable> {
        if !map.judges_samples() {
            self.key = None;
            self.fold = crate::ordered_fold::Resumable::default();
            return Some(E2eTable::default());
        }
        if self.key.as_deref() != Some(text) {
            self.key = Some(String::from(text));
            self.fold = crate::ordered_fold::Resumable::default();
        }
        let grouping = crate::node::SessionGrouping::of(&self.nodes.nodes(dissection));
        self.fold
            .advance(dissection, &grouping, &mut self.stats, progress, || {
                crate::payload::PayloadFold::judging_everything(dissection, &grouping, map)
            })?;
        for copy in self.fold.copies_mut() {
            copy.number_transfers(ids);
            copy.forget_judged_not_held(dissection);
        }
        self.fold.fold()?.judgements().cloned()
    }

    /// The number of the row the transfer `number` began on, asked when it
    /// began; `None` for a row the handle gave none.
    pub(crate) fn begun_seq(&self, number: u64) -> Option<u64> {
        let judged = self.fold.fold()?.judgements()?;
        judged.begun(number)?.0.seq?
    }

    /// The transfers met so far, under the text of the last call; `None` when
    /// it judges nothing.
    pub fn transfers(&self) -> Option<&TransferLedger> {
        self.fold
            .fold()
            .and_then(crate::payload::PayloadFold::transfers)
    }

    /// Bytes the judgements hold ([`E2eJudgements::memory`]); the slots' and
    /// the streams' state follows the count of slots and streams and is not
    /// counted.
    pub fn memory(&self) -> usize {
        self.fold
            .fold()
            .and_then(crate::payload::PayloadFold::judgements)
            .map_or(0, |judged| judged.memory())
    }

    /// The messages the judge has folded and the times it began again.
    pub fn stats(&self) -> crate::FoldStats {
        self.stats
    }
}
