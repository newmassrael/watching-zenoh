// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y855 — the FIELD layer over a whole capture: every message dissected
//! into the byte ranges it was decoded from.
//!
//! ## The walk this makes possible, which was documented and impossible
//!
//! `wz_dissect.h` has told a C consumer since R311y586 to "walk the flows, then
//! expand the messages you want with `wz_dissect_transport_message`". That walk
//! could not be performed. The summary reports per-flow frame COUNTS, so there
//! is nothing to enumerate messages by — and even holding a coordinate, a
//! caller could not slice the bytes out: a stream message lives in the
//! REASSEMBLED per-direction stream, which exists only inside this library. The
//! capture file a caller passed in does not contain the message contiguously.
//!
//! So the fix could not be "report offsets and let the caller slice". The walk
//! has to happen here, where the reassembly is, and hand back the trees.
//!
//! ## One coordinate space, and the row says which one
//!
//! Every span inside a tree is MESSAGE-RELATIVE — the walk is driven at base 0.
//! Where the message sits is on the row, once, because the three row producers
//! put three different kinds of number there:
//!
//! - a stream message carries `message_at`, a BYTE OFFSET into the direction's
//!   retained stream, so a span added to it is a capture coordinate;
//! - a datagram message carries `packet`, the INDEX of the packet in the file,
//!   which is not a byte offset and must not be added to anything.
//!
//! `offset_space` names which, so a reader never has to tell them apart by
//! inspection — they are small numbers all round.
//!
//! ## The walk is CHECKED against the session that framed it
//!
//! A tree is emitted only when the field walker's name for a message agrees
//! with the name the passive session gave it. A disagreement means the
//! coordinate this row was sliced at does not name the message the session
//! framed, and it is reported as a `declined` row with the reason rather than
//! dropped: R311y687 found a live misread this way (a batched unit's second
//! message walked as its first). Dropping the check to save work here would
//! give this surface a weaker guarantee than the command line's, which is the
//! divergence the two-renderings debt is about.
//!
//! ## Both halves, and the datagram half needs the file again
//!
//! A datagram flow retains no stream — its messages' bytes are packet payloads
//! — so the capture is parsed a SECOND time and each packet re-decapsulated.
//! That second read can disagree with the first, and every way it can is
//! counted rather than skipped: a `continue` there would drop rows and leave
//! the listing looking whole, which is the failure this whole layer exists to
//! end.

use alloc::borrow::Cow;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write as _;

use wz_session_core::doc_out::{CborOut, DocOut, JsonOut};
use wz_session_core::passive::{Direction, PassiveFrame};
use wz_session_core::unit_front::{Front, Reach};

use crate::census_json::{dir_name, write_flow};
use crate::payload_decode::{
    decode_payload_at_the_end_of, write_decoding, Declarations, KeyexprAt,
};
use crate::payload_run::RowEnd;

/// Every message in `capture`, dissected into fields.
///
/// `capture` is the same bytes `d` was built from; the datagram half needs them
/// again (see the module doc). `max_messages_shown_per_flow` bounds each flow's
/// listing — `None` is unbounded, which is the shape that works for a test and
/// fails for a session, so a caller with a screen to fill should pass a bound.
///
/// R311y856 — `declarations` is the payload format mapping in force, or `None`
/// for a caller that declared nothing. A row gets a `payload_decode` object
/// only when a mapping exists, which is the rule the command line has followed
/// since R311y699: a reader who declared no format is not told about payloads
/// they did not ask about.
///
/// R2440 (open-debt item 691) — the RESOLVED KEYEXPR does not ride on that rule
/// and never should have. It is emitted on every `carried` entry of every walked
/// row whatever this argument is; `push_carried` in this module is where.
///
/// R2441 — that reference is deliberately NOT an intra-doc link. `push_carried`
/// is private, and a public item linking a private one is refused by
/// `rustdoc::private-intra-doc-links` under `-D warnings`. Widening the
/// function to satisfy a doc link would export a helper for a sentence's sake;
/// naming it in prose points the reader who has the source, which is the only
/// reader who can follow it either way.
pub fn fields_json(
    d: &crate::Dissection,
    capture: &[u8],
    max_messages_shown_per_flow: Option<usize>,
    declarations: Option<&Declarations<'_>>,
) -> String {
    fields_json_grouped(
        d,
        capture,
        max_messages_shown_per_flow,
        declarations,
        &crate::node::session_grouping(d),
    )
}

/// R2765 (open debt 788) — the same document, with each row told whether a
/// SELECTOR picked it.
///
/// # What was missing, in the consumer's words
///
/// There is a census door that takes a selector and a field door that does
/// not, so a reader wanting "the messages matching this" could only take the
/// rows and apply the selector again on its own side. That is a second
/// implementation of one language, and the verdicts of two implementations
/// disagree eventually — which is the cost this door removes.
///
/// # Where the answer comes from
///
/// NOT from here. [`crate::payload`] walks the records, builds each
/// `RecordView` to its own plane's rules, and asks the filter once; this
/// function renders what that walk already decided. Evaluating the selector
/// again at render time would build a second `RecordView` from a different
/// walk, which is the same defect one layer down.
///
/// # The verdict is per ROW
///
/// A row may carry several records. Any match makes the row a match, all
/// misses make it a miss, and anything else is undecided — the consumer's
/// rule, adopted because a record's reassembled coordinates live only inside
/// a reader, so a row per record would have to invent one for each.
///
/// # An EMPTY selector is the identity, and asks nothing
///
/// It selects everything, so it is the document [`fields_json`]
/// makes, byte for byte: no walk to judge the rows and no `selected` key on
/// any of them, because a verdict is an answer to a question and none was
/// asked. It used to render `yes` on every judged row and `unjudged` on the
/// rest, which contradicted the header's own sentence that a document asked
/// for without a selector carries no such key, and made the field family the
/// one place where the empty selector was not the identity — the reading the
/// census planes had taught every consumer.
pub fn fields_json_where(
    d: &crate::Dissection,
    capture: &[u8],
    max_messages_shown_per_flow: Option<usize>,
    declarations: Option<&Declarations<'_>>,
    filter: &crate::filter::Filter,
) -> String {
    let grouping = crate::node::session_grouping(d);
    let verdicts = judged_by(
        d,
        filter,
        &grouping,
        None,
        declarations.map(|run| run.map()),
    );
    fields_json_selected(
        d,
        capture,
        max_messages_shown_per_flow,
        declarations,
        &grouping,
        RowAttachments {
            verdicts: verdicts.as_ref(),
            ..RowAttachments::default()
        },
    )
}

/// The walk that judges the rows, or nothing when no question was
/// asked.
///
/// One function for every renderer that takes a selector, so the rule that an
/// empty selector is the identity is written in one place and cannot be kept
/// by one of them and forgotten by the other.
///
/// `coordinates` are the numbers the document prints for its lists. A `flow`
/// term compares those numbers, so where a document numbers its lists itself
/// (a live handle) the term is read against them first
/// ([`crate::filter::Filter::numbered_by`]); without them a list's number is
/// its position, which is what every plane hands a row already.
///
/// `map` is the declarations the document was handed, which the payload plane
/// reads the capture by ([`crate::payload::PayloadFold::read_by`]): the keys
/// they fix, and the end-to-end judge a selector's `e2e` terms read. `None` for
/// a document handed none, where those terms are undecided over a sample.
pub(crate) fn judged_by(
    d: &crate::Dissection,
    filter: &crate::filter::Filter,
    grouping: &crate::node::SessionGrouping,
    coordinates: Option<&dyn RowCoordinates>,
    map: Option<&crate::payload::formats::FormatMap<'_>>,
) -> Option<RowJudgement> {
    if filter.is_any() {
        return None;
    }
    let read = read_against_the_documents(d, filter, coordinates);
    Some(RowJudgement::of(d, &read, grouping, map))
}

/// `filter` read against the numbers the documents print, before any row is
/// judged: a `flow` term against the caller's list numbers where it numbers
/// its lists itself ([`crate::filter::Filter::numbered_by`]), and a `row`
/// term against the places [`row_ordinals`] gives the rows of `d`
/// ([`crate::filter::Filter::rows_numbered_by`]). The places are counted only
/// for a selector that names `row`.
pub(crate) fn read_against_the_documents(
    d: &crate::Dissection,
    filter: &crate::filter::Filter,
    coordinates: Option<&dyn RowCoordinates>,
) -> crate::filter::Filter {
    let numbered = match coordinates {
        Some(c) => {
            let lists = d.message_lists_with_origin().count();
            filter.numbered_by(lists, &|list| c.list_id(list))
        }
        None => filter.clone(),
    };
    if numbered.reads_row_ordinal() {
        numbered.rows_numbered_by(&row_ordinals(d))
    } else {
        numbered
    }
}

/// The selector's document, with each row carrying the
/// COORDINATES of a record door that shares this dissection.
///
/// # The join this makes possible
///
/// A consumer whose message list stands on drained records and whose detail
/// comes from this document had to line the two up itself, and it could only
/// do that by direction and anchor order on a capture with one flow: the
/// document named flows by their 5-tuple and the records by numbers the handle
/// minted, and nothing published said which was which. So on a capture with
/// several flows, or with datagram rows, the detail simply did not attach.
///
/// With coordinates, every row carries `list_id`, `anchor` and `batch_index` —
/// the three fields that identify a record within its handle — so a record
/// and its row are joined on equal values rather than on a guess. The
/// coordinates come from `coordinates`, which is the handle's own numbering; a
/// list it has no id for gets no coordinate keys rather than an invented one.
///
/// Everything else is [`fields_json_where`], by the same function.
pub fn fields_json_where_coordinated(
    d: &crate::Dissection,
    capture: &[u8],
    max_messages_shown_per_flow: Option<usize>,
    declarations: Option<&Declarations<'_>>,
    filter: &crate::filter::Filter,
    coordinates: &dyn RowCoordinates,
) -> String {
    fields_json_where_coordinated_progress(
        d,
        capture,
        max_messages_shown_per_flow,
        declarations,
        filter,
        coordinates,
        None,
    )
    .expect("a walk nobody can stop runs to its end")
}

/// [`fields_json_where_coordinated`], reporting how far the walk has got to
/// `progress` and stopping when it says to: the answer is then `None`. This
/// document keeps nothing between calls, so there is nothing to drop.
pub fn fields_json_where_coordinated_progress(
    d: &crate::Dissection,
    capture: &[u8],
    max_messages_shown_per_flow: Option<usize>,
    declarations: Option<&Declarations<'_>>,
    filter: &crate::filter::Filter,
    coordinates: &dyn RowCoordinates,
    progress: Option<&crate::Progress<'_>>,
) -> Option<String> {
    let grouping = crate::node::session_grouping(d);
    let verdicts = judged_by(
        d,
        filter,
        &grouping,
        Some(coordinates),
        declarations.map(|run| run.map()),
    );
    let document = fields_json_selected(
        d,
        capture,
        max_messages_shown_per_flow,
        declarations,
        &grouping,
        RowAttachments {
            verdicts: verdicts.as_ref(),
            coordinates: Some(coordinates),
            since: None,
            sink: None,
            closings: None,
            progress,
            walk: None,
            trees: Trees::Written,
        },
    );
    if crate::progress::cancelled(progress) {
        return None;
    }
    if let Some(p) = progress {
        p.finish();
    }
    Some(document)
}

/// The field document's rows AFTER a cursor, and only those.
///
/// # What a consumer was paying for
///
/// The document of a live handle grows with the capture: measured by the
/// consumer at about 2.3 KB a row, so a list model that asked for the whole
/// document at every step received, and parsed, every row it already held.
/// This renders the rows whose sequence number is greater than `after_seq` and
/// nothing else, so the cost of an answer follows what is NEW.
///
/// # The rest of the document is the same document
///
/// One function under both doors, for the reason R2765 gives about the selected
/// and unselected documents: this is `fields_json_where_coordinated` with the
/// rows before the cursor left out, not a second renderer. The keyexpr table and
/// the session grouping are built from the whole capture before any row is
/// written, so which rows are written cannot change them. The one thing a row
/// loop carries from a row to the next is the chain fold: a completing row is
/// numbered by the identity its begun row opened, so a row the cursor passes over
/// still advances it and only its WRITING is skipped. A row written here is
/// therefore byte for byte the row the whole-document door writes for it at the
/// same handle state.
///
/// # What is different, and named
///
/// * `window` says which rows were asked for: `after_seq` is the cursor given
///   and `through_seq` the highest sequence number the handle had issued when
///   the document was made — the value to pass next. It is NOT the highest row
///   written: a datagram row whose second read was declined is listed under
///   `disagreements` and has no row now or later, and the cursor passes it.
/// * No selector and no row cap. A selector's verdict is a walk over the whole
///   capture and would put back the cost this door exists to remove; the
///   verdict-only door is the one for narrowing. A cap counts rows in list
///   order from the front, which a cursor turns into a different question.
/// * Every flow object is written, with `messages` empty when the flow has no
///   new row, so the flow's `context` is refreshed on every call. That header
///   is NOT covered by the promise about rows; see [`REVISABLE_ROW_CELLS`].
/// * The document-level tallies that rows feed — `disagreements`,
///   `payload_mapping_counts` and `payload_refusals` — count the rows written
///   here, and `payload_mapping_counts_exact` is false whenever the cursor
///   passed a row over, which is what the flag means.
pub fn fields_json_since_coordinated(
    d: &crate::Dissection,
    capture: &[u8],
    declarations: Option<&Declarations<'_>>,
    coordinates: &dyn RowCoordinates,
    since: Since,
) -> String {
    let grouping = crate::node::session_grouping(d);
    fields_json_selected(
        d,
        capture,
        None,
        declarations,
        &grouping,
        RowAttachments {
            verdicts: None,
            coordinates: Some(coordinates),
            since: Some(since),
            sink: None,
            closings: None,
            progress: None,
            walk: None,
            trees: Trees::Written,
        },
    )
}

/// What the since-door remembers between calls, for ONE declaration text: the
/// digest of every row it wrote, and the state of the capture it wrote them in.
///
/// # What it is for
///
/// A row written by the since-door is held by the consumer from then on, and the
/// cells [`REVISABLE_ROW_CELLS`] names can read differently at a later state: a
/// declaration decoded after the packets that followed it resolves a reference
/// that was written unresolved. Without this a consumer that wants to be right
/// reads the whole document again when the capture ends, which is the cost the
/// door was meant to remove. With it the document says which rows moved, under
/// `revised`, and writes each whole.
///
/// # When nothing can have moved, and what that costs
///
/// A held row is written from the frame it stands for (fixed once decoded) and
/// from state that is a function of the capture's PREFIX up to it: the keyexpr
/// table at the row's packet, the end-to-end counters of its slot before it, the
/// exchange pairing, the chain numbering from the first message the list EVER held.
/// So when the capture is a prefix-extension of the one the last call saw (see
/// [`crate::Dissection`]'s ordering condition, held by the same check the census
/// folds use but for one thing: a front trim does not end the prefix, see below),
/// with the same session grouping, or one that only gave a session to flows
/// that had carried no network message (every session that opens after another),
/// and the same declaration text, no held row can read differently and the
/// document says so without looking: there is nothing to compare. Any other state
/// is compared, by writing every row once into a scratch and holding each digest
/// against the one remembered.
///
/// # A front trim, and what this memory is then
///
/// A ceiling that takes the front of a list does not end the prefix, because what
/// the rows already written were written from is the HISTORY this memory holds, and
/// a call after a trim then costs the messages that arrived and not the capture.
/// The price is stated, not hidden: after a trim this memory is the history of the
/// handle and the whole-document door is the capture it HOLDS, so they can read
/// differently in the cells [`REVISABLE_ROW_CELLS`] names, and only for a row whose
/// inputs a trim took (a final whose request was trimmed, a reference to an id
/// whose base another link of the session declared in a row that was). A window that ends inside a list leaves the walk where the window
/// ended, and the next window goes on from there, so reading a capture window by
/// window visits each message once. An end-to-end profile rule does not end it
/// either: a frame's verdict is the payload plane's, judged in capture order over
/// the whole capture, and the rows read it. A segment rule does not either: the
/// pieces of a row are a fact about the pieces BEFORE it, so the memory keeps the
/// streams the last walk left and joins the pieces that arrived against them. What
/// still begins the walk again, at the cost of a pass over what is held, is any
/// state the prefix test refuses (a flow that left, a message that sorts before
/// one already taken, a handshake that changes who owns a list that had carried a
/// network message).
///
/// # What it does not claim
///
/// Rows it never wrote (a first call with a cursor above zero) have no digest and
/// cannot be reported. A different declaration text empties the memory, so ask
/// from zero after changing it. The comparison is of whole rows, so a row whose
/// bytes a ceiling has since discarded (it reads `declined` when asked again) is
/// NOT reported: the row the consumer holds stays true.
///
/// # One shape per memory
///
/// A memory writes its rows in one [`Trees`] shape, fixed when it is made
/// ([`Self::with_trees`]): the digests it compares are of the rows it writes, and a
/// row with its trees and the same row without them are two texts. A caller that
/// asks for both shapes holds two memories, and neither disturbs the other.
#[derive(Debug, Default)]
pub struct FieldsMemory {
    key: Option<String>,
    /// The encoding of the rows it wrote ([`DocOut::ENCODING`]), whose
    /// digests it holds: another encoding empties it, as another declaration
    /// text does.
    encoding: Option<&'static str>,
    /// How much of a value the rows it wrote hold
    /// ([`crate::payload::formats::FormatMap::value_limit`]): under another
    /// limit a row is another text, so it empties the memory as another
    /// declaration text does.
    limit: crate::value_limit::ValueLimit,
    /// The shape of every row this memory writes. Not emptied with the rest when
    /// the declaration text changes.
    trees: Trees,
    /// The node census the session grouping is derived from, kept so that the
    /// grouping is not rebuilt from every message at each call.
    nodes: crate::node::NodeMemory,
    /// The exchange plane's pairing of requests and finals, folded under the
    /// identity selector and continued between calls like the census planes are,
    /// so a `ResponseFinal` row can name the request it closed without the call
    /// folding the whole capture again. It depends on no declaration text, so a
    /// change of text does not empty it.
    ///
    /// It holds the keyexpr bindings of every message too, which the rows
    /// resolve their references against.
    pairing: crate::ordered_fold::Resumable<crate::exchange::ExchangeFold>,
    pairing_work: crate::FoldStats,
    /// The entries the pairing kept when it last gave up what no list holds.
    pairing_after_forget: usize,
    saved: Option<FieldsSaved>,
    /// What the walker left: for each list where it stopped and the folds it
    /// held. Meaningful only beside `saved`.
    walk: WalkState,
    /// The flow heads the last document wrote, which the consumer holds: what
    /// [`Heads::Changed`] leaves a head out against. Emptied whenever the
    /// consumer may not hold them: a document that wrote every head, a cursor
    /// below the last document's ceiling (a consumer that asks again from
    /// earlier may have begun again), a stopped call, another container and
    /// another declaration text or encoding. NOT when the walk begins again
    /// because the capture is not a prefix-extension of the last one: a head is
    /// held against its own flow's revision and its own digest, never against
    /// the walk, so a ceiling that drops one flow costs the other flows nothing.
    heads: HeldHeads,
    /// The pieces the last walk left joined, for a walk that goes on from where it
    /// stopped to join the pieces that arrived against. Meaningful only beside
    /// `saved` and `walk`, and `None` for a walk that joined nothing. The
    /// end-to-end counters are not here: the payload plane judged every frame,
    /// and the walk reads what it judged.
    pieces: Option<crate::segment_chain::PieceLedger>,
    /// The digest of every row the walk has written, by sequence number
    /// ([`crate::digest_column`]): what a later call holds the rows it would
    /// write now against, to find the ones that moved.
    digests: crate::digest_column::DigestColumn,
    stats: FieldsStats,
}

#[derive(Debug)]
struct FieldsSaved {
    marks: crate::OrderMarks,
    grouping: crate::node::SessionGrouping,
    origin_ms: Option<u64>,
    /// The cursor's ceiling of the last document: every row numbered at or below
    /// it had been passed to the consumer, which is what lets a walk skip them.
    through_seq: u64,
}

/// What a [`FieldsMemory`] has done, for a test to read instead of a clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FieldsStats {
    /// Calls that found the capture a prefix-extension of the last one and
    /// compared nothing.
    pub unchanged: u64,
    /// Calls that wrote every row into a scratch to compare digests.
    pub compared: u64,
    /// Earlier rows written into a scratch to compare digests because a message
    /// read since sorts before them, summed over every call.
    pub asked_again: u64,
    /// Rows written again under `revised`, summed over every call.
    pub revised_rows: u64,
    /// Calls whose walk continued from where the last one stopped.
    pub resumed: u64,
    /// Calls whose walk began at the first message.
    pub restarted: u64,
    /// Messages the walk visited (a message passed over by a cursor without being
    /// visited is not counted), summed over every call.
    pub messages_walked: u64,
    /// Flow heads a document that leaves unchanged heads out ([`Heads::Changed`])
    /// left out without writing them, because nothing they read had moved,
    /// summed over every call.
    pub heads_proven: u64,
    /// Flow heads such a document wrote into a scratch, found as they were and
    /// left out, summed over every call.
    pub heads_compared: u64,
    /// Flow heads such a document wrote, summed over every call.
    pub heads_written: u64,
}

/// WHICH FLOW HEADS a since-document writes.
///
/// A flow object is its HEAD — every member but the rows and their counts
/// (`messages`, `shown`, `omitted` and a datagram flow's `disagreements`):
/// the flow, its `list_id`, what its packets said (`network`, `tcp`,
/// `handshake`, `context`, `halves` and the rest) and, after the rows, its
/// `ended_chains` and `unrowed_comments` — and its rows. A consumer stepping
/// through a live capture holds every head it was given, and most of them read
/// the same at the next step: only the flows packets arrived on have moved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Heads {
    /// Every flow object whole: the document every since-door has written.
    #[default]
    Every,
    /// A flow whose head reads, byte for byte, as the head this memory last
    /// wrote for the flow with the same `list_id` is written as that `list_id`,
    /// `"head_unchanged":true` and its rows and their counts; every other flow
    /// whole, as [`Self::Every`] writes it.
    Changed,
}

/// The heads a memory last wrote, by the `list_id` of their flow: what the
/// consumer holds, and what [`Heads::Changed`] holds a head against.
#[derive(Debug, Default)]
struct HeldHeads {
    by_list: alloc::collections::BTreeMap<u64, HeldHead>,
}

/// One head a memory wrote: the state it was written from, and its digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeldHead {
    state: HeadState,
    digest: u64,
}

/// What a flow's head is written from, beside the flow itself: the flow's
/// revision in its table (`crate::Dissection::flow_revision`), which table, and
/// whether the container could be read again (a head's `unrowed_comments` is
/// `null` when it could not).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeadState {
    datagram: bool,
    revision: u64,
    reread: bool,
    /// The head reads something besides the flow and the above: a keyexpr an
    /// ended chain names, resolved against the capture's tables, or a comment
    /// on one of the flow's packets. Such a head is compared, never taken as
    /// unchanged for its state alone.
    outside: bool,
}

/// How a since-document writes one flow's head under [`Heads::Changed`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeadPlan {
    list_id: u64,
    /// The head this memory last wrote for the flow, if it holds one.
    held: Option<HeldHead>,
    now: HeadState,
}

/// What [`push_planned`] did with a head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HeadOutcome {
    Proven,
    Compared,
    Written,
}

impl FieldsMemory {
    /// What the memory holds that follows the row count: the pairing fold's
    /// verdict for every row that ends an exchange, and the digest of every row
    /// written. The payload plane is not folded here, so `payload_rows` is zero.
    pub fn memory(&self) -> crate::FoldMemory {
        crate::FoldMemory {
            payload_rows: 0,
            exchange_rows: self.pairing.fold().map_or(0, |fold| fold.memory()),
            row_digests: self.digests.allocated_bytes(),
        }
    }
}

impl FieldsMemory {
    /// A memory that has written nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// A memory that has written nothing and writes its rows in `trees`' shape.
    pub fn with_trees(trees: Trees) -> Self {
        Self {
            trees,
            ..Self::default()
        }
    }

    /// Whether the pieces this memory holds joined may be gone on from: it holds
    /// them. A stream's open bytes are bounded by the ledger, and what it kept of
    /// each row is let go with the row.
    fn pieces_may_continue(&self) -> bool {
        self.pieces.is_some()
    }

    /// Open-debt item 924, D9 — whether the pieces this memory holds joined may
    /// be joined on from by a walk that begins again: it holds them, and in every
    /// stream list the rows it has not joined sort, in capture order, after every
    /// row a piece of which it has joined in their direction. A walk then reads
    /// back the rows behind the frontier and joins the rest in the order one walk
    /// over everything joins them.
    fn pieces_ledger_holds(&self, d: &crate::Dissection) -> bool {
        let Some(ledger) = self.pieces.as_ref() else {
            return false;
        };
        let lists = crate::node::stream_list_indices(d);
        d.flows().iter().zip(lists).all(|(flow, list)| {
            let first_held = flow.frames.produced() - flow.frames.len() as u64;
            let from = usize::try_from(ledger.frontier(list).saturating_sub(first_held))
                .unwrap_or(usize::MAX)
                .min(flow.frames.len());
            let mut packet = inherited_order_packet(flow, 0, from).unwrap_or(0);
            (first_held + from as u64..)
                .zip(flow.frames().heads_from(from))
                .all(|(produced, head)| {
                    packet = packet_of_first_byte(flow, &head).unwrap_or(packet);
                    let from_low = E2eSource::of(head.direction).from_low;
                    ledger.joins_next(list, from_low, (packet, produced))
                })
        })
    }

    /// What this memory has done since it was made.
    pub fn stats(&self) -> FieldsStats {
        self.stats
    }

    /// The work of the exchange pairing this memory keeps, for a test.
    #[cfg(test)]
    pub(crate) fn pairing_work(&self) -> crate::FoldStats {
        self.pairing_work
    }

    /// Give up the walk of the container the rows were read again from: the
    /// container a live handle follows has ended and the capture's next one
    /// begins. The walk is otherwise kept only while the bytes handed over digest
    /// as the container it walked, and two containers of one capture can begin
    /// with the same headers; this makes the next call walk the next container
    /// from its first packet whatever its bytes are.
    pub fn forget_container(&mut self) {
        self.walk.reread = None;
        self.forget_heads();
    }

    /// Hold no flow head: the next document under [`Heads::Changed`] writes every
    /// head whole. For a caller whose consumer did not receive the last
    /// document (a live handle whose document was never taken).
    pub fn forget_heads(&mut self) {
        self.heads.by_list.clear();
    }

    /// Keep the exchange pairing, which goes on across front trims, near what the
    /// lists hold.
    ///
    /// It still holds the exchanges whose messages the ceiling has taken, and a
    /// handle that lives for hours would carry every exchange it ever saw. Its
    /// per-row tables can never need more than a few entries per held message (a
    /// row batches a handful of records), so past four per held message and a
    /// floor, and past twice what it last kept, it gives up the rows no list
    /// holds and the exchanges whose request's row is one of them: one pass over
    /// what it keeps per as many new entries. What that costs a reader is only
    /// the pairing of finals whose requests the ceiling had already taken (a row
    /// written after it then names no request, as a reader that began at the
    /// front would have written it).
    fn keep_pairing_to_what_is_held(&mut self, d: &crate::Dissection) {
        let kept = |pairing: &crate::ordered_fold::Resumable<crate::exchange::ExchangeFold>| {
            pairing.fold().map_or(0, |fold| fold.kept_entries())
        };
        let held: usize = d
            .message_lists_with_origin()
            .map(|(_, _, list)| list.len())
            .sum();
        if kept(&self.pairing) <= (4 * held + 1024).max(2 * self.pairing_after_forget) {
            return;
        }
        let first = crate::ordered_fold::first_held(d);
        let keep = |row: &crate::payload::RowKey| crate::ordered_fold::is_held(&first, row);
        for copy in self.pairing.copies_mut() {
            copy.forget_rows(&keep);
            copy.forget_open(&keep);
        }
        self.pairing_after_forget = kept(&self.pairing);
    }

    /// The rows an earlier document wrote and the cursor passes that follow a
    /// message read since it was written: the pairing folded each of them again.
    fn rows_asked_again(&self, coordinates: &dyn RowCoordinates, since: Since) -> WrittenAgain {
        WrittenAgain::of(self.pairing.folded_again().iter().filter_map(|row| {
            let (list, _, _) = row.parts();
            let seq = coordinates.row_seq(list, row.produced())?;
            (seq <= since.after_seq && self.digests.get(seq).is_some()).then_some((seq, *row))
        }))
    }
}

/// [`fields_json_since_coordinated`], and the rows the cursor passes whose text
/// has moved since `memory` last wrote them, written again under `revised`.
///
/// `key` is the text `map` was declared from: the memory is for one text, and
/// another empties it. `map` is borrowed rather than built here because the
/// caller owns the declaration text and its parse.
///
/// For a capture the memory has not seen change, the document is exactly
/// [`fields_json_since_coordinated`]'s with `"revised":[]`; the difference is
/// only ever the rows listed there, so a consumer applies them by `seq` over the
/// rows it holds and appends `messages` as it always did.
pub fn fields_json_since_remembering(
    d: &crate::Dissection,
    capture: &[u8],
    map: Option<&crate::payload::formats::FormatMap<'_>>,
    key: &str,
    coordinates: &dyn RowCoordinates,
    since: Since,
    memory: &mut FieldsMemory,
) -> String {
    fields_json_since_remembering_progress(d, capture, map, key, coordinates, since, memory, None)
        .expect("a walk nobody can stop runs to its end")
}

/// [`fields_json_since_remembering`], reporting how far the walk has got to
/// `progress` and stopping when it says to: the answer is then `None`.
///
/// A document that was stopped is half built, and the walk it advanced is half
/// advanced, so nothing of it is kept: the memory's saved position and walk state
/// are dropped and the next call begins the walk again. The digests of rows written
/// by earlier calls, the node census and the pairing's folds are kept, since the
/// stop did not touch them.
///
/// The end-to-end verdicts are judged for this call over the whole capture; a
/// caller that keeps a judge between calls hands its judgements to
/// [`fields_json_since_judged`] instead.
#[allow(clippy::too_many_arguments)]
pub fn fields_json_since_remembering_progress(
    d: &crate::Dissection,
    capture: &[u8],
    map: Option<&crate::payload::formats::FormatMap<'_>>,
    key: &str,
    coordinates: &dyn RowCoordinates,
    since: Since,
    memory: &mut FieldsMemory,
    progress: Option<&crate::Progress<'_>>,
) -> Option<String> {
    fields_json_since_judged(
        d,
        capture,
        map,
        None,
        key,
        coordinates,
        since,
        memory,
        progress,
    )
}

/// [`fields_json_since_remembering_progress`], with the rows' end-to-end
/// verdicts read from `judged`: the judgements a judge of the whole capture
/// kept under the same declarations between calls ([`crate::E2eMemory`]), which
/// the selection documents of the same handle read too. `None` judges the
/// capture for this call.
///
/// A frame's verdict is the payload plane's, made in capture order over the
/// whole capture, so this memory keeps no counter of its own and a row the
/// cursor passes is not walked to move one.
#[allow(clippy::too_many_arguments)]
pub fn fields_json_since_judged(
    d: &crate::Dissection,
    capture: &[u8],
    map: Option<&crate::payload::formats::FormatMap<'_>>,
    judged: Option<&crate::e2e_plane::E2eTable>,
    key: &str,
    coordinates: &dyn RowCoordinates,
    since: Since,
    memory: &mut FieldsMemory,
    progress: Option<&crate::Progress<'_>>,
) -> Option<String> {
    document_since_judged::<JsonOut>(
        d,
        capture,
        map,
        judged,
        key,
        coordinates,
        since,
        memory,
        progress,
        Heads::Every,
    )
}

/// [`fields_json_since_judged`], writing the flow heads `heads` says. Under
/// [`Heads::Every`] it is that function's document, byte for byte.
///
/// Under [`Heads::Changed`] a flow whose head reads as the one this memory last
/// wrote for its `list_id` is written short, and `memory` holds the heads this
/// document wrote for the next one. A head is left out without being written
/// when the flow has not been changed since that head was written (its revision
/// in its table, `crate::Dissection::flow_revision`) and the head reads nothing
/// besides the flow (no ended chain that names a keyexpr, no comment on one of
/// its packets) and the container could be read again then as now; any other
/// head is written into a scratch and its digest held against the one kept.
/// Only a caller that numbers lists names a flow (`list_id`), so under any
/// other every head is written.
#[allow(clippy::too_many_arguments)]
pub fn fields_json_since_with_heads(
    d: &crate::Dissection,
    capture: &[u8],
    map: Option<&crate::payload::formats::FormatMap<'_>>,
    judged: Option<&crate::e2e_plane::E2eTable>,
    key: &str,
    coordinates: &dyn RowCoordinates,
    since: Since,
    memory: &mut FieldsMemory,
    progress: Option<&crate::Progress<'_>>,
    heads: Heads,
) -> Option<String> {
    document_since_judged::<JsonOut>(
        d,
        capture,
        map,
        judged,
        key,
        coordinates,
        since,
        memory,
        progress,
        heads,
    )
}

/// [`fields_json_since_judged`]'s document in its binary form, written
/// straight: RFC 8949's CBOR, byte for byte the mapping (§6.2) of the JSON
/// [`fields_json_since_judged`] writes at the same state, by the same writer
/// through [`CborOut`] ([`wz_session_core::doc_out`]). The JSON text is never
/// made.
///
/// `memory` holds the digests of the rows it wrote, and those are of the CBOR
/// rows here: a memory used by both doors would compare one encoding's rows
/// with the other's, so a memory that changes encoding begins again, as one
/// that changes declaration text does.
#[allow(clippy::too_many_arguments)]
pub fn fields_cbor_since_judged(
    d: &crate::Dissection,
    capture: &[u8],
    map: Option<&crate::payload::formats::FormatMap<'_>>,
    judged: Option<&crate::e2e_plane::E2eTable>,
    key: &str,
    coordinates: &dyn RowCoordinates,
    since: Since,
    memory: &mut FieldsMemory,
    progress: Option<&crate::Progress<'_>>,
) -> Option<alloc::vec::Vec<u8>> {
    document_since_judged::<CborOut>(
        d,
        capture,
        map,
        judged,
        key,
        coordinates,
        since,
        memory,
        progress,
        Heads::Every,
    )
}

/// [`fields_cbor_since_judged`], writing the flow heads `heads` says: the CBOR
/// form of [`fields_json_since_with_heads`]'s document.
#[allow(clippy::too_many_arguments)]
pub fn fields_cbor_since_with_heads(
    d: &crate::Dissection,
    capture: &[u8],
    map: Option<&crate::payload::formats::FormatMap<'_>>,
    judged: Option<&crate::e2e_plane::E2eTable>,
    key: &str,
    coordinates: &dyn RowCoordinates,
    since: Since,
    memory: &mut FieldsMemory,
    progress: Option<&crate::Progress<'_>>,
    heads: Heads,
) -> Option<alloc::vec::Vec<u8>> {
    document_since_judged::<CborOut>(
        d,
        capture,
        map,
        judged,
        key,
        coordinates,
        since,
        memory,
        progress,
        heads,
    )
}

/// [`fields_cbor_since_with_heads`]'s document with its keys numbered by
/// [`crate::numbered_keys::RowFactsKeys`]
/// ([`wz_session_core::doc_out::NumberedCborOut`]): written in one pass, and
/// the text-key document once each number is read back as its text. A memory
/// holds one encoding, so asking `memory` for the other form begins it again.
#[allow(clippy::too_many_arguments)]
pub fn fields_numbered_cbor_since_with_heads(
    d: &crate::Dissection,
    capture: &[u8],
    map: Option<&crate::payload::formats::FormatMap<'_>>,
    judged: Option<&crate::e2e_plane::E2eTable>,
    key: &str,
    coordinates: &dyn RowCoordinates,
    since: Since,
    memory: &mut FieldsMemory,
    progress: Option<&crate::Progress<'_>>,
    heads: Heads,
) -> Option<alloc::vec::Vec<u8>> {
    document_since_judged::<
        wz_session_core::doc_out::NumberedCborOut<crate::numbered_keys::RowFactsKeys>,
    >(
        d,
        capture,
        map,
        judged,
        key,
        coordinates,
        since,
        memory,
        progress,
        heads,
    )
    .map(wz_session_core::doc_out::Numbered::into_bytes)
}

/// The since-document of [`fields_json_since_judged`] in `W`'s encoding.
#[allow(clippy::too_many_arguments)]
fn document_since_judged<W: DocOut>(
    d: &crate::Dissection,
    capture: &[u8],
    map: Option<&crate::payload::formats::FormatMap<'_>>,
    judged: Option<&crate::e2e_plane::E2eTable>,
    key: &str,
    coordinates: &dyn RowCoordinates,
    since: Since,
    memory: &mut FieldsMemory,
    progress: Option<&crate::Progress<'_>>,
    heads: Heads,
) -> Option<W::Done> {
    let limit = map.map(|m| m.value_limit()).unwrap_or_default();
    if memory.key.as_deref() != Some(key)
        || memory.encoding != Some(W::ENCODING)
        || memory.limit != limit
    {
        let nodes = core::mem::take(&mut memory.nodes);
        let pairing = core::mem::take(&mut memory.pairing);
        let pairing_work = memory.pairing_work;
        let pairing_after_forget = memory.pairing_after_forget;
        *memory = FieldsMemory {
            key: Some(String::from(key)),
            encoding: Some(W::ENCODING),
            limit,
            trees: memory.trees,
            nodes,
            pairing,
            pairing_work,
            pairing_after_forget,
            ..FieldsMemory::default()
        };
    }
    // The node census and the pairing below go on ACROSS a front trim: this memory
    // keeps the history of what it has folded, because the rows it writes are a
    // function of that history and a trim must not make every later call cost the
    // whole capture. See `crate::Dissection::goes_on_since`.
    let grouping = crate::node::SessionGrouping::of(&memory.nodes.nodes(d));
    let origin_ms = d.capture_origin_ms();
    // Which request each `ResponseFinal` row closed, and the binding each keyexpr
    // id had at each packet: the exchange plane's own fold, continued from where
    // the last call stopped (it begins again only where the lists or the sessions
    // it was made over are others, which is what the census planes do too), and
    // the same tables for the comparison below and for the document, so the two
    // cannot differ on them.
    memory.keep_pairing_to_what_is_held(d);
    let begun = memory.pairing_work.restarts;
    let stopped = memory
        .pairing
        .advance(d, &grouping, &mut memory.pairing_work, progress, || {
            crate::exchange::ExchangeFold::begin(d, &crate::filter::Filter::any(), &grouping)
        })
        .is_none();
    if stopped {
        // Which rows the next call's walk of it folds again is not known: the
        // next one goes over every row.
        memory.saved = None;
        return None;
    }
    let pairing_went_on = memory.pairing_work.restarts == begun;
    // Whether a rule binds a key to a segment profile, which makes the pieces
    // joined before a row part of what the walk's result depends on.
    let joins_pieces = map.is_some_and(|m| m.has_segment_rules());
    // The capture is an extension of the one the last call saw, and the messages
    // that arrived since, when it is. Of the grouping a row reads its list's
    // owners and nothing else, and those only where it holds a network message,
    // so a session given to a list that carried none moves no row. A trim of a
    // list's FRONT does not end it here: the rows already written were written
    // from the history this memory holds, and the messages a ceiling took are not
    // rows that can still be asked for.
    //
    // A message among them can sort before rows already written, having waited
    // behind a loss: then the rows that follow it, which the pairing's fold names,
    // are the ones that may read otherwise. Of the pieces a segment rule joins,
    // what was kept of each row still stands where no piece now read comes before
    // one already joined in its stream; a stream is one key's, so where such a
    // message declares a key, or where that order does not hold, every row is
    // asked again.
    let extension = memory
        .saved
        .as_ref()
        .filter(|saved| saved.origin_ms == origin_ms)
        .and_then(|saved| {
            d.goes_on_since(
                &saved.grouping,
                &saved.marks,
                &grouping,
                crate::filter::MovingFacts::default(),
                true,
            )
        })
        .filter(|on| on.new.late.is_none() || pairing_went_on);
    // What this memory keeps by a list's place is named by where the list stands
    // now before anything reads it. The pairing's fold renames its own.
    if let Some(on) = extension.as_ref().filter(|on| !on.moves.stand()) {
        memory.walk.relist(&on.moves);
        if let Some(pieces) = &mut memory.pieces {
            pieces.relist(&on.moves);
        }
    }
    // Whether a list of a QUIC connection holds a message.
    let quic_held = d.message_lists_with_origin().any(|(_, origin, list)| {
        matches!(
            origin,
            crate::MessageListOrigin::QuicStream(_) | crate::MessageListOrigin::QuicDatagram
        ) && list.produced() > 0
    });
    let advance = extension.filter(|on| {
        on.new.late.is_none()
            || !joins_pieces
            || (!quic_held && memory.pieces_ledger_holds(d) && !on.new.declares_late())
    });
    let continues = advance.is_some();
    let late = advance.as_ref().is_some_and(|on| on.new.late.is_some());
    // The heads the last document wrote are what the consumer holds only while
    // it goes on from that document: from a cursor at or past its ceiling.
    if memory
        .saved
        .as_ref()
        .is_some_and(|saved| since.after_seq < saved.through_seq)
    {
        memory.forget_heads();
    }
    // The end-to-end judgements every row of this call reads: the caller's, or
    // made here once for the probe and the document alike.
    let judged: Option<crate::e2e_plane::E2eTable> = match (judged, map) {
        (Some(judged), _) => Some(judged.clone()),
        (None, Some(m)) if m.judges_samples() => Some(crate::e2e_plane::judge_capture(
            d,
            &grouping,
            m,
            Some(coordinates),
        )),
        (None, _) => None,
    };

    // WHETHER THE WALK MAY CONTINUE from where the last one stopped. Every
    // condition is one the walk's own result depends on:
    //
    // * the capture is an extension of the last (`advance`) and every message that
    //   arrived sorts after what it held, so the order the rows are written in is
    //   the one the last walk left, plus what arrived;
    // * the cursor is at or above the last document's ceiling, so every message
    //   the walk would skip is a row the cursor passes;
    // * no skipped row had no sequence number (one is written by every
    //   since-document) and none is a scouting row the list was trimmed under;
    // * when a segment rule binds a key to a profile, the pieces the last walk
    //   left joined are held (a piece's verdict is a fact about the pieces before
    //   it, and a row not visited would not join it). An end-to-end rule asks
    //   nothing here: the payload plane judged every frame of the capture in
    //   capture order, and a row reads its own;
    // * no QUIC list holds a message, because the datagram walk folds those into
    //   the table after each flow and that fold is not repeatable;
    // * the container is the one the saved cursor was walking.
    let resume_plans = (|| {
        let saved = memory.saved.as_ref()?;
        advance.as_ref().filter(|_| !late)?;
        if since.after_seq < saved.through_seq
            || (joins_pieces && !memory.pieces_may_continue())
            || memory
                .walk
                .stream
                .iter()
                .chain(memory.walk.datagram.iter())
                .any(|w| w.unnumbered)
            || quic_held
            || memory.walk.stream.len() > d.flows().len()
            || memory.walk.datagram.len() > d.datagram_flows().len()
        {
            return None;
        }
        let container = memory.walk.reread.as_ref()?;
        if !container.readable || !container.reads(capture) {
            return None;
        }
        for (walk, flow) in memory.walk.datagram.iter().zip(d.datagram_flows()) {
            // A scouting list that produced FEWER than the walk saw is another
            // list; one whose front moved is the same list, trimmed, and the
            // walk goes on from the first message it did not see.
            if walk.scouting_produced > flow.scouting.produced()
                || walk.produced > flow.frames.produced()
            {
                return None;
            }
        }
        let stream_lists = crate::node::stream_list_indices(d);
        let mut plans = Vec::with_capacity(d.flows().len());
        for (i, flow) in d.flows().iter().enumerate() {
            let first_held = flow.frames.produced() - flow.frames.len() as u64;
            let (start, packet, after) = match memory.walk.stream.get(i) {
                // A flow the last walk did not see: nothing walked of it yet.
                None => (0, 0, None),
                Some(walk) => {
                    if walk.produced > flow.frames.produced() {
                        return None;
                    }
                    (
                        walk.resume_position(first_held),
                        walk.order_packet,
                        walk.order_last,
                    )
                }
            };
            // Open-debt item 924, D9 — from the window's first row when no row
            // before it has to be visited, which is the producer's own rule
            // (`RowTags::first_unpassed`; a continuing walk has no row to write
            // again and no cap): the rows between are passed and ordered by
            // nobody, and the order of the window's own rows is their keys'.
            let window_start = match stream_lists.get(i).copied() {
                Some(list) => {
                    let first = first_unpassed_position(
                        |produced| coordinates.row_seq(list, produced),
                        first_held,
                        start,
                        flow.frames.len(),
                        since.after_seq,
                    );
                    // Under a segment rule, no later than the first row the
                    // ledger has not joined, as the producer has it.
                    match memory.pieces.as_ref().filter(|_| joins_pieces) {
                        None => first,
                        Some(ledger) => {
                            let joined = ledger.frontier(list).saturating_sub(first_held);
                            first
                                .min(usize::try_from(joined).unwrap_or(usize::MAX))
                                .max(start)
                        }
                    }
                }
                None => start,
            };
            let (start, packet, after) = if window_start > start {
                let packet = inherited_order_packet(flow, start, window_start).unwrap_or(packet);
                (window_start, packet, None)
            } else {
                (start, packet, after)
            };
            // The order is made for the messages THIS document covers and no more, so
            // the cost of a window is the size of the window and not of the list
            // behind it. The walker finds the same end by the same rule.
            let end = window_end(
                coordinates,
                stream_lists.get(i).copied(),
                first_held,
                start,
                flow.frames.len(),
                since.through_seq,
            );
            plans.push(flow.capture_order_from(start, packet, after, end));
            plans.last()?.as_ref()?;
        }
        Some(plans)
    })();
    let resume = resume_plans.is_some();
    // Of the rows already written, the ones to be held against what they read:
    // none when every new message follows them, the ones that follow the first of
    // them when one does not, and every row (`None`) when the capture is another.
    let asked_again = continues.then(|| match late {
        true => memory.rows_asked_again(coordinates, since),
        false => WrittenAgain::default(),
    });
    // The pieces this walk joins against: the last walk's when it goes on from
    // there. Open-debt item 924, D9 — and when it begins again, too, with what
    // they joined of each row, when they are still this capture's and every row
    // they have not joined sorts after every row they have; otherwise none.
    let ledger_kept = joins_pieces && (resume || (continues && memory.pieces_ledger_holds(d)));
    let fold = memory
        .pairing
        .fold_mut()
        .expect("the walk above left the fold it made or went on with");
    let pairing_table = fold.table();
    // A document over QUIC streams folds their declarations into the bindings
    // after each flow, which the fold took in capture order: a copy for it.
    let mut own_spaces = quic_held.then(|| fold.spaces_mut().clone());
    let spaces = match own_spaces.as_mut() {
        Some(own) => own,
        None => fold.spaces_mut(),
    };
    let closings: Option<&PairingTable> = Some(&pairing_table);

    let mut pieces = memory.pieces.take().filter(|_| ledger_kept);
    let mut revised = WrittenAgain::default();
    if memory.saved.is_some() && !memory.digests.is_empty() {
        // The rows to hold against the digests remembered: every one, or the ones
        // that follow a message read late.
        let asked = asked_again.as_ref();
        if asked.is_some_and(|asked| asked.rows.is_empty()) {
            memory.stats.unchanged += 1;
        } else {
            // Each written once into a scratch. Every row is joined into a
            // SEPARATE ledger, which the document's own must not find joined;
            // the rows that follow a message read late are read back from the
            // document's own, which joins what they are not. The end-to-end
            // judgements are the same ones the document reads.
            let ledger = asked.and_then(|_| pieces.take()).unwrap_or_default();
            let declared = map.map(|m| declared_run(m, ledger, judged.as_ref()));
            let probe = RowSink::<W::Done>::new(asked.cloned().unwrap_or_default());
            let mut no_heads = HeldHeads::default();
            let mut no_stats = FieldsStats::default();
            let _ = document_selected::<W>(
                d,
                capture,
                None,
                declared.as_ref(),
                &grouping,
                RowAttachments {
                    verdicts: None,
                    coordinates: Some(coordinates),
                    // Past a cursor above every row only the ones asked for are
                    // written.
                    since: asked.map(|_| Since {
                        after_seq: u64::MAX,
                        through_seq: u64::MAX,
                    }),
                    sink: Some(&probe),
                    closings,
                    progress,
                    walk: asked.map(|_| WalkRun {
                        state: &mut memory.walk,
                        spaces: &mut *spaces,
                        resume: false,
                        plans: Vec::new(),
                        heads: HeadsRun {
                            held: &mut no_heads,
                            stats: &mut no_stats,
                            leave_unchanged: false,
                        },
                    }),
                    // The digests are of the rows this memory writes, so the probe
                    // writes them in the memory's shape.
                    trees: memory.trees,
                },
            );
            // A probe that was stopped holds the digests of some rows only, and
            // comparing them to the rows held would call every other row moved.
            if crate::progress::cancelled(progress) {
                memory.saved = None;
                memory.walk = WalkState::default();
                return None;
            }
            if asked.is_some() {
                pieces = declared
                    .filter(|_| ledger_kept)
                    .map(Declarations::into_ledger);
            }
            let (now, _) = probe.into_parts();
            let moved = |seq: u64| match (memory.digests.get(seq), now.get(seq)) {
                (Some(was), Some(is)) => was != is,
                _ => false,
            };
            match asked {
                Some(asked) => {
                    memory.stats.asked_again += asked.rows.len() as u64;
                    memory.stats.messages_walked += memory.walk.visited();
                    revised = WrittenAgain::of(
                        asked
                            .rows
                            .iter()
                            .filter(|(seq, _)| moved(**seq))
                            .map(|(seq, row)| (*seq, *row)),
                    );
                    memory.digests.extend_from(&now);
                }
                None => {
                    revised.anywhere = memory
                        .digests
                        .iter()
                        .map(|(seq, _)| seq)
                        .filter(|seq| *seq <= since.after_seq && moved(*seq))
                        .collect();
                    // The rows still held are the ones the probe saw: a row a
                    // ceiling trimmed has no digest to keep. A row the probe read as
                    // `declined` has none either: a memory's column is built from
                    // the probe's, which holds no cell for such a row.
                    memory.digests = crate::digest_column::DigestColumn::new();
                    memory.digests.extend_from(&now);
                    memory.stats.compared += 1;
                }
            }
        }
    }

    let sink = RowSink::<W::Done>::new(revised);
    let declared = map.map(|m| declared_run(m, pieces.unwrap_or_default(), judged.as_ref()));
    // The marks an extension handed back are the marks of the capture as it
    // stands, so they are not made again from the first message (which is a sort
    // of every message and would put the cost back).
    let advance_marks = advance.map(|on| on.new.marks);
    let document = document_selected::<W>(
        d,
        capture,
        None,
        declared.as_ref(),
        &grouping,
        RowAttachments {
            verdicts: None,
            coordinates: Some(coordinates),
            since: Some(since),
            sink: Some(&sink),
            closings,
            progress,
            walk: Some(WalkRun {
                state: &mut memory.walk,
                spaces,
                resume,
                plans: resume_plans.unwrap_or_default(),
                heads: HeadsRun {
                    held: &mut memory.heads,
                    stats: &mut memory.stats,
                    leave_unchanged: heads == Heads::Changed,
                },
            }),
            trees: memory.trees,
        },
    );
    // A document that was stopped is half built and the walk it advanced is half
    // advanced: keep none of it, and let the next call begin the walk again. The
    // heads it wrote were never delivered.
    if crate::progress::cancelled(progress) {
        memory.saved = None;
        memory.walk = WalkState::default();
        memory.pieces = None;
        memory.forget_heads();
        return None;
    }
    // What this call visited, which each list's producer recorded. Summed after
    // the call and not as a difference of two sums of lengths, because a front
    // trim makes a list SHORTER between two calls and the difference would then
    // be negative.
    memory.stats.messages_walked += memory.walk.visited();
    if resume {
        memory.stats.resumed += 1;
    } else {
        memory.stats.restarted += 1;
    }
    let (written, kept) = sink.into_parts();
    memory.stats.revised_rows += kept.len() as u64;
    memory.digests.extend_from(&written);
    // The digests of rows a ceiling has since taken answer nothing: no later call
    // can compare a row the handle no longer holds. Dropped once they outnumber
    // the held rows by a fraction, so the memory follows the handle's size and a
    // call does not pass over the whole map for the sake of a few rows.
    if memory.digests.len() > 256 {
        // The count first: the ranges are only asked for when the digests have
        // outgrown the rows held, which is once per fraction of them and not per call.
        if let Some(held) = coordinates.held_row_count() {
            if memory.digests.len() as u64 > held + held / 4 + 256 {
                if let Some(ranges) = coordinates.held_seq_ranges() {
                    memory.digests.retain(|seq| seq_in_ranges(&ranges, seq));
                }
            }
        }
    }
    let marks = match advance_marks {
        Some(marks) => marks,
        None => {
            d.capture_order_since(None)
                .expect("a walk with nothing remembered has nothing to disagree with")
                .1
        }
    };
    // The pieces the walk leaves joined, for the next one to join the pieces that
    // arrive against. A walk that joined nothing leaves none.
    memory.pieces = declared
        .filter(|_| joins_pieces)
        .map(Declarations::into_ledger);
    memory.saved = Some(FieldsSaved {
        marks,
        grouping,
        origin_ms,
        through_seq: since.through_seq,
    });
    if let Some(p) = progress {
        p.finish();
    }
    Some(document)
}

/// The declarations a since-document's walk reads by: `map`, joining pieces
/// against `ledger`, and writing the end-to-end verdicts `judged` holds.
fn declared_run<'a>(
    map: &'a crate::payload::formats::FormatMap<'a>,
    ledger: crate::segment_chain::PieceLedger,
    judged: Option<&crate::e2e_plane::E2eTable>,
) -> Declarations<'a> {
    let run = Declarations::with_ledger(map, ledger);
    match judged {
        Some(judged) => run.reading(judged.clone()),
        None => run,
    }
}

/// A digest of the first bytes of a capture container and of the bytes just before
/// `consumed`: what says the bytes handed over now are the container a saved walk
/// was reading, and not another that happens to be as long.
fn container_fingerprint(capture: &[u8], consumed: usize) -> u64 {
    let end = consumed.min(capture.len());
    let mut hash = fnv1a(0xcbf2_9ce4_8422_2325, &capture[..capture.len().min(32)]);
    hash = fnv1a(hash, &capture[end.saturating_sub(16)..end]);
    hash
}

/// FNV-1a over `bytes`, from `seed`: a change detector and not a security digest,
/// the same on every build.
pub(crate) fn fnv1a(seed: u64, bytes: &[u8]) -> u64 {
    let mut hash = seed;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// The cursor a since-document is made against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Since {
    /// Rows with a sequence number at or below this are not written.
    pub after_seq: u64,
    /// The last sequence number the document covers, carried into
    /// `window.through_seq`: the cursor to give next. A row numbered above it is
    /// neither written nor walked.
    ///
    /// For a document that is not windowed this is the highest number the handle
    /// had issued when the document was made, so no row is above it. A caller that
    /// wants a bounded document passes a smaller one (a handle's `max_rows` is
    /// `after_seq + max_rows`), and asks again from it for the rest.
    pub through_seq: u64,
}

/// Whether a row writes the FIELD TREES its walks made.
///
/// # What a row is without them
///
/// A row's `fields` is the tree the field walker made of the message's bytes, and a
/// completed chain's `above_transport.fields` is the tree of each record the joined
/// buffer held. They are most of a row (measured on a capture of small pushes: see
/// `benches/fields_row_cost.rs`), and a consumer that lists rows uses none of them:
/// the list reads what the row SAYS about the message (`carried`, `payload_decode`,
/// `above_transport`, `sn`, `chain`, `first_byte`, `l2`), and it asks for one
/// message's tree when that message is picked.
///
/// [`Trees::Left`] writes every key of the row but those two, from the same walk and
/// by the same writer; nothing else about the row changes. A document written so is
/// the `row_facts` document and says so in its envelope, so its rows cannot be read
/// as field-document rows the walker declined.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Trees {
    /// Every key, the trees included: every document but the row-facts door's.
    #[default]
    Written,
    /// Every key but the two trees: the row-facts door's document.
    Left,
}

/// The cells of a row that a LATER document may write differently from the one
/// that first wrote the row, while the row is still held. Every cell of a row
/// that is in neither this list nor [`RETIRABLE_ROW_CELLS`] is the value the row
/// was written with, at every later state.
///
/// A path is the row object's own keys joined by `/`, with `[]` for any element
/// of an array and a trailing `/**` for everything beneath. The list is DERIVED
/// from what a row's writer reads, not collected from runs: a row is written from
/// the frame it stands for (fixed once it is decoded), the message bytes and the
/// packet map behind them (see [`RETIRABLE_ROW_CELLS`]), the keyexpr table, the
/// end-to-end judge's counters, the exchange pairing and the caller's
/// declarations. Only those last four can differ between two renderings of a
/// row that is still held, and each names its cells:
///
/// * **The keyexpr table** is folded over every list in capture order, and a
///   declaration is stamped with the packet it went past at. A declaration that
///   is DECODED later than a packet that arrived after it — a TCP segment that
///   arrived ahead of the one before it is held until the gap fills — still
///   carries the earlier packet, so a reference written unresolved before it was
///   decoded is written resolved after. The cells that read the table are the
///   `keyexpr`, `keyexpr_cause` and `keyexpr_id` of each `carried` entry, the same
///   three of each `above_transport.carried` entry (a reference inside a completed
///   chain, read from the joined buffer), and everything under `payload_decode` — the row's
///   own and each `above_transport.carried` entry's — whose verdict starts from
///   the resolved key.
/// * **The end-to-end judge** keeps a counter per slot, and a frame's verdict
///   depends on the frames of its slot BEFORE it in the document. A front trim
///   makes a slot's oldest retained frame its first reception, a zid learned
///   late turns an unjudged verdict into a judged one, and a key that resolves
///   late brings the block itself into being. The cells are everything under
///   the `e2e` key of each `carried` entry and of each `above_transport.carried`
///   entry, the key included.
/// * **The exchange pairing** names, on a final's `carried` entry, the request it
///   closed (`closes`), and on a response's the request it answered (`answers`);
///   a front trim that takes the request leaves the final or the response held
///   and unpaired. The cells are everything under `closes` and `answers`.
/// * **The caller's declarations** are an input of every document: a row written
///   under one declaration text and read under another differs under
///   `payload_decode` for that reason, which is the same subtree.
///
/// What is NOT here, and was measured to hold: `direction`, `offset_space`,
/// `message_at`, `packet`, the four coordinates and `seq`, `sn`, and the rest of
/// `chain` (`outcome`, `reason`) are read off the decoded frame. `chain.chain_id`
/// is not here either, and it WAS until a list began to keep the chain fold of the
/// messages it discards: the identity is counted from the first message the list
/// EVER held, so a front trim renumbers nothing and a consumer may keep it across
/// documents. A chain result
/// arrives as a NEW row, the one that completed it, and not as a change to an
/// earlier fragment's. Giving up on a reassembly gap (a handle's `end` call)
/// releases held messages as new rows and changes none that was already written.
///
/// The flow object around the rows — `context`, `shown`, `omitted`,
/// `disagreements` — is not a row and is not covered.
pub const REVISABLE_ROW_CELLS: &[&str] = &[
    "/above_transport/carried[]/answers/**",
    "/above_transport/carried[]/closes/**",
    "/above_transport/carried[]/e2e/**",
    "/above_transport/carried[]/keyexpr",
    "/above_transport/carried[]/keyexpr_cause",
    "/above_transport/carried[]/keyexpr_id",
    "/above_transport/carried[]/keyexpr_source",
    "/above_transport/carried[]/keyexpr_suffix",
    "/above_transport/carried[]/payload_decode/**",
    "/above_transport/carried[]/segment/**",
    "/above_transport/carried[]/transfer_message/**",
    "/carried[]/e2e/**",
    "/carried[]/keyexpr",
    "/carried[]/keyexpr_cause",
    "/carried[]/keyexpr_id",
    "/carried[]/keyexpr_source",
    "/carried[]/keyexpr_suffix",
    "/carried[]/segment/**",
    "/carried[]/transfer_message/**",
    // A final's `closes` (on its `carried` entry) names the request the exchange
    // plane paired it with, and the pairing needs the request to still be held: a
    // front trim that takes the request leaves the final held and unpaired, so
    // `closes` becomes an object of nulls where it named a request, and
    // `request_seq` becomes `null` when only the request's row went.
    "/carried[]/closes/**",
    // A response's `answers` names the request the same pairing gave it, and
    // reads the same way when a trim takes the request.
    "/carried[]/answers/**",
    "/payload_decode/**",
];

/// The cells that read differently when the row's BYTES are gone.
///
/// A stream row is walked from the reassembled bytes of its message, and the
/// per-direction byte ceiling discards them from the front. A row written before
/// that reads as walked; the same row written after it is written as declined —
/// `message_bytes` answers `Retired`, so the writer takes the other branch and
/// writes `declined` in place of the walk, and the packet map that names the
/// message's first byte goes with the bytes. These are the cells of that swap.
///
/// A consumer that already holds the row keeps a true row: the bytes were the
/// message's when it was written. What it must not do is re-request the row and
/// treat a `declined` where it holds a walk as a correction. A datagram row is
/// re-read from the capture container the caller holds and is subject to it only
/// where it completed a message joined out of others.
pub const RETIRABLE_ROW_CELLS: &[&str] = &[
    "/above_transport",
    "/carried",
    "/declined",
    "/declined_by",
    "/fields",
    "/first_byte",
    "/l2",
    "/name",
    // Revision 81: the comments of the packet holding the first byte, read
    // through the same packet map, which goes with the bytes.
    "/packet_comments",
    // Revision 64: the walk's own facts go with the walk.
    "/transport_header",
    "/unnamed_extensions",
];

/// Does `pattern` — a path in the syntax [`REVISABLE_ROW_CELLS`] states — name
/// `path`? One function, so a consumer applying the list and the test that holds
/// it to the measurement are not two readings of the same syntax.
pub fn names_row_cell(pattern: &str, path: &str) -> bool {
    match pattern.strip_suffix("/**") {
        Some(subtree) => path == subtree || path.starts_with(&alloc::format!("{subtree}/")),
        None => pattern == path,
    }
}

/// The numbering a record door gave the lists of one dissection.
///
/// A trait rather than a map handed in, because the numbering is the CALLER's:
/// this crate renders rows and has no business minting the ids a handle in
/// another crate publishes. The two questions are the two kinds of list a row
/// can come from.
pub trait RowCoordinates {
    /// The id for the list at `list` in `Dissection::message_lists_with_origin`
    /// order, or `None` for a list the caller does not number.
    fn list_id(&self, list: usize) -> Option<u64>;
    /// The id for `flow`'s SCOUTING list, which is not in that enumeration.
    fn scouting_list_id(&self, flow: &crate::link::FlowKey) -> Option<u64>;
    /// The ROW SEQUENCE NUMBER of the message at produced-index
    /// `produced` of the list at `list`, or `None` when the caller numbers no
    /// rows.
    ///
    /// A sequence number is the handle's own count of rows it has issued, in the
    /// order it first issued them: unique, increasing, and untouched by a front
    /// trim or by a list being replaced. The produced-index is the list's own
    /// absolute counter (how many messages it has ever produced, minus how many
    /// it still holds, plus the position), which is what makes the answer
    /// independent of how many messages a ceiling has already discarded.
    ///
    /// A default of `None`, and that is the true answer for a numbering that
    /// issues none: the two implementations that pre-date this method number
    /// LISTS and say nothing about rows, and a row with no sequence number is
    /// written without the key rather than with an invented one.
    fn row_seq(&self, _list: usize, _produced: u64) -> Option<u64> {
        None
    }
    /// [`Self::row_seq`] for a message of `flow`'s SCOUTING list.
    fn scouting_row_seq(&self, _flow: &crate::link::FlowKey, _produced: u64) -> Option<u64> {
        None
    }
    /// The sequence numbers of the rows the caller STILL HOLDS, as inclusive
    /// `(first, last)` ranges in ascending order, disjoint and not adjacent; or
    /// `None` for a numbering that cannot say.
    ///
    /// What a memory that keeps something per row asks, to give up what it keeps
    /// for rows a front trim has taken: a row the caller no longer holds can never
    /// be passed, compared or written again, and a memory that kept every row it
    /// ever saw would grow with the life of a handle whose ceilings exist to stop
    /// that. `None` is the true answer for a numbering that issues none, and the
    /// memory then keeps what it has.
    fn held_seq_ranges(&self) -> Option<Vec<(u64, u64)>> {
        None
    }
    /// How many rows the caller STILL HOLDS, or `None` for a numbering that cannot say.
    ///
    /// The count alone, for a memory that only needs to know whether it has outgrown
    /// what is held before it asks for the ranges: the ranges are sorted and merged
    /// from every run of every list, which grows with the number of calls, and a call
    /// that wants no pruning should not pay for them. The default is the ranges' sum.
    fn held_row_count(&self) -> Option<u64> {
        self.held_seq_ranges()
            .map(|ranges| ranges.iter().map(|(first, last)| last - first + 1).sum())
    }
    /// How many of the rows numbered after `after` and up to `through` the caller
    /// STILL HOLDS, or `None` for a numbering that cannot say: what a window's
    /// document says is missing from it. The default counts the ranges'.
    fn held_rows_between(&self, after: u64, through: u64) -> Option<u64> {
        self.held_seq_ranges().map(|ranges| {
            ranges
                .iter()
                .map(|&(first, last)| numbers_between(first, last, after, through))
                .sum()
        })
    }
    /// The number the first packet of the container the document is handed
    /// takes in the rows' numbering: `0` for a dissection read from one
    /// container from its first packet, and for a live handle that went on into a
    /// later container of its capture the number that container began at. A row
    /// whose packet comes before it was in an earlier container and is not read
    /// again.
    fn container_first_packet(&self) -> usize {
        0
    }
}

/// How many of the numbers `first..=last` come after `after` and up to `through`.
pub fn numbers_between(first: u64, last: u64, after: u64, through: u64) -> u64 {
    let from = first.max(after.saturating_add(1));
    last.min(through).saturating_add(1).saturating_sub(from)
}

/// The position, in a list whose oldest held message has produced-index
/// `first_held` and which holds `len` messages, of the first message from
/// `start` that is numbered past `through_seq`: where a window ends in it, or
/// `len` when the window covers the rest.
///
/// ONE rule for the two places that need it, and the same one [`RowTags`] applies
/// to a row: a message with no sequence number is never past the window. A list
/// numbers its messages in order, so everything from the first one past it is
/// past it too, and the scan stops there: it costs the size of the window.
fn window_end(
    coordinates: &dyn RowCoordinates,
    list: Option<usize>,
    first_held: u64,
    start: usize,
    len: usize,
    through_seq: u64,
) -> usize {
    let Some(list) = list else {
        return len;
    };
    (start..len)
        .find(|&position| {
            coordinates
                .row_seq(list, first_held + position as u64)
                .is_some_and(|seq| seq > through_seq)
        })
        .unwrap_or(len)
}

/// Whether `seq` lies in one of `ranges`, which are ascending and disjoint (see
/// [`RowCoordinates::held_seq_ranges`]).
pub(crate) fn seq_in_ranges(ranges: &[(u64, u64)], seq: u64) -> bool {
    let at = ranges.partition_point(|(_, last)| *last < seq);
    ranges.get(at).is_some_and(|(first, _)| *first <= seq)
}

/// R2458 (open-debt item 703) — the same document, against a grouping the
/// caller already has.
///
/// The shape `crate::agg::aggregate_grouped` and `crate::payload::payloads_grouped`
/// set at R2457 and for their reason: the node census must be complete before
/// the first keyexpr fold, and a consumer rendering several planes has already
/// paid for it. Handed in, the second walk is not made at all.
///
/// See `crate::node::session_grouping` for the ordering cost this imposes, and
/// [`crate::agg::KeyexprSpaces`] for what the grouping buys — a declaration on
/// one link of a `max_links: 2` session reaching a reference on the other.
pub fn fields_json_grouped(
    d: &crate::Dissection,
    capture: &[u8],
    max_messages_shown_per_flow: Option<usize>,
    declarations: Option<&Declarations<'_>>,
    grouping: &crate::node::SessionGrouping,
) -> String {
    fields_json_selected(
        d,
        capture,
        max_messages_shown_per_flow,
        declarations,
        grouping,
        RowAttachments::default(),
    )
}

/// What a caller attaches to the ROWS of the field document beyond the walk:
/// the selector's verdicts, the record coordinates and row numbers of a live
/// handle, and a cursor.
///
/// One value for the reason [`RowTags`] is one: `fields_json_selected` was at
/// clippy's bound of seven arguments, and each of these is the same kind of
/// input — something that joins a row to, or picks it out by, a fact outside
/// this document. All three default to absent, which is the document a capture
/// door writes.
///
/// `D` is what a row of the document's encoding is held as ([`RowSink`]).
struct RowAttachments<'a, D> {
    verdicts: Option<&'a RowJudgement>,
    coordinates: Option<&'a dyn RowCoordinates>,
    since: Option<Since>,
    /// What a since-document remembers of the rows it writes and which earlier
    /// rows it writes again. Absent for every document that remembers nothing.
    sink: Option<&'a RowSink<D>>,
    /// The exchange plane's pairing of requests and finals, when the caller
    /// already holds it (a selector's walk made one, or a live handle kept one
    /// between calls). Absent: the document makes the pairing itself, over the
    /// identity selector. The pairing does not depend on a selector, so any table
    /// the exchange plane made says the same thing about which request a final
    /// closed.
    closings: Option<&'a PairingTable>,
    /// Told how far the walk has got, and able to stop it. Absent for a document
    /// nobody is watching. A walk that was stopped returns a partial document, and
    /// its caller reads [`Progress::cancelled`](crate::Progress::cancelled) and
    /// throws it away.
    progress: Option<&'a crate::Progress<'a>>,
    /// The walker's own state, kept between calls, and whether this call
    /// continues it. Absent for every document that keeps none.
    walk: Option<WalkRun<'a>>,
    /// Whether the rows write the trees their walks made. Every door but the
    /// row-facts door writes them.
    trees: Trees,
}

// By hand, not derived: a derive would ask `D` for a default, and `D` is only
// ever behind the reference.
impl<D> Default for RowAttachments<'_, D> {
    fn default() -> Self {
        Self {
            verdicts: None,
            coordinates: None,
            since: None,
            sink: None,
            closings: None,
            progress: None,
            walk: None,
            trees: Trees::default(),
        }
    }
}

/// What names the request a `ResponseFinal` row closed: the exchange plane's
/// pairing.
type PairingTable = crate::exchange::ExchangeTable;

/// What the field walker keeps of ONE message list between calls: where it
/// stopped and the folds it left, so a walk that continues visits only the
/// messages that arrived.
#[derive(Clone, Debug, Default)]
pub(crate) struct ListWalk {
    /// Messages this walk visited (a message a cursor passed without visiting is
    /// not counted): what the memory's work counter sums.
    visited: usize,
    /// How many messages of the list the walk had been over when it stopped: all it
    /// had produced, or the ones before the end of the window when the window ended
    /// inside it. The messages BELOW this were walked, so a walk that continues
    /// starts at the first held message at or past it ([`Self::resume_position`]),
    /// wherever a front trim has since put the front. A produced-index and not a
    /// position, because a position is counted from the front and the front moves.
    produced: u64,
    /// Pass one's running packet, which a message with no packet of its own
    /// inherits.
    last_packet: usize,
    /// The capture-order key's running packet and its largest key so far, which
    /// the next messages must sort after (see
    /// [`crate::FlowDissection::capture_order_from`]). The key's second part is a
    /// produced-index, so a trim does not move it.
    order_packet: usize,
    order_last: Option<(usize, u64)>,
    /// Some row of the list had no sequence number. Such a row is written by
    /// every since-document (dropping one is not recoverable), so a walk that
    /// skipped the old rows would not write what a whole one does.
    unnumbered: bool,
    /// The scouting list's own mark, for the same purpose.
    scouting_produced: u64,
}

impl ListWalk {
    /// The position, in a list whose oldest held message has produced-index
    /// `first_held`, of the first message this walk did not see: everything
    /// before it was walked and is still held, and what a trim took is not there
    /// to be walked. `0` when the trim took everything this walk had seen.
    fn resume_position(&self, first_held: u64) -> usize {
        self.produced.saturating_sub(first_held) as usize
    }

    /// [`Self::resume_position`] for the scouting list.
    fn scouting_resume_position(&self, first_held: u64) -> usize {
        self.scouting_produced.saturating_sub(first_held) as usize
    }
}

/// How many packets of the container one chunk of the second read holds, and so how
/// far apart its checkpoints stand: a packet is found by the checkpoint before it
/// and at most this many record headers.
const REREAD_CHUNK: usize = 256;

/// Where the capture container's own walk stopped, so that a walk that continues
/// reads the packets after it and not the whole container again, and a CHECKPOINT of
/// that walk every [`REREAD_CHUNK`] packets, so that a packet behind it can be read
/// again without walking from the start.
///
/// # Why checkpoints
///
/// A row is written from the packet its message came in, and a document that covers
/// a WINDOW of a list writes rows whose packets the walk passed in an earlier call.
/// A walk that kept only where it stopped could read the packets after that and no
/// others, so the rows of a window behind it came out without the link layer and
/// the frame offset; a walk that began the container again at every window read the
/// whole of it each time. A checkpoint is a copy of the container walk at a packet
/// boundary (a few words), so the packets a window names are read from the one
/// before the first of them, and a chunk costs [`REREAD_CHUNK`] headers.
///
/// What a checkpoint holds is the walk's state before a packet, not the packet, so
/// the memory is one cursor per chunk and not one entry per packet; those before the
/// oldest packet a held message names are given up ([`Self::prune_before`]).
#[derive(Clone, Debug)]
pub(crate) struct RereadResume {
    /// The walk, standing where the last call left it: past the last whole record.
    cursor: crate::CaptureCursor,
    /// A digest of the first bytes of the container and of the bytes just
    /// before the cursor: what says the bytes handed over now are the container
    /// the cursor was walking.
    fingerprint: u64,
    /// The number of the first chunk `checkpoints` holds.
    first_chunk: usize,
    /// The walk standing before packet `chunk * REREAD_CHUNK`, for each chunk from
    /// `first_chunk` on that the walk has reached the start of.
    checkpoints: alloc::collections::VecDeque<crate::CaptureCursor>,
    /// Whether the bytes are a container this can read a second time (see
    /// [`WholeContainer::of`]). A walk that stopped at bytes that are not is
    /// kept with what it noted, and goes on from there, so the bytes before
    /// the stop are not read again at every call.
    readable: bool,
    /// What the walk noted of the packets and headers it has passed.
    notes: ContainerNotes,
}

/// What a walk of the container notes on its way, for the members that say
/// something of the container as a whole. Kept whole, unlike the checkpoints:
/// a comment on a packet older than every held message is still a flow's, and
/// what is noted grows with the headers and the commented packets, which are
/// few, and not with the packets.
#[derive(Clone, Debug, Default)]
struct ContainerNotes {
    /// The interfaces the headers describe, in file order: a pcapng's IDBs, or
    /// one for each file header of a classic pcap.
    interfaces: Vec<crate::pcapng::InterfaceDescription>,
    /// `(section, packet)` for every section that holds a packet, ascending:
    /// the number its first packet takes in the container.
    first_packets: Vec<(usize, usize)>,
    /// Every packet whose block carries a comment, in container order.
    commented: Vec<CommentedPacket>,
}

impl ContainerNotes {
    /// Note what the walk hands on next.
    fn take(&mut self, event: &crate::CaptureEvent<'_>) {
        match event {
            crate::CaptureEvent::Frame(frame) => {
                if self.first_packets.last().map(|&(section, _)| section) != Some(frame.section) {
                    self.first_packets.push((frame.section, frame.index));
                }
                self.commented.extend(CommentedPacket::of(frame));
            }
            crate::CaptureEvent::Interface(described) => self.interfaces.push(described.clone()),
            crate::CaptureEvent::Secrets(_)
            | crate::CaptureEvent::Stats(_)
            | crate::CaptureEvent::Drops(_) => {}
        }
    }
}

impl RereadResume {
    /// A walk at the start of a container, with nothing read.
    fn new() -> Self {
        let start = crate::CaptureCursor::new();
        Self {
            cursor: start.clone(),
            fingerprint: 0,
            first_chunk: 0,
            checkpoints: alloc::collections::VecDeque::from([start]),
            readable: false,
            notes: ContainerNotes::default(),
        }
    }

    /// Whether `capture` is the container this walk was walking: it holds every
    /// byte the walk read, and the digest of them is the one the walk left.
    fn reads(&self, capture: &[u8]) -> bool {
        capture.len() >= self.cursor.consumed()
            && container_fingerprint(capture, self.cursor.consumed()) == self.fingerprint
    }

    /// Walk `capture` from where the last call stopped to where its bytes end,
    /// leaving a checkpoint at the start of every chunk it passes, and say
    /// whether the bytes are a container this can read a second time.
    fn advance(&mut self, capture: &[u8]) -> bool {
        self.readable = self.walk_on(capture);
        self.fingerprint = container_fingerprint(capture, self.cursor.consumed());
        self.readable
    }

    /// [`Self::advance`]'s walk, and its answer.
    fn walk_on(&mut self, capture: &[u8]) -> bool {
        loop {
            let mut chunk_ended = false;
            let notes = &mut self.notes;
            let walk = self.cursor.walk(capture, |event| {
                notes.take(&event);
                if let crate::CaptureEvent::Frame(frame) = event {
                    if (frame.index + 1) % REREAD_CHUNK == 0 {
                        chunk_ended = true;
                        return core::ops::ControlFlow::Break(());
                    }
                }
                core::ops::ControlFlow::Continue(())
            });
            match walk {
                // The cursor stands past the record of the chunk's last packet, which
                // is the start of the next chunk.
                Ok(crate::CaptureWalk::Stopped) if chunk_ended => {
                    self.checkpoints.push_back(self.cursor.clone());
                }
                // To where the bytes end, on a boundary or inside a record, once the
                // container has begun (see [`WholeContainer::of`]).
                Ok(crate::CaptureWalk::Halted { .. }) if self.cursor.consumed() > 0 => return true,
                _ => return false,
            }
        }
    }

    /// Give up the checkpoints of the chunks that end before `packet`: nothing a
    /// held message names is in them.
    fn prune_before(&mut self, packet: usize) {
        let keep_from = packet / REREAD_CHUNK;
        while self.first_chunk < keep_from && self.checkpoints.len() > 1 {
            self.checkpoints.pop_front();
            self.first_chunk += 1;
        }
    }
}

/// The number of the oldest packet any message the dissection still holds names: the
/// first held message of each list, which is the oldest of it. A message whose packet
/// cannot be named counts as packet 0, since nothing can be said of what it needs.
fn oldest_held_packet(d: &crate::Dissection) -> usize {
    // Heads: only the coordinates are read, so nothing is decoded.
    let streams = d.flows().iter().map(|flow| {
        flow.frames()
            .heads_from(0)
            .next()
            .map_or(usize::MAX, |frame| {
                flow.packet_for(frame.direction, frame.stream_offset)
                    .unwrap_or(0)
            })
    });
    let datagrams = d.datagram_flows().iter().flat_map(|flow| {
        [
            flow.frames()
                .heads_from(0)
                .next()
                .map_or(usize::MAX, |frame| frame.stream_offset),
            flow.scouting()
                .first()
                .map_or(usize::MAX, |datagram| datagram.packet_index),
        ]
    });
    // Nothing held names no packet, and a message that arrives next may name any.
    streams
        .chain(datagrams)
        .min()
        .filter(|&packet| packet != usize::MAX)
        .unwrap_or(0)
}

/// What the field walker keeps of the capture between calls.
#[derive(Clone, Debug, Default)]
pub(crate) struct WalkState {
    /// Per list, by its place in `Dissection::message_lists_with_origin`, which
    /// of its requests it still holds, for the rows of the finals that close
    /// them.
    requests: alloc::collections::BTreeMap<usize, RequestIndex>,
    stream: Vec<ListWalk>,
    datagram: Vec<ListWalk>,
    reread: Option<RereadResume>,
}

impl WalkState {
    /// Name every list by what `moves` says it is named now. The walks of the
    /// lists stand in their flows' order, which no list that appears changes.
    fn relist(&mut self, moves: &crate::list_moves::ListMoves) {
        self.requests = core::mem::take(&mut self.requests)
            .into_iter()
            .map(|(list, requests)| (moves.list(list), requests))
            .collect();
    }

    /// The messages the last walk visited, which each list's producer recorded.
    /// Summed after a call and not as a difference of two sums of lengths,
    /// because a front trim makes a list SHORTER between two calls and the
    /// difference would then be negative.
    fn visited(&self) -> u64 {
        self.stream
            .iter()
            .chain(&self.datagram)
            .map(|walk| walk.visited as u64)
            .sum()
    }
}

/// The requests of the list at `list` among `requests`, having forgotten the ones
/// older than `first_held`, the produced-index of the oldest message it holds.
fn list_requests(
    requests: &mut alloc::collections::BTreeMap<usize, RequestIndex>,
    list: Option<usize>,
    first_held: u64,
) -> Option<&RequestIndex> {
    let requests = requests.entry(list?).or_default();
    requests.forget_before(first_held);
    Some(requests)
}

/// How a call uses a [`WalkState`].
pub(crate) struct WalkRun<'a> {
    state: &'a mut WalkState,
    /// The keyexpr bindings of every message of the capture, each stamped with
    /// the packet it went past at (open-debt item 924, `docs/dissect-row-index.md`,
    /// D9): a row resolves at its own packet, without a walk of the rows before
    /// it.
    spaces: &'a mut crate::agg::KeyexprSpaces,
    /// `true`: continue the state. `false`: begin it afresh and leave it holding
    /// where this walk stopped.
    resume: bool,
    /// For a continuing walk, each stream flow's capture-order plan from where
    /// it stopped.
    plans: Vec<Option<CaptureOrderPlan>>,
    /// The heads the memory holds, and whether this document leaves the
    /// unchanged ones out.
    heads: HeadsRun<'a>,
}

/// A since-document's share of a memory's [`HeldHeads`].
pub(crate) struct HeadsRun<'a> {
    held: &'a mut HeldHeads,
    stats: &'a mut FieldsStats,
    /// [`Heads::Changed`]. Under [`Heads::Every`] every head is written and the
    /// memory is left holding none.
    leave_unchanged: bool,
}

/// What every flow's head reads beside the flow, read once for a document.
struct HeadInputs {
    /// The container could be read again: a head's `unrowed_comments` is `[]`
    /// or a list then, and `null` otherwise.
    reread: bool,
    /// The flows a commented packet of the container belongs to.
    commented: alloc::collections::BTreeSet<crate::link::FlowKey>,
}

impl HeadInputs {
    fn of(reread: Option<&Reread<'_>>) -> Self {
        Self {
            reread: reread.is_some(),
            commented: reread
                .map(|r| r.notes.commented.iter().filter_map(|p| p.flow).collect())
                .unwrap_or_default(),
        }
    }
}

impl HeadsRun<'_> {
    /// How the head of the flow `flow`, whose list is `list` and whose
    /// `list_id` is `list_id`, is written: `table` is whether it is a datagram
    /// flow, and its revision in that table.
    fn plan(
        &self,
        inputs: &HeadInputs,
        list_id: u64,
        flow: &crate::link::FlowKey,
        list: &crate::messages::MessageList,
        table: (bool, u64),
    ) -> HeadPlan {
        let (datagram, revision) = table;
        HeadPlan {
            list_id,
            held: self.held.by_list.get(&list_id).copied(),
            now: HeadState {
                datagram,
                revision,
                reread: inputs.reread,
                outside: inputs.commented.contains(flow) || ended_chain_names_a_key(list),
            },
        }
    }

    /// Count what was done with one head, and keep the head the consumer now
    /// holds for it.
    fn note(
        &mut self,
        written: Option<(u64, HeadOutcome, HeldHead)>,
        into: &mut alloc::collections::BTreeMap<u64, HeldHead>,
    ) {
        let Some((list_id, outcome, held)) = written else {
            return;
        };
        match outcome {
            HeadOutcome::Proven => self.stats.heads_proven += 1,
            HeadOutcome::Compared => self.stats.heads_compared += 1,
            HeadOutcome::Written => self.stats.heads_written += 1,
        }
        into.insert(list_id, held);
    }
}

/// Whether an ended chain of `list` names a keyexpr, which its `ended_chains`
/// entry resolves against the capture's tables and not off the flow.
fn ended_chain_names_a_key(list: &crate::messages::MessageList) -> bool {
    list.ended_chains()
        .any(|ended| ended.head.as_ref().is_some_and(|h| h.keyexpr.is_some()))
}

/// The digest a head is held by: FNV-1a over its members before the rows and
/// then over its members after them, as [`RowSink`] digests a row.
const HEAD_SEED: u64 = 0xcbf2_9ce4_8422_2325;

/// ONE FLOW OBJECT under [`Heads::Changed`]: `head` writes the members before
/// the rows, `rows` is the `messages` array the walk wrote, `counts` writes
/// the members that count those rows and `foot` the members after them.
///
/// A flow whose head is the one the memory holds is written short:
/// `list_id`, `"head_unchanged":true`, `messages` and the counts. It is the
/// one held without being written when its state says nothing it reads has
/// moved; otherwise it is written whole into a scratch, and either its digest
/// is the one held and it is written short, or the scratch is the flow object,
/// byte for byte the one [`Heads::Every`] writes. Returns the flow's
/// `list_id`, what was done, and the head the consumer now holds.
fn push_planned<W: DocOut>(
    plan: HeadPlan,
    out: &mut W,
    head: impl Fn(&mut W),
    rows: &W::Done,
    counts: impl Fn(&mut W),
    foot: impl Fn(&mut W),
) -> (u64, HeadOutcome, HeldHead) {
    let short = |out: &mut W| {
        out.open_map();
        out.key("list_id");
        out.uint(plan.list_id);
        out.key("head_unchanged");
        out.bool(true);
        out.key("messages");
        out.splice(rows);
        counts(out);
        out.close_map();
    };
    if let Some(held) = plan
        .held
        .filter(|held| !plan.now.outside && held.state == plan.now)
    {
        short(out);
        return (plan.list_id, HeadOutcome::Proven, held);
    }
    let mut whole = W::default();
    whole.open_map();
    let at = whole.written_since(0).len();
    head(&mut whole);
    let digest = fnv1a(HEAD_SEED, whole.written_since(at));
    whole.key("messages");
    whole.splice(rows);
    counts(&mut whole);
    let at = whole.written_since(0).len();
    foot(&mut whole);
    let digest = fnv1a(digest, whole.written_since(at));
    whole.close_map();
    let held = HeldHead {
        state: plan.now,
        digest,
    };
    if plan.held.is_some_and(|was| was.digest == digest) {
        short(out);
        (plan.list_id, HeadOutcome::Compared, held)
    } else {
        out.splice(&whole.finish());
        (plan.list_id, HeadOutcome::Written, held)
    }
}

/// The order in which a stream flow's new messages are written, the running
/// packet at its end, and its largest key.
pub(crate) type CaptureOrderPlan = (Vec<usize>, usize, Option<(usize, u64)>);

/// One list's share of a [`WalkRun`].
pub(crate) struct FlowRun<'a> {
    walk: &'a mut ListWalk,
    resume: bool,
    plan: Option<CaptureOrderPlan>,
    /// How the flow's head is written, under [`Heads::Changed`]; `None` writes
    /// it whole into the document as every door does.
    head: Option<HeadPlan>,
}

/// R2765 (open debt 788) — ONE implementation under both doors.
///
/// A document with no selector is the `None` case of a document with one, not
/// a separate renderer: two copies of this walk would be two chances for the
/// unselected document to drift from the selected one, and a reader comparing
/// them would be comparing two programs.
fn fields_json_selected(
    d: &crate::Dissection,
    capture: &[u8],
    max_messages_shown_per_flow: Option<usize>,
    declarations: Option<&Declarations<'_>>,
    grouping: &crate::node::SessionGrouping,
    attach: RowAttachments<'_, String>,
) -> String {
    document_selected::<JsonOut>(
        d,
        capture,
        max_messages_shown_per_flow,
        declarations,
        grouping,
        attach,
    )
}

/// [`fields_json_selected`] in any encoding: the one writer of the field
/// document and of the row-facts document, whose JSON and CBOR forms are the
/// same document ([`wz_session_core::doc_out`]).
fn document_selected<W: DocOut>(
    d: &crate::Dissection,
    capture: &[u8],
    max_messages_shown_per_flow: Option<usize>,
    declarations: Option<&Declarations<'_>>,
    grouping: &crate::node::SessionGrouping,
    attach: RowAttachments<'_, W::Done>,
) -> W::Done {
    let RowAttachments {
        verdicts,
        coordinates,
        since,
        sink,
        closings,
        progress,
        walk,
        trees,
    } = attach;
    // THE PAIRING a `ResponseFinal` row names its request from. A caller that
    // holds one (a live handle's kept fold) hands it in; a selector's walk made
    // one, and the pairing it recorded does not depend on the selector; and a
    // document with neither folds the exchange plane once under the identity
    // selector. Whichever it is, it is the exchange plane's own pairing and not a
    // second opinion of this renderer.
    let own_pairing;
    let closings: Option<&PairingTable> =
        match closings.or_else(|| verdicts.and_then(RowJudgement::exchanges)) {
            Some(table) => Some(table),
            None => {
                own_pairing =
                    crate::exchange::exchanges_grouped(d, &crate::filter::Filter::any(), grouping);
                Some(&own_pairing)
            }
        };
    // A map with no rules answers `NoRules` for every message, so it renders
    // nothing either way -- folded here so the row renderers ask one question
    // rather than two.
    let declarations = declarations.filter(|d| !d.is_empty());
    // The end-to-end verdicts the rows write are the payload plane's, judged in
    // capture order over the whole capture: handed in by a caller that keeps
    // the judge, or made here for this document.
    if let Some(declarations) = declarations {
        declarations.judge_capture(d, grouping, coordinates);
    }
    // R2458 (open-debt item 703) — which lists this document renders, DERIVED.
    // See `RenderedLists`.
    let lists = RenderedLists::of(d);
    // How many rows the walk may write, for a caller watching it: every message the
    // two flow tables hold. A floor, since a window or a cursor passes some of them.
    if let Some(p) = progress {
        p.expect(
            d.flows().iter().map(|f| f.frames.len() as u64).sum::<u64>()
                + d.datagram_flows()
                    .iter()
                    .map(|f| f.frames.len() as u64)
                    .sum::<u64>(),
        );
    }
    // The walker's state, when the caller keeps it between calls. A caller that
    // does not gets a throwaway one and every producer is told to keep nothing,
    // so the document it writes is the document it always wrote.
    let tracking = walk.is_some();
    let (resume, mut plans, kept, bindings, mut heads) = match walk {
        Some(w) => (
            w.resume,
            w.plans,
            Some(w.state),
            Some(w.spaces),
            Some(w.heads),
        ),
        None => (false, Vec::new(), None, None, None),
    };
    let mut throwaway = WalkState::default();
    let state: &mut WalkState = match kept {
        Some(state) => state,
        None => &mut throwaway,
    };
    if !resume {
        // Open-debt item 924, D9 — what does not depend on where a walk stands
        // outlives its beginning again: the container's own walk when the bytes
        // are still the container it was walking. Only the lists' walks begin
        // again.
        let reread = state.reread.take().filter(|kept| kept.reads(capture));
        *state = WalkState {
            reread,
            ..WalkState::default()
        };
    }
    let WalkState {
        requests: list_requests_of,
        stream: stream_walks,
        datagram: datagram_walks,
        reread: reread_slot,
    } = state;
    stream_walks.resize_with(d.flows().len(), ListWalk::default);
    datagram_walks.resize_with(d.datagram_flows().len(), ListWalk::default);
    // R2458 — ONE instance for the capture, exactly as the census planes hold
    // one. Per-folder it was the defect: two flows of one session each built
    // their own tables, so a `DeclKexpr` that went out on the first link left
    // every reference on the second unresolved.
    //
    // R2513 (open-debt item 713) — EVERY declaration of the capture, absorbed
    // in capture order and stamped with the packet it went past at, before any
    // row is rendered. See `absorb_every_declaration`. A caller that keeps a
    // fold of the capture hands in the bindings that fold took.
    let mut absorbed = crate::agg::KeyexprSpaces::new();
    let spaces = match bindings {
        Some(bindings) => bindings,
        None => {
            crate::agg::absorb_every_declaration(d, grouping, &mut absorbed);
            &mut absorbed
        }
    };
    // The key ids THIS call's declarations fix. The table above outlives the
    // call and is the capture's; the fixed ids are the declaration text's, so
    // they are set on every call, and a call that declares none clears them.
    match declarations {
        Some(declarations) => declarations.fix_key_ids(spaces),
        None => spaces.fix_key_ids(core::iter::empty::<(u64, &str)>()),
    }
    // R2100 (open-debt item 509) — the document's own revision, first key. See
    // `doc_revision`; the census document opens the same way.
    let mut document = W::document();
    let out = &mut document;
    out.open_map();
    // A document whose rows leave their trees out is a document of its own, with
    // its own name and revision: the name is what tells a reader which shape it
    // holds, so a row with no `fields` is not read as one the walker declined.
    crate::doc_revision::write_envelope(
        match trees {
            Trees::Written => crate::doc_revision::FIELDS,
            Trees::Left => crate::doc_revision::ROW_FACTS,
        },
        out,
    );
    // Which rows were asked for, written by the since-door ALONE, on the
    // precedent `list_id` set: a key only one door writes is still in the key
    // set, and the revision says so.
    if let Some(Since {
        after_seq,
        through_seq,
    }) = since
    {
        out.key("window");
        out.open_map();
        out.key("after_seq");
        out.uint(after_seq);
        out.key("through_seq");
        out.uint(through_seq);
        out.close_map();
    }
    out.key("stream_flows");
    out.open_array();
    // Re-read ONCE, ahead of both flow tables: a stream row now
    // names the packet holding its first byte and that packet's link
    // addresses, which only the capture's own bytes can say.
    //
    // A walk that keeps its state also keeps where the container's own walk
    // stopped and a checkpoint of it every chunk of packets, walks only the packets
    // after it, and reads a packet a row names from the chunk that holds it: the
    // packets the rows of THIS call name, wherever in the container they are.
    //
    // A handle that went on into a later container of its capture numbers its
    // packets across containers, and `capture` is the container it follows now:
    // its first packet is `first_packet` in the rows' numbering.
    let first_packet = coordinates.map_or(0, |c| c.container_first_packet());
    let whole;
    let (reread, notes) = if tracking {
        // Held only while it reads this container: a walk that begins again
        // dropped it above if it did not.
        let kept = reread_slot.get_or_insert_with(RereadResume::new);
        kept.advance(capture);
        kept.prune_before(oldest_held_packet(d).saturating_sub(first_packet));
        let kept = &*kept;
        (
            kept.readable
                .then(|| Reread::indexed(capture, kept, first_packet)),
            &kept.notes,
        )
    } else {
        whole = WholeContainer::of(capture);
        (whole.reread(first_packet), &whole.notes)
    };
    // Under `Heads::Changed`, what every head is written from beside its flow,
    // read once for the document; and the heads this document writes, which the
    // memory holds in place of the last document's once it is written.
    let head_inputs = heads
        .as_ref()
        .filter(|h| h.leave_unchanged)
        .map(|_| HeadInputs::of(reread.as_ref()));
    let mut heads_written: alloc::collections::BTreeMap<u64, HeldHead> =
        alloc::collections::BTreeMap::new();
    for (i, flow) in d.flows().iter().enumerate() {
        let mut own = None;
        let spaces = enter(
            &mut *spaces,
            &mut own,
            grouping,
            lists.stream.get(i).copied(),
        );
        let head = heads.as_ref().and_then(|h| {
            Some(h.plan(
                head_inputs.as_ref()?,
                coordinates.and_then(|c| c.list_id(*lists.stream.get(i)?))?,
                &flow.flow,
                &flow.frames,
                (false, d.flow_revision(i)),
            ))
        });
        let run = tracking.then(|| FlowRun {
            walk: &mut stream_walks[i],
            resume,
            plan: plans.get_mut(i).and_then(Option::take),
            head,
        });
        let written = push_stream_flow(
            flow,
            spaces,
            reread.as_ref(),
            max_messages_shown_per_flow,
            declarations,
            // R2765 (open debt 788) — the LIST index, not the flow. The
            // caller already resolved it one line up for the keyexpr owner,
            // and it is what the verdict map is keyed by: a TCP flow and a UDP
            // flow may carry the identical 5-tuple, so a flow key would read
            // one list's verdicts onto the other's rows.
            RowTags {
                selection: RowSelection::of(verdicts, lists.stream.get(i).copied()),
                // Keyed by the SAME list index, for the same
                // reason: the index is what names this list unambiguously.
                list_id: coordinates.and_then(|c| c.list_id(*lists.stream.get(i)?)),
                flow_id: flow_number(coordinates, lists.stream.get(i).copied()),
                scouting_list_id: None,
                numbering: coordinates.map(|coordinates| RowNumbering {
                    coordinates,
                    list: lists.stream.get(i).copied(),
                }),
                after_seq: since.map(|s| s.after_seq),
                through_seq: since.map(|s| s.through_seq),
                progress,
                judged_list: lists.stream.get(i).copied(),
                sink,
                closings: RowClosings::of(closings, lists.stream.get(i).copied()),
                requests: list_requests(
                    list_requests_of,
                    lists.stream.get(i).copied(),
                    flow.frames.produced() - flow.frames.len() as u64,
                ),
                trees,
            },
            run,
            out,
        );
        if let Some(h) = heads.as_mut() {
            h.note(written, &mut heads_written);
        }
    }
    out.close_array();
    out.key("datagram_flows");
    out.open_array();
    for (i, flow) in d.datagram_flows().iter().enumerate() {
        let mut own = None;
        let spaces = enter(
            &mut *spaces,
            &mut own,
            grouping,
            lists.datagram.get(i).copied(),
        );
        let head = heads.as_ref().and_then(|h| {
            Some(h.plan(
                head_inputs.as_ref()?,
                coordinates.and_then(|c| c.list_id(*lists.datagram.get(i)?))?,
                &flow.flow,
                &flow.frames,
                (true, d.datagram_flow_revision(i)),
            ))
        });
        let run = tracking.then(|| FlowRun {
            walk: &mut datagram_walks[i],
            resume,
            plan: None,
            head,
        });
        let written = push_datagram_flow(
            flow,
            spaces,
            reread.as_ref(),
            max_messages_shown_per_flow,
            declarations,
            // R2765 (open debt 788) — this flow's CLEARTEXT list, which is the
            // one whose rows this producer renders. The sub-lists folded after
            // this call are the ones the header says the document does not
            // show, so they have no rows here to carry a verdict.
            RowTags {
                selection: RowSelection::of(verdicts, lists.datagram.get(i).copied()),
                list_id: coordinates.and_then(|c| c.list_id(*lists.datagram.get(i)?)),
                flow_id: flow_number(coordinates, lists.datagram.get(i).copied()),
                scouting_list_id: coordinates.and_then(|c| c.scouting_list_id(&flow.flow)),
                numbering: coordinates.map(|coordinates| RowNumbering {
                    coordinates,
                    list: lists.datagram.get(i).copied(),
                }),
                after_seq: since.map(|s| s.after_seq),
                through_seq: since.map(|s| s.through_seq),
                progress,
                judged_list: lists.datagram.get(i).copied(),
                sink,
                closings: RowClosings::of(closings, lists.datagram.get(i).copied()),
                requests: list_requests(
                    list_requests_of,
                    lists.datagram.get(i).copied(),
                    flow.frames.produced() - flow.frames.len() as u64,
                ),
                trees,
            },
            run,
            out,
        );
        if let Some(h) = heads.as_mut() {
            h.note(written, &mut heads_written);
        }
        // R2460 (open-debt item 705) — the flow's QUIC sub-lists, folded after
        // its cleartext one and before the next flow, which is where the census
        // folds them. This document renders no recovered QUIC row (see
        // `RenderedLists`), so nothing of THIS flow changes; what changes is
        // that a `DeclKexpr` carried on a QUIC stream now reaches the lists that
        // come after it, exactly as it always did on the census plane.
        if let Some(row) = lists.sub.get(i) {
            crate::node::absorb_datagram_sublists(flow, row, grouping, spaces);
        }
    }
    // The memory holds the heads this document wrote, and no others: a flow no
    // longer in the document has no head the consumer needs to be told is unchanged.
    if let Some(h) = heads {
        h.held.by_list = heads_written;
    }
    // Said rather than left to be inferred from empty datagram listings: a
    // capture this reader cannot parse a second time yields no datagram rows
    // for a reason that has nothing to do with the traffic.
    out.close_array();
    out.key("capture_reread");
    out.bool(reread.is_some());
    // R311y917 (open-debt item 366) — WHAT A CEILING COST, in the document the
    // ceiling made short.
    //
    // The field layer was the one read plane with no way to be bounded, and
    // adding the door without this would have made it silent in the way
    // R311y885 measured for the census: a plane made short by an evicted flow
    // reads exactly like a quiet network. The group is the SAME rendering the
    // summary's health object and the census document carry
    // (`report::dropped_by_limits_json`), a second consumer rather than a
    // second rendering.
    //
    // Emitted STRUCTURALLY, for the reason that rendering's own doc gives:
    // every counter is zero for a dissection built without caps, and a
    // consumer that can only see the group when it is non-zero cannot tell
    // "no caps" from "caps that did not bite".
    // The since-door's second list: rows the cursor PASSES whose text has moved
    // since this handle wrote them, written again whole, in sequence order. The
    // list is always there for a since-document and empty unless the handle
    // remembered a row whose digest has changed; see `RowSink`.
    if since.is_some() {
        out.key("revised");
        out.open_array();
        if let Some(sink) = sink {
            for row in sink.kept.borrow().values() {
                out.splice(row);
            }
        }
        out.close_array();
    }
    out.key("dropped_by_limits");
    crate::report::write_dropped_by_limits(d, out);
    // THE CHAINS NO ROW ENDED, beside the rows that begin them.
    //
    // A reader indexing `chain.chain_id` finds some chains with a `begun` row
    // and no closing one, and the rows cannot say why: the router gave those up
    // with no fragment in hand — past their deadline, still open when the
    // capture stopped, or on a flow the cap evicted. Those three counts are
    // this group, and it is the SAME rendering the command line's capture
    // report carries (`report::reassembly_json`), a second consumer rather
    // than a second spelling. Capture-wide because that is the grain the
    // dissection books them at.
    out.key("reassembly");
    crate::report::write_reassembly(d, out);
    // Revision 76 — the IGMP and MLD membership messages the capture carried,
    // capture-wide because a multicast group is not one flow's.
    write_membership(d.control(), out);
    // Revision 77 — the interfaces a flow's `network.interface_ids` name, and
    // since revision 91 which packets each one's section holds.
    write_capture_interfaces(notes, first_packet, out);
    // Revision 80 — the name lookups, capture-wide because a lookup precedes
    // the flow it names, and when it fails there is no flow.
    write_dns(d.dns(), &tcp_openings(d), out);
    // R311y875 — the run's misbound rules, AFTER every row producer, for the
    // reason `wz-analyze` places its unbound-declaration note there: this is a
    // fact about what the capture turned out to hold, and both producers above
    // decide it while they walk. Emitted even for a caller that declared
    // nothing, so the key is structural rather than conditional.
    crate::payload_decode::write_misbindings(declarations, out);
    out.close_map();
    document.finish_document()
}

/// R2458 (open-debt item 703) — the `Dissection::message_lists` index of every
/// list THIS DOCUMENT renders.
///
/// # Why this is derived and not arithmetic
///
/// `crate::node::SessionGrouping` is keyed by list index, and the four census
/// planes get theirs for free because they ARE
/// `Dissection::message_lists().enumerate()`. This document is not: it renders
/// `stream_flows` and `datagram_flows` as two arrays keyed to the two tables,
/// so it has to say which enumeration position each row stands at. Computing
/// that from table lengths would be a second copy of the enumeration's order —
/// the exact shape `Dissection::message_lists` exists to end — and it would be
/// WRONG today, because a datagram flow contributes one list plus one per QUIC
/// stream plus one for its RFC 9221 datagrams.
///
/// So the origins are READ. Every list whose origin is `Stream` is one row of
/// `d.flows()` in order, and every list whose origin is `Datagram` is one row
/// of `d.datagram_flows()` in order, because those are the only two producers
/// of those origins — see `Dissection::message_lists_with_origin`.
///
/// # The set, and what is NOT in it
///
/// Named arms and no catch-all, so a producer added to that enumeration has to
/// be decided here rather than falling into a default:
///
/// * `Stream` and `Datagram` — RENDERED, one row each.
/// * `QuicStream(_)` and `QuicDatagram` — NOT rendered, and structurally so.
///   This document walks a message's own BYTES, and
///   `Dissection::message_bytes_at` answers `NoByteSource` for both: a
///   recovered QUIC stream's plaintext was never on the wire in that form and
///   is not retained, and the RFC 9221 list anchors to a packet index whose
///   re-read yields the PROTECTED bytes, not the ones the message was framed
///   out of. `Reread` below has nothing to open them with.
/// * `Serial` — NOT rendered. This document has two flow arrays and a serial
///   line stands in neither table; `FlowKey::serial_line` is the empty key.
///
/// The lists left out are the subject of a separate report — they are absent
/// from this document's ROWS, which is a rendering question, and this type only
/// records which indices the rows it does render stand at.
///
/// Crate-visible, because the verdict-only document renders exactly
/// these lists and a second copy of "which lists are rows" is the enumeration
/// this type exists to keep single. It reads `stream` and `datagram` and folds
/// nothing, so `sub` stays this document's own.
pub(crate) struct RenderedLists {
    /// One index per `d.flows()` row, in order.
    pub(crate) stream: alloc::vec::Vec<usize>,
    /// One index per `d.datagram_flows()` row, in order — its cleartext list.
    pub(crate) datagram: alloc::vec::Vec<usize>,
    /// R2460 (open-debt item 705) — one ROW per `d.datagram_flows()` entry,
    /// holding EVERY list that flow contributes in
    /// `DatagramDissection::frame_lists_with_origin` order.
    ///
    /// Not a rendering fact and deliberately so: the lists past the first are
    /// the ones the header above says this document does not render. They are
    /// here because a list this document cannot SHOW still mints ids the lists
    /// after it USE, and folding them is what keeps this document's answer to
    /// "does this id resolve" the same as the census plane's.
    sub: alloc::vec::Vec<alloc::vec::Vec<usize>>,
}

/// THE PLACE OF EVERY ROW in the order the documents write rows: what a
/// selector's `row` terms compare ([`crate::filter::RowOrdinals`]).
///
/// The order is the selection document's, which is the field document's: the
/// stream flows, each in capture order (`FlowDissection::capture_order_from`,
/// the order both walk), then each datagram flow's transport rows and its
/// scouting rows. A list contributes every row it ever PRODUCED, the ones a
/// ceiling has taken from its front included, so the place of a held row is the
/// rows produced before it in the order and no trim moves it. A scouting row is
/// never judged and holds its place all the same; a list no document writes (a
/// recovered QUIC stream, a serial line) has no places.
pub(crate) fn row_ordinals(d: &crate::Dissection) -> crate::filter::RowOrdinals {
    let lists = RenderedLists::of(d);
    let mut ordinals = crate::filter::RowOrdinals::default();
    let mut next = 0u64;
    for (i, flow) in d.flows().iter().enumerate() {
        let produced = flow.frames.produced();
        let first = produced - flow.frames.len() as u64;
        if let Some(&list) = lists.stream.get(i) {
            ordinals.write_list(list);
            let order = flow
                .capture_order_from(0, 0, None, usize::MAX)
                .into_iter()
                .flat_map(|(order, _, _)| order);
            for (rank, position) in order.enumerate() {
                ordinals.place(list, first + position as u64, next + first + rank as u64);
            }
        }
        next += produced;
    }
    for (i, flow) in d.datagram_flows().iter().enumerate() {
        let produced = flow.frames.produced();
        let first = produced - flow.frames.len() as u64;
        if let Some(&list) = lists.datagram.get(i) {
            ordinals.write_list(list);
            for at in first..produced {
                ordinals.place(list, at, next + at);
            }
        }
        next += produced + flow.scouting().produced();
    }
    ordinals.sorted()
}

impl RenderedLists {
    /// R2459 (open-debt item 704) — the two doors on `Dissection`, not a walk
    /// of its own.
    ///
    /// The origin match lived here until `wz-analyze`'s listing needed the same
    /// answer. Leaving a copy behind would have made this the second
    /// enumeration of one fact — and the two would not even have agreed for
    /// long, because that listing RENDERS the recovered QUIC rows this document
    /// cannot. What is shared is the INDEX; which origins a document renders
    /// stays each document's own decision, and this type is where this
    /// document's is written down.
    pub(crate) fn of(d: &crate::Dissection) -> Self {
        Self {
            stream: crate::node::stream_list_indices(d),
            datagram: crate::node::datagram_list_indices(d),
            sub: crate::node::datagram_flow_list_indices(d),
        }
    }
}

/// Begin one list, on the spaces it writes into.
///
/// `Some(list)` is the ordinary path: the capture-wide instance, told whose
/// tables this list's two directions belong to. `None` is a list
/// [`RenderedLists`] did not name, which cannot happen for a row this document
/// renders and is answered anyway rather than left to leak the PREVIOUS list's
/// owners into it — that would resolve one flow's ids against another's, which
/// is the one failure `KeyexprSpaces` documents as never happening. A private
/// instance is the pre-R2458 reach exactly: per-flow tables, and
/// `crate::agg::UnresolvedCause::NoSession` on what they miss.
fn enter<'a>(
    shared: &'a mut crate::agg::KeyexprSpaces,
    own: &'a mut Option<crate::agg::KeyexprSpaces>,
    grouping: &crate::node::SessionGrouping,
    list: Option<usize>,
) -> &'a mut crate::agg::KeyexprSpaces {
    match list {
        Some(list) => {
            shared.enter_flow(grouping.owners(list));
            shared
        }
        None => {
            // Private tables, and the same fixed ids: those are the
            // declarations', not any list's.
            let mut private = crate::agg::KeyexprSpaces::new();
            private.fix_key_ids(shared.fixed_key_ids());
            own.insert(private)
        }
    }
}

/// Rows of one stream list [`push_stream_flow`]'s first pass hands to its second,
/// so the second does not decode them again: the window a consumer asks for at a
/// time, so a windowed walk decodes each row once and a walk over a whole list
/// holds no more of it decoded at once than a window does.
const ROWS_HANDED_ON: usize = 8192;

/// Open-debt item 924, D9 — the position, from `from` up to `len`, of the first
/// row of a list whose sequence number is past `after_seq` or that has none, with
/// `seq_of` a row's number by its produced-index and `first_produced` the
/// produced-index of the list's oldest row. A list numbers its rows in order and
/// leaves only its newest unnumbered, so the rows before the answer are exactly
/// the ones the cursor passes, and it is found by halving.
fn first_unpassed_position(
    seq_of: impl Fn(u64) -> Option<u64>,
    first_produced: u64,
    from: usize,
    len: usize,
    after_seq: u64,
) -> usize {
    let (mut low, mut high) = (from, len.max(from));
    while low < high {
        let mid = low + (high - low) / 2;
        if seq_of(first_produced + mid as u64).is_some_and(|seq| seq <= after_seq) {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low
}

/// Open-debt item 924, D9 — the packet pass one carries into the row at `to`:
/// the one the nearest row before it, from `from` on, names by its stream
/// offset, which is what a walk over those rows would have left; `None` when
/// none of them names one. Read off the rows' heads, so nothing is decoded, and
/// only as far back as the first row that names a packet.
fn inherited_packet(flow: &crate::FlowDissection, from: usize, to: usize) -> Option<usize> {
    flow.frames()
        .heads_from(from)
        .take(to.saturating_sub(from))
        .rev()
        .find_map(|head| flow.packet_for(head.direction, head.stream_offset))
}

/// [`inherited_packet`] for the capture-order key, whose packet is named by a
/// message's first byte (`FlowDissection::capture_order_from`).
pub(crate) fn inherited_order_packet(
    flow: &crate::FlowDissection,
    from: usize,
    to: usize,
) -> Option<usize> {
    flow.frames()
        .heads_from(from)
        .take(to.saturating_sub(from))
        .rev()
        .find_map(|head| packet_of_first_byte(flow, &head))
}

/// The packet of the capture-order key of the row `head` heads, when the flow's
/// packets name one.
fn packet_of_first_byte(
    flow: &crate::FlowDissection,
    head: &wz_session_core::passive_messages::RowHead,
) -> Option<usize> {
    flow.packet_for(head.direction, crate::FlowDissection::first_byte(head))
}

// Eight: the seven a flow producer always took and the walk it resumes.
// Folding `run` into `RowTags` would put a `&mut` in a `Copy` struct.
#[allow(clippy::too_many_arguments)]
fn push_stream_flow<W: DocOut>(
    flow: &crate::FlowDissection,
    spaces: &mut crate::agg::KeyexprSpaces,
    reread: Option<&Reread>,
    cap: Option<usize>,
    declarations: Option<&Declarations<'_>>,
    tags: RowTags<'_, W::Done>,
    mut run: Option<FlowRun<'_>>,
    out: &mut W,
) -> Option<(u64, HeadOutcome, HeldHead)> {
    // The HEAD: every member before the rows (see `Heads`).
    let head = |w: &mut W| {
        w.key("flow");
        write_flow(&flow.flow, w);
        push_flow_number(tags.flow_id, w);
        write_zenoh(flow.ingest.versions(), &flow.zenoh_evidence(), w);
        write_foreign_zenoh(flow.ingest.foreign_zenoh(), w);
        write_icmp_errors(flow.ingest.control_errors(), w);
        write_network(flow.ingest.ip_facts(), w);
        write_tcp(
            (flow.flow.link() == crate::link::LinkKind::Tcp).then(|| flow.ingest.tcp_facts()),
            w,
        );
        write_handshake(Handshakes::of_stream(flow), w);
        write_unit_readings(flow.ingest.readings(), w);
        write_context(
            &flow.session.context(),
            &ParameterGrounds::of(&flow.session),
            w,
        );
        push_halves(&flow.half(Direction::A), &flow.half(Direction::B), w);
    };
    // A flow whose head is planned has its rows written apart, for
    // `push_planned` to put them in whichever object it writes; every other flow
    // is written straight into the document, as it always was.
    let planned = run.as_mut().and_then(|r| r.head.take());
    let mut own_rows = W::default();
    let rows: &mut W = if planned.is_some() {
        &mut own_rows
    } else {
        out.open_map();
        head(out);
        out.key("messages");
        &mut *out
    };
    rows.open_array();
    let (mut shown, mut omitted) = (0usize, 0usize);
    tags.enter_list(declarations);
    // The produced-index of the OLDEST message still held, so a row's
    // sequence number is looked up by an index a front trim does not move.
    let first_produced = flow.frames.produced() - flow.frames.len() as u64;
    tags.forget_judged_before(declarations, first_produced);
    // A resumed walk starts where the last one stopped and takes the folds it
    // left; every message before `start` is a row the cursor passes (the caller
    // holds that to be true before it asks), so none of them is visited and the
    // tally says so once. Any other walk starts at the first message.
    //
    // `start` is counted from the front of the list AS IT STANDS: a ceiling may
    // have taken messages this walk already saw, and the ones it saw that are
    // still held are the ones before `start`.
    let resumed = run.as_ref().is_some_and(|r| r.resume);
    let resumed_at = match run.as_ref() {
        Some(r) if r.resume => r.walk.resume_position(first_produced),
        _ => 0,
    };
    // Open-debt item 924, D9 — and from there, past every row the cursor passes,
    // when no row before the window has to be visited (see
    // `RowTags::first_unpassed`). The chain identity and the request a final
    // closes are read by position, so nothing is folded over the rows skipped.
    let start = tags
        .first_unpassed(
            first_produced,
            resumed_at,
            flow.frames.len(),
            cap,
            declarations,
        )
        .unwrap_or(resumed_at);
    let jumped = start > resumed_at;
    if start > 0 {
        if let Some(d) = declarations {
            d.note_unwalked_n(start);
        }
    }
    let mut unnumbered = false;
    // R311y856 — folded in FRAME ORDER and before the cap bites, which is the
    // rule R311y701 settled for the same table: a keyexpr id resolves through
    // the bindings that were live when the message travelled, and a listing
    // that stopped absorbing where it stopped PRINTING would resolve later ids
    // against a table missing the declarations a held-back row carried.
    //
    // R2513 (open-debt item 713) — the absorbing itself moved OUT, to a
    // capture-ordered pre-pass over every list (`absorb_every_declaration`).
    // This loop now only says WHERE each frame is, and the rule above is kept by
    // the anchor rather than by the order this loop happens to run in: a
    // declaration that went out on the session's OTHER link is in the table, and
    // one that went out LATER than this frame is still not applied to it. That
    // is the half a renderer could not have by walking, because its rows have to
    // come out grouped by flow.
    let carried_packet = match run.as_ref() {
        Some(r) if r.resume => r.walk.last_packet,
        _ => 0usize,
    };
    // A walk that skipped rows inherits the packet the nearest of them that names
    // one names, as the walk over them would have carried it.
    let mut last_packet = if jumped {
        inherited_packet(flow, resumed_at, start).unwrap_or(carried_packet)
    } else {
        carried_packet
    };
    // The same of the packet a row's place in capture order is named by.
    let carried_order_packet = match run.as_ref() {
        Some(r) if r.resume => r.walk.order_packet,
        _ => 0,
    };
    let order_packet_at_start = if jumped {
        inherited_order_packet(flow, resumed_at, start).unwrap_or(carried_order_packet)
    } else {
        carried_order_packet
    };
    let mut next_order_packet = order_packet_at_start;
    let mut heads = flow.frames().heads_from(start);
    // PASS ONE, in LIST order, which is the order the session decoded the
    // messages in and so the only order its folds are valid in: the chain fold
    // follows the router's outcomes as they came, and a row's keyexpr scope is
    // the packet its frame was decoded at, inherited down the list where the run
    // map cannot name one.
    //
    // Everything a row needs from the folds is taken HERE and written NEXT, in
    // capture order below. Folding and writing in one walk was right while the
    // two orders were one, and they stop being one the first time a unit
    // completes after a unit that began later (it spans packets, or a segment
    // arrived out of order, or a hole was stepped over).
    //
    // AFTER the chain fold and BEFORE anything is written: a row the cursor
    // passes over still has to advance the fold, or a completing row behind it
    // is numbered as if its chain had never begun. The keyexpr table needs no
    // such care -- it is filled up front from every list, and the packet a row
    // resolves AT is set per row. Only the WRITING is skipped.
    let mut folded: Vec<FoldedRow> = Vec::with_capacity(flow.frames.len() - start);
    // The rows pass one read, handed to pass two so it does not decode them
    // again (open-debt item 924: a stream list decodes a row each time it is
    // read). Bounded by `ROWS_HANDED_ON`, so a document over a whole list holds
    // no more of it decoded at once than a window does; the rows past the bound
    // are decoded again when pass two reaches them.
    let mut handed: Vec<Option<wz_session_core::passive_messages::Row<'_>>> = Vec::new();
    // WHERE THE WINDOW ENDS in this list: the first message numbered past the
    // document's last row. A list numbers its messages in order, so everything from
    // here on is past it. Not visited, not folded and not written: the consumer
    // asks for those rows in its next window, and a walk that began again then will
    // fold them in their turn.
    let mut end = flow.frames.len();
    let reach = row_reach(tags.trees, declarations);
    let list = read_to(flow.frames(), reach);
    for (position, row) in list.iter().enumerate().skip(start) {
        if tags.beyond_window(tags.frame_seq(first_produced + position as u64)) {
            end = position;
            break;
        }
        let past_the_bound;
        let frame: &PassiveFrame = if position - start < ROWS_HANDED_ON {
            handed.push(Some(row));
            handed
                .last()
                .and_then(Option::as_ref)
                .expect("a row was just handed on")
        } else {
            past_the_bound = row;
            &past_the_bound
        };
        last_packet = flow
            .packet_for(frame.direction, frame.stream_offset)
            .unwrap_or(last_packet);
        let produced = first_produced + position as u64;
        let seq = tags.frame_seq(produced);
        unnumbered |= seq.is_none();
        next_order_packet = heads
            .next()
            .and_then(|head| packet_of_first_byte(flow, &head))
            .unwrap_or(next_order_packet);
        folded.push(FoldedRow {
            packet: last_packet,
            order_packet: next_order_packet,
            // The list's own fact, decided when the row was appended.
            session: ChainIds::of(
                &flow.frames,
                produced,
                frame,
                flow.session.context().sn_mask(),
            ),
            seq,
        });
    }
    // PASS TWO, in CAPTURE order: the order of the packets that carried each
    // message's first byte. See `FlowDissection::capture_order_from` for the rule and
    // its tiebreak. The cap counts rows from the FRONT of this order, so the rows
    // a ceiling holds back are the last ones the capture took.
    //
    // A walk that keeps its state takes the order from the caller when it is
    // resuming (the caller computed it, from where the last one stopped, to know
    // the walk may resume at all), and makes it whole otherwise, so that it
    // can say where it stopped.
    //
    // Only the messages inside the window are ordered, from where the walk began to
    // `end`, so the order, the running packet and the largest key it leaves are those
    // of the window's last message: where the next window continues from.
    //
    // A walk that skipped rows orders the window's own: the order of two rows is
    // their keys', whatever stands between them, and a skipped row is not
    // written. The running packet is the one the skipped rows would have left.
    //
    // A continuing walk's caller made the order from the same first row, by the
    // same rule, to know the walk may continue at all.
    let plan = run.as_mut().and_then(|r| r.plan.take());
    let (order, order_packet, order_last) = match plan {
        Some(plan) => plan,
        None => flow
            .capture_order_from(start, order_packet_at_start, None, end)
            .expect("an order with nothing before it to sort after"),
    };
    debug_assert!(
        order
            .iter()
            .all(|&position| (start..end).contains(&position)),
        "an order made for one window holds a message outside the rows walked"
    );
    // Messages past the window were not examined: say so in the tally a payload
    // reader reads, as a cap does, and leave them to the next window.
    if end < flow.frames.len() {
        if let Some(d) = declarations {
            d.note_unwalked_n(flow.frames.len() - end);
        }
    }
    for position in order {
        // A walk someone told to stop writes no more rows; its caller reads
        // that from the progress and throws the document away.
        if !tags.keep_going() {
            break;
        }
        let row = position
            .checked_sub(start)
            .and_then(|at| handed.get_mut(at))
            .and_then(Option::take)
            .unwrap_or_else(|| list.get(position).expect("a message the list holds"));
        let frame: &PassiveFrame = &row;
        let session = SessionFrame {
            frame,
            end: RowEnd::of(list, position),
            reach,
        };
        let FoldedRow {
            packet,
            order_packet,
            session: session_row,
            seq,
        } = &folded[position - start];
        let seq = *seq;
        tags.at_row(
            declarations,
            first_produced + position as u64,
            (*packet, *order_packet),
            frame,
            seq,
        );
        spaces.at_packet(*packet);
        let e2e = E2eSource::of(frame.direction);
        // A row the cursor passes is skipped, unless its text has moved since the
        // consumer was handed it: then it is written again, into the document's
        // `revised` list and not into this flow's messages.
        let passed = tags.passed_by_cursor(seq);
        let revising = passed && tags.is_revised(seq);
        if passed && !revising {
            if let Some(d) = declarations {
                d.note_unwalked();
            }
            // A piece's verdict is a fact about the pieces before it, so a row
            // the cursor passes over still joins the pieces it carries. Its
            // frames need nothing: the payload plane judged them already.
            if declarations.is_some_and(|d| d.has_segment_rules()) {
                match flow.message_bytes(&row) {
                    Ok(bytes) => judge_unwritten_row(RowWalk {
                        bytes: &bytes,
                        space: MidSpace::of_frame(frame),
                        direction: frame.direction,
                        framed: &message_name(frame),
                        spaces,
                        declarations,
                        session: Some(session),
                        e2e,
                        closes: None,
                        trees: tags.trees,
                    }),
                    Err(_) => pieces_unread(declarations),
                }
            }
            continue;
        }
        if !revising && cap.is_some_and(|c| shown >= c) {
            omitted += 1;
            // Round 2029 (item 298) — TELL THE RULE RUN. The misbinding verdict
            // is reached inside `push_walk` below, so a message held back here
            // is one no rule was applied to: the tally beside the findings is
            // a floor from this point on. Both surfaces already emitted their
            // own `omitted` and nothing joined them, which is the item.
            if let Some(d) = declarations {
                d.note_unwalked();
            }
            continue;
        }
        let mut again = W::default();
        let w: &mut W = if revising {
            &mut again
        } else {
            shown += 1;
            &mut *rows
        };
        let row_start = w.begin_item();
        let mut declined = false;
        let space = crate::anchor_space_of(frame);
        // The anchor under the key its space names, as a datagram row writes
        // it. A message a stream flow anchors at a PACKET (a WebSocket unit)
        // has a packet index where a stream message has a byte, and the byte
        // inside its unit added to that index named no place at all.
        let (anchor_key, at) = match space {
            crate::AnchorSpace::StreamBytes => ("message_at", message_at(frame)),
            crate::AnchorSpace::PacketIndex => ("packet", frame.stream_offset),
        };
        // R311y919 — the word comes from `AnchorSpace` now, so this row and
        // the census planes cannot drift into two vocabularies for one fact.
        // R2206 (open-debt item 561) — and it comes off the FRAME, not from
        // a literal named here. A literal per producer is exactly what the
        // message-list enumeration used to carry, and the serial line is
        // what it cost: two places deciding one fact, with nothing joining
        // either to the caller that chose the coordinate.
        w.open_map();
        w.key("direction");
        w.text(dir_name(frame.direction));
        w.key("offset_space");
        w.text(space.name());
        w.key(anchor_key);
        w.uint(at as u64);
        push_coordinates(
            tags.list_id,
            frame.stream_offset as u64,
            frame.batch_index as u64,
            seq,
            w,
        );
        push_selected(tags.selection, &row, w);
        let space = MidSpace::of_frame(frame);
        match space.read(reach, |first| flow.message_front(&row, first)) {
            Err(why) => {
                declined = true;
                pieces_unread(declarations);
                push_declined(&why, frame.body.is_let_go().then_some(crate::RETIRED), w)
            }
            Ok((bytes, walked)) => push_walk(
                RowWalk {
                    bytes: &bytes,
                    space,
                    direction: frame.direction,
                    framed: &message_name(frame),
                    spaces,
                    declarations,
                    session: Some(session),
                    e2e,
                    closes: RowCloses::of(&tags, tags.requests, &row),
                    trees: tags.trees,
                },
                walked,
                w,
            ),
        }
        push_session_row(session_row, w);
        push_first_byte(
            // A decompressed message's coordinate indexes the reader's own
            // buffer, not the stream, so it names no packet byte.
            flow.byte_origin(frame.direction, at)
                .filter(|_| frame.decompressed.is_none())
                .map(|(packet, payload_offset)| FirstByte {
                    packet,
                    payload_offset,
                    read_off: read_off_of(flow.ingest.ip_facts(), frame.direction, packet),
                }),
            reread,
            w,
        );
        w.close_map();
        tags.record_row(seq, w.written_since(row_start), declined);
        if revising {
            // A row that now reads `declined` is not a correction: the row the
            // consumer holds stays true. It was never put in the set.
            tags.keep_revised(seq, again.finish());
        }
    }
    if let Some(r) = run.as_mut() {
        // Where this walk stopped, for the next one to start from: the first message
        // it did not visit, which is the end of the window when the window ended inside
        // the list. Everything every piece of state here was folded over is what came
        // before it.
        r.walk.visited = end.saturating_sub(start);
        r.walk.produced = first_produced + end as u64;
        r.walk.last_packet = last_packet;
        r.walk.order_packet = order_packet;
        r.walk.order_last = order_last;
        r.walk.unnumbered = (resumed && r.walk.unnumbered) || unnumbered;
        // Every row before `end` has now been joined in capture order, the walk
        // having begun no later than the first row the ledger had not joined.
        tags.judged_up_to(declarations, first_produced + end as u64);
    }
    rows.close_array();
    let counts = |w: &mut W| {
        w.key("shown");
        w.uint(shown as u64);
        w.key("omitted");
        w.uint(omitted as u64);
    };
    let spaces: &crate::agg::KeyexprSpaces = spaces;
    let foot = |w: &mut W| {
        push_ended_chains(&flow.frames, spaces, w);
        write_unrowed_comments(&flow.flow, reread, || stream_rowed_packets(flow), w);
    };
    match planned {
        None => {
            counts(out);
            foot(out);
            out.close_map();
            None
        }
        Some(plan) => Some(push_planned(
            plan,
            out,
            head,
            &own_rows.finish(),
            counts,
            foot,
        )),
    }
}

// Eight: see `push_stream_flow`.
#[allow(clippy::too_many_arguments)]
fn push_datagram_flow<W: DocOut>(
    flow: &crate::DatagramDissection,
    spaces: &mut crate::agg::KeyexprSpaces,
    reread: Option<&Reread>,
    cap: Option<usize>,
    declarations: Option<&Declarations<'_>>,
    tags: RowTags<'_, W::Done>,
    mut run: Option<FlowRun<'_>>,
    out: &mut W,
) -> Option<(u64, HeadOutcome, HeldHead)> {
    // The HEAD, as the stream producer has it.
    let head = |w: &mut W| {
        w.key("flow");
        write_flow(&flow.flow, w);
        push_flow_number(tags.flow_id, w);
        write_zenoh(flow.ingest.versions(), &flow.zenoh_evidence(), w);
        write_foreign_zenoh(flow.ingest.foreign_zenoh(), w);
        write_icmp_errors(flow.ingest.control_errors(), w);
        write_network(flow.ingest.ip_facts(), w);
        write_tcp(
            (flow.flow.link() == crate::link::LinkKind::Tcp).then(|| flow.ingest.tcp_facts()),
            w,
        );
        write_handshake(Handshakes::of_datagram(flow), w);
        write_unit_readings(flow.ingest.readings(), w);
        write_context(
            &flow.session.context(),
            &ParameterGrounds::of(&flow.session),
            w,
        );
        push_halves(&flow.half(Direction::A), &flow.half(Direction::B), w);
    };
    // See the stream producer: a planned head's rows are written apart.
    let planned = run.as_mut().and_then(|r| r.head.take());
    let mut own_rows = W::default();
    let rows: &mut W = if planned.is_some() {
        &mut own_rows
    } else {
        out.open_map();
        head(out);
        out.key("messages");
        &mut *out
    };
    rows.open_array();
    let (mut shown, mut omitted) = (0usize, 0usize);
    tags.enter_list(declarations);
    // See the stream producer: a resumed walk starts where the last stopped, and
    // where that is is counted from the front of the list AS IT STANDS.
    //
    // The produced-index of the oldest message each list still holds, so a row's
    // sequence number is looked up by an index a front trim does not move.
    let first_produced = flow.frames.produced() - flow.frames.len() as u64;
    tags.forget_judged_before(declarations, first_produced);
    // The scouting list's own produced-index base: `ScoutingList` is trimmed from
    // the front by the same ceiling and counts what it ever held.
    let scouting_first = flow.scouting.produced() - flow.scouting.len() as u64;
    let resumed = run.as_ref().is_some_and(|r| r.resume);
    let (resumed_at, scouting_start) = match run.as_ref() {
        Some(r) if r.resume => (
            r.walk.resume_position(first_produced),
            r.walk.scouting_resume_position(scouting_first),
        ),
        _ => (0, 0),
    };
    // Open-debt item 924, D9 — past every row the cursor passes, when none of
    // them has to be visited; see the stream producer. A datagram row inherits no
    // packet (its anchor is its packet), so nothing is carried over the skip.
    let start = tags
        .first_unpassed(
            first_produced,
            resumed_at,
            flow.frames.len(),
            cap,
            declarations,
        )
        .unwrap_or(resumed_at);
    if start > 0 {
        if let Some(d) = declarations {
            d.note_unwalked_n(start);
        }
    }
    let mut unnumbered = false;
    let mut disagreed = 0usize;
    let mut named: Vec<(usize, &'static str)> = Vec::new();
    // The stream half's rule, unchanged: anchored for every frame, ahead of
    // every reason this loop has for skipping one. R2513 (open-debt item 713) —
    // the absorb moved to the capture-ordered pre-pass, exactly as in the stream
    // half; see `absorb_every_declaration`.
    // Where the document's window ends in this list, as the stream half has it:
    // the first message numbered past the last row, from which nothing is visited.
    // The walk's place is saved at it, so the next window goes on from there.
    let mut frames_end = flow.frames.len();
    let mut scouting_end = flow.scouting.len();
    let reach = row_reach(tags.trees, declarations);
    let list = read_to(flow.frames(), reach);
    for (position, row) in list.iter().enumerate().skip(start) {
        let frame: &PassiveFrame = &row;
        let session = SessionFrame {
            frame,
            end: RowEnd::of(list, position),
            reach,
        };
        if tags.beyond_window(tags.frame_seq(first_produced + position as u64)) {
            frames_end = position;
            if let Some(d) = declarations {
                d.note_unwalked_n(flow.frames.len() - position);
            }
            break;
        }
        // As in the stream half: a stopped walk writes no more rows.
        if !tags.keep_going() {
            break;
        }
        // `stream_offset` names the PACKET here: a datagram link has no stream
        // for an offset to be into, so the field carries the only anchor there
        // is.
        let index = frame.stream_offset;
        spaces.at_packet(index);
        // The chain identity is the list's own fact, decided when the row was
        // appended, so a datagram the second read disagrees about keeps it.
        let produced = first_produced + position as u64;
        let session_row = ChainIds::of(
            &flow.frames,
            produced,
            frame,
            flow.session.context().sn_mask(),
        );
        // BEFORE the second read: a row the cursor passes over is not re-read
        // from the container, which is most of what a datagram row costs.
        let seq = tags.frame_seq(produced);
        unnumbered |= seq.is_none();
        tags.at_row(declarations, produced, (index, index), frame, seq);
        let e2e = E2eSource::of(frame.direction);
        // See the stream producer: a passed row is skipped unless its text has
        // moved, and then it is written again into `revised`.
        let passed = tags.passed_by_cursor(seq);
        let revising = passed && tags.is_revised(seq);
        if passed && !revising {
            if let Some(d) = declarations {
                d.note_unwalked();
            }
            // A piece a row the cursor passes over carries still has to be
            // joined, so a segment rule makes the row worth re-reading. Without
            // one, the row stays as cheap as it was: its frames were judged by
            // the payload plane already.
            if declarations.is_some_and(|d| d.has_segment_rules()) {
                let datagram = reread
                    .and_then(|file| reread_datagram(file, flow, frame.direction, index).ok());
                match datagram
                    .as_ref()
                    .filter(|_| !joined_let_go(frame))
                    .and_then(|d| datagram_message(frame, d))
                {
                    Some(message) => judge_unwritten_row(RowWalk {
                        bytes: message,
                        space: MidSpace::of_frame(frame),
                        direction: frame.direction,
                        framed: &message_name(frame),
                        spaces,
                        declarations,
                        session: Some(session),
                        e2e,
                        closes: None,
                        trees: tags.trees,
                    }),
                    None => pieces_unread(declarations),
                }
            }
            continue;
        }
        let Some(file) = reread else {
            pieces_unread(declarations);
            continue;
        };
        let datagram = match reread_datagram(file, flow, frame.direction, index) {
            Ok(datagram) => datagram,
            Err(why) => {
                pieces_unread(declarations);
                note(&mut named, &mut disagreed, cap, index, why);
                continue;
            }
        };
        let message = datagram_message(frame, &datagram);
        let Some(message) = message else {
            pieces_unread(declarations);
            note(&mut named, &mut disagreed, cap, index, "short_payload");
            continue;
        };
        if !revising && cap.is_some_and(|c| shown >= c) {
            omitted += 1;
            // Item 298 — the datagram half of the same join. Both listings cap,
            // so a fix on one of them would leave a capture of a UDP
            // deployment reporting exact counts it does not have.
            if let Some(d) = declarations {
                d.note_unwalked();
            }
            continue;
        }
        let mut again = W::default();
        let w: &mut W = if revising {
            &mut again
        } else {
            shown += 1;
            &mut *rows
        };
        let row_start = w.begin_item();
        // R2206 (open-debt item 561) — off the FRAME, on the argument the
        // stream producer above makes.
        w.open_map();
        w.key("direction");
        w.text(dir_name(frame.direction));
        w.key("offset_space");
        w.text(crate::anchor_space_of(frame).name());
        w.key("packet");
        w.uint(index as u64);
        push_coordinates(tags.list_id, index as u64, frame.batch_index as u64, seq, w);
        push_selected(tags.selection, &row, w);
        // The packet still has the row's own bytes and nothing has the message
        // joined out of the others.
        let declined = joined_let_go(frame);
        if declined {
            pieces_unread(declarations);
            push_declined(crate::LET_GO, Some(crate::RETIRED), w);
        } else {
            // The space the session read the unit in, as the stream producer takes
            // it: a lowlatency datagram IS its network message, and read in the
            // transport space its MID names no transport message (`0x1e` is a
            // `Declare`, not an unknown).
            let space = MidSpace::of_frame(frame);
            // The payloads of a compressed batch stand nowhere but in the row, so
            // its tree holds them whole.
            let reach = reach.filter(|_| frame.decompressed.is_none());
            let walked = space.read_from(reach, message);
            push_walk(
                RowWalk {
                    bytes: message,
                    space,
                    direction: frame.direction,
                    framed: &message_name(frame),
                    spaces,
                    declarations,
                    session: Some(session),
                    e2e,
                    closes: RowCloses::of(&tags, tags.requests, &row),
                    trees: tags.trees,
                },
                walked,
                w,
            );
        }
        push_session_row(&session_row, w);
        push_first_byte(
            // A decompressed message has no byte in the packet to point at.
            frame.decompressed.is_none().then(|| FirstByte {
                packet: index,
                payload_offset: frame.unit_offset,
                read_off: read_off_of(flow.ingest.ip_facts(), frame.direction, index),
            }),
            reread,
            w,
        );
        w.close_map();
        tags.record_row(seq, w.written_since(row_start), declined);
        if revising {
            tags.keep_revised(seq, again.finish());
        }
    }
    // R2629 (open-debt item 744) — AND THE SCOUTING LIST, which this document
    // never read.
    //
    // The first pass puts a datagram in `scouting` rather than `frames` when it
    // belongs to the scouting MID space. The summary has counted that list since
    // R311y608 and the census folds it, while this loop walked `frames` alone —
    // so a discovery capture went out as `"messages":[]` with no disagreement
    // named, and the listing that most needed a row was the one with none.
    //
    // AFTER the transport rows rather than interleaved: `wz-analyze`'s listing
    // orders the two the same way, and every row's `packet` is the coordinate a
    // consumer merges on. NOT stamped into the id spaces: a scouting message
    // references no keyexpr, and its packet may precede the last frame's, which
    // would move a cursor that only moves forward.
    //
    // Open-debt item 924, step 4c — a message is decoded again from its payload
    // only once the cursor and the window have said it is written.
    let scouting = flow.scouting();
    for position in scouting_start..scouting.len() {
        let seq = tags.scouting_seq(&flow.flow, scouting_first + position as u64);
        unnumbered |= seq.is_none();
        if tags.beyond_window(seq) {
            scouting_end = position;
            break;
        }
        if !tags.keep_going() {
            break;
        }
        if tags.passed_by_cursor(seq) {
            continue;
        }
        let Some(datagram) = scouting.get(position) else {
            break;
        };
        let index = datagram.packet_index;
        let Some(file) = reread else {
            continue;
        };
        let read = match reread_datagram(file, flow, datagram.direction, index) {
            Ok(read) => read,
            Err(why) => {
                note(&mut named, &mut disagreed, cap, index, why);
                continue;
            }
        };
        if cap.is_some_and(|c| shown >= c) {
            // No `note_unwalked` here: that counter says a PAYLOAD went
            // unexamined, and a scouting message carries none.
            omitted += 1;
            continue;
        }
        shown += 1;
        rows.open_map();
        rows.key("direction");
        rows.text(dir_name(datagram.direction));
        rows.key("offset_space");
        rows.text(crate::AnchorSpace::PacketIndex.name());
        rows.key("packet");
        rows.uint(index as u64);
        // R2765 (open debt 788) — a SCOUTING row is unjudged BY CONSTRUCTION,
        // and it says so directly rather than through a lookup. The payload
        // plane never sees these: the comment above this loop's cap says a
        // scouting message carries no payload, so a key built here would miss
        // the map and answer `unjudged` by accident. Writing the word is the
        // same answer with its reason attached, and it cannot become wrong if
        // the map's keying changes.
        // The scouting list's own id: this row joins a record the
        // record door drains with ORIGIN_SCOUTING, whose batch index is 0
        // because a scouting message is never batched.
        push_coordinates(tags.scouting_list_id, index as u64, 0, seq, rows);
        if tags.selection.is_some() {
            RowVerdict::Unjudged.push(rows);
        }
        push_walk(
            RowWalk {
                bytes: read.payload,
                space: MidSpace::Scouting,
                direction: datagram.direction,
                framed: &scouting_name(&datagram),
                spaces,
                declarations,
                // A scouting datagram is not a session frame: there is no
                // `Carried` to report, and `null` says so rather than leaving
                // the key absent.
                session: None,
                // Nor does it carry a sample, so there is no frame to judge.
                e2e: E2eSource::default(),
                // And no exchange: scouting is not a request protocol.
                closes: None,
                trees: tags.trees,
            },
            MidSpace::Scouting.walk(read.payload),
            rows,
        );
        // No SN and no chain on a scouting message, said as `null`
        // like `above_transport` above; the datagram IS the message, so its
        // first byte is the payload's first.
        push_session_row(
            &SessionRow {
                sn: None,
                chain: None,
            },
            rows,
        );
        push_first_byte(
            Some(FirstByte {
                packet: index,
                payload_offset: 0,
                read_off: read_off_of(flow.ingest.ip_facts(), datagram.direction, index),
            }),
            reread,
            rows,
        );
        rows.close_map();
    }
    rows.close_array();
    if let Some(r) = run.as_mut() {
        // Where this walk stopped, for the next one to start from: the first message of
        // each list it did not visit.
        r.walk.visited = frames_end.saturating_sub(start);
        r.walk.produced = first_produced + frames_end as u64;
        r.walk.scouting_produced = scouting_first + scouting_end as u64;
        r.walk.unnumbered = (resumed && r.walk.unnumbered) || unnumbered;
        tags.judged_up_to(declarations, first_produced + frames_end as u64);
    }
    let counts = |w: &mut W| {
        w.key("shown");
        w.uint(shown as u64);
        w.key("omitted");
        w.uint(omitted as u64);
        w.key("disagreements");
        w.open_map();
        w.key("count");
        w.uint(disagreed as u64);
        w.key("named");
        w.open_array();
        for (at, why) in &named {
            w.open_map();
            w.key("at");
            w.uint(*at as u64);
            w.key("why");
            w.text(why);
            w.close_map();
        }
        w.close_array();
        w.close_map();
    };
    let spaces: &crate::agg::KeyexprSpaces = spaces;
    let foot = |w: &mut W| {
        push_ended_chains(&flow.frames, spaces, w);
        write_unrowed_comments(&flow.flow, reread, || datagram_rowed_packets(flow), w);
    };
    match planned {
        None => {
            counts(out);
            foot(out);
            out.close_map();
            None
        }
        Some(plan) => Some(push_planned(
            plan,
            out,
            head,
            &own_rows.finish(),
            counts,
            foot,
        )),
    }
}

/// Revision 63: the flow's `ended_chains`, every fragment chain of its list that
/// ended without being reassembled and still has a row held, in the order they
/// ended. See [`wz_session_core::passive_messages::ChainFold`] for how each
/// ending is known and when a chain's first fragment begins a message.
///
/// The key a message head names is resolved against the tables as they stand
/// after the flow's last row (or a key a declaration fixed); its id and suffix
/// are written beside it, as on a `carried` entry.
fn push_ended_chains<W: DocOut>(
    list: &crate::messages::MessageList,
    spaces: &crate::agg::KeyexprSpaces,
    out: &mut W,
) {
    let integer = push_ended_integer::<W>;
    out.key("ended_chains");
    out.open_array();
    for ended in list.ended_chains() {
        let (direction, reliable, priority) = ended.key;
        out.open_map();
        out.key("chain_id");
        out.uint(ended.chain_id);
        out.key("ending");
        out.text(ended.ending.word());
        out.key("reason");
        match ended.ending {
            wz_session_core::passive_messages::ChainEnding::Aborted(why) => {
                out.text(ChainReason::of_abort(why).name());
            }
            _ => out.null(),
        }
        out.key("conduit");
        out.open_map();
        out.key("direction");
        out.text(dir_name(direction));
        out.key("priority");
        out.text(priority.name());
        out.key("reliable");
        out.bool(reliable);
        out.close_map();
        out.key("fragments");
        out.uint(u64::from(ended.fragments));
        out.key("bytes");
        out.uint(ended.bytes);
        out.key("first_sn");
        match ended.first_sn {
            Some(sn) => integer(sn, out),
            None => out.null(),
        }
        out.key("last_sn");
        match ended.last_sn {
            Some(sn) => integer(sn, out),
            None => out.null(),
        }
        out.key("starts_at_message");
        out.bool(ended.starts_at_message);
        out.key("message");
        let head = ended.head.as_ref();
        out.opt_text(head.and_then(|h| h.message).map(|message| message.name()));
        let key = head.and_then(|h| h.keyexpr.as_ref());
        out.key("keyexpr");
        let resolved = key.and_then(|k| {
            let space = if k.mapping == 1 {
                direction
            } else {
                direction.peer()
            };
            spaces
                .resolve_parts(space, k.id, k.suffix.as_deref())
                .ok()
                .or_else(|| spaces.fixed_binding(k.id, k.suffix.as_deref()))
                .filter(|keyexpr| !keyexpr.is_empty())
        });
        out.opt_text(resolved.as_deref());
        out.key("keyexpr_id");
        match key {
            Some(k) => integer(k.id, out),
            None => out.null(),
        }
        out.key("keyexpr_suffix");
        out.opt_text(key.and_then(|k| k.suffix.as_deref()));
        out.close_map();
    }
    out.close_array();
}

/// Every integer of an `ended_chains` entry that is a wire value, through the
/// shared integer door: `first_sn`, `last_sn` and `keyexpr_id`.
fn push_ended_integer<W: DocOut>(value: u64, out: &mut W) {
    out.uint_exact(value);
}

/// The bytes of one datagram frame's message: the lz4 batch's own copy when the
/// message was decompressed out of one (it is not in the packet), otherwise the
/// packet's payload from the message's offset in its unit. `None` when the
/// payload is shorter than that offset.
fn datagram_message<'d>(
    frame: &'d PassiveFrame,
    datagram: &'d crate::link::Datagram,
) -> Option<&'d [u8]> {
    match &frame.decompressed {
        Some(own) => Some(own.as_slice()),
        None => datagram.payload.get(frame.unit_offset..),
    }
}

/// R2629 (open-debt item 744) — the SECOND read of one datagram, judged against
/// the first, for both of a datagram flow's lists.
///
/// Hoisted out of the transport loop when the scouting list joined it. The same
/// re-read written twice is the shape Round 2443 paid for, where widening one
/// copy to raweth and not the other would have left a flow answering differently
/// depending on which list asked.
///
/// `Err` is the disagreement's word, exactly as `note` records it.
fn reread_datagram<'a>(
    file: &Reread<'a>,
    flow: &crate::DatagramDissection,
    direction: Direction,
    index: usize,
) -> Result<crate::link::Datagram<'a>, &'static str> {
    let Some(packet) = file.packet(index) else {
        return Err("absent");
    };
    // Round 2443 (open-debt item 694) — BOTH DATAGRAM ARMS, not one.
    //
    // This read `Transport::Udp(..)` alone, so every raweth (L2) frame fell
    // through to the refusal below and the flow went out with `"messages":[]`
    // — while `summary` counted the same frames and `census` read the node's
    // zid off them. A downstream consumer measured exactly that split and
    // reported it.
    //
    // The first pass tells the two apart deliberately (`Dissection`'s own
    // `Transport::Udp` / `Transport::RawEth` arms, whose comment calls that
    // site "the last place that knows which one it was") because a raweth
    // flow is keyed by MAC with no ports. That distinction is about how a
    // flow is NAMED. It is not a reason to refuse to read the payload back,
    // and `Transport::RawEth` carries the same `Datagram` this arm binds —
    // which is why `Dissection::push_tunnelled` already spells the pattern
    // this way.
    let Ok(crate::link::Transport::Udp(datagram) | crate::link::Transport::RawEth(datagram)) =
        crate::link::decapsulate(packet.link_type, packet.index, packet.data)
    else {
        // RENAMED with the widening, because the old word became false in
        // the useful direction: with raweth accepted, a frame reaching here
        // is TCP, vsock or undecodable on a flow the first pass called a
        // datagram flow. "not_udp" named a UDP-shaped expectation that was
        // never what this loop wanted, and it read as a defect in the
        // CAPTURE when the fact was that the reader declined a link kind it
        // knows.
        return Err("not_datagram");
    };
    // The second read's own coordinates, against the first read's. Three
    // axes rather than one boolean, because they fail for different reasons
    // and a reader chasing one of them needs to know which.
    let travels = if datagram.from_low {
        Direction::A
    } else {
        Direction::B
    };
    if datagram.flow != flow.flow {
        return Err("flow");
    }
    if travels != direction {
        return Err("direction");
    }
    if datagram.packet_index != index {
        return Err("index");
    }
    Ok(datagram)
}

/// Walk `bytes` and emit either the tree or the reason it was declined.
///
/// The walk is driven at base 0 so every span is message-relative; the row's
/// own coordinate says where the message sits (see the module doc).
///
/// `spaces` is the id table this flow has declared so far and `declarations` is
/// the payload format mapping in force, or `None` for a caller that declared no
/// format. TWO arguments, and R2440 (open-debt item 691) is what separated them.
///
/// R311y856 rode them as one `lens`, on the argument that they are one fact: a
/// mapping with nothing to resolve against would silently miss every message a
/// running capture names by id. That is true of the MAPPING and it was made to
/// hold in the other direction too, where it is false. A resolved keyexpr is a
/// property of the message; a payload format is the reader's own input; and
/// pairing them meant the only door to the first was a declaration about the
/// second. A consumer building a republisher reported the consequence — with no
/// format declared it got `state: "no_rules"` and NO key, and with any format at
/// all, even one matching nothing, it got a key — so whether a sample could be
/// replayed turned on whether its reader had opinions about payloads. See
/// [`push_carried`], which now resolves for every walked row.
///
/// The payload block hangs off a WALKED tree and never off a declined row: a
/// decline means the bytes are not the message the session framed, and decoding
/// a payload out of them would be a confident statement about bytes nobody
/// asked for -- the failure the decline itself exists to avoid.
///
/// R2629 (open-debt item 744) — `space` is which MID space the first pass read
/// these bytes in, and `framed` is the name it gave them. Both are handed in
/// rather than recovered here, because the bytes cannot answer either: `0x01`
/// is `Init` on a session and `Scout` on the scouting group, and a walker
/// choosing by byte is the confident wrong answer.
/// The frame the session read a row's bytes as, and how the document reads it.
#[derive(Clone, Copy)]
struct SessionFrame<'a> {
    frame: &'a PassiveFrame,
    /// The row, where the rest of a payload read by its front stands.
    end: RowEnd<'a>,
    /// How far into the row the document reads ([`row_reach`]).
    reach: Option<Reach>,
}

/// How far into each row a document reads, `None` for one that reads rows whole:
/// one that writes their trees, one whose segment rules join pieces out of them,
/// and one that writes values without a limit.
fn row_reach(trees: Trees, declarations: Option<&Declarations<'_>>) -> Option<Reach> {
    if trees == Trees::Written {
        return None;
    }
    match declarations {
        // Without a declaration a payload is named by its place and its length.
        None => Some(crate::front::reach(0)),
        Some(d) if d.has_segment_rules() || !d.value_limit().is_set() => None,
        Some(d) => Some(crate::front::reach(d.value_limit().reads())),
    }
}

/// `list`, its rows read as far as `reach` says.
fn read_to(
    list: crate::messages::Messages<'_>,
    reach: Option<Reach>,
) -> crate::messages::Messages<'_> {
    match reach {
        Some(reach) => list.by_front(reach),
        None => list,
    }
}

/// One row's inputs, grouped.
///
/// R2706 — a STRUCT rather than an eighth parameter, and the boundary is not
/// arbitrary: clippy's ceiling is seven and this row needed one more. The
/// grouping is the whole of what a row is walked FROM, which is why `out` stays
/// a parameter — it is where the walk goes, not part of its subject.
struct RowWalk<'a> {
    /// The message bytes this row was sliced at.
    bytes: &'a [u8],
    /// Which MID space to read the first byte in.
    space: MidSpace,
    direction: Direction,
    /// What the SESSION named this message, for the agreement check.
    framed: &'a str,
    spaces: &'a crate::agg::KeyexprSpaces,
    declarations: Option<&'a Declarations<'a>>,
    /// What the SESSION made of this frame, for the two facts a second walk
    /// over these bytes structurally cannot reach. `None` for a scouting row,
    /// which has no session frame. See [`push_above_transport`].
    session: Option<SessionFrame<'a>>,
    /// The half the row travelled, which names the sender of its pieces.
    e2e: E2eSource,
    /// The pairing the `carried` entry of each `ResponseFinal` names its request
    /// from. `None` for a row that is not being written (it is only judged), a
    /// scouting row, and a document with no pairing for this list.
    closes: Option<RowCloses<'a>>,
    /// Whether the walk's trees are written ([`Trees`]). A row that is only judged
    /// writes nothing and ignores it.
    trees: Trees,
}

/// Write `row`, whose bytes were walked as `walked` ([`MidSpace::read`]).
fn push_walk<W: DocOut>(row: RowWalk<'_>, walked: WalkedTree, out: &mut W) {
    let RowWalk {
        bytes,
        space,
        direction,
        framed,
        spaces,
        declarations,
        session,
        e2e,
        closes,
        trees,
    } = row;
    let judging = E2eRow {
        declarations,
        source: e2e,
    };
    let end = session.map(|s| s.end);
    match walked {
        Err(err) => {
            let mut why = String::from("the field walker refused these bytes: ");
            why.push_str(&err);
            push_declined(&why, None, out);
        }
        // Only the scouting walker gives this answer, and only for a byte
        // outside its space — which the first pass, having put these bytes in
        // the scouting list, said they were not. A disagreement between the two
        // readers, so it is declined the way the arm below declines one.
        Ok(None) => {
            let mut why = String::from("the session read these bytes as ");
            why.push_str(framed);
            why.push_str(" and the field walker names no message in their MID space");
            push_declined(&why, None, out);
        }
        Ok(Some(field)) => {
            if walk_agrees(&field.name, framed) {
                let at = KeyexprAt::new(direction, spaces);
                out.key("name");
                out.text(&field.name);
                if trees == Trees::Written {
                    out.key("fields");
                    wz_session_core::dissect::write_tree(&field, out);
                }
                push_row_header_facts(&field, out);
                let planes = RecordPlanes {
                    closes,
                    session: SessionBatch::of_row(session.map(|s| s.frame), &field, space),
                };
                push_carried(bytes, &field, space, at, judging, planes, out);
                push_payload_block(end, &field, declarations, at, out);
            } else {
                let mut why = String::from("the session read these bytes as ");
                why.push_str(framed);
                why.push_str(" and the field walker reads them as ");
                why.push_str(&field.name);
                why.push_str(
                    ", so the coordinate this row was sliced at does not name \
                     the message the session framed",
                );
                push_declined(&why, None, out);
            }
        }
    }
    // R2706 — AFTER THE MATCH, so every arm carries it. A row whose second walk
    // was DECLINED still had a session verdict, and that is the case where this
    // matters most: the reader is being told these bytes could not be walked
    // here, and `above_transport` is the only thing on the row that can say
    // whether the session nonetheless read what they carried.
    push_above_transport(
        session,
        KeyexprAt::new(direction, spaces),
        judging,
        closes,
        trees,
        out,
    );
}

/// The records a walked row's `carried` array has an entry for, in order: the
/// batched records of a `Frame`, or the row's own message when it is already a
/// network message (a lowlatency row).
fn row_records(
    field: &wz_session_core::dissect::Field,
    space: MidSpace,
) -> Vec<&wz_session_core::dissect::Field> {
    if matches!(space, MidSpace::Network) {
        alloc::vec![field]
    } else {
        batched_records(field)
    }
}

/// The word a record's `carried` entry names it by, read off its first byte
/// through the message vocabulary and falling back to the walker's own name.
fn record_word<'f>(bytes: &[u8], record: &'f wz_session_core::dissect::Field) -> &'f str {
    use wz_session_core::dissect::MessageName;
    bytes
        .get(record.span.start)
        .and_then(|b| MessageName::of_network(b & 0x1F))
        .map_or(record.name.as_ref(), |m| m.name())
}

/// What carried a walked record's payload, when a piece or a frame may ride in
/// it: a `Push` carrying a `put`, or a `Response` whose `Reply` carries a
/// `put`, named by the `request_id` the `Response` echoes. `None` for every
/// other record: a `del` has no payload, a request's put and an error are not
/// samples of a key, and a query is not an answer.
fn piece_carrier(
    record: &wz_session_core::dissect::Field,
    word: &str,
) -> Option<crate::segment_chain::Carrier> {
    use crate::segment_chain::Carrier;
    use wz_session_core::dissect::{BodyName, MessageName};
    if word == MessageName::Push.name() {
        return (record.body() == Some(BodyName::Put)).then_some(Carrier::Push);
    }
    if word != MessageName::Response.name() {
        return None;
    }
    let reply = record
        .body_field()
        .filter(|body| body.name == BodyName::Reply.name())?;
    if reply.body() != Some(BodyName::Put) {
        return None;
    }
    request_id(record).map(|request| Carrier::Reply { request })
}

/// The `request_id` a `Response` or a `ResponseFinal` echoes: a direct child
/// of the message's own node.
fn request_id(record: &wz_session_core::dissect::Field) -> Option<u64> {
    use wz_session_core::dissect::FieldValue;
    let FieldValue::Nested(children) = &record.value else {
        return None;
    };
    children
        .iter()
        .find_map(|child| match (child.name.as_ref(), &child.value) {
            ("request_id", FieldValue::Uint(request)) => Some(*request),
            _ => None,
        })
}

/// Judge ONE carried record under the end-to-end rule that governs its key, or
/// answer `None` when none does.
///
/// A `Push` carrying a `put` and a `Reply` carrying one (inside a `Response`)
/// are read, and nothing else ([`piece_carrier`]). A reply is matched against
/// the rules by its own key, as the wire wrote it, exactly as a `Push` is; its
/// pieces join a stream of their own per query, and its frame is read with its
/// counter and timeout not judged (`unjudged_reason` `reply`), because an
/// answer is not the live counter stream. A record whose key did not resolve
/// has no key to match a rule against, and is not judged; its `keyexpr_cause`
/// already says why.
///
/// The one place a record is handed to the judges, so the entry that prints its
/// verdict and the pass that joins a row's pieces without printing it ask the
/// same question of the same bytes. A frame's verdict is not judged here: it is
/// the payload plane's, looked up by the record's place `place` in its row
/// ([`Declarations::judge_e2e`]).
fn judge_record<'d>(
    record: &wz_session_core::dissect::Field,
    word: &str,
    place: u32,
    keyexpr: Option<&Result<String, crate::payload_decode::UnresolvedRef>>,
    declarations: &Declarations<'d>,
    source: E2eSource,
) -> RecordJudged<'d> {
    use wz_session_core::dissect::FieldValue;
    let none = RecordJudged::default();
    // A run whose rules name no profile judges nothing, and does not pay for
    // looking at a payload to find that out.
    if !declarations.has_stateful_rules() {
        return none;
    }
    // A final closes its query's reply streams; it travels the way the
    // replies did, so its own direction names them.
    if word == wz_session_core::dissect::MessageName::ResponseFinal.name() {
        return RecordJudged {
            closed: request_id(record)
                .and_then(|request| declarations.close_replies(request, source.from_low)),
            ..none
        };
    }
    let Some(carrier) = piece_carrier(record, word) else {
        return none;
    };
    let payload =
        crate::payload_decode::subtree_payload_bytes(record).and_then(|f| match &f.value {
            FieldValue::Bytes(bytes) => Some(bytes.as_slice()),
            _ => None,
        });
    // A PIECE first: a payload a segment rule's profile recognises is judged
    // as a piece and never as a frame, because it is not one (its counter
    // would be read out of a chunk). The message it completes, when it
    // completes one, is the frame, judged here at this piece's instant.
    // The key a record is read under: the wire's, or the key a declaration
    // fixed for an id the wire did not answer.
    let read_as = keyexpr.and_then(crate::payload_decode::key_read_as);
    if let (Some(payload), Some(reference)) = (payload, keyexpr) {
        let key = match (read_as, reference) {
            (Some(keyexpr), _) => crate::segment_chain::KeyRef::Resolved(keyexpr.into()),
            (None, Err(miss)) => crate::segment_chain::KeyRef::Unresolved {
                id: miss.id,
                suffix: miss.suffix.clone(),
            },
            // A reference that resolved is read as itself, above.
            (None, Ok(_)) => return none,
        };
        if let Some(segment) =
            declarations.judge_segment(key, carrier, payload, source.from_low, place)
        {
            // The message the piece completed is the frame, and the payload
            // plane judged it at this piece's record.
            let joined_e2e = match (&segment.verdict.joined, read_as) {
                (Some(_), Some(keyexpr)) => declarations.judge_e2e(keyexpr, place),
                _ => None,
            };
            return RecordJudged {
                e2e: None,
                segment: Some(SegmentEntry {
                    judged: segment,
                    joined_e2e,
                }),
                ..none
            };
        }
    }
    let Some(keyexpr) = read_as else {
        return none;
    };
    let transfer = declarations.judge_transfer(keyexpr, place);
    // Likewise: what a piece completed is the frame, and a piece is none.
    if let Some(judged) = transfer {
        let whole = judged.message.whole.as_ref();
        let whole_e2e = whole
            .and_then(|whole| whole.key.as_ref().ok())
            .and_then(|key| declarations.judge_e2e(key, place));
        let e2e = (!judged.message.is_piece())
            .then(|| declarations.judge_e2e(keyexpr, place))
            .flatten();
        return RecordJudged {
            e2e,
            transfer: Some(TransferEntry { judged, whole_e2e }),
            ..none
        };
    }
    RecordJudged {
        e2e: declarations.judge_e2e(keyexpr, place),
        ..none
    }
}

/// What [`judge_record`] made of one record: the end-to-end verdict of a frame,
/// or the verdict of a piece of a split message (with the end-to-end verdict of
/// the message it completed, when it completed one), or what it is of a transfer.
/// A payload is a piece or a frame, and a message of a transfer may be a frame
/// too.
#[derive(Default)]
struct RecordJudged<'d> {
    e2e: Option<crate::payload_decode::E2eJudged<'d>>,
    segment: Option<SegmentEntry<'d>>,
    transfer: Option<TransferEntry<'d>>,
    /// On a `ResponseFinal` under declared segment rules, the reply transfers
    /// it ended unfinished; `None` on every other record.
    closed: Option<Vec<crate::segment_chain::Ended>>,
}

/// One piece's verdict as an entry writes it.
struct SegmentEntry<'d> {
    judged: crate::payload_decode::SegmentJudged<'d>,
    /// The end-to-end verdict of the message the piece completed, when a
    /// profile rule covers its key.
    joined_e2e: Option<crate::payload_decode::E2eJudged<'d>>,
}

/// What one record is of a transfer, as an entry writes it.
struct TransferEntry<'d> {
    judged: crate::payload_decode::TransferJudged<'d>,
    /// The end-to-end verdict of the message it completed, when a profile rule
    /// covers the key that is read under.
    whole_e2e: Option<crate::payload_decode::E2eJudged<'d>>,
}

/// Join the pieces of a row that is NOT written: one a cursor passes over.
///
/// A piece's verdict is a fact about the pieces of its stream BEFORE it, so a
/// row the since-door does not write still has to join the pieces it carries,
/// or the first piece after the cursor would be joined as if its stream began
/// there. The verdicts are discarded and nothing else is touched: no tally of
/// the payload plane moves, because that plane's rule is that a row it did not
/// write was not walked. A frame's counter needs nothing here: the payload
/// plane judged every frame of the capture.
///
/// Costs a walk of the row, and so is done only when a rule binds a key to a
/// segment profile.
fn judge_unwritten_row(row: RowWalk<'_>) {
    let RowWalk {
        bytes,
        space,
        direction,
        framed,
        spaces,
        declarations,
        session,
        e2e,
        // A row that is only judged writes nothing, so it names no request and
        // writes no tree.
        closes: _,
        trees: _,
    } = row;
    let Some(declarations) = declarations.filter(|d| d.has_segment_rules()) else {
        return;
    };
    let at = KeyexprAt::new(direction, spaces);
    if let Ok(Some(field)) = space.walk(bytes) {
        if walk_agrees(&field.name, framed) {
            for (place, record) in row_records(&field, space).into_iter().enumerate() {
                let keyexpr = crate::payload_decode::subtree_keyexpr_outcome(record, at);
                let _ = judge_record(
                    record,
                    record_word(bytes, record),
                    record_place(place),
                    keyexpr.as_ref(),
                    declarations,
                    e2e,
                );
            }
        }
    }
    // Under a segment rule rows are read whole ([`row_reach`]), so this is all of
    // the message.
    if let Some(wz_session_core::passive::Carried::Reassembled { joined, .. }) =
        session.map(|s| &s.frame.carried)
    {
        let walked = wz_session_core::dissect::dissect_batch(joined, 0);
        for (place, record) in walked.records.iter().enumerate() {
            let keyexpr = crate::payload_decode::subtree_keyexpr_outcome(record, at);
            let _ = judge_record(
                record,
                record_word(joined, record),
                record_place(place),
                keyexpr.as_ref(),
                declarations,
                e2e,
            );
        }
    }
}

/// A record's place in its row's batch, as the key a frame's judgement is kept
/// under writes it.
fn record_place(place: usize) -> u32 {
    u32::try_from(place).unwrap_or(u32::MAX)
}

/// The bytes of the row being walked were not to be had, so a transfer of
/// pieces may have begun in it.
fn pieces_unread(declarations: Option<&Declarations<'_>>) {
    if let Some(d) = declarations.filter(|d| d.has_segment_rules()) {
        d.pieces_unread();
    }
}

/// Whether `frame` completed a message joined out of fragments whose bytes were
/// let go of since.
fn joined_let_go(frame: &PassiveFrame) -> bool {
    frame.body.is_let_go()
        && matches!(
            frame.carried,
            wz_session_core::passive::Carried::Reassembled { .. }
        )
}

/// Why a row has no walk: `why` in words, and in `declined_by` the name of the
/// one cause a reader can act on, [`crate::RETIRED`], or `null`.
fn push_declined<W: DocOut>(why: &str, by: Option<&'static str>, out: &mut W) {
    out.key("declined");
    out.text(why);
    out.key("declined_by");
    out.opt_text(by);
}

/// The `payload_decode` key of ONE walked message, or nothing.
///
/// Written once because two places write it: a row's own message
/// ([`push_walk`]) and each record of a chain a row completed
/// ([`push_above_transport`]). The second was absent until fields revision 22,
/// and what it lacked was not a decode but this rule: a reader who declared a
/// format could read a message's payload off every row except the ones whose
/// message was only ever whole in a buffer this reader joined.
///
/// A reader that declared a format is always told, in whatever state the
/// decode lands. One that declared nothing is told nothing, with the one
/// exception below.
///
/// R2209 (open-debt item 563) — THE ONE STATE A READER WHO DECLARED NOTHING IS
/// STILL TOLD.
///
/// Every other `payload_decode` state answers a question about the reader's own
/// declarations, and the rule above is right for those: somebody who asked
/// about no formats is not lectured about payloads. `not_on_the_wire` is not
/// one of them. It says the data this record names never crossed the wire being
/// read -- a fact about the CAPTURE, true whether or not anybody declared a
/// format, and the reason `Verdict::NotOnTheWire` was built as a NAMED ABSENCE
/// rather than left as a silent `no_payload`.
///
/// R2170 made that argument inside `decode_payload` and the emitter did not
/// inherit it, so the fact stayed behind the declarations one level up: a
/// consuming surface counting `payloads.descriptors` could see HOW MANY records
/// were SHM and could not say WHICH. That is item 563, and the consuming
/// surface's own sufficient condition is exactly this marker -- it does not ask
/// for the descriptor bytes, which were never on the wire either.
fn push_payload_block<W: DocOut>(
    end: Option<RowEnd<'_>>,
    field: &wz_session_core::dissect::Field,
    declarations: Option<&Declarations<'_>>,
    at: KeyexprAt<'_>,
    out: &mut W,
) {
    if let Some(declarations) = declarations {
        out.key("payload_decode");
        write_decoding(
            &decode_payload_at_the_end_of(end, field, declarations, at),
            out,
        );
    } else if let Some(decoding) = crate::payload_decode::shm_decoding(field) {
        out.key("payload_decode");
        write_decoding(&decoding, out);
    }
}

/// R2223 (open-debt item 573) — WHICH MESSAGES THIS ROW CARRIES, by name and by
/// span, from a CLOSED vocabulary.
///
/// # The key `name` could not be
///
/// A consumer of this document splits traffic by message — `Push` here,
/// `Declare` there — and the only word it had to do that with was `name`, which
/// `DocumentShape::keys`' own rule makes the UNION of every field name at every
/// depth of the tree. That is an open set by construction, so no revision could
/// ever declare it, and a message name added upstream reached a consumer as a
/// `switch` fallthrough. `message` is the closed half of that fact, given its
/// own key so it can be declared.
///
/// # Read off the WIRE, through the vocabulary
///
/// The word comes from the MID BYTE — `bytes[0]` for the row's own message,
/// read in the row's [`MidSpace`] (R2629, open-debt item 744: `0x01` is `Init`
/// on a session and `Scout` on the scouting group), and the first byte of each
/// batched record's span for the network ones —
/// resolved through [`MessageName`]. Not from the tree's node names: those are
/// the walker's own strings, and asking the walker to confirm the walker is the
/// tautology this whole axis exists to avoid. `dissect_transport_message` is
/// driven at base 0 here (see [`push_walk`]), so a record's `span.start` indexes
/// `bytes` directly.
///
/// # An UNNAMED transport MID emits no entry, and that is a statement
///
/// A byte this build does not name walks as the `Unknown` group, which the row
/// already reports under `name`. Adding `Unknown` to this family would make the
/// vocabulary something other than the message set the wire constants define,
/// so the entry is omitted instead — and what makes the omission a statement
/// rather than a silence is
/// `the_message_vocabulary_is_the_one_the_dispatchers_produce`, which holds
/// "the dispatcher named it `Unknown`" and "the vocabulary does not claim this
/// MID" to be the same set over all thirty-two MIDs.
///
/// A BATCHED record is a different case and is never dropped: those bytes were
/// accepted by `walk_network_record`, so a vocabulary with no answer for one is
/// a disagreement and not a gap. It arrives under its walked name, where the
/// declared-values gate reports it as a word no revision declares — the rule
/// this workspace states as "unclassified is RED, not a pass".
///
/// # R2440 (open-debt item 691) — AND THE KEY EACH ONE TRAVELLED UNDER
///
/// Every entry carries `keyexpr`, RESOLVED through
/// [`crate::payload_decode::subtree_keyexpr_outcome`] — the same
/// `KeyexprSpaces::resolve_parts` the payload plane uses, never a second copy of
/// the rule. It is emitted for every walked row whatever the caller declared,
/// and that is the item: the value was already computed on every frame (the
/// table is folded in frame order above, ahead of the display cap) and the only
/// door to it was `payload_decode.keyexpr`, which exists only when a payload
/// FORMAT was declared. A consumer building a republisher out of a capture needs
/// the key and does not care about payload formats; it was having to declare one
/// it would never read, purely as a side channel. Emitting the key here couples
/// nothing: a keyexpr is a property of the message, which is what this listing
/// is about.
///
/// # `null` rather than an absent key, and why the ENTRY is the home
///
/// Emitted STRUCTURALLY on every entry, `null` where there is no key to name.
/// That is [`crate::doc_revision::CarriesShape::Passenger`]'s own rule — an
/// inapplicable companion arrives as `null` rather than absent — and here it is
/// load-bearing twice over: a consumer cannot tell "this build stopped emitting
/// it" from "this message has no key" out of an absence, and `message` would
/// stop being a passenger the moment the word decided whether the key arrived.
///
/// The ENTRY and not the row, which is the placement the reporting consumer left
/// to this tree. A row is one transport message and a `Frame` batches several
/// network messages that need not share a key, so a row-level key would have to
/// pick one of them — the pairing defect
/// [`crate::payload_decode::keyexpr_and_payload`] measured one level down, where
/// taking the first keyexpr under a batch paired it with another record's bytes.
/// The entry is the smallest object that names ONE network message, so it is the
/// only place where the key is a property of its subject.
///
/// A transport message that BATCHES records names no key of its own for the same
/// reason: every keyexpr under it belongs to a record that has its own entry
/// below. One that batches nothing is searched, so a transport MID that ever
/// carries a `WireExpr` is answered by the structure rather than by a list of
/// which MIDs do.
///
/// # R2458 (open-debt item 703) — AND WHY, when the key is `null`
///
/// `keyexpr_cause` beside it, from
/// [`crate::payload_decode::subtree_keyexpr_outcome`]. A `null` key has two
/// meanings that send a reader to opposite places, and this document could not
/// tell them apart: the message referenced an id nothing in its session ever
/// declared (`no_declaration`), or this capture never saw the flow's handshake
/// so the declaration may be one link over (`no_session`). That split is the
/// acceptance the consumer who filed item 702 derived; the census document has
/// carried it since R2457 and this is the document a consumer walking MESSAGES
/// reads.
///
/// The third state stays a `null` cause, and it is not the same fact: a message
/// that references no keyexpr at all — a `KeepAlive`, or a `WireExpr` naming
/// `id 0` with an empty suffix — has nothing to explain. A word for it would
/// declare a failure where there was no reference.
///
/// # Revision 24 — AND WHICH ID, when it does not resolve
///
/// `keyexpr_id` follows the cause: the numeric id the message referenced, present
/// exactly when `keyexpr_cause` is. A list that has to name a row whose key it
/// cannot print has nothing but this to print, and the row's own tree names the id
/// only once the row is selected. The entry is where every row of such a list comes
/// from, so the id has to arrive here and not be fetched per row. See
/// [`push_keyexpr_miss`], which writes the three keys from one place.
///
/// # Revision 28 — AND WHAT THE MESSAGE SAYS ABOUT ITS PAYLOAD
///
/// `payload` follows the key, on every entry, whatever the caller declared. It
/// is `null` for a message with no payload slot (a `Del`, a `Query` with no body,
/// a `Declare`, and every transport message), and otherwise the slot's byte range
/// in the entry's own coordinates, the encoding the sample carried (`null` when it
/// carried none) and whether the range is an SHM descriptor. See
/// [`crate::payload_decode::PayloadSlot`] for what the slot is.
///
/// WHY THE ENTRY AND NOT THE ROW, which is the placement the consumer that asked
/// proposed and this document declined, for the reason the key above already gave:
/// a row is one transport message and a `Frame` batches several network messages
/// that need not share a key, a payload or an encoding. A row-level summary would
/// have to name one of them, and the first message with both a key and bytes is
/// the pairing `keyexpr_and_payload` documents as the defect. The entry is the
/// smallest object that names ONE message, and its key, its cause and now its
/// payload are read from it together.
///
/// A TRANSPORT message's own entry says `null`, as it names no key: what a `Frame`
/// carries is each batched record's, and a `Fragment`'s `payload` is a piece of a
/// batch and not application data.
///
/// # Revision 33 — AND WHICH BODY THE MESSAGE CARRIES
///
/// `body` follows `message`, on every entry. `message` is
/// the OUTER message (`Push`, `Declare`, `Request`, `Response`); the body it
/// carries (`put`, `del`, `decl_subscriber`, `decl_final`, `query`, `reply`) was
/// a branch of the row's tree and nowhere in the entry, so an entry for a body
/// that names no key (`decl_final`, `undecl_subscriber`) could not be told from
/// any other `Declare` without reading the tree.
///
/// The value is the name of the direct branch of the message's own tree node
/// that carries the message's own `mid`, and nothing finer: a `Response` says
/// `reply` (or `err`), and the `put`, `del` or `err` a reply carries stays a
/// branch of the `reply` branch. The names are `BodyName`'s (in
/// `wz_session_core::dissect`), which the walkers build the branches with, so
/// the entry, the tree and the declared `body` family cannot spell one body
/// three ways.
///
/// `null` for a message with no such branch: every transport message, a
/// `ResponseFinal`, an `Oam`, and an `Interest`, whose only direct branch is its
/// restriction (a `body` of the TREE that is not a kind of message). The key is
/// on EVERY entry, which is the rule `keyexpr`, `keyexpr_cause`, `keyexpr_id`
/// and `payload` already keep and for the reason `keyexpr` gives: a reader
/// cannot tell "this build stopped reporting it" from "this message has none"
/// out of an absence. It is also what keeps `message` a passenger in the
/// declared `carries` axis: were the key absent for a bodiless message, the
/// message word would decide whether it arrives, and every consumer that was
/// told `message` decides nothing would be wrong.
///
/// Per ENTRY, for the reason `keyexpr` is: a `Frame` that batches a `Declare`
/// and an `Interest` gives each its own answer. It is written by [`push_body`]
/// in both lists, the row's `carried` and a completed chain's
/// `above_transport.carried`, and no existing key moves.
fn push_carried<W: DocOut>(
    bytes: &[u8],
    field: &wz_session_core::dissect::Field,
    space: MidSpace,
    at: KeyexprAt<'_>,
    judging: E2eRow<'_>,
    planes: RecordPlanes<'_>,
    out: &mut W,
) {
    let RecordPlanes { closes, session } = planes;
    out.key("carried");
    out.open_array();
    let entry = |word: &str,
                 node: &wz_session_core::dissect::Field,
                 is_record: bool,
                 facts: bool,
                 keyexpr: Option<crate::payload_decode::KeyReference>,
                 payload: Option<crate::payload_decode::PayloadSlot>,
                 judged: RecordJudged<'_>,
                 closed: Option<(RowCloses<'_>, usize)>,
                 answered: Option<(RowCloses<'_>, usize)>,
                 out: &mut W| {
        out.open_map();
        out.key("message");
        out.text(word);
        push_body(node, out);
        out.key("start");
        out.uint(node.span.start as u64);
        out.key("end");
        out.uint(node.span.end as u64);
        out.key("keyexpr");
        push_keyexpr_read(keyexpr.as_ref(), judging.declarations, out);
        push_payload_slot(payload.as_ref(), out);
        push_payload_size(session, is_record.then_some(node), out);
        push_message_facts(facts.then_some(node), out);
        push_e2e(judged.e2e.as_ref(), out);
        push_segment(judged.segment.as_ref(), node, judging.declarations, at, out);
        push_transfer(judged.transfer.as_ref(), judging.declarations, at, out);
        // On EVERY entry, `null` on one that is not a `ResponseFinal`: the rule
        // `body` states, and the reason `message` stays a passenger in the
        // declared `carries` axis (see `RowCloses`).
        out.key("closes");
        match closed {
            Some((closes, record)) => closes.write_value(record, out),
            None => out.null(),
        }
        // The same rule: on every entry, `null` on one that is not a `Response`.
        out.key("answers");
        match answered {
            Some((closes, record)) => closes.write_answer(record, out),
            None => out.null(),
        }
        // Revision 66: what a final ended of its query's replies, by the same
        // rule.
        push_final_ends(judged.closed.as_deref(), out);
        out.close_map();
    };
    // The first listing entry is the row itself; subsequent entries are its
    // network records. A lean row and its sole record share the same span.
    let records = row_records(field, space);
    if let Some(message) = bytes.first().and_then(|b| space.head(b & 0x1F)) {
        let keyexpr = if records.is_empty() {
            crate::payload_decode::subtree_keyexpr_reference(field, at)
        } else {
            None
        };
        // The row's own message speaks for itself only when it is not split
        // into records, the rule its `keyexpr` follows.
        let facts = records.is_empty();
        entry(
            message.name(),
            field,
            false,
            facts,
            keyexpr,
            None,
            RecordJudged::default(),
            None,
            None,
            out,
        );
    }
    for (index, record) in records.into_iter().enumerate() {
        let word = record_word(bytes, record);
        let keyexpr = crate::payload_decode::subtree_keyexpr_reference(record, at);
        // Joined HERE, in the order the entries are written, which is the order
        // the pieces were batched in; a frame's verdict is the payload plane's,
        // kept under the record's place in the batch, which is `index`.
        let judged = judging
            .declarations
            .map(|declarations| {
                let outcome = keyexpr.as_ref().map(|r| &r.outcome);
                judge_record(
                    record,
                    word,
                    record_place(index),
                    outcome,
                    declarations,
                    judging.source,
                )
            })
            .unwrap_or_default();
        // The pairing is by the record's place in its row, which is `index`: the
        // exchange plane folds a batch's records in the order this list is in.
        let closed = closes
            .filter(|_| word == "ResponseFinal")
            .map(|c| (c, index));
        let answered = closes.filter(|_| word == "Response").map(|c| (c, index));
        entry(
            word,
            record,
            true,
            true,
            keyexpr,
            crate::payload_decode::payload_slot(record),
            judged,
            closed,
            answered,
            out,
        );
    }
    out.close_array();
}

/// The `segment` key of one `carried` entry: the verdict on a PIECE of a
/// message its application split over several samples, or nothing.
///
/// # Revision 59 — WHAT A PIECE IS, AND WHAT IT MADE
///
/// ABSENT on an entry no segment rule covers and on one whose payload the
/// rule's profile did not recognise, for the reason `e2e` is absent where no
/// profile rule covers: every other payload under the pattern is an ordinary
/// message, and an entry is not made to answer a question nobody asked of it.
/// Present, in whatever state, on every piece:
///
/// ```text
/// "segment":{"profile":"split-a","matched_rule":{"index":0,"pattern":"**"},
///            "header":[{"name":"mark","offset":0,"bytes":2,"value":N}, ...],
///            "chunk_bytes":N,
///            "crc_stated":N,"crc_computed":N,"crc_error":false,
///            "stream":[{"name":"origin","value":N}],
///            "transfer":N,"begun":{"at":AT},"whole_bytes":N,"chunk_offset":N,
///            "unjoined":null,"place":"continuing",
///            "missing_ranges":[[from,to], ...],
///            "out_of_order":false,"overlap":false,
///            "ended_transfers":[{"transfer":N,"whole_bytes":N,
///                                "received_bytes":N,"evicted":false,
///                                "ended_by":"superseded"}],
///            "joined":null}
/// ```
///
/// * `header` is every field of the profile, in wire order, its offset and
///   width in the payload and its value; `stream`, `transfer`, `whole_bytes`
///   and `chunk_offset` repeat the values of the fields with those roles, so
///   a reader does not have to know the profile to read them.
/// * The three CRC keys are `null` when the profile declares no CRC.
/// * `unjoined` is why the piece joined no transfer (`crc_mismatch`,
///   `empty_total`, `total_past_max`, `empty_chunk`, `past_total`,
///   `total_disagrees`), and `null` when it joined one; `place` is then `null`
///   and is otherwise `first`, `continuing`, `closing`, `whole` or
///   `after_closing` ([`crate::segment_chain::Place`]).
/// * `begun` is where the transfer it joined began, the first piece of it seen,
///   in the shape a row of the transfers document has ([`push_begun`]): the
///   value that tells two transfers of one number apart. `null` on a piece that
///   joined none.
/// * `missing_ranges` is the bytes of the whole still missing below the
///   furthest byte its transfer has received, after this piece; empty when the
///   piece joined nothing.
/// * `ended_transfers` is the transfers this piece ended unjoined: its stream's
///   previous one (`ended_by` `superseded`), and any the bound on held bytes
///   ended (`evicted`). A query's final names what it ended on its own entry
///   (`closed`; [`push_final_ends`]).
/// * `joined` is `null` except on the piece that completed its transfer
///   (`closing` or `whole`), where it is the message: its length, its
///   `payload_decode` under the key's own rule (spans relative to the joined
///   message), and its `e2e` verdict when a profile rule covers the key, absent
///   otherwise, exactly as on an entry.
///
/// Every integer goes through the shared integer door, because a header field
/// is up to eight bytes wide.
fn push_segment<W: DocOut>(
    entry: Option<&SegmentEntry<'_>>,
    record: &wz_session_core::dissect::Field,
    declarations: Option<&Declarations<'_>>,
    at: KeyexprAt<'_>,
    out: &mut W,
) {
    let Some(entry) = entry else {
        return;
    };
    let integer = push_segment_integer::<W>;
    let (profile, verdict) = (entry.judged.profile, &entry.judged.verdict);
    let value_of = |index: usize| verdict.values[index];
    out.key("segment");
    out.open_map();
    out.key("profile");
    out.text(profile.name());
    out.key("matched_rule");
    crate::payload_decode::write_matched_rule(&entry.judged.rule, out);
    out.key("header");
    out.open_array();
    for (i, field) in profile.fields().iter().enumerate() {
        out.open_map();
        out.key("name");
        out.text(&field.name);
        out.key("offset");
        out.uint(field.offset as u64);
        out.key("bytes");
        out.uint(field.bytes as u64);
        out.key("value");
        integer(value_of(i), out);
        out.close_map();
    }
    out.close_array();
    out.key("chunk_bytes");
    out.uint(verdict.chunk_bytes as u64);
    match verdict.crc {
        Some(crc) => {
            out.key("crc_stated");
            integer(crc.stated, out);
            out.key("crc_computed");
            integer(crc.computed, out);
            out.key("crc_error");
            out.bool(!crc.matches());
        }
        None => {
            for key in ["crc_stated", "crc_computed", "crc_error"] {
                out.key(key);
                out.null();
            }
        }
    }
    out.key("stream");
    out.open_array();
    for &field in profile.stream() {
        out.open_map();
        out.key("name");
        out.text(&profile.fields()[field].name);
        out.key("value");
        integer(value_of(field), out);
        out.close_map();
    }
    out.close_array();
    out.key("transfer");
    integer(value_of(profile.transfer()), out);
    push_begun(entry.judged.begun.as_ref(), out);
    out.key("whole_bytes");
    integer(value_of(profile.total()), out);
    out.key("chunk_offset");
    integer(value_of(profile.offset()), out);
    out.key("unjoined");
    out.opt_text(verdict.unjoined.map(|why| why.word()));
    out.key("place");
    out.opt_text(verdict.place.map(|place| place.word()));
    out.key("missing_ranges");
    out.open_array();
    for (from, to) in &verdict.missing {
        out.open_array();
        integer(*from, out);
        integer(*to, out);
        out.close_array();
    }
    out.close_array();
    out.key("out_of_order");
    out.bool(verdict.out_of_order);
    out.key("overlap");
    out.bool(verdict.overlap);
    out.key("ended_transfers");
    push_ended_transfers(&verdict.ended, out);
    out.key("joined");
    match (&verdict.joined, declarations) {
        (Some(joined), Some(declarations)) => {
            out.open_map();
            out.key("whole_bytes");
            out.uint(joined.len() as u64);
            push_e2e(entry.joined_e2e.as_ref(), out);
            out.key("payload_decode");
            write_decoding(
                &crate::payload_decode::decode_joined(record, joined, declarations, at),
                out,
            );
            out.close_map();
        }
        // A piece is only ever judged under declarations, so a joined message
        // without them cannot occur; `null` keeps the block total.
        _ => out.null(),
    }
    out.close_map();
}

/// The `transfer_message` key of one `carried` entry: what a sample on a channel
/// of a described transfer is, or nothing.
///
/// # Revision 100 — A MESSAGE MOVED OVER SEVERAL KEYS
///
/// ABSENT on an entry no transfer rule covers, for the reason `segment` is, and
/// on one whose payload is another message than the channel's (its layout has a
/// mark and the payload another):
///
/// ```text
/// "transfer_message":{"protocol":"handover-a",
///                     "matched_rule":{"index":2,"pattern":"demo/ctl/part"},
///                     "channel":"pieces","class":"piece",
///                     "id_count":N,"id_sender":N,
///                     "roles":[{"role":"id","value":N,"called":null}, ...],
///                     "begun":{"at":AT},"transfer_row":N,
///                     "answered_as":null,"offer_seen":true,
///                     "target_keyexpr":"demo/pose","target_cause":null,
///                     "fault":null,"place":"continuing",
///                     "missing_ranges":[[from,to], ...],
///                     "out_of_order":false,"overlap":false,
///                     "ended_transfers":[...],
///                     "joined":null}
/// ```
///
/// * `class` is what the message is (`null` for a payload that is none of the
///   channel's), and `roles` its numbers by what they mean; `called` is the name
///   the protocol gives the number (a result, a reason, a target's key).
/// * `id_count` and `id_sender` are the two halves of its `id`: what its
///   counting bits hold, and what the others do, which are the sender's own
///   (`null` where the protocol leaves the sender none).
/// * `begun` is where its transfer began, the `begun` of that transfer's row in
///   the transfers document ([`crate::transfers_json`]), and `transfer_row` the
///   member of that name there, `null` once the table let the row go. Both are
///   `null` on a message that is of no transfer.
/// * `answered_as` is what a message that answers an offer or an end comes to
///   ([`crate::transfer_protocol::Answered`]), whatever the protocol calls its
///   result.
/// * `offer_seen` is whether an offer of its transfer was seen, by this row
///   (`null` where the protocol has none), and `target_keyexpr` the key its
///   transfer's message is read under as far as the rows before it say, or why
///   not (both `null` where the protocol names no targets).
/// * `fault` is what is wrong with it ([`crate::transfer_ledger::Fault`]). A
///   piece with a fault is joined to nothing.
/// * `place` to `ended_transfers` read as in a `segment` block, and say nothing
///   of a message that is not a piece; an offer's `ended_transfers` is the open
///   transfer it began anew.
/// * `joined` is the message a piece completed: the number it was announced by
///   (`target`), the key it is read under (`target_keyexpr`; `null` and why in
///   `target_cause` when that is not known), its length, its end-to-end verdict
///   when a profile rule covers that key, and its `payload_decode` by that key's
///   rule.
fn push_transfer<W: DocOut>(
    entry: Option<&TransferEntry<'_>>,
    declarations: Option<&Declarations<'_>>,
    at: KeyexprAt<'_>,
    out: &mut W,
) {
    let (Some(entry), Some(declarations)) = (entry, declarations) else {
        return;
    };
    let integer = push_segment_integer::<W>;
    let (binding, message) = (entry.judged.binding, &*entry.judged.message);
    let protocol = &binding.protocol;
    out.key("transfer_message");
    out.open_map();
    out.key("protocol");
    out.text(protocol.name());
    out.key("matched_rule");
    crate::payload_decode::write_matched_rule(&entry.judged.rule, out);
    out.key("channel");
    out.text(protocol.channel_name(binding.channel));
    out.key("class");
    out.opt_text(message.class.map(|class| class.word()));
    let halves = message
        .role(crate::transfer_protocol::Role::Id)
        .and_then(|id| protocol.id_halves(id));
    out.key("id_count");
    match halves {
        Some((count, _)) => integer(count, out),
        None => out.null(),
    }
    out.key("id_sender");
    match halves.and_then(|(_, own)| own) {
        Some(own) => integer(own, out),
        None => out.null(),
    }
    push_roles(binding, &message.roles, out);
    push_begun(entry.judged.begun.as_ref(), out);
    out.key("transfer_row");
    match entry.judged.transfer_row {
        Some(row) => out.uint(row),
        None => out.null(),
    }
    out.key("answered_as");
    out.opt_text(message.answered(protocol).map(|answered| answered.word()));
    out.key("offer_seen");
    out.opt_bool(message.offer_seen);
    let read_under = message.read_under(binding);
    out.key("target_keyexpr");
    out.opt_text(read_under.and_then(Result::ok));
    out.key("target_cause");
    out.opt_text(read_under.and_then(Result::err).map(|why| why.word()));
    out.key("fault");
    out.opt_text(message.fault.map(|fault| fault.word()));
    let taken = &message.taken;
    out.key("place");
    out.opt_text(taken.place.map(|place| place.word()));
    out.key("missing_ranges");
    out.open_array();
    for (from, to) in &taken.missing {
        out.open_array();
        integer(*from, out);
        integer(*to, out);
        out.close_array();
    }
    out.close_array();
    out.key("out_of_order");
    out.bool(taken.out_of_order);
    out.key("overlap");
    out.bool(taken.overlap);
    out.key("ended_transfers");
    push_ended_transfers(&taken.ended, out);
    out.key("joined");
    match &message.whole {
        Some(whole) => {
            out.open_map();
            out.key("target");
            match whole.target {
                Some(target) => integer(target, out),
                None => out.null(),
            }
            out.key("target_keyexpr");
            out.opt_text(whole.key.as_deref().ok());
            out.key("target_cause");
            out.opt_text(whole.key.as_ref().err().map(|why| why.word()));
            out.key("whole_bytes");
            out.uint(whole.bytes.len() as u64);
            push_e2e(entry.whole_e2e.as_ref(), out);
            out.key("payload_decode");
            let decoding = crate::payload_decode::decode_whole(whole, declarations, at);
            write_decoding(&decoding, out);
            out.close_map();
        }
        None => out.null(),
    }
    out.close_map();
}

/// The `roles` of a message of a transfer: its numbers, by what they mean.
pub(crate) fn push_roles<W: DocOut>(
    binding: &crate::payload::formats::TransferBinding,
    roles: &[(crate::transfer_protocol::Role, u64)],
    out: &mut W,
) {
    out.key("roles");
    out.open_array();
    for (role, value) in roles {
        out.open_map();
        out.key("role");
        out.text(role.word());
        out.key("value");
        push_segment_integer(*value, out);
        out.key("called");
        out.opt_text(binding.called(*role, *value));
        out.close_map();
    }
    out.close_array();
}

/// Where a message stands; `seq` is its row's number, and `None` from a
/// document that numbers no row.
pub(crate) fn push_at<W: DocOut>(
    at: &crate::transfer_ledger::At,
    seq: Option<Option<u64>>,
    out: &mut W,
) {
    out.key("at");
    out.open_map();
    out.key("packet");
    match at.packet {
        Some(packet) => out.uint(packet as u64),
        None => out.null(),
    }
    out.key("record");
    out.uint(u64::from(at.record));
    out.key("time_ns");
    match at.observed_at_ns {
        Some(ns) => out.uint_exact(ns),
        None => out.null(),
    }
    if let Some(seq) = seq {
        out.key("seq");
        match seq {
            Some(seq) => out.uint(seq),
            None => out.null(),
        }
    }
    out.close_map();
}

/// The `begun` of a transfer, on its row of the transfers document and on every
/// row of the field document that is of it: `null` on a row of none, and an `at` of `null`
/// where the first message came before what was read.
pub(crate) fn push_begun<W: DocOut>(begun: Option<&crate::transfer_ledger::Begun>, out: &mut W) {
    out.key("begun");
    let Some(begun) = begun else {
        out.null();
        return;
    };
    out.open_map();
    match &begun.at {
        Some(at) => push_at(at, begun.seq, out),
        None => {
            out.key("at");
            out.null();
        }
    }
    out.close_map();
}

/// Every integer of a `segment` block, through the shared integer door: the
/// `value` of each `header` and `stream` entry, `crc_stated`, `crc_computed`,
/// `transfer`, `whole_bytes`, `chunk_offset`, the bounds of each
/// `missing_ranges` pair and the `transfer`, `whole_bytes` and `received_bytes`
/// of each `ended_transfers` entry. One writer, so the block's integers are one
/// cell of the integer rule rather than twelve that could drift apart.
fn push_segment_integer<W: DocOut>(value: u64, out: &mut W) {
    out.uint_exact(value);
}

/// An `ended_transfers` array: each transfer ended before it completed, with
/// how many of its bytes had arrived and what ended it. One writer for a
/// piece's `segment` block and a final's entry, so the two cannot spell an
/// ended transfer two ways.
///
/// `ended_by` is the word (`superseded`, `evicted`, `closed`;
/// [`crate::segment_chain::Ending`]) and `evicted` the boolean the block wrote
/// before the word, kept beside it.
fn push_ended_transfers<W: DocOut>(ended: &[crate::segment_chain::Ended], out: &mut W) {
    let integer = push_segment_integer::<W>;
    out.open_array();
    for ended in ended {
        out.open_map();
        out.key("transfer");
        integer(ended.transfer, out);
        out.key("whole_bytes");
        match ended.total {
            Some(total) => integer(total, out),
            None => out.null(),
        }
        out.key("received_bytes");
        integer(ended.received, out);
        out.key("evicted");
        out.bool(ended.evicted());
        out.key("ended_by");
        out.text(ended.ending.word());
        out.close_map();
    }
    out.close_array();
}

/// The `ended_transfers` key of one `carried` entry: on a `ResponseFinal` read
/// under declared segment rules, the reply transfers of its query it ended
/// before they completed (an empty array when it ended none); `null` on every
/// other entry, on the rule `closes` keeps.
fn push_final_ends<W: DocOut>(closed: Option<&[crate::segment_chain::Ended]>, out: &mut W) {
    out.key("ended_transfers");
    match closed {
        Some(ended) => push_ended_transfers(ended, out),
        None => out.null(),
    }
}

/// The `e2e` key of one `carried` entry: the end-to-end verdict, or nothing.
///
/// ABSENT for an entry no profile rule covers, and not `null`: the block exists
/// for the reader who registered a profile, and an entry it has nothing to say
/// about is not made to carry a key that answers a question nobody asked. See
/// `crate::e2e_row` for the block.
fn push_e2e<W: DocOut>(judged: Option<&crate::payload_decode::E2eJudged<'_>>, out: &mut W) {
    if let Some(judged) = judged {
        out.key("e2e");
        crate::e2e_row::write_block(judged, out);
    }
}

/// The `payload` key of one `carried` entry: `null`, or the slot's range, its
/// encoding and whether the range is an SHM descriptor.
///
/// One body for the two places an entry is written, as [`push_keyexpr_miss`]
/// is for the key beside it. `encoding` is `null` when the message carried none
/// and otherwise a string, so a consumer reading it never confuses "the default"
/// with "nothing was said"; the two are different facts on the wire. A schema
/// that is not UTF-8 is `schema_hex` beside it (revision 67).
fn push_payload_slot<W: DocOut>(slot: Option<&crate::payload_decode::PayloadSlot>, out: &mut W) {
    out.key("payload");
    let Some(slot) = slot else {
        out.null();
        return;
    };
    out.open_map();
    out.key("start");
    out.uint(slot.start as u64);
    out.key("end");
    out.uint(slot.end as u64);
    out.key("encoding");
    out.opt_text(slot.encoding.as_deref());
    // Revision 67 — a schema that is not UTF-8 is not in `encoding`, which
    // names the id alone then, and is written here as its bytes in hex. Only
    // then: a reader that sees no `schema_hex` reads the schema, if any, in
    // `encoding`.
    if let Some(hex) = &slot.schema_hex {
        out.key("schema_hex");
        out.text(hex);
    }
    out.key("shm_descriptor");
    out.bool(slot.shm_descriptor());
    // Revision 64 — which node the range is the span of. The range is the
    // body's `payload` leaf exactly when this says `payload`.
    out.key("span_of");
    out.text(slot.span_of.word());
    out.close_map();
}

/// The `declared_id` and `timestamp_ntp64` keys of one `carried` entry, after
/// `payload_size` (revision 64).
///
/// On EVERY entry, `null` where the message has none, so a reader's lookup does
/// not depend on which message an entry is. `declared_id` is the id a
/// declaration body declares ([`crate::tree_facts::declared_id`]);
/// `timestamp_ntp64` is the NTP64 time of the sample's own timestamp, the one
/// its `Put` or `Del` body carries, a `Reply`'s included
/// ([`crate::tree_facts::body_timestamp`]). Both are protocol values and take
/// the shared integer door: an NTP64 time passes 2^53 for any date after 1900,
/// so it is a decimal string on every stamped sample. `message` is `None` for a
/// row's own entry when the row is split into records, which then speak for
/// themselves.
fn push_message_facts<W: DocOut>(message: Option<&wz_session_core::dissect::Field>, out: &mut W) {
    let optional = |value: Option<u64>, out: &mut W| match value {
        Some(value) => out.uint_exact(value),
        None => out.null(),
    };
    out.key("declared_id");
    optional(message.and_then(crate::tree_facts::declared_id), out);
    out.key("timestamp_ntp64");
    optional(message.and_then(crate::tree_facts::body_timestamp), out);
}

/// The `transport_header` and `unnamed_extensions` keys of a walked row, after
/// its `name` (and its `fields`, where the trees are written) (revision 64).
///
/// `transport_header` is `{"sn":N,"reliable":bool,"more":bool|null}` on a
/// `Frame` or `Fragment` row and `null` on every other walked row; `more` is
/// `null` on a `Frame`, whose header has no such flag. `sn` takes the shared
/// integer door. `unnamed_extensions` is the `ext_id` of every extension in the
/// row's tree that the walker names no extension for, in walk order, over the
/// transport header's chain, the network messages' and the bodies'; an empty
/// array when there is none. Each extension is listed once.
fn push_row_header_facts<W: DocOut>(row: &wz_session_core::dissect::Field, out: &mut W) {
    out.key("transport_header");
    match crate::tree_facts::transport_header(row) {
        Some(header) => {
            out.open_map();
            out.key("sn");
            out.uint_exact(header.sn);
            out.key("reliable");
            out.bool(header.reliable);
            out.key("more");
            out.opt_bool(header.more);
            out.close_map();
        }
        None => out.null(),
    }
    out.key("unnamed_extensions");
    out.open_array();
    for id in crate::tree_facts::unnamed_extensions(row) {
        out.uint(id);
    }
    out.close_array();
}

/// The SESSION's parse of the batch a walked list's records come from, and
/// where that batch begins in the walk's coordinates.
///
/// The census sums what the session parsed (`BatchParse::messages`), and the
/// entries are what a second walk over the same bytes found. The two are tied
/// by PLACE: a walked record whose offset into the batch and length are those
/// of a parsed message is that message. Not by index alone, because the two
/// readers stop at different places when a record will not decode, and an
/// index would then pair an entry with a message it is not.
#[derive(Clone, Copy)]
struct SessionBatch<'a> {
    parse: &'a wz_session_core::network_message::BatchParse,
    /// Where offset 0 of `parse.spans` sits in the walk's coordinates.
    base: usize,
    /// The row the batch is of.
    frame: &'a PassiveFrame,
}

impl<'a> SessionBatch<'a> {
    /// The batch a row's own `carried` entries are records of: a `Frame`'s
    /// payload, which starts where the walk's `payload` group does, or a
    /// lowlatency row's one network message, which is the row.
    ///
    /// `None` for a row the session parsed no batch out of (it carried none, or
    /// it is a fragment, whose records a completed chain reports under
    /// `above_transport`), and for a `Frame` whose walk names no payload group.
    fn of_row(
        frame: Option<&'a PassiveFrame>,
        field: &wz_session_core::dissect::Field,
        space: MidSpace,
    ) -> Option<Self> {
        let frame = frame?;
        let wz_session_core::passive::Carried::Batch(parse) = &frame.carried else {
            return None;
        };
        let base = if matches!(space, MidSpace::Network) {
            field.span.start
        } else {
            let wz_session_core::dissect::FieldValue::Nested(children) = &field.value else {
                return None;
            };
            children.iter().find(|c| c.name == "payload")?.span.start
        };
        Some(Self { parse, base, frame })
    }

    /// The batch a completed chain's records are, walked from offset 0 of the
    /// joined buffer the session parsed.
    fn joined(
        frame: &'a PassiveFrame,
        parse: &'a wz_session_core::network_message::BatchParse,
    ) -> Self {
        Self {
            parse,
            base: 0,
            frame,
        }
    }

    /// The census's size of the parsed message at the walked record's place, or
    /// `None` when the session parsed none there or the census sizes no payload
    /// of it.
    fn payload_size_at(
        &self,
        record: &wz_session_core::dissect::Field,
    ) -> Option<crate::agg::PayloadSize> {
        let offset = record.span.start.checked_sub(self.base)?;
        // `spans` is in wire order, so it is sorted by offset.
        let index = self
            .parse
            .spans
            .binary_search_by_key(&offset, |(at, _)| *at)
            .ok()?;
        let (_, len) = self.parse.span_of(index)?;
        if len != record.span.len() {
            return None;
        }
        let message = self.parse.messages.get(index)?;
        crate::agg::payload_size(message, self.frame.payload_unread_of(index))
    }
}

/// What the planes that read a row's records ELSEWHERE say about each of them,
/// for [`push_carried`] to write beside the walk's own reading.
#[derive(Clone, Copy)]
struct RecordPlanes<'a> {
    /// The exchange pairing, by the record's place in its row.
    closes: Option<RowCloses<'a>>,
    /// The session's parse, which the census counts, tied to each record by its
    /// place in the batch.
    session: Option<SessionBatch<'a>>,
}

/// The `payload_size` key of one `carried` entry: the census's size of the
/// payload of the message the entry names, or `null`.
///
/// `record` is `None` for the entry that names the ROW, which is a transport
/// message (or, on a lowlatency row, the same message its one record entry
/// names, and counted there).
///
/// `null` when the census sizes no payload for this entry: the message has no
/// payload slot the census sizes (a `Del`, a `Query` with no value, a
/// `Declare`, every transport message), or the session parsed no message at
/// the entry's place, so the census did not count it either. Otherwise the
/// census's answer for exactly this message (`agg::payload_size`, the function
/// `classify` counts through):
///
/// ```text
/// {"size_verdict":"measured","bytes":N,"at_most_bytes":null}
/// {"size_verdict":"elsewhere","bytes":null,"at_most_bytes":null}
/// {"size_verdict":"unresolved","bytes":null,"at_most_bytes":N}
/// ```
///
/// A KEY OF ITS OWN and not a member of `payload`, because `payload` is the
/// walk's reading of the slot and this is the census's reading of the message,
/// and the two do not coincide: a query whose value's encoding the walk cannot
/// read has no slot and has a census size (`unresolved`), and a query value's
/// slot includes the length prefix the census does not count. Nested under
/// `payload`, the census's answer would be missing exactly where it differs.
fn push_payload_size<W: DocOut>(
    session: Option<SessionBatch<'_>>,
    record: Option<&wz_session_core::dissect::Field>,
    out: &mut W,
) {
    use crate::agg::PayloadSize;
    out.key("payload_size");
    let size = record
        .zip(session)
        .and_then(|(record, session)| session.payload_size_at(record));
    let Some(size) = size else {
        out.null();
        return;
    };
    out.open_map();
    out.key("size_verdict");
    out.text(size.name());
    // Both numbers on every word, `null` where the word gives none, so the
    // word decides the values and not which keys arrive.
    let (bytes, at_most) = match size {
        PayloadSize::Measured(n) => (Some(n), None),
        PayloadSize::Elsewhere => (None, None),
        PayloadSize::Unresolved { at_most } => (None, Some(at_most)),
    };
    out.key("bytes");
    out.opt_uint(bytes);
    out.key("at_most_bytes");
    out.opt_uint(at_most);
    out.close_map();
}

/// The `body` key of one `carried` entry, after its `message`: the name of the
/// body the message carries, or `null`.
///
/// One body for the two places an entry is written, as [`push_keyexpr_miss`] is
/// for the keys beside it, so a row's list and a chain's list cannot name a body
/// two ways. The word is `Field::body`'s, which reads it off the entry's own
/// tree: the direct branch that carries the message's own MID.
///
/// `null` and not an absent key for a message that has no such branch, on the
/// rule every other key of the entry follows ([`push_carried`] states it): the
/// entry is emitted STRUCTURALLY, an inapplicable companion arrives as `null`,
/// and `message` stays a passenger. An absent key would make the message word
/// decide which keys arrive, which turns `message` into a discriminant in the
/// document's declared `carries` axis and so changes what every consumer was
/// told about it.
fn push_body<W: DocOut>(node: &wz_session_core::dissect::Field, out: &mut W) {
    out.key("body");
    out.opt_text(node.body().map(|body| body.name()));
}

/// The `keyexpr_cause`, `keyexpr_id` and `keyexpr_suffix` keys of one `carried`
/// entry, after its `keyexpr`.
///
/// One body for the two places an entry is written, so the three cannot drift: a
/// miss writes its cause word, its id and its suffix (`null` when the reference
/// wrote none), and anything else, a resolved key or no reference at all, writes
/// `null` for all three. The id is a protocol field's value, so
/// it takes the shared integer door like every other such value in this document
/// (a bare number up to 2^53 - 1, a decimal string past it); the wire id is a
/// 32-bit value in practice, and the door is what makes that a property of the
/// writer rather than of a capture that obeys it.
fn push_keyexpr_read<W: DocOut>(
    reference: Option<&crate::payload_decode::KeyReference>,
    declarations: Option<&Declarations<'_>>,
    out: &mut W,
) {
    let outcome = reference.map(|r| &r.outcome);
    // The key the message is READ under: the wire's, or, since revision 61,
    // the key a declaration fixed for an id the wire did not answer.
    out.opt_text(outcome.and_then(crate::payload_decode::key_read_as));
    let miss = outcome.and_then(|o| o.as_ref().err());
    push_keyexpr_miss(miss, out);
    // Revision 61: where `keyexpr` came from. `wire` when the wire's tables
    // answered the reference, `fixed_id` when they did not and a declaration
    // fixed the id (the miss cells above still say what the wire did not
    // answer), `null` when there is no key.
    out.key("keyexpr_source");
    match outcome.and_then(crate::payload_decode::KeySource::of) {
        Some(source) => {
            if let (crate::payload_decode::KeySource::FixedId, Some(declarations), Some(miss)) =
                (source, declarations, miss)
            {
                declarations.record_key_binding(miss.id);
            }
            out.text(source.word());
        }
        None => out.null(),
    }
    // Revision 65: how the wire carried the key (`whole_key`, `id`,
    // `id_and_suffix`), on a resolved reference as on a miss, so a reader of a
    // row without its tree can still tell. `null` when there is no reference.
    out.key("keyexpr_carriage");
    out.opt_text(reference.map(|reference| reference.carriage().word()));
    push_keyexpr_wire(reference.map(|reference| &reference.wire), out);
}

/// The `keyexpr_wire_id`, `keyexpr_wire_suffix` and `keyexpr_mapping` keys of
/// one `carried` entry, after `keyexpr_carriage` (revision 89): the
/// `WireExpr` as the wire wrote it, on a resolved reference as on a miss.
///
/// New keys rather than a wider `keyexpr_id` and `keyexpr_suffix`: those two
/// say what the tables did NOT answer and are `null` on a resolved entry
/// (revisions 24 and 58), and a reader that tells a miss by them keeps doing so.
/// The `wire` infix names the difference, the value written rather than the
/// value missed; `keyexpr_mapping` is the `M` flag, under zenoh's own name
/// for it (`Mapping`), and its words are zenoh's (`sender`, `receiver`).
///
/// * `keyexpr_wire_id` is the scope id whenever the reference named a declared
///   id, resolved or not, not remapped between the two tables; `null` for a
///   whole key (scope 0) and where there is no reference. It takes the shared
///   integer door, as `keyexpr_id` does.
/// * `keyexpr_wire_suffix` is the suffix verbatim whenever the reference wrote
///   a non-empty one: the text after the id, or the whole key at scope 0.
/// * `keyexpr_mapping` is whose table the id is an entry of, `null` when
///   `keyexpr_wire_id` is, and `null` for the key a `DeclareKeyExpr`
///   declares, whose header carries no `M` flag.
///
/// All three are read off the same `keyexpr` node the key is resolved from, in
/// the same walk, so they move with nothing a table learns.
fn push_keyexpr_wire<W: DocOut>(wire: Option<&crate::payload_decode::WireKey<'_>>, out: &mut W) {
    out.key("keyexpr_wire_id");
    match wire.and_then(|wire| wire.declared_id()) {
        Some(id) => out.uint_exact(id),
        None => out.null(),
    }
    out.key("keyexpr_wire_suffix");
    out.opt_text(wire.and_then(|wire| wire.suffix));
    out.key("keyexpr_mapping");
    out.opt_text(
        wire.and_then(|wire| wire.id_mapping())
            .map(|mapping| mapping.word()),
    );
}

fn push_keyexpr_miss<W: DocOut>(miss: Option<&crate::payload_decode::UnresolvedRef>, out: &mut W) {
    out.key("keyexpr_cause");
    out.opt_text(miss.map(|miss| miss.cause.name()));
    out.key("keyexpr_id");
    match miss {
        Some(miss) => out.uint_exact(miss.id),
        None => out.null(),
    }
    // Revision 58: the suffix the reference wrote after that id, verbatim, so
    // `<id>` and `<id>/@sidecar` stay two references. `null` on a miss whose
    // `WireExpr` wrote none, and on every entry that is not a miss: a resolved
    // `keyexpr` already has its suffix appended, and no reference has none.
    out.key("keyexpr_suffix");
    out.opt_text(miss.and_then(|miss| miss.suffix.as_deref()));
}

/// The network records a `Frame` batched, or nothing for every other message.
///
/// STRUCTURAL rather than by name: `dissect_transport_message`'s Frame arm is
/// the only one that builds a NESTED `payload` group, and it fills it with
/// `dissect_batch`'s records plus — when the walk halted — one `unparsed`
/// remainder that is a byte range and not a message. Every other MID either
/// carries no payload or carries it as a leaf, so this returns empty for them
/// without needing to know which they are.
fn batched_records(
    field: &wz_session_core::dissect::Field,
) -> Vec<&wz_session_core::dissect::Field> {
    use wz_session_core::dissect::FieldValue;
    let FieldValue::Nested(children) = &field.value else {
        return Vec::new();
    };
    children
        .iter()
        .find(|c| c.name == "payload")
        .and_then(|payload| match &payload.value {
            FieldValue::Nested(records) => Some(records),
            _ => None,
        })
        .map(|records| records.iter().filter(|r| r.name != "unparsed").collect())
        .unwrap_or_default()
}

/// R2706 — WHAT THE SESSION MADE OF THIS FRAME'S PAYLOAD, which this row's own
/// bytes cannot show.
///
/// # The gap this closes
///
/// Every other key on a row comes from walking the row's bytes a second time
/// ([`push_walk`] → `dissect_transport_message`). That walk is complete for a
/// message whose bytes were contiguous on the wire and it is STRUCTURALLY blind
/// to two cases the session already decided:
///
/// * a `Fragment` that COMPLETED a chain carries records whose bytes were never
///   contiguous, so no second walk over this row can reach them. A reporting
///   consumer measured the cost on its own frozen capture: 85 of 99 rows were
///   `Fragment`s, the census attributed the 5 `Push`es those chains carried, and
///   this document had no row saying any of them happened. Silence there is not
///   "nothing travelled" — it is indistinguishable from it.
/// * a `Frame` whose body the session could not decompress. `dissect_batch` has
///   no lz4 and never has (`grep -ci decompress` over `dissect.rs` answers 0),
///   so it walks the compressed bytes and halts wherever a record first fails —
///   reporting `UnknownMid`, a word that cannot be told apart from a MID this
///   build's wire vintage genuinely does not know.
///
/// Both facts are already on the frame, in [`Carried`], and were already read by
/// every census plane. This document simply never asked.
///
/// # Why the word rather than an absence
///
/// Emitted on every row that has a session frame, whatever it says, on the
/// `keyexpr_cause` rule this document already follows: a consumer cannot tell
/// "this build stopped emitting it" from "this frame carried nothing" out of an
/// absence. A scouting row has no session frame and no `Carried` to report, and
/// answers `null` for the same reason.
///
/// # ⚠ The spans under `reassembled` are NOT capture offsets
///
/// They index the buffer the chain was joined in, which exists only inside the
/// reader. `PassiveFrame::batch_offset` states the rule this obeys — "handing
/// out the buffer's offset is how a fabricated coordinate gets read as a
/// measured one" — and it is why the coordinate is named by the WORD here
/// rather than left for a reader to infer from the row's `offset_space`, which
/// keeps its own meaning: where the FRAGMENT stands in the capture, a fact that
/// remains true and measured.
///
/// Matched exhaustively and by name, on the rule `agg::absorb_frame` states: a
/// new `Carried` variant must fail to compile here rather than fall into a
/// catch-all that reports it as something it is not.
fn carried_state(carried: &wz_session_core::passive::Carried) -> CarriedState {
    use wz_session_core::passive::Carried;
    match carried {
        Carried::Nothing => CarriedState::Nothing,
        Carried::Batch(_) => CarriedState::Batch,
        Carried::Undecompressible => CarriedState::Undecompressible,
        Carried::Fragment { .. } => CarriedState::Fragment,
        Carried::Reassembled { .. } => CarriedState::Reassembled,
        Carried::FragmentWithoutResolution => CarriedState::FragmentWithoutResolution,
    }
}

/// The word `above_transport.carried_state` carries, as a closed type.
///
/// A type rather than a `&'static str` return, on `AnchorSpace`'s rule: a
/// vocabulary a consumer SWITCHES on is declared per revision and that
/// declaration is joined to a WALK, and a walk needs something to walk. The
/// chain below visits every word without a written list, so a state added here
/// fails at `cargo build` rather than at review.
///
/// The six words are what this DOCUMENT can ever report, and a consumer
/// switching on one must handle all six — a vocabulary that shrank with the
/// emitter's feature set would make "this build cannot say `reassembled`" and
/// "this capture had no chains" the same answer, which is the class this whole
/// object exists to separate.
#[derive(Clone, Copy)]
enum CarriedState {
    Batch,
    Fragment,
    FragmentWithoutResolution,
    Nothing,
    Reassembled,
    Undecompressible,
}

impl CarriedState {
    const fn name(self) -> &'static str {
        match self {
            Self::Batch => "batch",
            Self::Fragment => "fragment",
            Self::FragmentWithoutResolution => "fragment_without_resolution",
            Self::Nothing => "nothing",
            Self::Reassembled => "reassembled",
            Self::Undecompressible => "undecompressible",
        }
    }

    /// The next state, so the walk visits every arm without a list.
    ///
    /// `#[cfg(test)]` with its caller rather than one condition wider: the
    /// vocabulary gate is the only consumer, and a helper gated more widely
    /// than what uses it is dead code in exactly the build nobody runs locally.
    /// `name` above is NOT gated — the emitter calls it.
    #[cfg(test)]
    fn next(self) -> Option<Self> {
        Some(match self {
            Self::Batch => Self::Fragment,
            Self::Fragment => Self::FragmentWithoutResolution,
            Self::FragmentWithoutResolution => Self::Nothing,
            Self::Nothing => Self::Reassembled,
            Self::Reassembled => Self::Undecompressible,
            Self::Undecompressible => return None,
        })
    }

    /// Every word [`Self::name`] can return, WALKED rather than written down.
    #[cfg(test)]
    pub(crate) fn names() -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut cur = Some(Self::Batch);
        while let Some(v) = cur {
            out.push(v.name());
            cur = v.next();
        }
        out
    }
}

/// Render `above_transport` for one row.
///
/// The `reassembled` arm dissects the JOINED buffer with the same
/// `dissect_batch` every other batch goes through, and resolves each record's
/// key through the same `subtree_keyexpr_outcome` [`push_carried`] uses. Two
/// walkers over one shape, or two keyexpr rules, is the drift this document has
/// paid for elsewhere; there is one of each.
///
/// Each record of a completed chain also carries its `payload_decode`, under the
/// rule [`push_payload_block`] states and from the record's OWN subtree, so a
/// chain holding two messages decodes each under its own key. The spans inside
/// a decoded payload index the JOINED buffer, in the same space as the entry's
/// `start` and `end` and for the same reason: they are not capture offsets.
///
/// And each carries the exchange pairing (`closes`, `answers`) as a row's own
/// entries do (fields revision 52). The exchange plane folds a completed
/// chain's records at the fragment that completed it, which is this row, in the
/// order of this array; a fragment row carries no records of its own, so the
/// record's place here is its place in the pairing.
fn push_above_transport<W: DocOut>(
    session: Option<SessionFrame<'_>>,
    at: KeyexprAt<'_>,
    judging: E2eRow<'_>,
    closes: Option<RowCloses<'_>>,
    trees: Trees,
    out: &mut W,
) {
    let declarations = judging.declarations;
    out.key("above_transport");
    let Some(SessionFrame { frame, end, reach }) = session else {
        out.null();
        return;
    };
    let carried = &frame.carried;
    out.open_map();
    out.key("carried_state");
    out.text(carried_state(carried).name());
    if let wz_session_core::passive::Carried::Reassembled { joined, batch, .. } = carried {
        let walked = walked_records(joined, joined.len() + frame.payload_unread, reach);
        // Walked from offset 0 of the buffer the session parsed, so the two
        // readers' coordinates are the same.
        let session = SessionBatch::joined(frame, batch);
        if trees == Trees::Written {
            out.key("fields");
            out.open_array();
            for record in &walked.records {
                wz_session_core::dissect::write_tree(record, out);
            }
            out.close_array();
        }
        out.key("carried");
        out.open_array();
        for (i, record) in walked.records.iter().enumerate() {
            let word = record_word(joined, record);
            out.open_map();
            out.key("message");
            out.text(word);
            push_body(record, out);
            out.key("start");
            out.uint(record.span.start as u64);
            out.key("end");
            out.uint(record.span.end as u64);
            out.key("keyexpr");
            let reference = crate::payload_decode::subtree_keyexpr_reference(record, at);
            push_keyexpr_read(reference.as_ref(), judging.declarations, out);
            let outcome = reference.map(|r| r.outcome);
            // Revision 28 — the same `payload` the row's own entries carry, from
            // the same finder, in the JOINED buffer's coordinates like the
            // entry's `start` and `end`.
            push_payload_slot(crate::payload_decode::payload_slot(record).as_ref(), out);
            // Since revision 55 — the census's size of the same message, as on a
            // row's own entries.
            push_payload_size(Some(session), Some(record), out);
            // Since revision 64 — the declared id and the timestamp, as on a
            // row's own entries.
            push_message_facts(Some(record), out);
            // The end-to-end verdict of a message that arrived in pieces: the
            // frames a profile protects are the ones large enough to be
            // fragmented, so a chain's records are judged like a batch's, at
            // the instant of the fragment that completed them.
            let judged = judging
                .declarations
                .map(|declarations| {
                    judge_record(
                        record,
                        word,
                        record_place(i),
                        outcome.as_ref(),
                        declarations,
                        judging.source,
                    )
                })
                .unwrap_or_default();
            push_e2e(judged.e2e.as_ref(), out);
            push_segment(judged.segment.as_ref(), record, declarations, at, out);
            push_transfer(judged.transfer.as_ref(), declarations, at, out);
            push_payload_block(Some(end), record, declarations, at, out);
            // On every entry, like the row's own, and from the same pairing: the
            // exchange plane folded this record at this row, at place `i`.
            // Last, so the keys the entry always wrote keep their order.
            out.key("closes");
            match closes.filter(|_| word == "ResponseFinal") {
                Some(c) => c.write_value(i, out),
                None => out.null(),
            }
            out.key("answers");
            match closes.filter(|_| word == "Response") {
                Some(c) => c.write_answer(i, out),
                None => out.null(),
            }
            push_final_ends(judged.closed.as_deref(), out);
            out.close_map();
        }
        out.close_array();
    }
    out.close_map();
}

/// What the session decided about ONE row that this document had
/// never said: the SN verdict with the conduit it was judged on, and the chain
/// router's outcome with the identity of the chain it touched.
///
/// # Why these belong on the row and not in a plane
///
/// Both verdicts are per FRAME and both are already computed — `sn_verdict` by
/// `PassiveSession::track_sn`, the outcome by the reassembly router, each
/// carried on the `PassiveFrame` this row is rendered from. A consumer that
/// wanted either had to rebuild it: re-read the SN, re-derive the conduit, and
/// re-run a chain router of its own over the `Fragment` rows, which is a
/// second implementation of a rule this library already enforces, holding it
/// to the same answer by hope.
///
/// Emitted STRUCTURALLY on every row — `null` when the row carries no SN or
/// touched no chain — so a reader's field lookup never depends on which
/// message a row happens to be.
struct SessionRow {
    /// `None` for every message that carries no SN.
    sn: Option<SnRow>,
    /// `None` for every row the chain router did not see.
    chain: Option<ChainRow>,
}

/// What a stream row takes from the walk in LIST order, held until the row is
/// written in capture order.
struct FoldedRow {
    /// The packet the row's keyexpr scope resolves at.
    packet: usize,
    /// The packet its place in capture order is named by.
    order_packet: usize,
    /// The session verdicts the folds gave the frame.
    session: SessionRow,
    /// The sequence number the handle issued the row, when it numbers rows.
    seq: Option<u64>,
}

/// The SN half of [`SessionRow`].
struct SnRow {
    verdict: SnVerdictWord,
    /// `Some` only for [`SnVerdictWord::Gap`].
    missing: Option<u64>,
    /// The hole of a gap and of a late frame that fills one.
    hole: SnHole,
    direction: Direction,
    priority: wz_session_core::qos::Priority,
    reliable: bool,
}

/// The chain half of [`SessionRow`].
struct ChainRow {
    outcome: ChainOutcome,
    /// `Some` only for an abort or a refusal.
    reason: Option<ChainReason>,
    /// `None` for a refusal: the router refused the fragment BEFORE allocating
    /// a chain, so there is nothing for an identity to name.
    chain_id: Option<u64>,
    /// Revision 62: where the fragment's bytes went in the chain's joined
    /// buffer (its place among the chain's fragments, the offset of its first
    /// byte, its length), when the router staged it and the list saw the chain
    /// from its first fragment.
    placed: Option<(u32, u64, u64)>,
    /// Revision 62, on an abort only: the sequence number the chain expected
    /// next (`None` when no chain the list followed was open) and the one this
    /// fragment carried.
    sns: Option<(Option<u64>, u64)>,
    /// Revision 62, on an abort only: the fragments and bytes the chain had
    /// staged when this fragment ended it, which are lost with it.
    held: Option<(u32, u64)>,
    /// Revision 69: the other open chain this fragment ended, as the router
    /// named it.
    displaced: Option<DisplacedWord>,
}

/// What a row says about the hole a gap left: the hole a `gap` row opens,
/// and the hole a `reordered` row fills with the SN it carries and what that
/// hole still lacks after it. Every field `None` on every other row.
#[derive(Clone, Copy, Default)]
struct SnHole {
    hole: Option<u64>,
    filled_sn: Option<u64>,
    remaining: Option<u64>,
}

/// The one word per `SnVerdict` variant this document writes under
/// `sn.verdict`.
///
/// A type rather than a `&'static str`, on [`CarriedState`]'s rule: a word a
/// consumer switches on is declared per revision and that declaration is held
/// to a WALK, which needs something to walk.
#[derive(Clone, Copy)]
enum SnVerdictWord {
    Baseline,
    Continuous,
    Duplicate,
    Gap,
    OutOfWindow,
    Reordered,
    WithoutResolution,
}

impl SnVerdictWord {
    /// Exhaustive over the session's enum, so a verdict added there fails to
    /// compile here rather than reaching a consumer under no word.
    fn of(verdict: &wz_session_core::passive::SnVerdict) -> (Self, Option<u64>, SnHole) {
        use wz_session_core::passive::SnVerdict;
        let none = SnHole::default();
        match *verdict {
            SnVerdict::WithoutResolution => (Self::WithoutResolution, None, none),
            SnVerdict::Baseline => (Self::Baseline, None, none),
            SnVerdict::Continuous => (Self::Continuous, None, none),
            SnVerdict::Gap { missing, hole } => (
                Self::Gap,
                Some(missing),
                SnHole {
                    hole: Some(hole),
                    ..none
                },
            ),
            SnVerdict::Duplicate => (Self::Duplicate, None, none),
            SnVerdict::OutOfWindow => (Self::OutOfWindow, None, none),
            SnVerdict::Reordered {
                hole,
                sn,
                remaining,
            } => (
                Self::Reordered,
                None,
                SnHole {
                    hole: Some(hole),
                    filled_sn: Some(sn),
                    remaining: Some(remaining),
                },
            ),
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Continuous => "continuous",
            Self::Duplicate => "duplicate",
            Self::Gap => "gap",
            Self::OutOfWindow => "out_of_window",
            Self::Reordered => "reordered",
            Self::WithoutResolution => "without_resolution",
        }
    }

    #[cfg(test)]
    fn next(self) -> Option<Self> {
        Some(match self {
            Self::Baseline => Self::Continuous,
            Self::Continuous => Self::Duplicate,
            Self::Duplicate => Self::Gap,
            Self::Gap => Self::OutOfWindow,
            Self::OutOfWindow => Self::Reordered,
            Self::Reordered => Self::WithoutResolution,
            Self::WithoutResolution => return None,
        })
    }

    /// Every word, WALKED.
    #[cfg(test)]
    pub(crate) fn names() -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut cur = Some(Self::Baseline);
        while let Some(v) = cur {
            out.push(v.name());
            cur = v.next();
        }
        out
    }
}

/// The chain router's outcome for one fragment, as the word
/// `chain.outcome` carries.
///
/// A joined payload is never decompressed on its own (compression wraps the
/// whole batch, before any fragment is read), so `reassembled` always sits
/// beside `carried_state: reassembled`.
#[derive(Clone, Copy)]
enum ChainOutcome {
    Aborted,
    Begun,
    Continued,
    Reassembled,
    Refused,
}

impl ChainOutcome {
    const fn name(self) -> &'static str {
        match self {
            Self::Aborted => "aborted",
            Self::Begun => "begun",
            Self::Continued => "continued",
            Self::Reassembled => "reassembled",
            Self::Refused => "refused",
        }
    }

    #[cfg(test)]
    fn next(self) -> Option<Self> {
        Some(match self {
            Self::Aborted => Self::Begun,
            Self::Begun => Self::Continued,
            Self::Continued => Self::Reassembled,
            Self::Reassembled => Self::Refused,
            Self::Refused => return None,
        })
    }

    #[cfg(test)]
    pub(crate) fn names() -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut cur = Some(Self::Aborted);
        while let Some(v) = cur {
            out.push(v.name());
            cur = v.next();
        }
        out
    }
}

/// Why the router aborted or refused, as the word `chain.reason`
/// carries. One vocabulary over the router's two reason enums, because a
/// consumer reads it beside `outcome`, which already says which of the two it
/// is.
///
/// `superseded` is declared although no row's `reason` carries it: a restart's
/// own outcome is its NEW chain's, and the stranded one is named by the row's
/// `displaced` ([`DisplacedWord`]). The word is the router's, and a router that
/// one day returns it as an outcome must not reach a consumer under an
/// undeclared word.
///
/// `unresolvable` is the router's refusal to judge a step it has no ring for,
/// and it is not `out_of_order`: that word says the router judged the step on a
/// ring it knows and found it wrong, and a flow whose handshake the capture
/// missed has no such ring. The two never appear on one flow.
#[derive(Clone, Copy)]
enum ChainReason {
    CapacityOverflow,
    MissingStartMarker,
    OutOfOrder,
    PeerQuota,
    PoolExhausted,
    SenderDropped,
    Superseded,
    Unresolvable,
}

impl ChainReason {
    fn of_abort(reason: wz_session_core::reassembly_dispatch::AbortReason) -> Self {
        use wz_session_core::reassembly_dispatch::AbortReason;
        match reason {
            AbortReason::OutOfOrder => Self::OutOfOrder,
            AbortReason::CapacityOverflow => Self::CapacityOverflow,
            AbortReason::SenderDropped => Self::SenderDropped,
            AbortReason::Superseded => Self::Superseded,
            AbortReason::Unresolvable => Self::Unresolvable,
        }
    }

    fn of_refusal(reason: wz_session_core::reassembly_dispatch::RefuseReason) -> Self {
        use wz_session_core::reassembly_dispatch::RefuseReason;
        match reason {
            RefuseReason::PeerQuota => Self::PeerQuota,
            RefuseReason::PoolExhausted => Self::PoolExhausted,
            RefuseReason::MissingStartMarker => Self::MissingStartMarker,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::CapacityOverflow => "capacity_overflow",
            Self::MissingStartMarker => "missing_start_marker",
            Self::OutOfOrder => "out_of_order",
            Self::PeerQuota => "peer_quota",
            Self::PoolExhausted => "pool_exhausted",
            Self::SenderDropped => "sender_dropped",
            Self::Superseded => "superseded",
            Self::Unresolvable => "unresolvable",
        }
    }

    #[cfg(test)]
    fn next(self) -> Option<Self> {
        Some(match self {
            Self::CapacityOverflow => Self::MissingStartMarker,
            Self::MissingStartMarker => Self::OutOfOrder,
            Self::OutOfOrder => Self::PeerQuota,
            Self::PeerQuota => Self::PoolExhausted,
            Self::PoolExhausted => Self::SenderDropped,
            Self::SenderDropped => Self::Superseded,
            Self::Superseded => Self::Unresolvable,
            Self::Unresolvable => return None,
        })
    }

    #[cfg(test)]
    pub(crate) fn names() -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut cur = Some(Self::CapacityOverflow);
        while let Some(v) = cur {
            out.push(v.name());
            cur = v.next();
        }
        out
    }
}

/// The other open chain a fragment ended, as the word `chain.displaced`
/// carries (revision 69): the router's
/// [`DisplacedChain`](wz_session_core::reassembly_dispatch::DisplacedChain).
///
/// One fragment can decide two chains, its own and one it displaced, and
/// `outcome` is its own: a restart reads `begun` (or `reassembled`, when it is
/// its whole chain) with `superseded` here, and the chain it ended is the
/// flow's `ended_chains` entry whose `ending` is `superseded`. `evicted` is
/// the router's word for a start that took the oldest chain's slot; this
/// reader's routers refuse such a start instead, so a capture does not
/// produce it, and the word is declared so that a router that does never
/// reaches a consumer under an undeclared word.
#[derive(Clone, Copy)]
enum DisplacedWord {
    Evicted,
    Superseded,
}

impl DisplacedWord {
    fn of(displaced: wz_session_core::reassembly_dispatch::DisplacedChain) -> Self {
        use wz_session_core::reassembly_dispatch::DisplacedChain;
        match displaced {
            DisplacedChain::Superseded => Self::Superseded,
            DisplacedChain::Evicted => Self::Evicted,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Evicted => "evicted",
            Self::Superseded => "superseded",
        }
    }

    #[cfg(test)]
    fn next(self) -> Option<Self> {
        Some(match self {
            Self::Evicted => Self::Superseded,
            Self::Superseded => return None,
        })
    }

    #[cfg(test)]
    pub(crate) fn names() -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut cur = Some(Self::Evicted);
        while let Some(v) = cur {
            out.push(v.name());
            cur = v.next();
        }
        out
    }
}

/// Chain IDENTITY, one per flow, assigned in frame order.
///
/// # What the identity is, and what it is not
///
/// A number shared by every row that touched ONE chain, unique within its flow
/// and counted from 0 in the order chains began. It is an identity for ROWS:
/// it says which fragments belong together. It is NOT a coordinate into the
/// buffer the chain was joined in — R2706 keeps that buffer's offsets off the
/// document, and nothing here changes that.
///
/// # Why it is folded here and cannot drift from the router
///
/// The router keys a chain by `(peer, reliable, priority)` and an observer
/// holds one router per direction, so the key is `(direction, reliable,
/// priority)` — read off the SAME `Fragment` fields the router was handed. The
/// fold then follows the router's OWN outcome rather than re-judging anything:
///
/// * `Begun` opens a new identity. A chain already open on the key was ended
///   by the router without a row (a `First` restart, or a deadline sweep), so
///   minting unconditionally is what keeps the two in step.
/// * `Continued` takes the key's open identity.
/// * `Reassembled` and `Aborted` take it and close it — or mint one, for a
///   chain that began and ended on this very fragment.
/// * `Refused` has none: no chain was allocated.
///
/// Folded for EVERY frame, including rows the listing cap holds back, for the
/// reason the keyexpr anchor is: an identity assigned only to printed rows
/// would renumber when the cap moved.
///
/// # Where it is folded, and what a front trim does to it
///
/// The fold is `wz_session_core::passive_messages::ChainFold`, and the list runs
/// it as each message is appended, keeping what it made of every row it moved
/// (`MessageList::chain_of`; open-debt item 924, D9). A row's identity is a fact
/// of the row from then on, read here wherever a walk begins, so a document of
/// any window needs no fold of the rows before it. A trim takes a row's fact
/// with the row and leaves the fold, so an identity already handed out names the
/// same chain in every later document, which is what a consumer that keeps rows
/// across calls needs, and `/chain/chain_id` is not a cell a trim can rewrite.
struct ChainIds;

impl ChainIds {
    /// The row's two session verdicts: the row at produced-index `produced` of
    /// `list`, which is `frame`.
    fn of(
        list: &wz_session_core::passive_messages::MessageList,
        produced: u64,
        frame: &PassiveFrame,
        ring: Option<u64>,
    ) -> SessionRow {
        SessionRow {
            sn: sn_row(frame),
            chain: Self::chain_row(list, produced, frame, ring),
        }
    }

    /// `ring` is the flow's sequence-number mask, when its handshake said: the
    /// sequence number a chain expects after its last is that one plus one on
    /// the ring, and plain plus one where there is no ring, which is the step a
    /// chain of such a flow is followed by.
    fn chain_row(
        list: &wz_session_core::passive_messages::MessageList,
        produced: u64,
        frame: &PassiveFrame,
        ring: Option<u64>,
    ) -> Option<ChainRow> {
        use wz_session_core::reassembly_dispatch::IngestOutcome;
        let fact = list.chain_of(produced, frame)?;
        let (outcome, reason) = match fact.outcome {
            IngestOutcome::Begun => (ChainOutcome::Begun, None),
            IngestOutcome::Continued => (ChainOutcome::Continued, None),
            IngestOutcome::Reassembled => (ChainOutcome::Reassembled, None),
            IngestOutcome::Aborted(why) => {
                (ChainOutcome::Aborted, Some(ChainReason::of_abort(why)))
            }
            IngestOutcome::Refused(why) => {
                (ChainOutcome::Refused, Some(ChainReason::of_refusal(why)))
            }
        };
        let aborted = matches!(fact.outcome, IngestOutcome::Aborted(_));
        let next = |last: u64| match ring {
            Some(mask) => last.wrapping_add(1) & mask,
            None => last.wrapping_add(1),
        };
        Some(ChainRow {
            outcome,
            reason,
            chain_id: fact.chain_id,
            placed: fact.placed.map(|p| (p.index, p.offset, p.length)),
            sns: aborted.then(|| (fact.held_at_abort.map(|b| next(b.last_sn)), fact.sn)),
            held: fact.held_at_abort.map(|b| (b.fragments, b.bytes)),
            displaced: frame.carried.displaced().map(DisplacedWord::of),
        })
    }
}

/// The SN half of a row, off the frame's own verdict and the conduit fields
/// `track_sn` judged it on.
fn sn_row(frame: &PassiveFrame) -> Option<SnRow> {
    use wz_session_core::inbound::InboundFrame;
    let verdict = frame.sn_verdict.as_ref()?;
    let (reliable, priority) = match &frame.frame {
        Ok(InboundFrame::Frame {
            reliable, priority, ..
        }) => (*reliable, *priority),
        Ok(InboundFrame::Fragment {
            reliable, priority, ..
        }) => (*reliable, *priority),
        // `track_sn` answers `None` for every other message, so a verdict here
        // would be one this function cannot place on a conduit. Said as an
        // absence rather than guessed.
        _ => return None,
    };
    let (word, missing, hole) = SnVerdictWord::of(verdict);
    Some(SnRow {
        verdict: word,
        missing,
        hole,
        direction: frame.direction,
        priority,
        reliable,
    })
}

/// Render the row's `sn` and `chain` keys.
fn push_session_row<W: DocOut>(row: &SessionRow, out: &mut W) {
    out.key("sn");
    match &row.sn {
        None => out.null(),
        Some(sn) => {
            out.open_map();
            out.key("verdict");
            out.text(sn.verdict.name());
            // The number of sequence numbers the gap skipped. It is read off
            // the wire as a distance in the session's SN window, which is as
            // wide as 2^63 at a 64-bit resolution: no host limit bounds it, so
            // it takes the shared integer door (a string past 2^53 - 1).
            out.key("missing");
            match sn.missing {
                Some(n) => out.uint_exact(n),
                None => out.null(),
            }
            // Revision 90. The hole is a count of the direction's gaps and
            // stays a bare number; the SN filled and what the hole still lacks
            // are wire values as wide as the ring, and take the integer door.
            out.key("hole");
            out.opt_uint(sn.hole.hole);
            out.key("filled_sn");
            push_hole_integer(sn.hole.filled_sn, out);
            out.key("hole_remaining");
            push_hole_integer(sn.hole.remaining, out);
            out.key("conduit");
            out.open_map();
            out.key("direction");
            out.text(dir_name(sn.direction));
            out.key("priority");
            out.text(sn.priority.name());
            out.key("reliable");
            out.bool(sn.reliable);
            out.close_map();
            out.close_map();
        }
    }
    out.key("chain");
    match &row.chain {
        None => out.null(),
        Some(chain) => {
            out.open_map();
            out.key("outcome");
            out.text(chain.outcome.name());
            out.key("reason");
            out.opt_text(chain.reason.map(|reason| reason.name()));
            out.key("chain_id");
            out.opt_uint(chain.chain_id);
            // Revision 62. Counts of bytes and fragments this reader holds are
            // bare numbers; a sequence number is a wire value up to the ring,
            // and takes the integer door.
            let placed = chain
                .placed
                .map(|(index, offset, length)| [u64::from(index), offset, length]);
            for (at, key) in ["index", "offset", "length"].into_iter().enumerate() {
                out.key(key);
                out.opt_uint(placed.map(|placed| placed[at]));
            }
            out.key("expected_sn");
            match chain.sns.and_then(|(expected, _)| expected) {
                Some(sn) => push_chain_sn(sn, out),
                None => out.null(),
            }
            out.key("received_sn");
            match chain.sns {
                Some((_, sn)) => push_chain_sn(sn, out),
                None => out.null(),
            }
            let held = chain
                .held
                .map(|(fragments, bytes)| [u64::from(fragments), bytes]);
            for (at, key) in ["held_fragments", "held_bytes"].into_iter().enumerate() {
                out.key(key);
                out.opt_uint(held.map(|held| held[at]));
            }
            // Revision 69.
            out.key("displaced");
            out.opt_text(chain.displaced.map(|word| word.name()));
            out.close_map();
        }
    }
}

/// The `expected_sn` and `received_sn` of a row's `chain`, through the shared
/// integer door: a sequence number is a wire value as wide as the session's
/// ring, which can pass 2^53.
fn push_chain_sn<W: DocOut>(sn: u64, out: &mut W) {
    out.uint_exact(sn);
}

/// One of the two wire integers of a row's `sn` that a hole gives it (`filled_sn`
/// and `hole_remaining`), `null` where the row fills no hole: through the integer
/// door, one writer.
fn push_hole_integer<W: DocOut>(value: Option<u64>, out: &mut W) {
    match value {
        Some(n) => out.uint_exact(n),
        None => out.null(),
    }
}

/// The captured packet holding a row's FIRST BYTE, and the link
/// addresses it travelled between.
///
/// * `packet` — the capture's packet index.
/// * `payload_offset` — where that byte sits inside the packet's transport
///   payload (the TCP segment body, the UDP datagram body, the raweth or vsock
///   payload).
/// * `frame_offset` — where it sits inside the CAPTURED FRAME, link header
///   included, or `null` where `link::transport_payload_at` cannot place the
///   payload in one packet's bytes. A reader highlighting the byte in a packet
///   view reads this and parses no header.
/// * `section` and `interface_id` (revision 99) — the capture interface that
///   packet was read off, as the capture numbers it: the section, counted from
///   0, and the id within it, which are the `section` and `id` of one of the
///   document's `capture_interfaces`. Each packet's own, so a row of a flow
///   read off two interfaces names the one its first byte came in on, and the
///   one a selector's `iface` term reads. `null` where the dissection keeps
///   no interface for the packet (the serial line, a packet a release let go
///   of).
///
/// `l2` is the packet's Ethernet II header: its source and destination and
/// where the header sits inside the captured frame (`frame_offset` and
/// `length`, which is `link::EthernetHeader`'s own extent and not a number
/// counted here). It is `null` on any other link — including a cooked capture,
/// which records one address, and every packet this document could not re-read.
/// The length is the header proper and holds no VLAN or QinQ tag.
struct FirstByte {
    packet: usize,
    payload_offset: usize,
    read_off: Option<crate::ip_facts::PacketInterface>,
}

/// The interface the packet `packet` of the flow `facts` are of was read off,
/// travelling `direction`.
fn read_off_of(
    facts: &crate::ip_facts::FlowFacts,
    direction: Direction,
    packet: usize,
) -> Option<crate::ip_facts::PacketInterface> {
    facts.read_off()[crate::agg::dir_index(direction)].at(packet as u64)
}

fn push_first_byte<W: DocOut>(at: Option<FirstByte>, reread: Option<&Reread>, out: &mut W) {
    let packet = at
        .as_ref()
        .and_then(|a| reread.and_then(|file| file.packet(a.packet)));
    out.key("first_byte");
    match &at {
        None => out.null(),
        Some(a) => {
            out.open_map();
            out.key("packet");
            out.uint(a.packet as u64);
            out.key("payload_offset");
            out.uint(a.payload_offset as u64);
            out.key("frame_offset");
            out.opt_uint(
                packet
                    .as_ref()
                    .and_then(|p| crate::link::transport_payload_at(p.link_type, p.index, p.data))
                    .map(|base| (base + a.payload_offset) as u64),
            );
            out.key("section");
            out.opt_uint(a.read_off.map(|i| u64::from(i.section)));
            out.key("interface_id");
            out.opt_uint(a.read_off.map(|i| u64::from(i.id)));
            out.close_map();
        }
    }
    push_l2(
        packet
            .as_ref()
            .and_then(|p| crate::link::ethernet_header(p.link_type, p.data)),
        out,
    );
    push_packet_comments(packet.as_ref().map(|p| p.options), out);
}

/// The row's `packet_comments` key (revision 81): every `opt_comment` of the
/// packet that holds the row's first byte, in the order its block lists them,
/// each as [`crate::report::write_comment`] writes it. `[]` for a packet with
/// none (every classic pcap record), and `null` when the packet is not in
/// hand: no first byte, or a packet this document could not re-read.
///
/// The first byte's packet and no other, so the comment sits on the rows a
/// viewer lists under that packet; a packet holding no row's first byte is
/// counted in the summary's `comments` and is on no row.
fn push_packet_comments<W: DocOut>(options: Option<crate::pcapng::OptionList<'_>>, out: &mut W) {
    out.key("packet_comments");
    match options {
        None => out.null(),
        Some(options) => {
            out.open_array();
            for value in options.comments() {
                crate::report::write_comment(&crate::pcapng::Comment::of(value), out);
            }
            out.close_array();
        }
    }
}

/// A flow's `unrowed_comments` key (revision 85): every packet of the flow whose
/// pcapng block carries a comment and which carries the first byte of none of
/// the flow's messages the dissection holds (a bare acknowledgement, a segment
/// in the middle of a message, a datagram that decoded to nothing), in packet
/// order, as `{"packet":N,"comments":[...]}`, each comment as
/// [`crate::report::write_comment`] writes it. The comments of a packet that
/// carries a row's first byte are that row's `packet_comments`, so between the
/// two every comment on a packet of a flow is carried once.
///
/// `[]` when there is none, and `null` when the container could not be read
/// a second time (`capture_reread` false), which is not known rather than none.
/// Which packets carry a first byte is read off the messages the dissection
/// holds, not off the rows a window or a cap writes, so the list is the same in
/// every document of one dissection; a message a retention ceiling gave up no
/// longer holds its packet.
fn write_unrowed_comments<W: DocOut>(
    flow: &crate::link::FlowKey,
    reread: Option<&Reread>,
    rowed: impl FnOnce() -> alloc::collections::BTreeSet<usize>,
    out: &mut W,
) {
    out.key("unrowed_comments");
    let Some(reread) = reread else {
        out.null();
        return;
    };
    let mut own = reread
        .notes
        .commented
        .iter()
        .filter(|packet| packet.flow.as_ref() == Some(flow))
        .peekable();
    out.open_array();
    // The first-byte packets are gathered only for a flow that has a commented
    // packet, which is few of them.
    if own.peek().is_some() {
        let rowed = rowed();
        for packet in own {
            let number = reread.first_packet + packet.index;
            if rowed.contains(&number) {
                continue;
            }
            out.open_map();
            out.key("packet");
            out.uint(number as u64);
            out.key("comments");
            out.open_array();
            for comment in &packet.comments {
                crate::report::write_comment(comment, out);
            }
            out.close_array();
            out.close_map();
        }
    }
    out.close_array();
}

/// The packets that carried the first byte of a message a stream flow holds,
/// read off the rows' heads as the document's capture order reads them
/// (`FlowDissection::capture_order_from`), so nothing is decoded.
///
/// A message read out of an lz4 batch has no byte of its own on the wire and
/// its row names no packet, so it holds none here either: a comment on its
/// batch's packet is then the flow's.
fn stream_rowed_packets(flow: &crate::FlowDissection) -> alloc::collections::BTreeSet<usize> {
    flow.frames()
        .heads_from(0)
        .filter(|head| !head.decompressed)
        .filter_map(|head| packet_of_first_byte(flow, &head))
        .collect()
}

/// The packets a datagram flow's held messages and scouting messages came in:
/// a datagram's row names its own packet.
fn datagram_rowed_packets(flow: &crate::DatagramDissection) -> alloc::collections::BTreeSet<usize> {
    flow.frames()
        .heads_from(0)
        .map(|head| head.stream_offset)
        .chain(flow.scouting().iter().map(|datagram| datagram.packet_index))
        .collect()
}

/// The row's `l2` key: the Ethernet II header's source, destination and place
/// in the frame, or `null`.
///
/// `frame_offset` is the same word `first_byte` uses for where a byte sits in
/// the captured frame, and means the same thing here: an offset from the
/// frame's first byte. `length` is how many bytes the header spans.
fn push_l2<W: DocOut>(header: Option<crate::link::EthernetHeader>, out: &mut W) {
    out.key("l2");
    match header {
        None => out.null(),
        Some(h) => {
            out.open_map();
            out.key("src");
            push_mac(&h.src, out);
            out.key("dst");
            push_mac(&h.dst, out);
            out.key("frame_offset");
            out.uint(h.frame_offset as u64);
            out.key("length");
            out.uint(h.length as u64);
            out.close_map();
        }
    }
}

fn push_mac<W: DocOut>(mac: &[u8; 6], out: &mut W) {
    let [a, b, c, d, e, f] = *mac;
    out.text_fmt(format_args!(
        "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}"
    ));
}

// A boolean that may be unknown is written by `DocOut::opt_bool`: `null` is
// "not known", a different answer from `false`.

/// Revision 43 — whether the flow's bytes are zenoh, and what that rests on:
/// three keys, shared with the session table, which writes them on a row and on
/// each flow of it.
///
/// * `zenoh` -- `yes`, `no` or `undecided`, the sequential test's verdict
///   ([`crate::session_table::ZenohVerdict`]);
/// * `announced_version` -- `none`, `own`, `foreign` or `mixed`, what the Inits,
///   Joins, Scouts and Hellos announced
///   ([`crate::session_table::AnnouncedVersion`]);
/// * `zenoh_evidence` -- the test itself: its two sums and the two thresholds
///   in millibits, the model the weights are, and one entry per check that
///   observed anything, in [`crate::zenoh_evidence::Check::ALL`] order, with
///   its strength, its counts, its millibits in each sum and the basis of each
///   side.
///
/// Revision 46 (model 2): `log2_lr_millibits` is the sum read against
/// `yes_at_millibits`, and `log2_lr_no_millibits`, new, the sum read against
/// `no_at_millibits`; each check's `millibits` is its part of the first and
/// `no_millibits`, new, its part of the second. Why there are two:
/// [`crate::zenoh_evidence`].
///
/// Model 3 (`model` reads 3): `zenoh` is the word at the FIRST crossing of a
/// threshold, where it latches, and `crossed_at_packet`, new, is the
/// capture-global index of the packet that crossing was made at (the axis of a
/// record's `packet`), `null` while no sum has crossed. `log2_lr_max_millibits`,
/// `log2_lr_min_millibits`, `log2_lr_no_max_millibits` and
/// `log2_lr_no_min_millibits`, new, are the extremes of each sum so far, the
/// starting zero included; the two sums stay the sums now.
///
/// Beside the context and not inside it: the context is what the handshake
/// negotiated, and this is what every message of the flow was evidence of, the
/// scouting ones included, which no session folds. Counted at ingest, so a
/// retention ceiling that has discarded the Init does not move it.
pub(crate) fn push_zenoh(
    versions: wz_session_core::passive::VersionEvidence,
    evidence: &crate::zenoh_evidence::ZenohEvidence,
    out: &mut String,
) {
    JsonOut::members_onto(out, |out| write_zenoh(versions, evidence, out));
}

/// [`push_zenoh`]'s members, written through any [`DocOut`].
pub(crate) fn write_zenoh<W: DocOut>(
    versions: wz_session_core::passive::VersionEvidence,
    evidence: &crate::zenoh_evidence::ZenohEvidence,
    out: &mut W,
) {
    use crate::zenoh_evidence::{model, Check};
    out.key("zenoh");
    out.text(crate::session_table::ZenohVerdict::of(evidence).name());
    out.key("announced_version");
    out.text(crate::session_table::AnnouncedVersion::of(versions).name());
    out.key("zenoh_evidence");
    out.open_map();
    out.key("log2_lr_millibits");
    out.int(evidence.log2_lr_millibits());
    out.key("log2_lr_no_millibits");
    out.int(evidence.log2_lr_no_millibits());
    out.key("yes_at_millibits");
    out.int(model::YES_AT);
    out.key("no_at_millibits");
    out.int(model::NO_AT);
    out.key("model");
    out.uint(u64::from(model::MODEL));
    out.key("crossed_at_packet");
    out.opt_uint(evidence.crossing().map(|c| c.packet));
    out.key("log2_lr_max_millibits");
    out.int(evidence.log2_lr_max_millibits());
    out.key("log2_lr_min_millibits");
    out.int(evidence.log2_lr_min_millibits());
    out.key("log2_lr_no_max_millibits");
    out.int(evidence.log2_lr_no_max_millibits());
    out.key("log2_lr_no_min_millibits");
    out.int(evidence.log2_lr_no_min_millibits());
    out.key("checks");
    out.open_array();
    for check in Check::ALL {
        let tally = evidence.tally(check);
        if !tally.observed() {
            continue;
        }
        out.open_map();
        out.key("check");
        out.text(check.name());
        out.key("strength");
        out.text(check.strength().name());
        out.key("confirmed");
        out.uint(tally.confirmed);
        out.key("violated");
        out.uint(tally.violated);
        out.key("millibits");
        out.int(tally.millibits);
        out.key("no_millibits");
        out.int(tally.no_millibits);
        out.key("q_basis");
        out.text(check.q_basis().name());
        out.key("eps_basis");
        out.text(check.eps_basis().name());
        out.close_map();
    }
    out.close_array();
    out.close_map();
}

/// Revision 42 — how the flow's framing units READ, beside the verdict
/// [`push_zenoh`] writes and not inside it: `unit_readings`, an object of three
/// tallies, `explained`, `residual` and `undecoded`, each `{"units":N,"bytes":B}`.
///
/// The three PARTITION the flow's units (see
/// [`wz_session_core::passive::UnitReading`]), so a consumer that wants the
/// unit total sums them and one that wants the share of bytes a decoded message
/// accounts for divides. It is evidence and not a verdict: the same units weigh
/// in `zenoh_evidence` as the `unit_reading` check, and the verdict is the
/// test's. Counted at ingest, so a retention ceiling does not move it. It is shared with
/// the session table, which writes the same object on a row and on each flow of
/// it.
pub(crate) fn push_unit_readings(
    readings: wz_session_core::passive::ReadingEvidence,
    out: &mut String,
) {
    JsonOut::members_onto(out, |out| write_unit_readings(readings, out));
}

/// The flow's `foreign_zenoh` member (field document revision 73): whether the
/// flow is zenoh of a protocol version this reader does not read, a zenoh 0.x
/// deployment being the case it answers ([`crate::foreign_zenoh`]).
///
/// `null` while no exchange recognised it, which says nothing either way: a
/// flow of this reader's version reads `null`, and so does a flow of another
/// version the capture joined after its handshake. Otherwise
///
/// ```text
/// {"version":8,"recognized_by":"answered",
///  "witnesses":[{"witness":"init_syn","direction":"a","packet":3},
///               {"witness":"init_ack","direction":"b","packet":4}]}
/// ```
///
/// `version` is the version the messages announced; `recognized_by` is
/// `answered`, `refused`, `answered_scout` or `repeated`; `witnesses` are the
/// messages of that exchange on this flow in arrival order, each `witness` a
/// word of `init_syn`, `init_ack`, `join`, `scout`, `hello` or `close`, its
/// `direction` and its capture-global `packet`. Beside `zenoh`, which is the
/// verdict of this reader's version alone and is left as it reads. Counted at
/// ingest, so a retention ceiling does not move it.
pub(crate) fn write_foreign_zenoh<W: DocOut>(
    recognition: Option<&crate::foreign_zenoh::Recognition>,
    out: &mut W,
) {
    out.key("foreign_zenoh");
    let Some(r) = recognition else {
        out.null();
        return;
    };
    out.open_map();
    out.key("version");
    out.uint(u64::from(r.version));
    out.key("recognized_by");
    out.text(r.recognized_by.name());
    out.key("witnesses");
    out.open_array();
    for w in &r.witnesses {
        out.open_map();
        out.key("witness");
        out.text(w.kind.name());
        out.key("direction");
        out.text(dir_name(w.direction));
        out.key("packet");
        out.uint(w.packet);
        out.close_map();
    }
    out.close_array();
    out.close_map();
}

/// The flow's `icmp_errors` member (field document revision 76): the ICMP and
/// ICMPv6 errors whose quote names a packet of this flow, in capture order
/// ([`crate::control`]).
///
/// ```text
/// "icmp_errors":{"errors":[{"unreachable":"port","packet":12,
///                           "from":"10.0.0.2","mtu":null}],"more":0}
/// ```
///
/// `unreachable` is why the packet was refused: `port`, `host`, `network`,
/// `protocol`, `fragmentation_needed`, `prohibited` or `other`. `packet` is the
/// capture-global packet that carried the error, `from` who sent it (the host
/// for a closed port, a router on the way for the others), `mtu` the MTU a
/// `fragmentation_needed` stated and `null` otherwise. The list holds the first
/// 64; `more` counts the rest. Counted at ingest.
pub(crate) fn write_icmp_errors<W: DocOut>(errors: &crate::control::FlowErrors, out: &mut W) {
    out.key("icmp_errors");
    out.open_map();
    out.key("errors");
    out.open_array();
    for e in errors.errors() {
        out.open_map();
        out.key("unreachable");
        out.text(e.why.name());
        out.key("packet");
        out.uint(e.packet as u64);
        out.key("from");
        out.text(&e.from.ip_text());
        out.key("mtu");
        out.opt_uint(e.mtu.map(u64::from));
        out.close_map();
    }
    out.close_array();
    out.key("more");
    out.uint(errors.more());
    out.close_map();
}

/// The flow's `network` member (field document revision 77): what its IP
/// headers and frames said beside the transport, one entry per direction, `a`
/// then `b` ([`crate::ip_facts`]).
///
/// ```text
/// "network":[{"direction":"a","packets":40,"ttl":{"min":64,"max":64},
///             "rst_ttl":null,"vlan_ids":[10],"interface_ids":[0],
///             "vlan_ids_more":false,"interface_ids_more":false,
///             "ip_checksum":{"valid":40,"invalid":0,"absent":0},
///             "transport_checksum":{"valid":40,"invalid":0,"absent":0,
///                                   "partial":0},
///             "reassembled":0,"over_mtu":0}, {"direction":"b",...}]
/// ```
///
/// `ttl` is the range of the TTL (IPv4) or hop limit (IPv6) over the
/// direction's packets, of the innermost IP header for a tunnelled one, and
/// `rst_ttl` the range over its TCP segments that carried RST: a reset whose
/// TTL is not the peer's came from something between the two. Each is `null`
/// with no such packet. `vlan_ids` are the outermost tags' VLAN ids and
/// `interface_ids` the capture interfaces the packets were read off (the
/// document's `capture_interfaces` names them), four of each at most.
/// `vlan_ids_more` and `interface_ids_more` (revision 94) are `true` when
/// their own list left an id out; a fifth VLAN does not move
/// `interface_ids_more`. Their union, `ids_more`, was dropped at revision 96. The two checksum
/// objects count each packet's verdict. `reassembled` counts the datagrams
/// that arrived as IP fragments, `over_mtu` the packets whose IP header
/// stated more than 1500 bytes, which a capture taken on the sending host
/// before segmentation offload shows. Counted at ingest.
fn write_network<W: DocOut>(facts: &crate::ip_facts::FlowFacts, out: &mut W) {
    out.key("network");
    out.open_array();
    for (direction, half) in [Direction::A, Direction::B].iter().zip(facts.halves()) {
        out.open_map();
        out.key("direction");
        out.text(dir_name(*direction));
        out.key("packets");
        out.uint(half.packets);
        for (key, range) in [("ttl", half.ttl), ("rst_ttl", half.rst_ttl)] {
            out.key(key);
            match range {
                Some(r) => {
                    out.open_map();
                    out.key("min");
                    out.uint(u64::from(r.min));
                    out.key("max");
                    out.uint(u64::from(r.max));
                    out.close_map();
                }
                None => out.null(),
            }
        }
        for (key, ids) in [
            ("vlan_ids", &half.vlans),
            ("interface_ids", &half.interfaces),
        ] {
            out.key(key);
            out.open_array();
            for id in &ids.held {
                out.uint(u64::from(*id));
            }
            out.close_array();
        }
        // Revision 94: each list's own; their union went at 96.
        out.key("vlan_ids_more");
        out.bool(half.vlans.more);
        out.key("interface_ids_more");
        out.bool(half.interfaces.more);
        out.key("ip_checksum");
        out.open_map();
        for (key, n) in ["valid", "invalid", "absent"].iter().zip(half.ip_checksum) {
            out.key(key);
            out.uint(n);
        }
        out.close_map();
        out.key("transport_checksum");
        out.open_map();
        for (key, n) in ["valid", "invalid", "absent", "partial"]
            .iter()
            .zip(half.transport_checksum)
        {
            out.key(key);
            out.uint(n);
        }
        out.close_map();
        out.key("reassembled");
        out.uint(half.reassembled);
        out.key("over_mtu");
        out.uint(half.over_mtu);
        out.close_map();
    }
    out.close_array();
}

/// The flow's `tcp` member (field document revision 78): what a TCP flow's
/// connection did ([`crate::tcp_facts`]); `null` for every other flow.
///
/// ```text
/// "tcp":{"attempts":[{"syn_packet":0,"syns":1,"syn_gaps_ns":[],
///                     "answer":"syn_ack","answer_packet":1,
///                     "syn_to_answer_ns":180000,"answer_to_ack_ns":40000,
///                     "port_reuse":false}],"attempts_more":0,
///        "halves":[{"direction":"a","window_scale":7,"mss":1460,
///                   "zero_window":{"spans":[{"start_packet":9,
///                                            "start_ns":...,"end_packet":12,
///                                            "end_ns":...}],"count":1},
///                   "window_full":0,"dup_acks":0,"last_ack_ns":...,
///                   "retransmits":{"timeout":0,"fast":0,"spurious":0,
///                                  "probe":1,
///                                  "events":[{"retransmit":"probe",
///                                             "packet":15,"at_ns":...,
///                                             "since_sent_ns":8000000,
///                                             "dsack":true}],
///                                  "dsacked":{"timeout":0,"fast":0,
///                                             "spurious":0,"probe":1}},
///                   "ack_gap_ns":{"samples":0,"median":null,"max":null},
///                   "more":0,"folded_copies":0,"copies_given_up":0,
///                   "send_bursts":{"bursts":[{"packet":5,"at_ns":...,
///                                             "idle_ns":300000000,
///                                             "flights":[{"segments":10,
///                                                         "bytes":14480},
///                                                        {"segments":20,
///                                                         "bytes":28960}],
///                                             "flights_more":0}],
///                                  "count":3,"one_flight":2,"more":0}},
///                  {"direction":"b",...}]}
/// ```
///
/// Per attempt: `syn_packet` the first SYN, `syns` how many it took and
/// `syn_gaps_ns` how far apart (the first eight), `answer` `syn_ack`, `rst` or
/// `none` with its `answer_packet`, `syn_to_answer_ns` from the last SYN and
/// `answer_to_ack_ns` to the opener's acknowledgement, both at the tap (a tap
/// beside the opener shows the round trip in the first, one beside the
/// acceptor in the second), and `port_reuse`, an earlier attempt of the capture
/// on this four-tuple. Per direction: `window_scale` the shift its windows are
/// read under, `null` when a SYN was not seen, and `window_full` `null` then
/// too; `mss` its SYN's; the zero-window spans (`end_packet` and `end_ns` `null`
/// while the window stayed 0) and their `count`; `dup_acks`; `last_ack_ns`;
/// retransmissions by kind with their events (see below); the small-segment
/// acknowledgement gap's `median` and `max` over `samples`; `more`, the events
/// and spans past the lists' bound of 64. Instants are capture nanoseconds,
/// `null` for a packet with no clock.
///
/// `send_bursts` (revision 87) is how the direction's congestion window grew
/// round trip by round trip ([`crate::tcp_facts`]): a burst begins at the
/// direction's first data after the handshake (`idle_ns` `null`) and at each
/// data segment after an idle of 200 ms or more with nothing outstanding
/// (`idle_ns` that idle), at its `packet` and `at_ns`; each of its `flights`
/// is the new data `segments` and `bytes` sent from a segment to the peer's
/// acknowledgement of it, sixteen of them and `flights_more` the rest. The list
/// holds the first sixteen bursts that reached a second flight; `count` is
/// every burst, `one_flight` those that ended within one, and `more` the
/// bursts of two flights or more past the list.
///
/// `folded_copies` (revision 92) counts the direction's segments read again
/// off another capture interface ([`crate::tcp::SegmentCopies`]): the same
/// sequence number, length, flags, acknowledgement, window and bytes as one
/// already read off a different interface, folded into it and counted in none
/// of the other members, so a connection captured on two interfaces shows the
/// retransmissions and SYNs it had and not one per interface. A segment read
/// again off the same interface is a retransmission. Counted for the
/// connection, as the other members are.
///
/// `retransmits` counts the direction's retransmissions by kind
/// ([`crate::tcp_facts::Retransmit`]): `spurious` when the peer had already
/// acknowledged the data; `fast` when the peer sent two or more duplicate
/// acknowledgements of its start, the last within 20 ms, or any duplicate
/// acknowledgement of its start when the resend came sooner than 200 ms
/// ([`crate::tcp_facts::RTO_MIN_NS`]) after the data's first transmission;
/// `probe` (revision 98) when it came that soon and the peer had sent no
/// duplicate acknowledgement of its start, which no retransmission timer
/// explains and a tail loss probe does; `timeout` otherwise. Each event
/// names its kind (`retransmit`), its `packet` and `at_ns`, and since
/// revision 98 `since_sent_ns`, from the first transmission of the data it
/// resent (`null` when that is no longer remembered or a clock is missing),
/// and `dsack`, `true` once a later D-SACK from the peer (RFC 2883)
/// reported its bytes received twice. `dsacked` (revision 98) counts those
/// reported by kind, the events past the list's bound included.
///
/// `copies_given_up` (revision 93) counts the segments the direction gave up
/// remembering, to stay within its last 64 distinct ones, while a copy of them
/// could still be read off another interface: one it was read off had seen
/// the segment fewer times than another had. Such a copy read later counts as
/// a transmission, so `folded_copies` may be short by as many and the
/// retransmissions and retried SYNs long. Always 0 on one interface.
fn write_tcp<W: DocOut>(facts: Option<&crate::tcp_facts::TcpFacts>, out: &mut W) {
    use crate::tcp_facts::Moment;
    out.key("tcp");
    let Some(facts) = facts else {
        out.null();
        return;
    };
    let instant = |at: Option<u64>, out: &mut W| match at {
        Some(ns) => out.uint_exact(ns),
        None => out.null(),
    };
    let opt_ns = |ns: Option<u64>, out: &mut W| match ns {
        Some(ns) => out.uint(ns),
        None => out.null(),
    };
    out.open_map();
    out.key("attempts");
    out.open_array();
    for a in facts.attempts() {
        out.open_map();
        out.key("syn_packet");
        out.uint(a.first_syn.packet as u64);
        out.key("syns");
        out.uint(u64::from(a.syns));
        out.key("syn_gaps_ns");
        out.open_array();
        for gap in &a.syn_gaps_ns {
            out.uint(*gap);
        }
        out.close_array();
        out.key("answer");
        out.text(a.answer.name());
        out.key("answer_packet");
        out.opt_uint(a.answered_at.map(|m| m.packet as u64));
        out.key("syn_to_answer_ns");
        opt_ns(a.syn_to_answer_ns, out);
        out.key("answer_to_ack_ns");
        opt_ns(a.answer_to_ack_ns, out);
        out.key("port_reuse");
        out.bool(a.port_reuse);
        out.close_map();
    }
    out.close_array();
    out.key("attempts_more");
    out.uint(facts.attempts_more());
    out.key("halves");
    out.open_array();
    for (d, (direction, h)) in [Direction::A, Direction::B]
        .iter()
        .zip(facts.halves())
        .enumerate()
    {
        out.open_map();
        out.key("direction");
        out.text(dir_name(*direction));
        out.key("window_scale");
        out.opt_uint(facts.window_scale(d).map(u64::from));
        out.key("mss");
        out.opt_uint(h.mss.map(u64::from));
        out.key("zero_window");
        out.open_map();
        out.key("spans");
        out.open_array();
        for span in &h.zero_spans {
            out.open_map();
            out.key("start_packet");
            out.uint(span.start.packet as u64);
            out.key("start_ns");
            instant(span.start.at_ns, out);
            out.key("end_packet");
            out.opt_uint(span.end.map(|m: Moment| m.packet as u64));
            out.key("end_ns");
            instant(span.end.and_then(|m| m.at_ns), out);
            out.close_map();
        }
        out.close_array();
        out.key("count");
        out.uint(h.zero_count);
        out.close_map();
        out.key("window_full");
        out.opt_uint(h.window_full);
        out.key("dup_acks");
        out.uint(h.dup_acks);
        out.key("last_ack_ns");
        instant(h.last_ack.and_then(|m| m.at_ns), out);
        out.key("retransmits");
        out.open_map();
        for kind in crate::tcp_facts::Retransmit::all() {
            out.key(kind.name());
            out.uint(h.retransmits[kind.index()]);
        }
        out.key("events");
        out.open_array();
        for e in &h.events {
            out.open_map();
            // Not `kind`, which names a field value's kind in this document.
            out.key("retransmit");
            out.text(e.kind.name());
            out.key("packet");
            out.uint(e.at.packet as u64);
            out.key("at_ns");
            instant(e.at.at_ns, out);
            // Revision 98.
            out.key("since_sent_ns");
            opt_ns(e.since_sent_ns, out);
            out.key("dsack");
            out.bool(e.dsack);
            out.close_map();
        }
        out.close_array();
        out.key("dsacked");
        out.open_map();
        for kind in crate::tcp_facts::Retransmit::all() {
            out.key(kind.name());
            out.uint(h.dsacked[kind.index()]);
        }
        out.close_map();
        out.close_map();
        out.key("ack_gap_ns");
        out.open_map();
        out.key("samples");
        out.uint(h.gaps.len() as u64 + h.gaps_more);
        let (median, max) = h.gap_median_max().unzip();
        out.key("median");
        opt_ns(median, out);
        out.key("max");
        opt_ns(max, out);
        out.close_map();
        out.key("more");
        out.uint(h.more);
        // Revision 92.
        out.key("folded_copies");
        out.uint(h.folded_copies);
        // Revision 93.
        out.key("copies_given_up");
        out.uint(h.copies_given_up);
        out.key("send_bursts");
        out.open_map();
        out.key("bursts");
        out.open_array();
        for b in &h.bursts {
            out.open_map();
            out.key("packet");
            out.uint(b.start.packet as u64);
            out.key("at_ns");
            instant(b.start.at_ns, out);
            out.key("idle_ns");
            opt_ns(b.idle_ns, out);
            out.key("flights");
            out.open_array();
            for flight in &b.flights {
                out.open_map();
                out.key("segments");
                out.uint(flight.segments);
                out.key("bytes");
                out.uint(flight.bytes);
                out.close_map();
            }
            out.close_array();
            out.key("flights_more");
            out.uint(b.flights_more);
            out.close_map();
        }
        out.close_array();
        out.key("count");
        out.uint(h.burst_count);
        out.key("one_flight");
        out.uint(h.one_flight());
        out.key("more");
        out.uint(h.bursts_more);
        out.close_map();
        out.close_map();
    }
    out.close_array();
    out.close_map();
}

/// What a flow's handshake said in the clear, for each layer it carried.
#[derive(Clone, Copy, Default)]
struct Handshakes<'f> {
    tls: Option<&'f crate::tls_handshake::TlsHandshake>,
    websocket: Option<[&'f crate::ws::WsDeframer; 2]>,
    quic: Option<&'f crate::quic::QuicCensus>,
}

impl<'f> Handshakes<'f> {
    /// A stream flow's: its TLS records or its WebSocket opening.
    fn of_stream(flow: &'f crate::FlowDissection) -> Self {
        match flow.framing() {
            crate::Framing::Encrypted(state) => Handshakes {
                tls: Some(state.handshake()),
                ..Self::default()
            },
            crate::Framing::WebSocket { a, b } => Handshakes {
                websocket: Some([a, b]),
                ..Self::default()
            },
            _ => Self::default(),
        }
    }

    /// A datagram flow's: its QUIC packets.
    fn of_datagram(flow: &'f crate::DatagramDissection) -> Self {
        Handshakes {
            quic: flow.quic.as_ref(),
            ..Self::default()
        }
    }
}

/// The flow's `handshake` member (revision 79), `null` for a flow that carried
/// no TLS, WebSocket or QUIC.
///
/// `tls`: `sni` the server name the ClientHello asked for; `version` the
/// version number the ServerHello chose (771 is TLS 1.2, 772 TLS 1.3);
/// `client` the direction of the ClientHello; `completed` `yes` when
/// application data flowed both ways after it, `no` when a fatal alert was
/// read, `undecided` otherwise; `alerts` those sent in the clear, before their
/// sender changed cipher spec, each with its `direction`, `level` (1 warning,
/// 2 fatal) and `description` (the alert number: 42 `bad_certificate`, 48
/// `unknown_ca`), the first 8 and `alerts_more` past them; `certificate` the
/// server's first, `subject`, `issuer`, `not_before` and `not_after`, when it
/// was sent in the clear (TLS 1.2 and below), `null` otherwise.
///
/// `websocket`: per direction, `opening_seen` whether its HTTP opening was in
/// the capture, its `status` (a response's code, `null` for a request) and
/// `subprotocols` (what a request offered or a response chose), and its Ping
/// and Pong frames as `controls`, each its `control`, `packet` and `at_ns`, the
/// first 64 and `more` past them.
///
/// `quic`: `client` the direction of the first Initial, `answered` whether the
/// other direction sent a packet after it, `initial_resends` the client's
/// Initials before the answer (or in all, unanswered) less the first.
fn write_handshake<W: DocOut>(found: Handshakes<'_>, out: &mut W) {
    out.key("handshake");
    if found.tls.is_none() && found.websocket.is_none() && found.quic.is_none() {
        out.null();
        return;
    }
    let side = |d: Option<usize>, out: &mut W| match d {
        Some(0) => out.text(dir_name(Direction::A)),
        Some(_) => out.text(dir_name(Direction::B)),
        None => out.null(),
    };
    out.open_map();
    out.key("tls");
    match found.tls {
        None => out.null(),
        Some(tls) => {
            out.open_map();
            out.key("sni");
            out.opt_text(tls.sni.as_deref());
            out.key("version");
            out.opt_uint(tls.version.map(u64::from));
            out.key("client");
            side(tls.client, out);
            out.key("completed");
            out.text(tls.completion().name());
            out.key("alerts");
            out.open_array();
            for alert in &tls.alerts {
                out.open_map();
                out.key("direction");
                side(Some(alert.direction), out);
                out.key("level");
                out.uint(u64::from(alert.level));
                out.key("description");
                out.uint(u64::from(alert.description));
                out.close_map();
            }
            out.close_array();
            out.key("alerts_more");
            out.uint(tls.alerts_more);
            out.key("certificate");
            match &tls.certificate {
                None => out.null(),
                Some(cert) => {
                    out.open_map();
                    out.key("subject");
                    out.text(&cert.subject);
                    out.key("issuer");
                    out.text(&cert.issuer);
                    out.key("not_before");
                    out.text(&cert.not_before);
                    out.key("not_after");
                    out.text(&cert.not_after);
                    out.close_map();
                }
            }
            out.close_map();
        }
    }
    out.key("websocket");
    match found.websocket {
        None => out.null(),
        Some(halves) => {
            out.open_map();
            out.key("halves");
            out.open_array();
            for (d, deframer) in halves.iter().enumerate() {
                out.open_map();
                out.key("direction");
                side(Some(d), out);
                let opening = deframer.opening();
                out.key("opening_seen");
                out.bool(opening.is_some());
                out.key("status");
                out.opt_uint(opening.and_then(|o| o.status).map(u64::from));
                out.key("subprotocols");
                out.open_array();
                for protocol in opening.map(|o| o.subprotocols.as_slice()).unwrap_or(&[]) {
                    out.text(protocol);
                }
                out.close_array();
                let (frames, more) = deframer.pings_pongs();
                out.key("controls");
                out.open_array();
                for frame in frames {
                    out.open_map();
                    out.key("control");
                    out.text(if frame.ping { "ping" } else { "pong" });
                    out.key("packet");
                    out.opt_uint(frame.packet.map(|p| p as u64));
                    out.key("at_ns");
                    match frame.at_ns {
                        Some(ns) => out.uint_exact(ns),
                        None => out.null(),
                    }
                    out.close_map();
                }
                out.close_array();
                out.key("more");
                out.uint(more);
                out.close_map();
            }
            out.close_array();
            out.close_map();
        }
    }
    out.key("quic");
    match found.quic {
        None => out.null(),
        Some(quic) => {
            out.open_map();
            out.key("client");
            side(quic.opener, out);
            out.key("answered");
            out.bool(quic.answered);
            out.key("initial_resends");
            out.uint(quic.initials_before_answer.saturating_sub(1) as u64);
            out.close_map();
        }
    }
    out.close_map();
}

/// Every TCP connection attempt of the capture: the endpoint its SYN was sent
/// to and the packet of that SYN, in capture order.
fn tcp_openings(d: &crate::Dissection) -> Vec<(crate::link::Endpoint, usize)> {
    let mut openings: Vec<(crate::link::Endpoint, usize)> = d
        .flows()
        .iter()
        .filter(|f| f.flow.link() == crate::link::LinkKind::Tcp)
        .flat_map(|f| {
            f.ingest.tcp_facts().attempts().iter().map(move |a| {
                let acceptor = if a.opener_is_a {
                    f.flow.high
                } else {
                    f.flow.low
                };
                (acceptor, a.first_syn.packet)
            })
        })
        .collect();
    openings.sort_by_key(|(_, packet)| *packet);
    openings
}

/// The document's `dns` member (revision 80): every A, AAAA and SRV question
/// the capture's DNS and multicast DNS datagrams asked, in the order first
/// sent, with what answered it ([`crate::dns`]).
///
/// ```text
/// "dns":{"queries":[{"name":"router.local","qtype":"a","mdns":false,
///                    "asker":{"addr":"10.0.0.1","port":40000},
///                    "server":{"addr":"10.0.0.53","port":53},
///                    "query_packet":0,"query_ns":T,"sent":1,
///                    "answered":true,"answer_packet":1,"answer_ns":T,
///                    "rcode":"noerror","rcode_number":0,
///                    "addresses":[{"addr":"10.0.0.2","target":null,
///                                  "port":null,"ttl_s":60,
///                                  "connected":{"syn_packet":2,
///                                               "port":7447}}],
///                    "addresses_more":0}],
///        "more":0,"unmatched_answers":0}
/// ```
///
/// `sent` counts the query and its resends; `answered` is `false`, with the
/// answer's keys `null`, when no response came. `rcode` is `noerror`,
/// `formerr`, `servfail`, `nxdomain`, `notimp`, `refused` or `other`, its
/// number beside it. `addresses` are the response's records about the name
/// and its SRV targets: an A or AAAA record's `addr`, an SRV record's `target`
/// and `port`, each `ttl_s`; `connected` the first TCP SYN the capture holds to
/// that address (and to the SRV port, for an SRV record's target) sent after
/// the answer, `null` when none was. `more` counts the queries past the
/// capture's bound of 256, `addresses_more` a query's records past 16, and
/// `unmatched_answers` the responses that answered no query the capture held.
fn write_dns<W: DocOut>(
    plane: &crate::dns::DnsPlane,
    openings: &[(crate::link::Endpoint, usize)],
    out: &mut W,
) {
    use crate::link::LinkKind;
    let endpoint = |e: &crate::link::Endpoint, out: &mut W| {
        out.open_map();
        out.key("addr");
        out.text(&e.addr_text(LinkKind::Udp));
        out.key("port");
        out.uint(u64::from(e.port));
        out.close_map();
    };
    let instant = |at: Option<u64>, out: &mut W| match at {
        Some(ns) => out.uint_exact(ns),
        None => out.null(),
    };
    out.key("dns");
    out.open_map();
    out.key("queries");
    out.open_array();
    for q in plane.queries() {
        out.open_map();
        out.key("name");
        out.text(&q.name);
        out.key("qtype");
        out.text(q.qtype.name());
        out.key("mdns");
        out.bool(q.mdns);
        out.key("asker");
        endpoint(&q.asker, out);
        out.key("server");
        endpoint(&q.server, out);
        out.key("query_packet");
        out.uint(q.query.packet as u64);
        out.key("query_ns");
        instant(q.query.at_ns, out);
        out.key("sent");
        out.uint(u64::from(q.sent));
        out.key("answered");
        out.bool(q.answer.is_some());
        out.key("answer_packet");
        out.opt_uint(q.answer.map(|a| a.packet as u64));
        out.key("answer_ns");
        instant(q.answer.and_then(|a| a.at_ns), out);
        out.key("rcode");
        out.opt_text(q.rcode.map(|r| crate::dns::Rcode::of(r).name()));
        out.key("rcode_number");
        out.opt_uint(q.rcode.map(u64::from));
        out.key("addresses");
        out.open_array();
        let after = q.answer.map_or(usize::MAX, |a| a.packet);
        // An SRV record's port, for the addresses of its target.
        let srv_port = q.records.iter().find_map(|r| r.port);
        for r in &q.records {
            out.open_map();
            out.key("addr");
            match &r.addr {
                Some(a) => out.text(&a.addr_text(LinkKind::Udp)),
                None => out.null(),
            }
            out.key("target");
            out.opt_text(r.target.as_deref());
            out.key("port");
            out.opt_uint(r.port.map(u64::from));
            out.key("ttl_s");
            out.uint(u64::from(r.ttl_s));
            out.key("connected");
            let opening = r.addr.and_then(|a| {
                openings.iter().find(|(to, packet)| {
                    *packet > after
                        && to.addr() == a.addr()
                        && match srv_port {
                            Some(port) => u32::from(port) == to.port,
                            None => true,
                        }
                })
            });
            match opening {
                Some((to, packet)) => {
                    out.open_map();
                    out.key("syn_packet");
                    out.uint(*packet as u64);
                    out.key("port");
                    out.uint(u64::from(to.port));
                    out.close_map();
                }
                None => out.null(),
            }
            out.close_map();
        }
        out.close_array();
        out.key("addresses_more");
        out.uint(q.records_more);
        out.close_map();
    }
    out.close_array();
    out.key("more");
    out.uint(plane.more());
    out.key("unmatched_answers");
    out.uint(plane.unmatched());
    out.close_map();
}

/// The document's `capture_interfaces` member (revision 77): every interface a
/// pcapng capture's IDBs describe, in file order, so a flow's
/// `network.interface_ids` can be named and each interface's clock read.
///
/// ```text
/// "capture_interfaces":[{"section":0,"id":0,"link_type":1,"name":"eth0",
///                        "ts_resolution":6,"ts_offset_s":0,"comments":[],
///                        "section_first_packet":0}]
/// ```
///
/// `section` counts Section Header Blocks from 0, and `id` restarts in each, so
/// the pair names an interface. `name` is `if_name`, `null` when unstated.
/// `ts_resolution` is the raw `if_tsresol` byte (a power of ten, or of two with
/// the high bit set; 6 is microseconds), `ts_offset_s` the `if_tsoffset`
/// seconds every timestamp of the interface is shifted by.
///
/// Revision 81 adds `comments`, the IDB's `opt_comment` values in order, each
/// as [`crate::report::write_comment`] writes it; `[]` when it has none.
///
/// Revision 91 lists a classic pcap too, as the sections its file headers open
/// ([`crate::pcap`]): one entry per file header, `id` 0, its link type, `name`
/// `null`, `ts_resolution` 6 or 9 as its magic says microseconds or
/// nanoseconds, `ts_offset_s` 0 and `comments` `[]`. A single file is one
/// entry, and files joined end to end one per file. It adds
/// `section_first_packet` to every entry: the number the first packet of the
/// entry's section takes in the rows' numbering, or `null` while that section
/// holds no packet. A row's packet is in the section with the greatest
/// `section_first_packet` not above it.
///
/// Written from what the walk of the container noted on its way
/// ([`ContainerNotes`]), so it lists what is described before the container
/// stops reading.
fn write_capture_interfaces<W: DocOut>(notes: &ContainerNotes, first_packet: usize, out: &mut W) {
    out.key("capture_interfaces");
    out.open_array();
    let firsts = &notes.first_packets;
    for i in &notes.interfaces {
        out.open_map();
        out.key("section");
        out.uint(i.section as u64);
        out.key("id");
        out.uint(u64::from(i.id));
        out.key("link_type");
        out.uint(u64::from(i.link_type));
        out.key("name");
        out.opt_text(i.name.as_deref());
        out.key("ts_resolution");
        out.uint(u64::from(i.ts_resol));
        out.key("ts_offset_s");
        out.int(i.ts_offset);
        out.key("comments");
        out.open_array();
        for comment in &i.comments {
            crate::report::write_comment(comment, out);
        }
        out.close_array();
        out.key("section_first_packet");
        out.opt_uint(
            firsts
                .binary_search_by_key(&i.section, |&(section, _)| section)
                .ok()
                .map(|at| (first_packet + firsts[at].1) as u64),
        );
        out.close_map();
    }
    out.close_array();
}

/// The document's `membership` member (revision 76): the IGMP and MLD messages
/// the capture carried, in capture order ([`crate::control`]). A switch that
/// stops forwarding a multicast group to a port is how scouting on
/// `224.0.0.224` fails without a word from zenoh, and these are what show it:
/// whether a querier asked, and whether the members answered.
///
/// ```text
/// "membership":{"events":[{"what":"query","packet":3,"from":"10.0.0.1",
///                          "groups":[]}],"more":0}
/// ```
///
/// `events` and not `messages`, which names a flow's zenoh messages: these are
/// not zenoh's, and a reader of one key must not have to know which object it
/// is under to know which it holds.
///
/// `what` is `query`, `report` or `leave`; `groups` the groups it names, none
/// for a general query and every group record's for a version 3 report.
/// `more` counts the control messages (these and the ICMP errors) past the
/// capture's bound of 1024, so a `0` says the list is every one.
fn write_membership<W: DocOut>(control: &crate::control::ControlPlane, out: &mut W) {
    use crate::control::ControlKind;
    out.key("membership");
    out.open_map();
    out.key("events");
    out.open_array();
    for m in control.messages() {
        let ControlKind::Membership { what, groups } = &m.kind else {
            continue;
        };
        out.open_map();
        out.key("what");
        out.text(what.name());
        out.key("packet");
        out.uint(m.packet as u64);
        out.key("from");
        out.text(&m.from.ip_text());
        out.key("groups");
        out.open_array();
        for group in groups {
            out.text(&crate::link::Endpoint::new(group, 0).ip_text());
        }
        out.close_array();
        out.close_map();
    }
    out.close_array();
    out.key("more");
    out.uint(control.more());
    out.close_map();
}

/// [`push_unit_readings`]' member, written through any [`DocOut`].
pub(crate) fn write_unit_readings<W: DocOut>(
    readings: wz_session_core::passive::ReadingEvidence,
    out: &mut W,
) {
    out.key("unit_readings");
    out.open_map();
    for (key, tally) in [
        ("explained", readings.explained),
        ("residual", readings.residual),
        ("undecoded", readings.undecoded),
    ] {
        // One tally as `{"units":N,"bytes":B}`.
        out.key(key);
        out.open_map();
        out.key("units");
        out.uint(tally.units);
        out.key("bytes");
        out.uint(tally.bytes);
        out.close_map();
    }
    out.close_map();
}

/// The flow's observation CONTEXT: what the handshake it watched
/// negotiated, as of the end of the flow.
///
/// A consumer re-read the `InitAck` tree for these, which is a second decode
/// of a negotiation the session already folded — and folded correctly, which
/// the re-read need not: every capability starts TRUE and is ANDed down per
/// Init, so reading one before both Inits were seen reads the identity element
/// of an `&=`. That is why `lowlatency`, `compression` and `qos` are `null`
/// until `negotiated` is `true` rather than a `true` nobody agreed to.
///
/// `negotiated` is the session's own answer to "was the Init pair seen", and it
/// is NOT `phase`: the phase is where the session is, and a `Close` moves it to
/// `closed` from any state. A flow that begins at its `Close`, or joined after
/// the handshake and ended in one, is `closed` with `negotiated: false` and
/// three `null` capabilities; a session whose Inits were seen keeps the answer
/// they gave through its `Open` and its `Close`.
///
/// `sn_mask` is the ring the SN verdicts on this flow were judged at, `null`
/// until an `InitAck` was observed or, on a multicast group, until a sender's
/// `Join` was: the ring that `Join` states, its defaults when its S flag is
/// clear. `null` is then why every `sn.verdict` on the flow is
/// `without_resolution`. A flow carrying two senders whose `Join`s state
/// different rings reads `null` here and judges each sender's frames on its own
/// ring ([`wz_session_core::passive::FlowContext::sn_mask_of`]). ⚠ It can reach
/// `2^63 - 1`, past what an IEEE double holds exactly: read it as an integer.
///
/// `version` is the protocol version the handshake announced, the acceptor's
/// when an `InitAck` was observed and the initiator's until then, `null` when
/// no Init was. It was in the `Init` row's tree and nowhere a row of any other
/// message could read it, so a header drawn from the flow's context had to go
/// back to that row. See [`wz_session_core::passive::FlowContext::version`] for
/// why the acceptor's word is preferred.
#[cfg(test)]
pub(crate) fn push_context(
    context: &wz_session_core::passive::FlowContext,
    compression: &ParameterGrounds,
    out: &mut String,
) {
    JsonOut::members_onto(out, |out| write_context(context, compression, out));
}

/// [`push_context`]'s member, written through any [`DocOut`].
pub(crate) fn write_context<W: DocOut>(
    context: &wz_session_core::passive::FlowContext,
    compression: &ParameterGrounds,
    out: &mut W,
) {
    out.key("context");
    out.open_map();
    out.key("phase");
    out.text(phase_word(context.phase).name());
    out.key("negotiated");
    out.bool(context.negotiated());
    out.key("lowlatency");
    out.opt_bool(context.lowlatency());
    out.key("compression");
    out.opt_bool(context.compression());
    out.key("qos");
    out.opt_bool(context.qos());
    out.key("patch");
    out.opt_uint(context.patch.map(u64::from));
    out.key("sn_mask");
    out.opt_uint(context.sn_mask());
    out.key("batch_size");
    out.opt_uint(context.batch_size().map(u64::from));
    out.key("version");
    out.opt_uint(context.version.map(u64::from));
    write_shm(&context.shm, out);
    push_parameters(context, compression, out);
    out.close_map();
}

/// Revision 74 — the context's `shm`: what the session's handshake said about
/// shared memory, message by message
/// ([`wz_session_core::passive::ShmHandshake`]).
///
/// ```text
/// "shm":{"init_syn":true,"init_ack":true,"open_syn":"zbuf",
///        "open_ack":"zbuf","established":true}
/// ```
///
/// `init_syn` and `init_ack` say whether that Init carried a `Shm` extension,
/// `null` until it was read. `open_syn` and `open_ack` say how that Open's was
/// encoded, a word of [`ShmExtWord`], `absent` when it carried none and `null`
/// until it was read: release 1.9.0 writes `z64` there and the pinned release
/// `zbuf`. `established` is `true` when both Opens carried it in one encoding,
/// `false` when a message of the exchange carried none or the two encodings
/// differ, and `null` while the messages read leave it open.
fn write_shm<W: DocOut>(shm: &wz_session_core::passive::ShmHandshake, out: &mut W) {
    out.key("shm");
    out.open_map();
    out.key("init_syn");
    out.opt_bool(shm.init_syn);
    out.key("init_ack");
    out.opt_bool(shm.init_ack);
    for (key, open) in [("open_syn", shm.open_syn), ("open_ack", shm.open_ack)] {
        out.key(key);
        out.opt_text(open.map(|e| ShmExtWord::of(e).name()));
    }
    out.key("established");
    out.opt_bool(shm.established());
    out.close_map();
}

/// The word an Open's `Shm` extension is written as: how it was encoded, or
/// `absent`. The closed set of `open_syn` and `open_ack` (revision 74).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShmExtWord {
    Absent,
    Unit,
    Z64,
    ZBuf,
    Reserved,
}

impl ShmExtWord {
    fn of(encoding: Option<wz_session_core::passive::ShmExtEncoding>) -> Self {
        use wz_session_core::passive::ShmExtEncoding;
        match encoding {
            None => ShmExtWord::Absent,
            Some(ShmExtEncoding::Unit) => ShmExtWord::Unit,
            Some(ShmExtEncoding::Z64) => ShmExtWord::Z64,
            Some(ShmExtEncoding::ZBuf) => ShmExtWord::ZBuf,
            Some(ShmExtEncoding::Reserved) => ShmExtWord::Reserved,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            ShmExtWord::Absent => "absent",
            ShmExtWord::Unit => "unit",
            ShmExtWord::Z64 => "z64",
            ShmExtWord::ZBuf => "zbuf",
            ShmExtWord::Reserved => "reserved",
        }
    }

    /// Every word, sorted, from an exhaustive walk: what the vocabulary gate
    /// holds `open_syn` and `open_ack` to.
    #[cfg(test)]
    pub(crate) fn names() -> Vec<&'static str> {
        use wz_session_core::passive::ShmExtEncoding;
        let mut words: Vec<&'static str> = [
            None,
            Some(ShmExtEncoding::Unit),
            Some(ShmExtEncoding::Z64),
            Some(ShmExtEncoding::ZBuf),
            Some(ShmExtEncoding::Reserved),
        ]
        .into_iter()
        .map(|e| ShmExtWord::of(e).name())
        .collect();
        words.sort_unstable();
        words
    }
}

/// What the bytes of a session say about its parameters beside what its
/// handshake stated, which the session holds beside its context and not in it:
/// the compression reading and the two directions' evidence it rests on
/// ([`wz_session_core::passive::PassiveSession::batch_header_evidence`]), and
/// the floors under the batch size and the SN ring
/// ([`wz_session_core::passive::PassiveSession::batch_size_floor`]).
pub(crate) struct ParameterGrounds {
    pub(crate) reading: wz_session_core::passive::Reading<bool>,
    pub(crate) evidence: [wz_session_core::passive::BatchHeaderEvidence; 2],
    pub(crate) batch_size: wz_session_core::passive::FloorReading,
    pub(crate) sn_mask: wz_session_core::passive::FloorReading,
}

impl ParameterGrounds {
    pub(crate) fn of(session: &wz_session_core::passive::PassiveSession) -> Self {
        Self {
            reading: session.compression_reading(),
            evidence: [Direction::A, Direction::B].map(|d| session.batch_header_evidence(d)),
            batch_size: session.batch_size_floor(),
            sn_mask: session.sn_mask_floor(),
        }
    }

    /// What a context alone says, with no bytes read for it: what its
    /// handshake stated, or nothing.
    #[cfg(test)]
    pub(crate) fn of_context(context: &wz_session_core::passive::FlowContext) -> Self {
        use wz_session_core::passive::FloorReading;
        let evidence = [wz_session_core::passive::BatchHeaderEvidence::default(); 2];
        Self {
            reading: context.compression_reading(evidence),
            evidence,
            batch_size: FloorReading::of(context.batch_size().map(u64::from), None),
            sn_mask: FloorReading::of(context.sn_mask(), None),
        }
    }
}

/// Revision 45 — `parameters`: every negotiated parameter of the session as
/// `{"value": ..., "basis": ...}`, the value beside the grounds it is known on
/// ([`BasisWord`]).
///
/// The flat keys beside it say what the handshake said and `null` otherwise,
/// which cannot tell "the capture holds no handshake and the bytes showed it"
/// from "nothing says it". A capture that joined a compressed session after
/// its handshake reads its batches headed (`halves[].batch_header`
/// `inferred`), and the flat `compression` stays `null` there. So each
/// parameter is written again here with its basis, and a consumer reads one
/// rule for all of them:
///
/// * `compression` — `"lz4"`, `"off"` or `null`, from
///   [`wz_session_core::passive::FlowContext::compression_reading`]: `stated`
///   by the Init pair; `inferred` from the bytes where the capture holds no
///   Init; `conflicting` where the two directions' bytes read differently;
///   `absent` otherwise. `evidence` is written exactly when the basis is
///   `inferred` or `conflicting`, the two the bytes decided, and is `null`
///   under `stated` and `absent`: per direction, `headed_units` and `plain_units`
///   (units that read whole in only one of the two readings) and
///   `headed_resyncs` and `plain_resyncs` (framings found again on a chain of
///   boundaries all in one reading).
/// * `lowlatency`, `qos` (booleans), `patch`, `sn_mask`, `batch_size` and
///   `version` (integers): `stated` or `absent`. Nothing reads them from the
///   bytes of a capture without the handshake today; `patch` and `version`
///   are carried by no message after the Init pair at all.
///
/// The integers follow the integer rule: a bare number up to 2^53 - 1 and a
/// string of the same digits above it, which `sn_mask` can reach.
fn push_parameters<W: DocOut>(
    context: &wz_session_core::passive::FlowContext,
    compression: &ParameterGrounds,
    out: &mut W,
) {
    use wz_session_core::passive::Reading;
    out.key("parameters");
    out.open_map();
    push_compression(compression, out);
    let flag = |name: &str, reading: Reading<bool>, out: &mut W| {
        out.key(name);
        out.open_map();
        out.key("value");
        out.opt_bool(reading.value);
        push_basis(reading.basis, out);
        out.close_map();
    };
    flag("lowlatency", Reading::stated(context.lowlatency()), out);
    flag("qos", Reading::stated(context.qos()), out);
    let number = |name: &str, reading: Reading<u64>, out: &mut W| {
        out.key(name);
        out.open_map();
        out.key("value");
        match reading.value {
            Some(v) => out.uint_exact(v),
            None => out.null(),
        }
        push_basis(reading.basis, out);
        out.close_map();
    };
    number("patch", Reading::stated(context.patch.map(u64::from)), out);
    floored("sn_mask", compression.sn_mask, out);
    floored("batch_size", compression.batch_size, out);
    number(
        "version",
        Reading::stated(context.version.map(u64::from)),
        out,
    );
    out.close_map();
}

/// Revision 47 — an entry of [`push_parameters`] the bytes bound from below:
/// `{"value", "basis"}` as the others, and
///
/// * `at_least` where `basis` is `absent`: the bytes show the value is no less
///   than this, which is not the value. For `batch_size` it is the longest unit
///   either direction sent; for `sn_mask` the narrowest ring a session can
///   negotiate (127, 16383, 268435455 or 2^63 - 1) that holds the largest SN
///   sent, and not written where that is the narrowest of the four, which
///   every session holds at least. It follows the integer rule as `value`
///   does, so an `sn_mask` past 2^53 is a string;
/// * `evidence` where `basis` is `conflicting`: `{"stated", "at_least"}`, the
///   handshake's value and the floor the bytes put above it, and `value` is
///   `null` since neither is taken.
///
/// Under `stated` neither key is written: the handshake's value is exact.
fn floored<W: DocOut>(name: &str, reading: wz_session_core::passive::FloorReading, out: &mut W) {
    use wz_session_core::passive::Basis;
    let integer = |v: Option<u64>, out: &mut W| match v {
        Some(v) => out.uint_exact(v),
        None => out.null(),
    };
    out.key(name);
    out.open_map();
    out.key("value");
    integer(reading.value, out);
    push_basis(reading.basis, out);
    match reading.basis {
        Basis::Absent if reading.at_least.is_some() => {
            out.key("at_least");
            integer(reading.at_least, out);
        }
        Basis::Conflicting => {
            out.key("evidence");
            out.open_map();
            out.key("stated");
            integer(reading.stated, out);
            out.key("at_least");
            integer(reading.at_least, out);
            out.close_map();
        }
        _ => {}
    }
    out.close_map();
}

/// The `compression` entry of [`push_parameters`], from the session's reading
/// and its two directions' evidence (`a` then `b`). The four counts are
/// counts of units this library read, which the integer rule leaves bare.
fn push_compression<W: DocOut>(grounds: &ParameterGrounds, out: &mut W) {
    use wz_session_core::passive::Basis;
    out.key("compression");
    out.open_map();
    out.key("value");
    out.opt_text(
        grounds
            .reading
            .value
            .map(|lz4| if lz4 { "lz4" } else { "off" }),
    );
    push_basis(grounds.reading.basis, out);
    out.key("evidence");
    if !matches!(grounds.reading.basis, Basis::Inferred | Basis::Conflicting) {
        out.null();
        out.close_map();
        return;
    }
    out.open_map();
    out.key("halves");
    out.open_array();
    for (direction, e) in [Direction::A, Direction::B].iter().zip(grounds.evidence) {
        out.open_map();
        out.key("direction");
        out.text(dir_name(*direction));
        out.key("headed_units");
        out.uint(e.headed_units);
        out.key("plain_units");
        out.uint(e.plain_units);
        out.key("headed_resyncs");
        out.uint(e.headed_resyncs);
        out.key("plain_resyncs");
        out.uint(e.plain_resyncs);
        out.close_map();
    }
    out.close_array();
    out.close_map();
    out.close_map();
}

fn push_basis<W: DocOut>(basis: wz_session_core::passive::Basis, out: &mut W) {
    out.key("basis");
    out.text(BasisWord::of(basis).name());
}

/// Revision 45 — the word a parameter's `basis` carries
/// ([`wz_session_core::passive::Basis`]).
#[derive(Clone, Copy)]
pub(crate) enum BasisWord {
    Stated,
    Inferred,
    Conflicting,
    Absent,
}

impl BasisWord {
    pub(crate) fn of(basis: wz_session_core::passive::Basis) -> Self {
        use wz_session_core::passive::Basis;
        match basis {
            Basis::Stated => Self::Stated,
            Basis::Inferred => Self::Inferred,
            Basis::Conflicting => Self::Conflicting,
            Basis::Absent => Self::Absent,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Stated => "stated",
            Self::Inferred => "inferred",
            Self::Conflicting => "conflicting",
            Self::Absent => "absent",
        }
    }

    /// Every word, sorted: what the field document's family is held to.
    #[cfg(test)]
    pub(crate) fn names() -> Vec<&'static str> {
        use wz_session_core::passive::Basis;
        let mut words: Vec<&'static str> = [
            Basis::Stated,
            Basis::Inferred,
            Basis::Conflicting,
            Basis::Absent,
        ]
        .into_iter()
        .map(|b| Self::of(b).name())
        .collect();
        words.sort_unstable();
        words
    }
}

/// R3054 — the flow's two DIRECTIONS, each with what its sender has been seen
/// to do, beside [`push_context`]'s negotiated parameters.
///
/// The context says what the handshake settled for the session. A reader asking
/// whether a direction has gone quiet, and how it stopped, needs facts about
/// each SENDER, and a negotiated value cannot say either: so the unit here is
/// the direction, exactly as the rows' `direction` is, and the two entries come
/// in the order `a` then `b`.
///
/// * `lease_ms` — the lease that direction's sender announced in its own
///   `Open`, in milliseconds; `null` until that `Open` was read. It judges THIS
///   direction going quiet.
/// * `last_seen_ts_ns` — the capture instant of the last message record that
///   direction produced, in the unit and on the clock a drained record's
///   `ts_ns` uses; `null` when nothing was read with a clock, which is a
///   different fact from `0`.
/// * `close_seen` — whether that direction carried a `Close`.
/// * `initial_sn` — the ring origin that direction's sender announced in its
///   `Open`; `null` until that `Open` was read. `initial_sn_derivation` —
///   `derived` when it is zenoh's derivation over the two zids, the sender's
///   first, on the session's ring, `not_derived` when it is not, `null` when
///   either zid or the ring is unknown.
/// * `fin_seen`, `rst_seen` — whether a TCP FIN or RST was observed on that
///   direction; `null` on a flow that is not TCP, where the flag does not
///   exist, and never `false` for a flag that could not have been looked for.
///
/// Every cell is an OBSERVATION. Whether a direction has expired is an
/// arithmetic the reader does on `lease_ms`, `last_seen_ts_ns` and its own
/// clock, and none of it is decided here. The two instants-and-leases follow
/// the integer rule: a bare number up to 2^53 - 1 and a string of the same
/// digits above it, and `last_seen_ts_ns` is past that on a real clock.
fn push_halves<W: DocOut>(a: &crate::HalfObservation, b: &crate::HalfObservation, out: &mut W) {
    out.key("halves");
    out.open_array();
    for (direction, half) in [(Direction::A, a), (Direction::B, b)] {
        out.open_map();
        out.key("direction");
        out.text(dir_name(direction));
        out.key("lease_ms");
        match half.lease_ms {
            Some(ms) => out.uint_exact(ms),
            None => out.null(),
        }
        out.key("last_seen_ts_ns");
        match half.last_seen_ns {
            Some(ns) => out.uint_exact(ns),
            None => out.null(),
        }
        out.key("close_seen");
        out.bool(half.close_seen);
        out.key("fin_seen");
        out.opt_bool(half.fin_seen);
        out.key("rst_seen");
        out.opt_bool(half.rst_seen);
        out.key("batch_header");
        out.text(BatchHeaderWord::of(half.batch_header).name());
        // Revision 70 — the origin the direction's `Open` announced, a wire
        // sequence number (the integer door), and whether it is zenoh's
        // derivation over the two zids.
        out.key("initial_sn");
        match half.initial_sn {
            Some(sn) => out.uint_exact(sn),
            None => out.null(),
        }
        out.key("initial_sn_derivation");
        out.opt_text(
            half.initial_sn_derivation
                .map(|derivation| DerivationWord::of(derivation).name()),
        );
        // Revision 45 — the direction's own parameter, in `push_parameters`'
        // shape: the lease its `Open` stated, or nothing.
        let lease = wz_session_core::passive::Reading::stated(half.lease_ms);
        out.key("parameters");
        out.open_map();
        out.key("lease_ms");
        out.open_map();
        out.key("value");
        match lease.value {
            Some(ms) => out.uint_exact(ms),
            None => out.null(),
        }
        push_basis(lease.basis, out);
        out.close_map();
        out.close_map();
        out.close_map();
    }
    out.close_array();
}

/// Revision 70 — the word a half's `initial_sn_derivation` carries: whether
/// the origin that direction's `Open` announced is zenoh's derivation over the
/// session's two zids (`derived`) or not (`not_derived`).
///
/// An observation about the sender and not a fault: zenoh derives the origin,
/// zenoh-pico draws it, and a constant is legal on the wire.
#[derive(Clone, Copy)]
pub(crate) enum DerivationWord {
    Derived,
    NotDerived,
}

impl DerivationWord {
    pub(crate) fn of(derivation: wz_session_core::passive::InitialSnDerivation) -> Self {
        use wz_session_core::passive::InitialSnDerivation;
        match derivation {
            InitialSnDerivation::Derived => Self::Derived,
            InitialSnDerivation::NotDerived => Self::NotDerived,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Derived => "derived",
            Self::NotDerived => "not_derived",
        }
    }

    /// Every word, sorted: what the field document's family is held to.
    #[cfg(test)]
    pub(crate) fn names() -> Vec<&'static str> {
        let mut words: Vec<&'static str> = [
            wz_session_core::passive::InitialSnDerivation::Derived,
            wz_session_core::passive::InitialSnDerivation::NotDerived,
        ]
        .into_iter()
        .map(|d| Self::of(d).name())
        .collect();
        words.sort_unstable();
        words
    }
}

/// Revision 44 — the word a half's `batch_header` carries: whether the
/// direction's batches open with a `BatchHeader`, and on what grounds
/// ([`wz_session_core::passive::BatchHeader`]): `absent`, `negotiated` by the
/// Init pair, or `inferred` from the bytes of a capture that holds no Init.
#[derive(Clone, Copy)]
pub(crate) enum BatchHeaderWord {
    Absent,
    Negotiated,
    Inferred,
}

impl BatchHeaderWord {
    pub(crate) fn of(header: wz_session_core::passive::BatchHeader) -> Self {
        use wz_session_core::passive::BatchHeader;
        match header {
            BatchHeader::Absent => Self::Absent,
            BatchHeader::Negotiated => Self::Negotiated,
            BatchHeader::Inferred => Self::Inferred,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Negotiated => "negotiated",
            Self::Inferred => "inferred",
        }
    }

    /// Every word, sorted: what the field document's family is held to.
    #[cfg(test)]
    pub(crate) fn names() -> Vec<&'static str> {
        use wz_session_core::passive::BatchHeader;
        let mut words: Vec<&'static str> = [
            BatchHeader::Absent,
            BatchHeader::Negotiated,
            BatchHeader::Inferred,
        ]
        .into_iter()
        .map(|h| Self::of(h).name())
        .collect();
        words.sort_unstable();
        words
    }
}

/// The word `context.phase` carries, one per `SessionPhase` variant.
///
/// `pub(crate)` for the session table, whose `phase` cell is the same word: one
/// walk for one vocabulary.
#[derive(Clone, Copy)]
pub(crate) enum PhaseWord {
    Closed,
    Established,
    HalfInit,
    InitComplete,
    Unseen,
}

pub(crate) fn phase_word(phase: wz_session_core::passive::SessionPhase) -> PhaseWord {
    use wz_session_core::passive::SessionPhase;
    match phase {
        SessionPhase::Unseen => PhaseWord::Unseen,
        SessionPhase::HalfInit => PhaseWord::HalfInit,
        SessionPhase::InitComplete => PhaseWord::InitComplete,
        SessionPhase::Established => PhaseWord::Established,
        SessionPhase::Closed => PhaseWord::Closed,
    }
}

impl PhaseWord {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Established => "established",
            Self::HalfInit => "half_init",
            Self::InitComplete => "init_complete",
            Self::Unseen => "unseen",
        }
    }

    #[cfg(test)]
    fn next(self) -> Option<Self> {
        Some(match self {
            Self::Closed => Self::Established,
            Self::Established => Self::HalfInit,
            Self::HalfInit => Self::InitComplete,
            Self::InitComplete => Self::Unseen,
            Self::Unseen => return None,
        })
    }

    #[cfg(test)]
    pub(crate) fn names() -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut cur = Some(Self::Closed);
        while let Some(v) = cur {
            out.push(v.name());
            cur = v.next();
        }
        out
    }
}

fn note(
    named: &mut Vec<(usize, &'static str)>,
    count: &mut usize,
    cap: Option<usize>,
    at: usize,
    why: &'static str,
) {
    *count += 1;
    // The COUNT is exact and never approximate; the per-message detail is a
    // listing like any other here and takes the same ceiling.
    if cap.is_none_or(|c| named.len() < c) {
        named.push((at, why));
    }
}

/// Where a stream message begins, through the crate's one accessor.
///
/// R311y900 — the arithmetic and the slice that reads it used to live here,
/// private, and item 406 needed the slice from OUTSIDE the crate: a witness
/// asserting on a foreign implementation's field values cannot go through
/// this renderer's JSON without re-deriving what it is trying to judge. Both
/// moved to [`crate::FlowDissection`] and this file kept the two call sites.
fn message_at(frame: &PassiveFrame) -> usize {
    crate::FlowDissection::message_at(frame)
}

/// R2765 (open debt 788) — what a row producer needs to report selection: the
/// list it is rendering, and the walk that judged it.
///
/// # Why one value and not two arguments
///
/// They are one fact. A verdict map without a list index cannot be looked up
/// in, and a list index without a map has nothing to look up — but as two
/// `Option`s those impossible pairs are representable, and the renderer had to
/// check for them at a point where the only honest response was to say
/// nothing. As one `Option` the impossible pairs do not exist, and the absence
/// means the one thing it should: no selector was given.
///
/// ⚠ AND IT KEPT AN ARITY HONEST. Splitting this into two arguments pushed
/// `push_datagram_flow` past clippy's bound, and the reflex there is an
/// `#[allow]`. The bound was right: the two arguments that broke it were the
/// two that should never have been separate.
#[derive(Clone, Copy)]
struct RowSelection<'a> {
    list: usize,
    judged: &'a RowJudgement,
}

impl<'a> RowSelection<'a> {
    /// Both halves, or neither.
    ///
    /// The list is an `Option` at the CALLER because a flow this document
    /// renders may have no list index to resolve — the header's own note on
    /// which lists it shows. Such a flow's rows cannot be looked up, so the
    /// honest answer is the same one a document with no selector gives, and
    /// this is the one place that decision is made.
    fn of(judged: Option<&'a RowJudgement>, list: Option<usize>) -> Option<Self> {
        Some(Self {
            list: list?,
            judged: judged?,
        })
    }
}

/// Everything a row producer writes about a row BESIDES its walk:
/// the selector's verdict and the record coordinates.
///
/// One value, for the reason [`RowSelection`] is one value: a producer's
/// arguments were at clippy's bound, and each thing that joins a row to
/// something outside this document is the same kind of input. `list_id` is the
/// flow's own list; `scouting_list_id` is its scouting list, which only a
/// datagram flow has.
///
/// `D` is what a row of the document's encoding is held as ([`RowSink`]).
struct RowTags<'a, D> {
    selection: Option<RowSelection<'a>>,
    list_id: Option<u64>,
    /// The number this document gives the flow's list, printed on the flow
    /// object as `list_id` and what a selector's `flow` term compares: the
    /// caller's numbering where it numbers lists, the list's position where it
    /// does not. `None` only for a flow with no list.
    flow_id: Option<u64>,
    scouting_list_id: Option<u64>,
    /// The caller's row numbering and the position of THIS flow's list
    /// in it, so a row can ask what sequence number the handle gave it. `None`
    /// for a document whose caller numbers no rows.
    numbering: Option<RowNumbering<'a>>,
    /// The cursor: a row whose sequence number is at or below it is
    /// passed over, and every other row is written. `None` writes them all.
    after_seq: Option<u64>,
    /// The last sequence number this document covers: a row numbered above it is
    /// neither written nor walked, and the next call asks from here. For a document
    /// that is not windowed it is the highest number the handle has issued, so no
    /// row is above it. `None` for a document with no cursor.
    through_seq: Option<u64>,
    /// Told after each row written how far the walk has got, and able to stop it.
    /// `None` for a document nobody is watching.
    progress: Option<&'a crate::Progress<'a>>,
    /// This flow's list's position in the capture's enumeration of lists,
    /// whatever the caller numbers: what the payload plane keeps a frame's
    /// judgement under, with the row and the record's place in it.
    judged_list: Option<usize>,
    /// What a since-document remembers of the rows it writes, and the earlier
    /// rows it writes again. `None` for a document that remembers nothing.
    sink: Option<&'a RowSink<D>>,
    /// The pairing a `ResponseFinal` row names its request from, and this flow's
    /// list index in it. `None` where the list has no index (a row this document
    /// does not render), which leaves its finals without a `closes` key rather
    /// than guessing.
    closings: Option<RowClosings<'a>>,
    /// Where each request of this flow's list was produced, from the capture's
    /// walk ([`WalkState`]), for the finals that close them; `None` for a
    /// list with no request.
    requests: Option<&'a RequestIndex>,
    /// Whether the rows write their trees ([`Trees`]).
    trees: Trees,
}

// By hand, not derived: a derive would ask `D` to be `Copy`, and `D` is only
// ever behind the reference.
impl<D> Clone for RowTags<'_, D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<D> Copy for RowTags<'_, D> {}

/// The exchange plane's pairing, and the list it is read for.
#[derive(Clone, Copy)]
struct RowClosings<'a> {
    table: &'a crate::exchange::ExchangeTable,
    list: usize,
}

impl<'a> RowClosings<'a> {
    fn of(table: Option<&'a crate::exchange::ExchangeTable>, list: Option<usize>) -> Option<Self> {
        Some(Self {
            table: table?,
            list: list?,
        })
    }
}

/// Where the `Request`s of ONE list stood, as the produced index of their
/// messages, so the row of a `ResponseFinal` can name the sequence number of the
/// request it closed.
///
/// A request and the final that closes it are always in the SAME list (the
/// exchange plane pairs them by list, direction and rid). The plane names a
/// request by its row's key, which IS the row's produced-index
/// ([`crate::payload::RowKey`]), so nothing is kept per request: what is kept,
/// between the calls of a walk that continues, is where the list's held rows
/// begin, below which a request has no row left to name.
#[derive(Clone, Debug, Default)]
pub(crate) struct RequestIndex {
    /// The produced-index of the oldest row the list still holds, as the last
    /// [`Self::forget_before`] was told it.
    first_held: u64,
}

impl RequestIndex {
    /// Forget the requests whose messages are older than `first_held`, the
    /// produced-index of the oldest message the list still holds.
    ///
    /// A request a trim took has no row for a final to name the sequence number
    /// of (`request_seq` reads `null` for it). The front only moves forward.
    fn forget_before(&mut self, first_held: u64) {
        self.first_held = self.first_held.max(first_held);
    }

    /// Where the request that stood at `request` in its list was produced,
    /// while the list still holds it.
    fn produced_of(&self, request: &crate::payload::RowKey) -> Option<u64> {
        let produced = request.produced();
        (produced >= self.first_held).then_some(produced)
    }
}

/// What one row needs to say, on the `carried` entry of each `ResponseFinal` it
/// batches, which request that final closed.
///
/// # Per ENTRY, because a row batches records
///
/// A row is a transport message and `carried` has an entry for each network record
/// it batches, so a `Frame` can hold a reply, a final and another query's request.
/// The pairing is therefore by the record's place in its row (the exchange plane
/// counts them in the order it folds them, which is the order `carried` lists
/// them), and the answer is written on the entry whose `message` is
/// `ResponseFinal`.
///
/// # The key is on EVERY entry, and three answers are told apart
///
/// - **an object with values** — the exchange plane paired this final with a
///   request it saw. `request_kind` is that request's kind in the selector
///   grammar's words, `request_seq` is the `seq` of the row that carried the
///   request (or `null` when the caller numbers no rows or that row is no longer
///   held), and `request_record` is the request's place among that row's batched
///   records.
/// - **an object of nulls** — the final's request is not in this capture: it began
///   mid-query, or its list was trimmed past the request. That is the exchange
///   plane's orphan ([`crate::exchange::ExchangeGaps::orphan_responses`]), said on
///   the entry.
/// - **`null`** — the entry is not a `ResponseFinal`, so there is no request to
///   name. The key is on every entry for the reason `body` is: were it absent from
///   an entry that is not a final, the word of `message` would decide whether the
///   key arrives, which turns `message` into a discriminant in the declared
///   `carries` axis and changes what every consumer was told about it.
///
/// A final or a response inside a REASSEMBLED chain (`above_transport.carried`)
/// is paired the same way since fields revision 52: the exchange plane folds the
/// chain's records at the fragment that completed it, which is the row they are
/// written on, and `request_record` of a request that arrived in a chain is its
/// place in that row's `above_transport.carried`.
#[derive(Clone, Copy)]
struct RowCloses<'a> {
    table: &'a crate::exchange::ExchangeTable,
    row: crate::payload::RowKey,
    /// The requests of the row's list, or `None` for a list that has none.
    requests: Option<&'a RequestIndex>,
    numbering: Option<RowNumbering<'a>>,
}

impl<'a> RowCloses<'a> {
    /// The pairing for the row `frame` is, or `None` where the document has none
    /// for this list.
    fn of<D>(
        tags: &RowTags<'a, D>,
        requests: Option<&'a RequestIndex>,
        frame: &crate::messages::Row<'_>,
    ) -> Option<Self> {
        let RowClosings { table, list } = tags.closings?;
        Some(Self {
            table,
            row: crate::payload::RowKey::of(list, frame),
            requests,
            numbering: tags.numbering,
        })
    }

    /// The value of `closes` for the `ResponseFinal` that is record `record` of
    /// this row.
    fn write_value<W: DocOut>(&self, record: usize, out: &mut W) {
        let Some(closing) = self.table.closing(&self.row, record) else {
            // The orphan: an object, so it is told from an entry that is not a
            // final (`null`), with nothing to name.
            out.open_map();
            for key in [
                "request_kind",
                "request_seq",
                "request_record",
                "completion_ns",
            ] {
                out.key(key);
                out.null();
            }
            out.close_map();
            return;
        };
        self.push_request(closing.kind, &closing.request, closing.request_record, out);
        out.key("completion_ns");
        out.opt_uint(closing.completion_ns);
        out.close_map();
    }

    /// The value of `answers` for the `Response` that is record `record` of
    /// this row.
    fn write_answer<W: DocOut>(&self, record: usize, out: &mut W) {
        let Some(answer) = self.table.answer(&self.row, record) else {
            // The orphan: an object of nulls, told from an entry that is not a
            // response (`null`) and from a first reply with no round trip
            // (`first_reply` true, `round_trip_ns` null).
            out.open_map();
            for key in [
                "request_kind",
                "request_seq",
                "request_record",
                "first_reply",
                "round_trip_ns",
                "since_request_ns",
            ] {
                out.key(key);
                out.null();
            }
            out.close_map();
            return;
        };
        self.push_request(answer.kind, &answer.request, answer.request_record, out);
        out.key("first_reply");
        out.bool(answer.first_reply);
        out.key("round_trip_ns");
        out.opt_uint(answer.round_trip_ns);
        out.key("since_request_ns");
        out.opt_uint(answer.since_request_ns);
        out.close_map();
    }

    /// The opening of a pairing object: the map and the three keys that name
    /// the request, unclosed so the caller adds its own.
    fn push_request<W: DocOut>(
        &self,
        kind: crate::filter::RecordKind,
        request: &crate::payload::RowKey,
        request_record: usize,
        out: &mut W,
    ) {
        let seq = self
            .requests
            .and_then(|requests| requests.produced_of(request))
            .and_then(|produced| {
                let n = self.numbering?;
                n.coordinates.row_seq(n.list?, produced)
            });
        out.open_map();
        out.key("request_kind");
        out.text(kind.word());
        out.key("request_seq");
        out.opt_uint(seq);
        out.key("request_record");
        out.uint(request_record as u64);
    }
}

/// What a since-document keeps of its rows, and which rows it writes AGAIN.
///
/// A row is written once, when the cursor first lets it through, and from then on
/// the consumer holds it. A few kinds of cell in it can read differently at a
/// later state (see [`REVISABLE_ROW_CELLS`]), and a consumer holding the old text
/// has no way to know. So the sink records a digest of every row it writes, and a
/// later document compares: a row at or below the cursor whose digest has moved is
/// written again, whole, under `revised`.
///
/// The digest is of the WHOLE ROW TEXT and not of the cells the list names. That
/// is deliberate and conservative: it cannot miss a cell the list forgot, and a
/// row it reports because of a cell the list does not name is a finding about the
/// list.
///
/// A row whose message bytes a ceiling has since discarded reads `declined` when
/// asked again, and that is not a correction (the row the consumer holds stays
/// true), so such a row has NO digest and is never reported.
///
/// The row's bytes are those of the document's own encoding, and `D` is what a
/// row of that encoding is held as ([`DocOut::Done`]): a memory writes one
/// encoding (see [`FieldsMemory`]), so the digests it compares are of one.
struct RowSink<D> {
    /// `seq` to the row's digest, and the rows that read `declined` as such.
    digests: core::cell::RefCell<crate::digest_column::DigestColumn>,
    /// The earlier rows to write again.
    revised: WrittenAgain,
    /// Those rows as they read now, by `seq`.
    kept: core::cell::RefCell<alloc::collections::BTreeMap<u64, D>>,
}

/// The earlier rows a document writes again, by number.
#[derive(Clone, Default)]
struct WrittenAgain {
    /// The ones whose place is known: a list's walk goes back to the first of
    /// its own and no further.
    rows: alloc::collections::BTreeMap<u64, crate::payload::RowKey>,
    /// The ones that may stand anywhere: every list is walked from its front to
    /// meet them.
    anywhere: alloc::collections::BTreeSet<u64>,
}

impl WrittenAgain {
    /// These rows, each at its place.
    fn of(rows: impl IntoIterator<Item = (u64, crate::payload::RowKey)>) -> Self {
        Self {
            rows: rows.into_iter().collect(),
            anywhere: alloc::collections::BTreeSet::new(),
        }
    }

    /// Whether the row numbered `seq` is one of them.
    fn names(&self, seq: u64) -> bool {
        self.rows.contains_key(&seq) || self.anywhere.contains(&seq)
    }

    /// The produced-index of the first of them the list at `list` holds.
    fn first_of(&self, list: usize) -> Option<u64> {
        self.rows
            .values()
            .filter(|row| row.parts().0 == list)
            .map(crate::payload::RowKey::produced)
            .min()
    }
}

impl<D> RowSink<D> {
    fn new(revised: WrittenAgain) -> Self {
        Self {
            digests: core::cell::RefCell::new(crate::digest_column::DigestColumn::new()),
            revised,
            kept: core::cell::RefCell::new(alloc::collections::BTreeMap::new()),
        }
    }

    /// FNV-1a over the row's bytes: not a security digest, a change detector, and
    /// the same on every build.
    fn digest(row: &[u8]) -> u64 {
        fnv1a(0xcbf2_9ce4_8422_2325, row)
    }

    pub(crate) fn into_parts(
        self,
    ) -> (
        crate::digest_column::DigestColumn,
        alloc::collections::BTreeMap<u64, D>,
    ) {
        (self.digests.into_inner(), self.kept.into_inner())
    }
}

/// What a row producer hands the entries it writes so they can join their
/// pieces and read their frames' verdicts: the declarations that hold the rules,
/// the pieces' state and the payload plane's judgements, and the half the row
/// travelled.
#[derive(Clone, Copy)]
struct E2eRow<'a> {
    declarations: Option<&'a Declarations<'a>>,
    source: E2eSource,
}

/// Which half of its list a row travelled: what names the sender of the pieces
/// it carries. Who sent a frame and when it was taken are the payload plane's
/// to read, where the frame is judged.
#[derive(Clone, Copy, Default)]
struct E2eSource {
    /// The half of the list the row travelled: `true` for the half named
    /// first. With the list it names the sender of an application's pieces,
    /// which a zid the capture may never have seen cannot.
    from_low: Option<bool>,
}

/// How a row producer asks for a row's sequence number.
#[derive(Clone, Copy)]
struct RowNumbering<'a> {
    coordinates: &'a dyn RowCoordinates,
    /// This flow's position in `Dissection::message_lists_with_origin`, or
    /// `None` for a flow that enumeration does not name, whose rows are then
    /// left unnumbered rather than numbered from a guess.
    list: Option<usize>,
}

impl<D> RowTags<'_, D> {
    /// Tell the declarations which list the rows written from here on are of: the
    /// caller's number for the pieces they join (a list this document does not
    /// number is told as one no other is), and the list's position in the
    /// capture for the end-to-end judgements they read.
    fn enter_list(&self, declarations: Option<&Declarations<'_>>) {
        if let Some(declarations) = declarations {
            declarations.enter_list(self.numbering.and_then(|n| n.list).unwrap_or(usize::MAX));
            declarations.enter_judged_list(self.judged_list);
        }
    }

    /// The sequence number of the message at produced-index `produced` of this
    /// flow's cleartext list.
    fn frame_seq(&self, produced: u64) -> Option<u64> {
        let n = self.numbering?;
        n.coordinates.row_seq(n.list?, produced)
    }

    /// The sequence number of the message at produced-index `produced` of
    /// `flow`'s scouting list.
    fn scouting_seq(&self, flow: &crate::link::FlowKey, produced: u64) -> Option<u64> {
        self.numbering?.coordinates.scouting_row_seq(flow, produced)
    }

    /// Is this row at or below the cursor, and so already handed over?
    ///
    /// A row with NO sequence number is never passed over: with a cursor set it
    /// cannot be compared, and writing a row twice is a recoverable answer where
    /// dropping one is not.
    fn passed_by_cursor(&self, seq: Option<u64>) -> bool {
        matches!((self.after_seq, seq), (Some(after), Some(s)) if s <= after)
    }

    /// Is this row past the end of the window the document covers? Such a row is
    /// not written and not walked: the consumer asks for it in the next window.
    ///
    /// A row with NO sequence number is never past it, for the reason
    /// [`Self::passed_by_cursor`] gives: it cannot be compared, and writing a row
    /// a window early is a recoverable answer where dropping one is not.
    fn beyond_window(&self, seq: Option<u64>) -> bool {
        matches!((self.through_seq, seq), (Some(through), Some(s)) if s > through)
    }

    /// One row is about to be written: `false` once whoever watches the walk has
    /// told it to stop, and for every row after.
    fn keep_going(&self) -> bool {
        crate::progress::step(self.progress)
    }

    /// Is this a row the cursor passes that the document writes again, because
    /// its text has moved since the consumer was handed it?
    fn is_revised(&self, seq: Option<u64>) -> bool {
        match (self.sink, seq) {
            (Some(sink), Some(seq)) => sink.revised.names(seq),
            _ => false,
        }
    }

    /// Open-debt item 924, D9 — where the walk of a list may begin: the position
    /// of its first row the cursor does not pass, when nothing before it has to
    /// be visited, or `None` when something does.
    ///
    /// A row the cursor passes is not written, and since every fact a written
    /// row reads of the rows before it is kept by position (the chain identity on
    /// the row, a request in the capture's tables, the packet a row inherits read
    /// back from the rows before it), such rows are not visited either. Three
    /// things still need them visited, and then the walk takes them as before: a
    /// segment rule (its pieces are joined over every row before), a row the
    /// cursor passes that is written again because its text moved, unless its
    /// place is known and the walk goes back to it alone, and a cap (it counts
    /// the rows written before). An end-to-end rule is not among them: the
    /// payload plane judged every frame of the capture, and a row reads its own.
    /// `from` is where the walk would begin without this, and `len` the list's
    /// length.
    ///
    /// A list numbers its rows in order and leaves only its newest unnumbered,
    /// so "passed by the cursor" is false from one position on and the position
    /// is found by halving.
    fn first_unpassed(
        &self,
        first_produced: u64,
        from: usize,
        len: usize,
        cap: Option<usize>,
        declarations: Option<&Declarations<'_>>,
    ) -> Option<usize> {
        let after_seq = self.after_seq?;
        let again = self.sink.map(|sink| &sink.revised);
        if cap.is_some() || again.is_some_and(|again| !again.anywhere.is_empty()) {
            return None;
        }
        let again = again
            .zip(self.numbering.and_then(|n| n.list))
            .and_then(|(again, list)| again.first_of(list));
        let first = first_unpassed_position(
            |produced| self.frame_seq(produced),
            first_produced,
            from,
            len,
            after_seq,
        );
        // Under a segment rule a piece's verdict depends on the pieces before it
        // in its stream: the rows the ledger has joined in order are read back
        // from it (D9), and the walk begins no later than the first row it has
        // not joined, so every row from there is joined in order.
        match declarations.filter(|d| d.has_segment_rules()) {
            None => Some(match again {
                Some(again) => first.min(again.saturating_sub(first_produced) as usize),
                None => first,
            }),
            Some(d) => {
                let list = self.numbering?.list?;
                let joined = d.pieces_frontier(list).saturating_sub(first_produced);
                let again = again.map_or(usize::MAX, |again| {
                    again.saturating_sub(first_produced) as usize
                });
                Some(
                    first
                        .min(again)
                        .min(usize::try_from(joined).unwrap_or(usize::MAX))
                        .max(from),
                )
            }
        }
    }

    /// The row the declarations read the frames' judgements of and join the
    /// pieces of from now on (D9): `frame`, at `produced` of this list, numbered
    /// `seq`, in the packet the payload plane places it at and the one that names
    /// its place in capture order.
    fn at_row(
        &self,
        declarations: Option<&Declarations<'_>>,
        produced: u64,
        (packet, order_packet): (usize, usize),
        frame: &PassiveFrame,
        seq: Option<u64>,
    ) {
        if let Some(d) = declarations.filter(|d| d.has_stateful_rules()) {
            d.at_row(crate::payload_decode::WalkedRow {
                produced,
                packet: Some(packet),
                order_packet,
                observed_at_ns: frame.observed_at_ns,
                seq: self.numbering.map(|_| seq),
            });
        }
    }

    /// The walk of this list joined it in order up to the row `produced` (D9);
    /// a list with no number has no frontier to keep.
    fn judged_up_to(&self, declarations: Option<&Declarations<'_>>, produced: u64) {
        if let (Some(d), Some(list)) = (
            declarations.filter(|d| d.has_segment_rules()),
            self.numbering.and_then(|n| n.list),
        ) {
            d.pieces_walked_up_to(list, produced);
        }
    }

    /// Let the declarations forget what they joined of this list's rows older
    /// than `first_held` (D9), and know that rows of it went by unread when no
    /// walk had joined them.
    fn forget_judged_before(&self, declarations: Option<&Declarations<'_>>, first_held: u64) {
        let Some(d) = declarations.filter(|d| d.has_segment_rules()) else {
            return;
        };
        match self.numbering.and_then(|n| n.list) {
            Some(list) => d.pieces_forget_before(list, first_held),
            None => d.pieces_begin_at(first_held),
        }
    }

    /// Remember a row the document wrote (or wrote again): its digest, or none
    /// when it read `declined`.
    fn record_row(&self, seq: Option<u64>, row: &[u8], declined: bool) {
        if let (Some(sink), Some(seq)) = (self.sink, seq) {
            let digest = (!declined).then(|| RowSink::<D>::digest(row));
            sink.digests.borrow_mut().set(seq, digest);
        }
    }

    /// Keep an earlier row the document writes again, as it reads now.
    fn keep_revised(&self, seq: Option<u64>, row: D) {
        if let (Some(sink), Some(seq)) = (self.sink, seq) {
            sink.kept.borrow_mut().insert(seq, row);
        }
    }
}

impl E2eSource {
    /// The half a row that travelled `direction` came from.
    fn of(direction: Direction) -> Self {
        Self {
            from_low: Some(crate::agg::dir_index(direction) == 0),
        }
    }
}

/// `"list_id":L,"anchor":A,"batch_index":B,` for a row whose list
/// the caller numbered, and nothing for one it did not.
///
/// The three fields are the record's (`list_id`, `anchor`, `batch_index`) with
/// the record's meanings, so a consumer joins on equal values. `anchor` is
/// written even where the row already carries `message_at` or `packet`: it is
/// the record's coordinate, which for a stream is the framing unit's LENGTH
/// PREFIX and not the message's first byte, so it is not the same number.
///
/// And `"seq":S,` after them when the caller also numbers rows. It is
/// written LAST so the text up to `batch_index` is what it has been since
/// revision 15, and it is a SEPARATE key from the three because it is not part
/// of the join: a row and its record still meet on the same four values.
/// The number a document gives the list at `list`: the caller's, where the
/// caller numbers lists (a live handle), and otherwise the list's position,
/// which is what the census planes hand a row as its `flow`.
fn flow_number(coordinates: Option<&dyn RowCoordinates>, list: Option<usize>) -> Option<u64> {
    let list = list?;
    match coordinates {
        Some(c) => c.list_id(list),
        None => Some(list as u64),
    }
}

/// The flow object's `list_id`: the number a selector's `flow` term names it
/// by, and the one its rows carry as `list_id` where they carry coordinates.
fn push_flow_number<W: DocOut>(flow_id: Option<u64>, out: &mut W) {
    if let Some(id) = flow_id {
        out.key("list_id");
        out.uint(id);
    }
}

fn push_coordinates<W: DocOut>(
    list_id: Option<u64>,
    anchor: u64,
    batch_index: u64,
    seq: Option<u64>,
    out: &mut W,
) {
    if let Some(list_id) = list_id {
        out.key("list_id");
        out.uint(list_id);
        out.key("anchor");
        out.uint(anchor);
        out.key("batch_index");
        out.uint(batch_index);
        if let Some(seq) = seq {
            out.key("seq");
            out.uint(seq);
        }
    }
}

/// R2765 (open debt 788) — what a selector said about ONE row, or nothing at
/// all on a document that was not given one.
///
/// # Four answers, and none of them is a nullable version of another
///
/// The consumer's own rule for its half-rows is that "we could not tell" and
/// "there is nothing to tell" must not render alike, and the same rule applies
/// coming the other way. So:
///
/// - **absent key** — no selector was given. The document says nothing about
///   selection and a reader must not infer a verdict from silence.
/// - **`"yes"` / `"no"`** — the fold decided, from records that were judged.
/// - **`"undecided"`** — records were judged and the capture does not carry
///   what deciding needs.
/// - **`"unjudged"`** — this row carried no record a selector can speak of: an
///   `Init`, `Open`, `Close`, `KeepAlive`, `Declare` or `Interest`, a
///   `ResponseFinal` whose request the capture never held, a frame whose batch
///   it could not read. Rendering that as `"undecided"` would claim a question
///   was asked here. (A `Request`, a `ResponseFinal` that has its request, a
///   `Push` carrying a del and a `Reply` carrying one are NOT in this list:
///   [`RowJudgement`] says which plane judges each.)
///
/// ⚠ THE LAST TWO ARE THE POINT. Folding them into one null is what lets a
/// reader mistake a gap in the capture for a measured exclusion, which is the
/// failure this axis was asked for in the first place.
fn push_selected<W: DocOut>(
    selection: Option<RowSelection<'_>>,
    frame: &crate::messages::Row<'_>,
    out: &mut W,
) {
    let Some(RowSelection { list, judged }) = selection else {
        return;
    };
    row_verdict_of(judged, list, frame).push(out);
}

/// What a selector said about the ROWS of a capture, read off the two planes
/// that judge a row's records.
///
/// # Why a row needs two planes, and which record belongs to which
///
/// The row verdict was first a by-product of the payload plane's walk, and that
/// plane sees only records that carry bytes to inspect. So a `Request` whose body
/// is a `Query`, a `Push` carrying a `Del`, and a `ResponseFinal` were never
/// visited, and the word `unjudged`, which means "this row carries no record the
/// selector speaks of", was written on rows whose kind the selector grammar
/// names. A consumer counting `kind == query` got zero `yes` rows from a capture
/// the exchange plane counted seven queries in.
///
/// The fix is not a second classification. A record is judged by the plane
/// whose UNIT it is, and the other plane reads that answer:
///
/// - a `Push`, and a `Response` carrying a `Reply` or an `Err`, are judged as
///   RECORDS by [`crate::payload`], with or without a payload. `kind` is their
///   own: `put`, `del`, `reply`, `err`. A reply carrying a put is `reply`, as
///   the grammar has it everywhere (`kind == reply and bytes > 0` picks its
///   payload).
/// - a `Request` and the `ResponseFinal` that closes it are one EXCHANGE, judged
///   once by [`crate::exchange`] at the close. Both rows carry that verdict, so a
///   `ResponseFinal`, which names no kind and no keyexpr itself, follows the
///   exchange it terminates for every selector, and the outcome terms
///   (`replies`, `closed`, `completion`) decide on the rows where an outcome
///   exists.
///
/// Both planes classify with `crate::agg::classify` and judge with the same
/// compiled filter, so no row is asked a different question by one door than by
/// the other.
///
/// Every other row (`Init`, `Open`, `Close`, `KeepAlive`, `Declare`,
/// `Interest`, a `ResponseFinal` whose request the capture never carried) has no
/// verdict in either plane and reads `unjudged`.
///
/// # A selector that is AMBIGUOUS in this capture judges no row
///
/// A `zid` prefix that begins two or more of the capture's zids has no
/// meaning here, and `no` from it would be false: the reader may have meant
/// either node. So the walk is not made, every row reads `unjudged`, and the
/// refusal travels with the verdict (`ambiguities`) for the document to write. `unjudged` and not `undecided` because the second says the
/// capture lacked a fact a decision needed, and the fact missing here is the
/// reader's: which node they meant.
pub(crate) struct RowJudgement {
    /// What the two planes made of the selector, or `None` when it was
    /// ambiguous in this capture and no walk was made. One value and not two
    /// `Option`s: the planes are judged together or not at all.
    walk: Option<PlaneVerdicts>,
    /// The `zid` terms that began more than one of the capture's zids. Empty
    /// exactly when `walk` is `Some`.
    ambiguities: Vec<crate::filter::ZidAmbiguity>,
}

/// The three planes' verdicts, over one selector, over one capture: the two
/// census planes that judge records, and the row plane that judges what they
/// leave ([`crate::row_plane`]).
struct PlaneVerdicts {
    payloads: crate::payload::PayloadCensus,
    exchanges: crate::exchange::ExchangeTable,
    rows: crate::row_plane::RowPlane,
}

impl RowJudgement {
    fn of(
        d: &crate::Dissection,
        filter: &crate::filter::Filter,
        grouping: &crate::node::SessionGrouping,
        map: Option<&crate::payload::formats::FormatMap<'_>>,
    ) -> Self {
        let resolved = grouping.resolve(filter);
        if resolved.is_ambiguous() {
            return Self {
                walk: None,
                ambiguities: resolved.into_ambiguities(),
            };
        }
        let exchanges = crate::exchange::exchanges_grouped(d, filter, grouping);
        let rows = crate::row_plane::RowPlane::of(d, resolved.filter(), grouping, &exchanges);
        Self {
            walk: Some(PlaneVerdicts {
                payloads: crate::payload::payloads_read_by(d, filter, grouping, map),
                exchanges,
                rows,
            }),
            ambiguities: Vec::new(),
        }
    }

    /// The `zid` terms that began more than one of the capture's zids: empty
    /// for a selector that was judged.
    pub(crate) fn ambiguities(&self) -> &[crate::filter::ZidAmbiguity] {
        &self.ambiguities
    }

    /// The exchange plane this selector's walk made, or `None` when it was
    /// ambiguous and no walk was made. Its record of which request each final
    /// closed is the same for every selector.
    pub(crate) fn exchanges(&self) -> Option<&crate::exchange::ExchangeTable> {
        self.walk.as_ref().map(|w| &w.exchanges)
    }

    /// The word for the row `key`: `unjudged` when no walk was made.
    pub(crate) fn verdict(&self, key: &crate::payload::RowKey) -> RowVerdict {
        RowVerdict::of_folded(self.folded(key))
    }

    /// The row's answer folded over the records any plane judged on it, or
    /// `None` when none judged one or no walk was made.
    fn folded(&self, key: &crate::payload::RowKey) -> Option<crate::filter::Truth> {
        let PlaneVerdicts {
            payloads,
            exchanges,
            rows,
        } = self.walk.as_ref()?;
        PlaneReadings {
            payloads,
            exchanges,
            open_exchanges: None,
            rows,
        }
        .folded(key)
    }
}

/// The planes that judge a row, read in place: the ONE list of which planes
/// speak of a row, for a judgement made by one walk ([`RowJudgement`]) and for
/// one kept between calls ([`crate::selection_json`]'s selection fold).
pub(crate) struct PlaneReadings<'p> {
    pub(crate) payloads: &'p crate::payload::PayloadCensus,
    /// The exchanges the walk closed (or displaced).
    pub(crate) exchanges: &'p crate::exchange::ExchangeTable,
    /// The exchanges still open, judged as unclosed, when they are held apart
    /// from the closed ones ([`crate::exchange::ExchangeFold::open_judged`]);
    /// `None` when `exchanges` already holds them.
    pub(crate) open_exchanges: Option<&'p crate::exchange::ExchangeTable>,
    pub(crate) rows: &'p crate::row_plane::RowPlane,
}

impl PlaneReadings<'_> {
    /// The row's answer folded over the records any plane judged on it, or
    /// `None` when none judged one.
    fn folded(&self, key: &crate::payload::RowKey) -> Option<crate::filter::Truth> {
        fn records(
            row: Option<&crate::payload::RowVerdict>,
        ) -> impl Iterator<Item = crate::filter::Truth> + '_ {
            row.map_or(&[][..], crate::payload::RowVerdict::records)
                .iter()
                .copied()
        }
        crate::payload::fold_records(
            records(self.payloads.row_verdict(key))
                .chain(records(self.exchanges.row_verdict(key)))
                .chain(records(
                    self.open_exchanges.and_then(|open| open.row_verdict(key)),
                ))
                .chain(records(self.rows.row_verdict(key))),
        )
    }

    /// The word for the row `key`.
    pub(crate) fn verdict(&self, key: &crate::payload::RowKey) -> RowVerdict {
        RowVerdict::of_folded(self.folded(key))
    }
}

/// The verdict for ONE row, asked of the planes that judged it.
///
/// Hoisted out of `push_selected` when the verdict-only document arrived, and
/// for the reason that document exists at all: two renderers reading the same
/// map are two places for the mapping from a fold to one of four words to
/// drift, and a row whose word differs between the document with trees and the
/// document without is the one disagreement neither consumer could debug from
/// its own half.
pub(crate) fn row_verdict_of(
    judged: &RowJudgement,
    list: usize,
    frame: &crate::messages::Row<'_>,
) -> RowVerdict {
    judged.verdict(&crate::payload::RowKey::of(list, frame))
}

/// The four words a row's `selected` key carries, as ONE type.
///
/// R2766 wrote them as literals in two places — the arm above and the scouting
/// arm, which writes `unjudged` directly — and declared neither the key nor
/// the set, so a consumer switching on the word had no revision to pin and no
/// `@values` marker to read, against R2175's contract that a closed set a
/// consumer switches on is declared. This enum is the walk the declaration in
/// [`crate::doc_revision::SELECTED_R13`] is held to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowVerdict {
    /// The row's records were judged and at least one matched.
    Yes,
    /// The row's records were judged and none matched.
    No,
    /// Records were judged and the capture does not carry what deciding needs.
    Undecided,
    /// The row carries no record a selector can speak of.
    Unjudged,
}

impl RowVerdict {
    /// The word for a row whose records the planes folded to `folded`: `None`
    /// when no plane judged a record on it. The one mapping from a fold to a
    /// word, for every renderer and every memory that asks.
    pub(crate) const fn of_folded(folded: Option<crate::filter::Truth>) -> Self {
        use crate::filter::Truth;
        match folded {
            Some(Truth::Yes) => Self::Yes,
            Some(Truth::No) => Self::No,
            Some(Truth::Unknown) => Self::Undecided,
            None => Self::Unjudged,
        }
    }

    /// The word as a number in `1..=4`, for a column that holds one a row
    /// ([`crate::word_column`]).
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Yes => 1,
            Self::No => 2,
            Self::Undecided => 3,
            Self::Unjudged => 4,
        }
    }

    /// The word [`Self::code`] numbered.
    pub(crate) const fn of_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Yes),
            2 => Some(Self::No),
            3 => Some(Self::Undecided),
            4 => Some(Self::Unjudged),
            _ => None,
        }
    }

    /// The word this verdict is written as.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::Undecided => "undecided",
            Self::Unjudged => "unjudged",
        }
    }

    /// Every word, by walking the variants — what the declared family is held to.
    pub fn names() -> alloc::vec::Vec<&'static str> {
        [Self::Yes, Self::No, Self::Undecided, Self::Unjudged]
            .into_iter()
            .map(|v| match v {
                // Exhaustive on purpose: a variant added later fails to compile
                // here rather than missing from the declaration.
                Self::Yes | Self::No | Self::Undecided | Self::Unjudged => v.word(),
            })
            .collect()
    }

    fn push<W: DocOut>(self, out: &mut W) {
        out.key("selected");
        out.text(self.word());
    }
}

fn message_name(frame: &PassiveFrame) -> String {
    if let Ok(wz_session_core::inbound::InboundFrame::Network { payload }) = &frame.frame {
        return payload
            .first()
            .and_then(|b| MidSpace::Network.head(b & 0x1f))
            .map_or("Unknown", |m| m.name())
            .to_string();
    }
    framed_name(frame.frame.as_ref().map(|f| f.kind_name()))
}

/// R2629 (open-debt item 744) — the first pass's name for a scouting datagram,
/// on the rule [`message_name`] follows.
fn scouting_name(datagram: &crate::ScoutingDatagram) -> String {
    framed_name(datagram.frame.as_ref().map(|f| f.kind_name()))
}

fn framed_name<E: core::fmt::Debug>(frame: Result<&'static str, &E>) -> String {
    match frame {
        Ok(name) => name.to_string(),
        // A message this reader could NOT decode is named as such rather than
        // omitted: a listing that shows only the successes is the silence this
        // layer exists to end.
        Err(e) => {
            let mut s = String::from("undecodable(");
            let _ = write!(s, "{e:?}");
            s.push(')');
            s
        }
    }
}

/// R2629 (open-debt item 744) — WHICH MID SPACE a row's bytes are read in.
///
/// Two spaces reach this document and they reuse each other's numbers: `0x01`
/// is `Init` on a session and `Scout` on the scouting group. The first pass
/// already decided which list a datagram belongs to, so a row carries that
/// decision here rather than letting the walker or the vocabulary guess it from
/// the byte.
#[derive(Clone, Copy)]
enum MidSpace {
    /// A session message: walked by `dissect_transport_message`, named through
    /// `MessageName::of_transport`.
    Transport,
    /// A bare network message on a negotiated lowlatency session.
    Network,
    /// A scouting datagram: walked by `dissect_scouting_message`, named through
    /// `MessageName::of_scouting`.
    Scouting,
}

/// What the field walker made of a row's bytes: its tree, `None` for a byte that
/// names no message in the row's space, or why it was refused.
type WalkedTree = Result<Option<wz_session_core::dissect::Field>, String>;

/// The records of a message of `whole` bytes joined out of fragments, of which
/// `joined` are held: the tree of each, of the payload that ends the last no more
/// than `reach` keeps.
fn walked_records(
    joined: &[u8],
    whole: usize,
    reach: Option<Reach>,
) -> wz_session_core::dissect::BatchDissection {
    use wz_session_core::dissect::{dissect_batch, dissect_batch_front};
    if let Some(reach) = reach {
        let first = joined.get(..reach.first()).unwrap_or(joined);
        let front = dissect_batch_front(Front::new(first, whole, reach.keep), 0);
        // What halts a front may be the front.
        if front.halt.is_none() {
            return front;
        }
    }
    dissect_batch(joined, 0)
}

impl MidSpace {
    fn of_frame(frame: &PassiveFrame) -> Self {
        if matches!(
            frame.frame,
            Ok(wz_session_core::inbound::InboundFrame::Network { .. })
        ) {
            Self::Network
        } else {
            Self::Transport
        }
    }

    /// Walk one row's message, of which `message` answers at least so many first
    /// bytes as it is asked for and how many there are: its bytes, as far as they
    /// were read, and what was made of them.
    ///
    /// Read as far as `reach` says, and whole where that does not say all that
    /// stands in front of its payload.
    fn read<'b, E>(
        self,
        reach: Option<Reach>,
        message: impl Fn(usize) -> Result<(Cow<'b, [u8]>, usize), E>,
    ) -> Result<(Cow<'b, [u8]>, WalkedTree), E> {
        let first = reach.map_or(usize::MAX, Reach::first);
        let (mut bytes, whole) = message(first)?;
        if let Some(reach) = reach.filter(|_| bytes.len() < whole) {
            if let Some(tree) = self.walk_front(Front::new(&bytes, whole, reach.keep)) {
                return Ok((bytes, Ok(Some(tree))));
            }
            (bytes, _) = message(usize::MAX)?;
        }
        let walked = self.walk(&bytes);
        Ok((bytes, walked))
    }

    /// [`Self::read`] of a message whose bytes are all at hand.
    fn read_from(self, reach: Option<Reach>, message: &[u8]) -> WalkedTree {
        let read: Result<_, core::convert::Infallible> = self.read(reach, |first| {
            let front = message.get(..first).unwrap_or(message);
            Ok((Cow::Borrowed(front), message.len()))
        });
        match read {
            Ok((_, walked)) => walked,
            Err(never) => match never {},
        }
    }

    /// The tree of a message read by its front, or `None` where the front does not
    /// say it.
    fn walk_front(self, message: Front<'_>) -> Option<wz_session_core::dissect::Field> {
        use wz_session_core::dissect::{dissect_network_front, dissect_transport_front};
        match self {
            Self::Transport => dissect_transport_front(message, 0).ok(),
            Self::Network => dissect_network_front(message, 0).ok().flatten(),
            Self::Scouting => None,
        }
    }

    /// Walk `bytes` at base 0 in this space.
    ///
    /// `Ok(None)` is the scouting walker's "not a MID of mine"; the transport
    /// walker has no such answer and names what it does not know `Unknown`.
    /// The error is rendered rather than named: its type is
    /// `sce_forge_runtime`'s and is not re-exported here, and this crate has no
    /// reason to take that dependency on for one message string.
    fn walk(self, bytes: &[u8]) -> WalkedTree {
        fn rendered<E: core::fmt::Debug>(err: E) -> String {
            let mut s = String::new();
            let _ = write!(s, "{err:?}");
            s
        }
        match self {
            Self::Transport => wz_session_core::dissect::dissect_transport_message(bytes, 0)
                .map(Some)
                .map_err(rendered),
            // The reader is `dissect_network_message`, the one function the
            // single-message door also calls, so a lean row and the same bytes
            // handed over with their session's context cannot read apart.
            Self::Network => {
                use wz_session_core::dissect::MessageReadError;
                wz_session_core::dissect::dissect_network_message(bytes, 0).map_err(|err| {
                    match err {
                        // The wording this document has always carried.
                        MessageReadError::TrailingBytes { .. } => {
                            "trailing bytes after a lowlatency network message".to_string()
                        }
                        MessageReadError::Codec(err) => rendered(err),
                        other => rendered(other),
                    }
                })
            }
            Self::Scouting => {
                wz_session_core::dissect::dissect_scouting_message(bytes, 0).map_err(rendered)
            }
        }
    }

    /// The message this space's MID byte names, through the one vocabulary.
    fn head(self, mid: u8) -> Option<wz_session_core::dissect::MessageName> {
        use wz_session_core::dissect::MessageName;
        match self {
            Self::Transport => MessageName::of_transport(mid),
            Self::Network => MessageName::of_network(mid),
            Self::Scouting => MessageName::of_scouting(mid),
        }
    }
}

/// `Unknown` on either side is not a disagreement — neither reader claimed to
/// have named the message — and an undecodable frame has no name to compare.
fn walk_agrees(walked: &str, framed: &str) -> bool {
    walked == "Unknown"
        || framed == "Unknown"
        || framed.starts_with("undecodable(")
        || walked == framed
}

/// The capture's packets, read a second time, in EITHER format.
///
/// Both formats, and that is not a convenience: reading only pcapng would tell a
/// classic `.pcap` holding datagram traffic that its packets could not be
/// re-read — a notice true about the code and false about the file.
///
/// # The same walk the frame door runs, and why that is the repair
///
/// This used to parse the whole file and answer `None` at the first record cut
/// short. A capture that is still being written, or a prefix a consumer hands
/// over at whatever byte a read landed on, ends inside a record at most of the
/// steps it is asked about, and the document then wrote every row without
/// `frame_offset` and `l2` and said `capture_reread: false` — cells the same
/// rows carry a moment later, once the record is whole. The dissection the rows
/// come from had never seen the cut record, so the rows were right and only the
/// second read was over-strict.
///
/// It now walks the container with [`crate::CaptureCursor`], which is the walk
/// [`crate::captured_frame`] answers a packet by number with and the walk that
/// numbers the packets a dissection anchors its messages to. A record cut off at
/// the end of the bytes is not held and is not an error: the packets before it
/// are all here, numbered as the whole file numbers them. A container that is
/// MALFORMED is still refused, as before — a file that is not there yet and a
/// file that is broken are different facts, and the cursor is what tells them
/// apart.
///
/// # Two shapes, one answer
///
/// A document that keeps nothing between calls reads the whole container into
/// memory ([`WholeContainer::of`]). One that keeps its walk reads a packet from the chunk of
/// the container that holds it, from the checkpoint before the chunk
/// ([`RereadResume`]), so what a call costs is the chunks its rows name and not the
/// container, and a window in the middle of a long capture finds its packets as
/// well as the first one does.
struct Reread<'a> {
    packets: RereadPackets<'a>,
    /// What the walk of the container noted.
    notes: &'a ContainerNotes,
    /// The number the container's first packet takes in the rows' numbering:
    /// `0` but for a live handle that went on into a later container of its
    /// capture ([`RowCoordinates::container_first_packet`]). A packet before it is
    /// in an earlier container, which this one cannot read again.
    first_packet: usize,
}

enum RereadPackets<'a> {
    /// Every whole packet, in the order the container holds them, which is
    /// ascending in `index`.
    All(&'a [crate::CapturedFrame<'a>]),
    /// Chunks read on demand.
    Chunked {
        capture: &'a [u8],
        resume: &'a RereadResume,
        /// The chunks read so far in this call, most recent last: the rows of a
        /// document name packets in near-ascending order, so a few chunks cover
        /// them.
        loaded: core::cell::RefCell<Vec<(usize, Vec<crate::CapturedFrame<'a>>)>>,
    },
}

/// How many chunks one call keeps read at a time.
const REREAD_CHUNKS_KEPT: usize = 4;

struct RereadPacket<'a> {
    link_type: u32,
    index: usize,
    data: &'a [u8],
    /// The block's option list, empty for a classic pcap record.
    options: crate::pcapng::OptionList<'a>,
}

/// A packet of the container whose pcapng block carries a comment: its number
/// in the container, the flow its bytes belong to, and its comments, read as
/// the container is walked so a flow's `unrowed_comments` needs no second walk.
#[derive(Clone, Debug)]
struct CommentedPacket {
    /// Its number in the container, from 0.
    index: usize,
    /// The flow it travelled on, decapsulated as the dissection decapsulates
    /// it; `None` for a packet that is no flow's, which no flow then carries: a
    /// piece of a fragmented IP datagram, and one decapsulation refuses.
    flow: Option<crate::link::FlowKey>,
    /// Its `opt_comment` values, in the order its block lists them.
    comments: Vec<crate::pcapng::Comment>,
}

impl CommentedPacket {
    /// The commented packet `frame` is, or `None` when its block carries no
    /// comment.
    fn of(frame: &crate::CapturedFrame<'_>) -> Option<Self> {
        let comments: Vec<crate::pcapng::Comment> = frame
            .options
            .comments()
            .map(crate::pcapng::Comment::of)
            .collect();
        if comments.is_empty() {
            return None;
        }
        let flow = match crate::link::decapsulate(frame.link_type, frame.index, frame.data) {
            Ok(crate::link::Transport::Tcp(segment)) => Some(segment.flow),
            Ok(
                crate::link::Transport::Udp(datagram) | crate::link::Transport::RawEth(datagram),
            ) => Some(datagram.flow),
            Ok(crate::link::Transport::Vsock(record)) => Some(record.flow),
            Ok(crate::link::Transport::IpFragment(_)) | Err(_) => None,
        };
        Some(Self {
            index: frame.index,
            flow,
            comments,
        })
    }
}

/// A container read once from its first byte, for a document that keeps nothing
/// between calls.
struct WholeContainer<'a> {
    /// Its packets, or `None` when the bytes are not a container that can be
    /// read a second time.
    frames: Option<Vec<crate::CapturedFrame<'a>>>,
    /// What the walk noted, up to where the container stops reading.
    notes: ContainerNotes,
}

impl<'a> WholeContainer<'a> {
    fn of(capture: &'a [u8]) -> Self {
        let mut frames = Vec::new();
        let mut notes = ContainerNotes::default();
        let mut cursor = crate::CaptureCursor::new();
        let walk = cursor.walk(capture, |event| {
            notes.take(&event);
            if let crate::CaptureEvent::Frame(frame) = event {
                frames.push(frame);
            }
            core::ops::ControlFlow::Continue(())
        });
        let readable = match walk {
            // To where the bytes end, on a boundary or inside a record — but
            // only once the FILE HEADER is whole. The cursor judges the header
            // before it judges the magic and calls a short one "not all there
            // yet", so eighteen bytes of text halt it exactly as a capture whose
            // writer has not finished its header does. It has consumed nothing
            // in both cases, and that is what tells a container that has begun
            // from bytes that have not become one: the second is not a capture
            // this could be said to have re-read, which is what the whole-file
            // parse always answered.
            Ok(crate::CaptureWalk::Halted { .. }) => cursor.consumed() > 0,
            // Fewer than four bytes: the format is not known and nothing was
            // read, which is the empty slice's answer as it always was.
            Ok(crate::CaptureWalk::Undecided) => false,
            // The sink above never asks to stop.
            Ok(crate::CaptureWalk::Stopped) => false,
            // A container that is malformed.
            Err(_) => false,
        };
        Self {
            frames: readable.then_some(frames),
            notes,
        }
    }

    /// Its packets by the rows' numbering, whose `first_packet` is the number
    /// of the container's first.
    fn reread(&self, first_packet: usize) -> Option<Reread<'_>> {
        Some(Reread {
            packets: RereadPackets::All(self.frames.as_deref()?),
            notes: &self.notes,
            first_packet,
        })
    }
}

impl<'a> Reread<'a> {
    /// The packets of `capture`, read from the checkpoints `resume` holds as the
    /// rows ask for them. `resume` has walked `capture` to its end
    /// ([`RereadResume::advance`]).
    fn indexed(capture: &'a [u8], resume: &'a RereadResume, first_packet: usize) -> Self {
        Self {
            packets: RereadPackets::Chunked {
                capture,
                resume,
                loaded: core::cell::RefCell::new(Vec::new()),
            },
            notes: &resume.notes,
            first_packet,
        }
    }

    fn packet(&self, number: usize) -> Option<RereadPacket<'a>> {
        // By the packet's own number and not by position: the number is the
        // coordinate a row names, and the two agree only while nothing in the
        // container is skipped. The container counts its own packets from 0, and
        // what a row names is that count plus `first_packet`.
        let index = number.checked_sub(self.first_packet)?;
        let first_packet = self.first_packet;
        let found = |frame: &crate::CapturedFrame<'a>| RereadPacket {
            link_type: frame.link_type,
            index: first_packet + frame.index,
            data: frame.data,
            options: frame.options,
        };
        match &self.packets {
            RereadPackets::All(frames) => {
                let at = frames.binary_search_by_key(&index, |f| f.index).ok()?;
                Some(found(&frames[at]))
            }
            RereadPackets::Chunked {
                capture,
                resume,
                loaded,
            } => {
                let chunk = index / REREAD_CHUNK;
                let mut loaded = loaded.borrow_mut();
                let at = match loaded.iter().position(|(held, _)| *held == chunk) {
                    Some(at) => at,
                    None => {
                        // A chunk before the first checkpoint was given up, and one
                        // after the walk's end was never reached.
                        let checkpoint = resume
                            .checkpoints
                            .get(chunk.checked_sub(resume.first_chunk)?)?;
                        let last = (chunk + 1) * REREAD_CHUNK;
                        // The oldest chunk kept makes room, and its buffer is
                        // filled again rather than given back and allocated anew.
                        let mut frames = if loaded.len() >= REREAD_CHUNKS_KEPT {
                            let (_, mut oldest) = loaded.remove(0);
                            oldest.clear();
                            oldest
                        } else {
                            Vec::with_capacity(REREAD_CHUNK)
                        };
                        let mut cursor = checkpoint.clone();
                        let _ = cursor.walk(capture, |event| {
                            if let crate::CaptureEvent::Frame(frame) = event {
                                frames.push(frame);
                                if frame.index + 1 >= last {
                                    return core::ops::ControlFlow::Break(());
                                }
                            }
                            core::ops::ControlFlow::Continue(())
                        });
                        loaded.push((chunk, frames));
                        loaded.len() - 1
                    }
                };
                let frames = &loaded[at].1;
                let at = frames.binary_search_by_key(&index, |f| f.index).ok()?;
                Some(found(&frames[at]))
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::datagram_tests::{tcp_packet, udp_packet};
    use crate::link::LINKTYPE_ETHERNET;
    use crate::Dissection;

    use alloc::vec;

    /// A rule to fill the `rule` field of the values the key-set pins render by
    /// hand: those pins read the KEYS and WORDS a rendering produces, and which
    /// rule it names is furniture there.
    fn demo_rule() -> crate::payload::formats::MatchedRule {
        crate::payload::formats::MatchedRule {
            index: 0,
            pattern: String::from("demo/**"),
        }
    }

    /// R2460 (open-debt item 705) — ACCEPTANCE: THIS DOCUMENT RESOLVES A KEY
    /// DECLARED ON THE PREVIOUS FLOW'S QUIC SUB-LIST.
    ///
    /// # What was wrong
    ///
    /// `push_datagram_flow` folded `flow.frames` — the cleartext list — and
    /// nothing else, so a `DeclKexpr` carried on a recovered QUIC stream went
    /// into no table at all. `crate::agg`'s census planes walk
    /// `Dissection::message_lists`, which is EVERY list, and resolved the same
    /// id from the same bytes. One capture, two answers.
    ///
    /// # Why the declaration is on flow ONE and the reference on flow TWO
    ///
    /// Within a flow the enumeration folds the cleartext list BEFORE that
    /// flow's QUIC sub-lists, so a declaration on the stream is legitimately
    /// not yet in the table when the flow's own rows are read. What diverges is
    /// the lists that come AFTER, which a one-flow capture cannot show.
    ///
    /// # Why the handshake is on the QUIC stream too
    ///
    /// `node::SessionGrouping` is keyed by LIST, not by flow — a link is
    /// recorded only where both ends sent an INIT on that list. With the
    /// handshake only on the cleartext list, the sub-list would fall to the
    /// `agg::SpaceOwner::Flow` fallback, its declaration would be private, and
    /// this test would pass with the fold removed. Fed as a length-prefixed
    /// pair, which is what a stream carries.
    #[test]
    fn a_key_declared_on_a_quic_sublist_reaches_the_next_flow() {
        use crate::node::tests::{framed_init, init_wire};
        use wz_session_core::passive::Direction;
        use wz_session_core::wire_const::T_MID_KEEP_ALIVE;

        const ZID_A: &[u8] = &[0xA1, 0xA1, 0xA1, 0xA1];
        const ZID_B: &[u8] = &[0xB2, 0xB2, 0xB2, 0xB2];
        const ID: wz_session_core::wire_id::ExprId = 7;

        let declare = wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(
                wz_codecs::lent::DeclKexpr {
                    header: wz_session_core::wire_const::D_MID_KEXPR
                        | wz_session_core::wire_const::FLAG_D_N,
                    id: u64::from(ID),
                    keyexpr: crate::datagram_tests::sender_space(0, Some("demo/temp")),
                    extensions: Default::default(),
                },
            ),
            ..Default::default()
        }
        .encode_to_vec();

        // A REAL capture file, because this document renders a row only by
        // RE-READING the bytes a message was framed out of: handed an empty
        // slice it reports `capture_reread: false` and every flow comes out
        // with no messages, which would make the claim below unfalsifiable.
        let packets: Vec<Vec<u8>> = alloc::vec![
            // FLOW ONE, in the clear: only a keepalive, so its cleartext list
            // declares nothing and names nobody. Everything this flow
            // contributes is on the sub-list fed below.
            udp_packet(
                [10, 0, 0, 1],
                43210,
                [10, 0, 0, 2],
                7447,
                &[T_MID_KEEP_ALIVE]
            ),
            // FLOW TWO, and it comes after: the same session's other link,
            // whose handshake and whose REFERENCE are both in the clear.
            udp_packet([10, 0, 0, 3], 43211, [10, 0, 0, 2], 7447, &init_wire(ZID_A)),
            udp_packet([10, 0, 0, 2], 7447, [10, 0, 0, 3], 43211, &init_wire(ZID_B)),
            udp_packet(
                [10, 0, 0, 3],
                43211,
                [10, 0, 0, 2],
                7447,
                &crate::datagram_tests::frame_carrying(&crate::datagram_tests::push(
                    crate::datagram_tests::sender_space(ID, None),
                    &[7u8; 5],
                )),
            ),
        ];
        let refs: Vec<(u32, u64, &[u8])> = packets
            .iter()
            .enumerate()
            .map(|(i, p)| (0u32, 1_000_000 + i as u64 * 100, p.as_slice()))
            .collect();
        let capture = crate::pcapng::write(&[(LINKTYPE_ETHERNET, 6)], &refs);
        let mut d = Dissection::from_capture(&capture).expect("the capture reads");

        // THE SUB-LIST. Fed rather than pushed because this crate carries no
        // cipher: what a caller hands in is the plaintext it decrypted. Both
        // directions on ONE stream id, which is what records the link at THIS
        // list's index and puts the declaration in the session's table.
        let first = d.datagram_flows()[0].flow;
        let mut opening = framed_init(ZID_A);
        opening.extend_from_slice(&{
            let framed = crate::datagram_tests::frame_carrying(&declare);
            let mut unit = (framed.len() as u16).to_le_bytes().to_vec();
            unit.extend_from_slice(&framed);
            unit
        });
        d.feed_quic_stream(first, Direction::A, 0, false, &opening);
        d.feed_quic_stream(first, Direction::B, 0, false, &framed_init(ZID_B));
        d.finish();

        // THE FIXTURE'S OWN ANCHOR: one session over two links, one of which is
        // the QUIC sub-list. Without it the declaration is private and the
        // claim below could not fail.
        let grouping = crate::node::session_grouping(&d);
        let inventory: Vec<(usize, String, usize)> = d
            .message_lists_with_origin()
            .enumerate()
            .map(|(i, (_, origin, list))| (i, alloc::format!("{origin:?}"), list.len()))
            .collect();
        assert_eq!(
            (grouping.sessions(), grouping.grouped_lists()),
            (1, 2),
            "one session, and its two links are the QUIC SUB-LIST of flow one \
             and the cleartext list of flow two.\n  lists: {inventory:?}\n  \
             links: {:?}",
            crate::node::nodes(&d).links()
        );

        let json = fields_json(&d, &capture, None, None);
        assert!(
            json.contains("\"keyexpr\":\"demo/temp\""),
            "the reference on flow two must resolve against the declaration \
             carried on flow one's QUIC stream: {json}"
        );
        assert!(
            !json.contains("\"keyexpr_cause\":\"no_declaration\""),
            "and nothing may still report that the session declared nothing, \
             which is the cause a walk of `flow.frames` alone produced: {json}"
        );
    }

    /// R2458 (open-debt item 703) — a capture whose datagram table carries QUIC
    /// SUB-LISTS, so the enumeration position of a row and its position in its
    /// own table are different numbers.
    ///
    /// TWO datagram flows and the QUIC lists on the FIRST, because that is what
    /// makes the second flow's list index disagree with its table index. One
    /// flow would leave the two the same and the derivation would be graded by
    /// a capture that cannot tell it from the arithmetic it replaced.
    ///
    /// Its own fixture rather than `tls_flow_tests::every_producer_corpus`,
    /// which reaches the same producers: that one lives in a module named for
    /// another subject and is private to it, and widening a fixture across
    /// modules to reach one number is how a fixture acquires callers whose
    /// needs pull against each other.
    fn quic_bearing_dissection() -> Dissection {
        use wz_session_core::passive::Direction;
        use wz_session_core::wire_const::T_MID_KEEP_ALIVE;

        const BATCH: usize = 4;
        let keepalive = alloc::vec![T_MID_KEEP_ALIVE];
        // One framing unit: a two-byte little-endian length prefix, then that
        // many one-byte messages. The stream half needs a whole unit or the
        // flow decodes nothing.
        let mut unit = (BATCH as u16).to_le_bytes().to_vec();
        unit.extend(core::iter::repeat_n(T_MID_KEEP_ALIVE, BATCH));

        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &tcp_packet(1000, &unit));
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::tcp_packet_reverse(2000, &unit),
        );
        for (i, (low, port)) in [([10u8, 0, 0, 1], 43210u16), ([10, 0, 0, 3], 43211)]
            .into_iter()
            .enumerate()
        {
            d.push_packet(
                LINKTYPE_ETHERNET,
                2 + i,
                &udp_packet(low, port, [10, 0, 0, 2], 7447, &keepalive),
            );
        }
        let flow = d.datagram_flows()[0].flow;
        // Fed rather than pushed: this crate carries no cipher, so what a
        // caller hands in is the plaintext it decrypted — which is exactly why
        // those bytes are not retained and why this document cannot render
        // them.
        d.feed_quic_stream(flow, Direction::A, 7, false, &unit);
        d.feed_quic_datagram(flow, Direction::A, 2, &keepalive);
        d.finish();
        d
    }

    /// R2458 (open-debt item 703) — THE LIST SET THIS DOCUMENT RENDERS, DERIVED
    /// FROM THE ENUMERATION AND NOT FROM TABLE ARITHMETIC.
    ///
    /// [`RenderedLists`] exists because `SessionGrouping` is keyed by the
    /// `Dissection::message_lists` position and this document is not that walk.
    /// What is graded here is that the derivation LANDS: one index per rendered
    /// row, and each index naming the list that row's frames actually are.
    ///
    /// The population is a QUIC-carrying capture on purpose. A datagram flow
    /// contributes one list plus one per QUIC stream plus one for its RFC 9221
    /// datagrams, so `datagram_flows[i]` is `flows.len() + i` only while no
    /// capture holds a QUIC flow — an assumption that is true of most fixtures
    /// here and false of the reader. This is the fixture where positional
    /// arithmetic and the derivation disagree, which is what makes the
    /// assertion mean something.
    #[test]
    fn the_field_document_names_a_list_index_for_every_row_it_renders() {
        for (what, d) in [
            ("multilink", crate::agg::tests::multilink_session()),
            ("quic", quic_bearing_dissection()),
        ] {
            let lists = RenderedLists::of(&d);
            assert_eq!(
                lists.stream.len(),
                d.flows().len(),
                "{what}: one list index per stream row"
            );
            assert_eq!(
                lists.datagram.len(),
                d.datagram_flows().len(),
                "{what}: one list index per datagram row"
            );
            // The index NAMES the row's own list, checked against the
            // enumeration rather than against a second computation of it.
            let all: Vec<(crate::link::FlowKey, crate::MessageListOrigin)> = d
                .message_lists_with_origin()
                .map(|(flow, origin, _)| (flow, origin))
                .collect();
            for (i, flow) in d.flows().iter().enumerate() {
                assert_eq!(
                    all[lists.stream[i]],
                    (flow.flow, crate::MessageListOrigin::Stream),
                    "{what}: stream row {i}"
                );
            }
            for (i, flow) in d.datagram_flows().iter().enumerate() {
                assert_eq!(
                    all[lists.datagram[i]],
                    (flow.flow, crate::MessageListOrigin::Datagram),
                    "{what}: datagram row {i}"
                );
            }
        }
    }

    /// THE ANTI-VACUITY HALF of the derivation: the QUIC fixture really does
    /// hold lists this document does not render, so the test above is not
    /// asserting that a positional guess happens to be right.
    ///
    /// Without it, a capture with no QUIC sub-list would satisfy every
    /// assertion above under `datagram_flows[i] == flows.len() + i`, and the
    /// derivation would be graded by a population that cannot tell it from the
    /// arithmetic it replaced.
    #[test]
    fn the_quic_fixture_holds_lists_the_field_document_does_not_render() {
        let d = quic_bearing_dissection();
        let lists = RenderedLists::of(&d);
        let total = d.message_lists_with_origin().count();
        let rendered = lists.stream.len() + lists.datagram.len();
        assert!(
            rendered < total,
            "the fixture must hold lists this document leaves out, or the \
             derivation is graded against a capture where position and \
             enumeration agree: {rendered} rendered of {total}"
        );
        let last = *lists.datagram.last().expect("a datagram row");
        assert_ne!(
            last,
            lists.stream.len() + lists.datagram.len() - 1,
            "and the LAST datagram row must not sit where the arithmetic would \
             put it, or the disagreement is behind the rows this test reads"
        );
    }

    /// Every `(keyexpr, keyexpr_cause)` pair the document carries, as the raw
    /// JSON values so `null` and `"null"` cannot be confused.
    fn carried_keys(doc: &str) -> Vec<(&str, &str)> {
        crate::doc_revision::object_scopes(doc)
            .into_iter()
            .filter_map(|scope| {
                let key = scope.iter().find(|(k, _)| *k == "keyexpr")?.1;
                let cause = scope.iter().find(|(k, _)| *k == "keyexpr_cause")?.1;
                Some((key, cause))
            })
            .collect()
    }

    /// Every `(keyexpr, keyexpr_cause, keyexpr_id)` triple the document carries, as
    /// the raw JSON values. An entry that has the first two and not the third is
    /// returned with `"<absent>"` for it, which is not a JSON value, so a document
    /// that stopped writing the id cannot be mistaken for one that wrote `null`.
    fn carried_triples(doc: &str) -> Vec<(&str, &str, &str)> {
        crate::doc_revision::object_scopes(doc)
            .into_iter()
            .filter_map(|scope| {
                let key = scope.iter().find(|(k, _)| *k == "keyexpr")?.1;
                let cause = scope.iter().find(|(k, _)| *k == "keyexpr_cause")?.1;
                let id = scope
                    .iter()
                    .find(|(k, _)| *k == "keyexpr_id")
                    .map_or("<absent>", |(_, v)| *v);
                Some((key, cause, id))
            })
            .collect()
    }

    /// A document with every row's `selected` key taken out — what a selector
    /// ADDS, so that the rest can be compared against a document made without
    /// one. `RowVerdict::push` writes the key with its trailing comma, and the
    /// four words are the whole vocabulary, so this removes exactly what the
    /// selector put there.
    fn without_selected(doc: &str) -> String {
        let mut out = String::from(doc);
        for word in RowVerdict::names() {
            out = out.replace(&alloc::format!("\"selected\":\"{word}\","), "");
        }
        out
    }

    /// THE EMPTY SELECTOR IS THE IDENTITY, for the field document as
    /// it is for every census plane: it asks no question, so it writes no answer.
    ///
    /// # What this holds, and where it was false
    ///
    /// `wz_dissect.h` says a document asked for without a selector carries no
    /// `selected` key, and says three times that an empty selector selects
    /// everything so that the door taking one is the door that does not. For the
    /// census that is true byte for byte. For this document it was not: the
    /// empty selector parsed to `Filter::any`, every row was judged against it,
    /// and each carried a `selected` word — `yes` for a judged row, `unjudged`
    /// for the rest. A consumer reading the SUBSUMED mark as "same answer"
    /// swapped the older door for the newer one and its golden moved on every
    /// row.
    ///
    /// Three arms, and the second is what keeps the first from being satisfied
    /// by a door that never writes the key: a narrowing selector DOES write it,
    /// and what it adds is that key and nothing else — so the two documents are
    /// one document, differing by exactly the question asked.
    #[test]
    fn an_empty_selector_asks_no_question_and_writes_no_verdict() {
        let (d, file) = crate::agg::tests::multilink_session_with_file();
        let plain = fields_json(&d, &file, None, None);
        assert!(
            !plain.contains("\"selected\""),
            "the document made with no selector must carry no verdict: {plain}"
        );

        let picky = crate::filter::Filter::parse("bytes > 6").expect("parses");
        let narrowed = fields_json_where(&d, &file, None, None, &picky);
        assert!(
            narrowed.contains("\"selected\":\"yes\"") && narrowed.contains("\"selected\":\"no\""),
            "anti-vacuity: a narrowing selector must write the key and divide the \
             rows, or the identity below is satisfied by a door that never does: \
             {narrowed}"
        );

        for source in ["", "   ", "\t\n"] {
            let any = crate::filter::Filter::parse(source).expect("parses");
            assert_eq!(
                fields_json_where(&d, &file, None, None, &any),
                plain,
                "selector {source:?} selects everything, so it must be the document \
                 that asks nothing, byte for byte"
            );
        }

        assert_eq!(
            without_selected(&narrowed),
            plain,
            "a selector adds the verdict key and nothing else"
        );
    }

    /// The same identity through the door that also carries the
    /// record coordinates, which is the one a live handle calls and the one a
    /// consumer passes an empty selector to when it is not narrowing.
    ///
    /// The coordinates are a separate axis from the verdict and stay when the
    /// verdict goes: an empty selector must not cost a consumer its join key.
    #[test]
    fn an_empty_selector_keeps_the_coordinates_and_drops_only_the_verdict() {
        let (d, file) = crate::agg::tests::multilink_session_with_file();
        let any = crate::filter::Filter::parse("").expect("parses");
        let picky = crate::filter::Filter::parse("bytes > 6").expect("parses");

        let every = fields_json_where_coordinated(&d, &file, None, None, &any, &EveryListNumbered);
        assert!(
            every.contains("\"list_id\":") && every.contains("\"anchor\":"),
            "an empty selector must not cost a consumer its join key: {every}"
        );
        assert!(
            !every.contains("\"selected\""),
            "and it must not write a verdict either: {every}"
        );

        let narrowed =
            fields_json_where_coordinated(&d, &file, None, None, &picky, &EveryListNumbered);
        assert!(
            narrowed.contains("\"selected\":"),
            "anti-vacuity: {narrowed}"
        );
        assert_eq!(
            without_selected(&narrowed),
            every,
            "a selector adds the verdict key and nothing else, coordinates included"
        );
    }

    /// One row of a document that carries the record coordinates, as the raw
    /// JSON values `(direction, list_id, anchor, batch_index, selected)` — the
    /// last empty when the row has no verdict. Rows are found by the key only a
    /// row carries, so the objects nested inside a row's tree never join them.
    fn coordinate_rows(doc: &str) -> Vec<(String, String, String, String, String)> {
        // A ROW is an object with coordinates: `list_id` AND `anchor`. A flow
        // object carries `list_id` too since revision 40, and is not a row.
        crate::doc_revision::object_scopes(doc)
            .into_iter()
            .filter(|scope| {
                scope.iter().any(|(key, _)| *key == "list_id")
                    && scope.iter().any(|(key, _)| *key == "anchor")
            })
            .map(|scope| {
                let get = |key: &str| {
                    scope
                        .iter()
                        .find(|(k, _)| *k == key)
                        .map_or_else(String::new, |(_, value)| String::from(*value))
                };
                (
                    get("direction"),
                    get("list_id"),
                    get("anchor"),
                    get("batch_index"),
                    get("selected"),
                )
            })
            .collect()
    }

    /// A numbering that numbers nothing — a caller whose handle minted no ids.
    struct NoListNumbered;

    impl RowCoordinates for NoListNumbered {
        fn list_id(&self, _list: usize) -> Option<u64> {
            None
        }

        fn scouting_list_id(&self, _flow: &crate::link::FlowKey) -> Option<u64> {
            None
        }
    }

    /// The captures the verdict document is held against: a session over two
    /// links with a datagram flow, a flow with no handshake, a compressed
    /// session, and — where the build reassembles — a capture that starts
    /// mid-chain. Each carries rows the others do not.
    fn verdict_fixtures() -> Vec<(&'static str, crate::Dissection, Vec<u8>)> {
        let mut out = Vec::new();
        let (d, file) = crate::agg::tests::multilink_session_with_file();
        out.push(("multilink", d, file));
        let (d, file) = crate::agg::tests::orphan_flow_session_with_file();
        out.push(("orphan flow", d, file));
        let (d, file) = crate::datagram_tests::compressed_session_dissection_with_file();
        out.push(("compressed", d, file));
        {
            let (d, file) = crate::datagram_tests::midsession_fragment_dissection_with_file();
            out.push(("midsession", d, file));
        }
        // Exchanges of every kind and their closes, a push carrying a del, a reply
        // carrying one, an orphan close and the whole transport: the rows the
        // verdict contract is written about.
        let (d, file) = crate::selection_json::tests::mixed_session_with_file();
        out.push(("mixed", d, file));
        out
    }

    /// THE VERDICT DOCUMENT IS THE FIELD DOCUMENT'S ROWS AND THE SAME
    /// WORD ON EACH, without the trees.
    ///
    /// # The claim, and why it is the whole of the contract
    ///
    /// A consumer that narrows a list from this document and shows a detail from
    /// the field document is reading two documents about one row, and the only
    /// thing that makes that safe is that they agree about which rows there are
    /// and what the selector said of each. So every row the field document
    /// renders must be here, in its order, with its coordinates and its word —
    /// over every capture the fixtures hold and every selector a consumer types
    /// a chip for.
    ///
    /// Equality where the field document lost nothing, and the field document's
    /// rows as an ORDERED SUBSET where it did: a datagram row is dropped there
    /// when its second read disagrees, and this document has no second read to
    /// disagree.
    #[test]
    fn the_verdict_document_is_the_field_documents_rows_without_the_trees() {
        let mut compared = 0usize;
        let mut exact = 0usize;
        for (name, d, file) in verdict_fixtures() {
            for source in [
                "bytes > 6",
                "bytes >= 0",
                "key == demo/temp",
                "kind == put",
                "kind == query",
                "not kind == put",
            ] {
                let filter = crate::filter::Filter::parse(source).expect("parses");
                let full = fields_json_where_coordinated(
                    &d,
                    &file,
                    None,
                    None,
                    &filter,
                    &EveryListNumbered,
                );
                let light = crate::selection_json::selection_json_where_coordinated(
                    &d,
                    &filter,
                    None,
                    &EveryListNumbered,
                );
                let (in_full, in_light) = (coordinate_rows(&full), coordinate_rows(&light));
                assert!(
                    !in_full.is_empty(),
                    "{name}/{source}: anti-vacuity, the field document must render rows: {full}"
                );
                assert!(
                    in_full.iter().all(|row| !row.4.is_empty()),
                    "{name}/{source}: every field row must carry a verdict under a selector"
                );

                let mut from = 0usize;
                for row in &in_full {
                    let at = in_light[from..]
                        .iter()
                        .position(|candidate| candidate == row)
                        .unwrap_or_else(|| {
                            panic!(
                                "{name}/{source}: the field document's row {row:?} is missing \
                                 from, or out of order in, the verdict document: {light}"
                            )
                        });
                    from += at + 1;
                }
                // Every datagram flow says how many rows its second read cost it; the
                // documents must agree exactly only where every flow says none.
                let lost_none = full.matches("\"disagreements\":{\"count\":0,").count()
                    == full.matches("\"disagreements\":").count();
                if lost_none && full.contains("\"capture_reread\":true") {
                    assert_eq!(
                        in_light, in_full,
                        "{name}/{source}: where the field document lost no row the two \
                         documents must list the same rows"
                    );
                    exact += 1;
                }
                assert!(
                    light.len() < full.len(),
                    "{name}/{source}: the verdict document must be the smaller one"
                );
                compared += 1;
            }
        }
        assert!(
            compared >= 12,
            "the population shrank: {compared} comparisons"
        );
        assert!(
            exact > 0,
            "anti-vacuity: at least one capture must have lost no row, or the equality arm \
             never ran"
        );
    }

    /// AND IT NEEDS NO CAPTURE CONTAINER, which is what lets a handle
    /// fed by `push` have datagram verdicts at all.
    ///
    /// The field document re-reads each datagram from the container to walk its
    /// tree, so given none it renders no datagram row and says so with
    /// `capture_reread: false`. The verdict is decided by the record plane, not
    /// by that walk, so this document has the row anyway. The three counts are
    /// the argument: the container-less field document has fewer rows than the
    /// one with a container, and the verdict document has at least as many as
    /// the latter.
    #[test]
    fn the_verdict_document_has_datagram_rows_a_container_less_field_document_cannot() {
        let (d, file) = crate::agg::tests::multilink_session_with_file();
        let filter = crate::filter::Filter::parse("bytes > 6").expect("parses");

        let blind = fields_json_where_coordinated(&d, &[], None, None, &filter, &EveryListNumbered);
        assert!(
            blind.contains("\"capture_reread\":false"),
            "anti-vacuity: with no container the field document must say it re-read nothing: \
             {blind}"
        );
        let with =
            fields_json_where_coordinated(&d, &file, None, None, &filter, &EveryListNumbered);
        let light = crate::selection_json::selection_json_where_coordinated(
            &d,
            &filter,
            None,
            &EveryListNumbered,
        );

        let (blind_rows, with_rows, light_rows) = (
            coordinate_rows(&blind),
            coordinate_rows(&with),
            coordinate_rows(&light),
        );
        assert!(
            blind_rows.len() < with_rows.len(),
            "anti-vacuity: the fixture must hold a datagram row the container-less document \
             loses: {} against {}",
            blind_rows.len(),
            with_rows.len()
        );
        assert!(
            light_rows.len() >= with_rows.len(),
            "the verdict document must not lose what the container-less field document does: \
             {} against {}",
            light_rows.len(),
            with_rows.len()
        );
    }

    /// AN EMPTY SELECTOR IS THE IDENTITY HERE TOO: the rows and their
    /// coordinates, and no verdict on any of them.
    ///
    /// The verdict document is the one place an empty selector could have been
    /// read as "everything matches" and answered `yes` throughout. It does not:
    /// that would be the census-and-field family's one exception again, and a
    /// consumer that passed an empty selector because it was not narrowing would
    /// read a verdict nobody asked for.
    #[test]
    fn the_verdict_document_under_an_empty_selector_lists_rows_and_says_nothing_of_them() {
        let (d, _file) = crate::agg::tests::multilink_session_with_file();
        let any = crate::filter::Filter::parse("  ").expect("parses");
        let picky = crate::filter::Filter::parse("bytes > 6").expect("parses");

        let asked_nothing = crate::selection_json::selection_json_where_coordinated(
            &d,
            &any,
            None,
            &EveryListNumbered,
        );
        let asked = crate::selection_json::selection_json_where_coordinated(
            &d,
            &picky,
            None,
            &EveryListNumbered,
        );
        assert!(
            !asked_nothing.contains("\"selected\""),
            "an empty selector asks nothing and must write no verdict: {asked_nothing}"
        );
        assert!(
            asked.contains("\"selected\":\"yes\"") && asked.contains("\"selected\":\"no\""),
            "anti-vacuity: a selector must divide the rows, or the arm above proves nothing: \
             {asked}"
        );
        let coordinates = |doc: &str| -> Vec<(String, String, String, String)> {
            coordinate_rows(doc)
                .into_iter()
                .map(|r| (r.0, r.1, r.2, r.3))
                .collect()
        };
        assert!(
            !coordinates(&asked_nothing).is_empty(),
            "an empty selector must not cost a consumer its rows: {asked_nothing}"
        );
        assert_eq!(
            coordinates(&asked_nothing),
            coordinates(&asked),
            "the selector adds the verdict and changes neither the rows nor their order"
        );
    }

    /// A list the caller does not number gets no coordinate keys and
    /// no invented ones, on the field document's own rule, and the verdict still
    /// arrives: a consumer that cannot join a row can still count it.
    #[test]
    fn a_row_of_a_list_nobody_numbered_carries_no_coordinates_and_still_a_verdict() {
        let (d, _file) = crate::agg::tests::multilink_session_with_file();
        let picky = crate::filter::Filter::parse("bytes > 6").expect("parses");
        let doc = crate::selection_json::selection_json_where_coordinated(
            &d,
            &picky,
            None,
            &NoListNumbered,
        );
        assert!(
            !doc.contains("\"list_id\"")
                && !doc.contains("\"anchor\"")
                && !doc.contains("\"batch_index\""),
            "no coordinate may be invented for a list nobody numbered: {doc}"
        );
        assert!(
            doc.contains("{\"direction\":\"a\",\"selected\":")
                || doc.contains("{\"direction\":\"b\",\"selected\":"),
            "and the verdict must still be there: {doc}"
        );
    }

    /// R2458 (open-debt item 703) — ACCEPTANCE, inherited from item 702 word for
    /// word and asked of the document R2457 did not reach.
    ///
    /// NOT "the multilink capture resolves", which a build that folded every
    /// table into one would satisfy while cross-resolving two unrelated
    /// sessions. The claim is the PAIR, on this document:
    ///
    /// 1. a reference on the SECOND link of a session resolves against the
    ///    declaration that went out on the first;
    /// 2. a reference that does NOT resolve says which of the two failures it
    ///    was — `no_declaration` (the session is named and nobody declared this
    ///    id) or `no_session` (this flow showed no handshake, so the
    ///    declaration may be one link over).
    ///
    /// R2765 (open debt 788) — A SELECTOR REACHES THE ROWS, and the document
    /// says which rows it picked rather than only how many.
    ///
    /// The consumer has a census door that takes a selector and a field door
    /// that does not, so the only way it could show "the messages matching
    /// this" was to re-implement the selector over the rows it got back. That
    /// is a second reading of one language, which is the failure both sides
    /// named independently.
    ///
    /// ⚠ THE VERDICT IS FOLDED PER ROW, NOT PER RECORD, and that is the
    /// consumer's decision rather than a convenience: a row may carry several
    /// records, and their reassembled coordinates exist only inside a reader,
    /// so a row-per-record rendering would have to invent a coordinate for
    /// each. Any Yes makes the row Yes; all No makes it No; anything else is
    /// the third value.
    ///
    /// ⚠ AND THE THIRD VALUE IS NOT `null`-FOR-EVERYTHING. "The capture did
    /// not carry what deciding needs" and "no record on this row could be
    /// judged at all" are different facts, and a reader that cannot separate
    /// them reads a silent gap as a measured exclusion.
    #[test]
    fn a_selector_picks_rows_in_the_field_document_and_says_which() {
        let (d, file) = crate::agg::tests::multilink_session_with_file();

        let unfiltered = fields_json(&d, &file, None, None);
        assert!(
            !carried_keys(&unfiltered).is_empty(),
            "anti-vacuity: the fixture must render carried rows at all, or \
             every count below is 0 and proves nothing: {unfiltered}"
        );

        // ⚠ THE AXIS IS PAYLOAD SIZE AND NOT THE KEYEXPR, measured rather than
        // chosen for taste. This fixture carries exactly one keyexpr that
        // resolves, so `key == ..` cannot produce a miss: every row is either
        // that key or undecided, and the arm below would fail for a reason
        // about the fixture rather than about the join. Its payloads are 3, 5
        // and 11 bytes, so a size question divides them — and it divides them
        // on an axis that does not depend on resolution, which keeps this test
        // about selection rather than about keyexpr binding.
        let picky = crate::filter::Filter::parse("bytes > 6")
            .expect("the fixture's own payload sizes must parse as a selector");
        let doc = fields_json_where(&d, &file, None, None, &picky);

        let yes = doc.matches("\"selected\":\"yes\"").count();
        let no = doc.matches("\"selected\":\"no\"").count();
        assert!(
            yes > 0,
            "the selector must pick something in a capture that carries it: {doc}"
        );
        assert!(
            no > 0,
            "and it must DIVIDE the rows -- a verdict that says yes to every \
             row is not a selection: {doc}"
        );
    }

    /// R2765 (open debt 788) — THE FOUR ANSWERS ARE FOUR, and the two that
    /// look alike are the reason this test exists.
    ///
    /// `undecided` and `unjudged` both mean "no verdict", and a renderer that
    /// folded them into one null would be defensible right up until a reader
    /// acted on it. They are different facts: one says the selector was
    /// applied and the capture does not carry what deciding needs, the other
    /// says this row carries nothing the record plane judges at all — a
    /// handshake, a declaration. A reader chasing "why did my filter miss
    /// this" needs to know which, because only the first is about the filter.
    ///
    /// ⚠ THE FIXTURE PRODUCES ALL FOUR WITHOUT BEING ASKED TO, which is what
    /// makes this gradeable rather than staged: its Inits and its Declare are
    /// unjudged, its Pushes with an unresolved keyexpr are undecided under a
    /// `key` selector, and its three payload sizes split yes from no under a
    /// `bytes` one.
    #[test]
    fn the_field_documents_selection_words_do_not_collapse_into_one_absence() {
        let (d, file) = crate::agg::tests::multilink_session_with_file();
        let count = |doc: &str, word: &str| {
            doc.matches(&alloc::format!("\"selected\":\"{word}\""))
                .count()
        };

        // A `key` selector: the resolved row answers, the unresolved ones
        // cannot, and the transport-only rows were never asked.
        let by_key = fields_json_where(
            &d,
            &file,
            None,
            None,
            &crate::filter::Filter::parse("key == demo/temp").expect("parses"),
        );
        assert!(
            count(&by_key, "yes") > 0,
            "the resolved row must answer: {by_key}"
        );
        assert!(
            count(&by_key, "undecided") > 0,
            "a row whose keyexpr never bound was ASKED and could not answer: \
             {by_key}"
        );
        // A row that carries no record (the Inits, the Declare) is judged since
        // the row plane: a term about a record is a field it does not carry,
        // which is the DECIDED `no`, and must not be the `undecided` a row whose
        // keyexpr never bound reads. Folding the two is the collapse this test
        // forbids, from the other side now.
        assert!(
            count(&by_key, "no") > 0,
            "a row with no record answers a record term as absent: {by_key}"
        );
        assert_eq!(
            count(&by_key, "unjudged"),
            0,
            "every row of this capture decodes, so every row is judged: {by_key}"
        );

        // A `bytes` selector reaches the same rows on an axis that does not
        // depend on resolution, so the misses here are misses and not gaps.
        let by_size = fields_json_where(
            &d,
            &file,
            None,
            None,
            &crate::filter::Filter::parse("bytes > 6").expect("parses"),
        );
        assert!(
            count(&by_size, "no") > 0,
            "a row that was asked and did not match: {by_size}"
        );

        // AND THE ABSENT KEY IS THE FOURTH ANSWER. A document rendered with no
        // selector must not say `unjudged` about every row -- that would be a
        // verdict where none was sought.
        let plain = fields_json(&d, &file, None, None);
        assert_eq!(
            count(&plain, "yes")
                + count(&plain, "no")
                + count(&plain, "undecided")
                + count(&plain, "unjudged"),
            0,
            "a document given no selector says NOTHING about selection: {plain}"
        );
    }

    /// R2765 (open debt 788) — TWO STREAM FLOWS, WHOSE FIRST MESSAGES SIT AT
    /// THE SAME OFFSET, get their OWN verdicts.
    ///
    /// # Why this fixture exists, and it is a finding rather than a flourish
    ///
    /// The round's first damage probe on this axis CAME BACK GREEN: removing
    /// the list index from the join key reddened nothing. The reason is
    /// structural and was invisible until it was measured — the other fixture
    /// is all datagram, and a datagram row's anchor is built from a PACKET
    /// INDEX, which is unique across the whole capture. The list index adds
    /// nothing there, so no datagram capture can grade it.
    ///
    /// A STREAM anchor is a byte offset within its own direction's stream, so
    /// the first message of flow one and the first message of flow two both
    /// sit at zero. That collision is the whole hazard, and it takes two
    /// stream flows to build.
    ///
    /// ⚠ THE TWO PAYLOADS DIFFER IN SIZE ON PURPOSE. Same-size payloads would
    /// make both rows answer alike, and a key that merged them would be
    /// indistinguishable from one that did not.
    #[test]
    fn two_stream_flows_at_the_same_offset_do_not_share_a_verdict() {
        use crate::census_json::fed_tests::framed_frame;
        use crate::datagram_tests::{push, sender_space, tcp_packet_on};

        let small = push(sender_space(1, Some("demo/a")), b"xx");
        let big = push(sender_space(1, Some("demo/b")), b"xxxxxxxxxxxx");

        let mut d = Dissection::new();
        // Two flows, each carrying ONE message, each at stream offset 0 of
        // direction A. Different source ports make them two flows; the
        // identical offset is what the key has to survive.
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &tcp_packet_on(40001, 0, &framed_frame(0, &small)),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &tcp_packet_on(40002, 0, &framed_frame(0, &big)),
        );
        d.finish();
        let file = crate::pcap::write(LINKTYPE_ETHERNET, &[]);

        let doc = fields_json_where(
            &d,
            &file,
            None,
            None,
            &crate::filter::Filter::parse("bytes > 6").expect("parses"),
        );

        let yes = doc.matches("\"selected\":\"yes\"").count();
        let no = doc.matches("\"selected\":\"no\"").count();
        assert_eq!(
            (yes, no),
            (1, 1),
            "one flow's message is over the bound and the other's is under, so \
             the two rows must answer DIFFERENTLY -- a key that merged them \
             would give both the same word: {doc}"
        );
    }

    /// Folded into one `"keyexpr":null`, a reader cannot tell a capture that
    /// started late from a genuine gap and searches the wrong thing. That is
    /// the consumer's own sentence, and it is why the second half is asserted
    /// as hard as the first.
    #[test]
    fn a_session_resolves_across_its_links_in_the_field_document() {
        let (d, file) = crate::agg::tests::multilink_session_with_file();
        let doc = fields_json(&d, &file, None, None);
        let pairs = carried_keys(&doc);
        assert!(
            !pairs.is_empty(),
            "the document rendered no carried entry at all, so nothing below \
             could have failed: {doc}"
        );

        // (1) THE SECOND LINK'S REFERENCE RESOLVED. The declaration went out on
        // port 43210 and the `Push` that names id 7 went out on 43211, so a
        // per-flow space cannot produce this literal on the second flow.
        let resolved = pairs
            .iter()
            .filter(|(key, _)| *key == "\"demo/temp\"")
            .count();
        assert!(
            resolved >= 2,
            "the declaration on link 1 names `demo/temp` and the reference on \
             link 2 must resolve to it as well, so the literal stands on TWO \
             entries; it stands on {resolved}: {pairs:?}"
        );

        // (2) AND THE REST SAY WHY, each arm with a population that is not
        // empty. id 9 was referenced on a link of a KNOWN session that declared
        // nothing for it; id 7 was referenced again on a third flow that never
        // handshook — the SAME id the session bound, which is exactly the
        // reference a grouping leaking across sessions would have resolved.
        let no_declaration = pairs
            .iter()
            .filter(|(key, cause)| *key == "null" && *cause == "\"no_declaration\"")
            .count();
        let no_session = pairs
            .iter()
            .filter(|(key, cause)| *key == "null" && *cause == "\"no_session\"")
            .count();
        assert_eq!(
            (no_declaration, no_session),
            (1, 1),
            "one reference of each kind, and DISTINGUISHED: {pairs:?}"
        );

        // The two columns never contradict: an entry that names a key does not
        // also carry a reason it has none. `(null, null)` is NOT in that class
        // and is the ordinary majority — a `KeepAlive` or an `Init` references
        // no keyexpr, so there is nothing to resolve and nothing to explain.
        let contradictory: Vec<&(&str, &str)> = pairs
            .iter()
            .filter(|(key, cause)| *key != "null" && *cause != "null")
            .collect();
        assert!(
            contradictory.is_empty(),
            "an entry names a key AND a reason it has none: {contradictory:?}"
        );
        // AND the quiet majority is not the whole document: without this the
        // assertion above holds over a population where every pair is
        // `(null, null)`, which is what a build that emitted the key and never
        // filled it would produce.
        assert!(
            pairs
                .iter()
                .any(|(key, cause)| *key != "null" || *cause != "null"),
            "every entry is (null, null), so nothing above was measured: {pairs:?}"
        );
    }

    /// R2513 (open-debt item 713) — the acceptance above on the axis it cannot
    /// reach: WHEN the id resolves, not merely WHERE.
    ///
    /// Its capture declares on the link this crate walks FIRST, so it is
    /// satisfied by a walk in list order and by one in capture order alike. This
    /// one declares on the link walked SECOND, two packets BEFORE the reference
    /// -- so `demo/temp` is what the session's own bytes say, and
    /// `"keyexpr_cause":"no_declaration"` is a statement about the session that
    /// the session contradicts.
    ///
    /// The document is GROUPED BY FLOW, which is why this is not the same fix
    /// the folds took: `crate::agg`, `crate::payload`, `crate::interest` and
    /// `crate::exchange` simply changed the order they walk in, and a renderer
    /// cannot -- its rows have to come out per flow. So resolution is separated
    /// from rendering instead.
    #[test]
    fn a_reference_resolves_against_the_later_links_declaration_in_the_field_document() {
        let (d, file) =
            crate::agg::tests::multilink_session_declaring_on_the_later_link_carrying_with_file(
                crate::agg::tests::push_for_item_713(),
            );
        let doc = fields_json(&d, &file, None, None);
        let pairs = carried_keys(&doc);
        assert!(
            !pairs.is_empty(),
            "the document rendered no carried entry at all, so nothing below \
             could have failed: {doc}"
        );
        // TWO, not "at least one". MEASURED: with the defect present the
        // literal already stands on ONE entry -- the `DeclKexpr` itself, which
        // carries `demo/temp` inline and resolves through no table at all. An
        // `any()` here passes on that entry alone and grades nothing, which is
        // what the first draft of this guard did. The SECOND is the reference.
        assert_eq!(
            pairs
                .iter()
                .filter(|(key, _)| *key == "\"demo/temp\"")
                .count(),
            2,
            "the declaration names the topic inline and the reference must \
             resolve to the same literal, so it stands on TWO entries: {pairs:?}"
        );
        assert_eq!(
            pairs
                .iter()
                .filter(|(_, cause)| *cause == "\"no_declaration\"")
                .count(),
            0,
            "and nothing is left claiming the session declared nothing: {pairs:?}"
        );
    }

    /// R2513 (open-debt item 713) — THE OTHER HALF, and the one that makes the
    /// guard above safe: a declaration that went out AFTER a reference must
    /// still not name it.
    ///
    /// This document now absorbs the whole capture before rendering a row,
    /// because a flow-grouped document cannot get `crate::agg`'s "one pass, in
    /// capture order" rule from its walk. Absorbing everything up front is
    /// precisely the retroactive naming that module weighed and refused — unless
    /// each binding carries the packet it went past at and each row resolves at
    /// its own. That is the whole content of
    /// `crate::agg::KeyexprSpaces::at_packet`, and this is where it is graded:
    /// with it, `id 7` is unbound when this reference travels; without it, the
    /// pre-pass has already bound it and the row would name `demo/temp`.
    ///
    /// A pair, then, not a single claim. The guard above says a reader now sees
    /// a declaration the OTHER LINK carried; this one says it still does not see
    /// one from the FUTURE.
    #[test]
    fn a_declaration_that_followed_a_reference_still_does_not_name_it() {
        let (d, file) =
            crate::agg::tests::multilink_session_declaring_after_the_reference_with_file();
        let doc = fields_json(&d, &file, None, None);
        let pairs = carried_keys(&doc);
        assert!(
            !pairs.is_empty(),
            "the document rendered no carried entry at all: {doc}"
        );
        // ONE `demo/temp`: the declaration's own inline literal, which consults
        // no table. The reference must NOT have become a second one.
        assert_eq!(
            pairs
                .iter()
                .filter(|(key, _)| *key == "\"demo/temp\"")
                .count(),
            1,
            "the declaration names the topic inline; the reference that PRECEDED \
             it must not be named by it: {pairs:?}"
        );
        assert_eq!(
            pairs
                .iter()
                .filter(|(key, cause)| *key == "null" && *cause == "\"no_declaration\"")
                .count(),
            1,
            "and the reference says why, on the session's own terms: {pairs:?}"
        );
    }

    /// AN UNRESOLVED REFERENCE NAMES ITS ID, and the id is present exactly when the
    /// cause is.
    ///
    /// A list of rows that cannot print a key prints the id the message asked
    /// for, and every row of that list comes from a `carried` entry, so the entry
    /// has to carry it. Measured over the same captures the cause is, so the id
    /// and the word are held to one another and not each to its own fixture:
    ///
    /// * the reference that preceded its declaration is unresolved, says
    ///   `no_declaration`, and says `7`, the id that capture's declaration binds
    ///   later;
    /// * a reference that resolves, to the later link's declaration or to its own
    ///   flow's, has no id to report and writes `null`, which is a value and not an
    ///   absence;
    /// * no entry anywhere has a cause and no id, an id and no cause, or a key and
    ///   an id.
    ///
    /// The population is asserted non-empty and to hold at least one entry of each
    /// kind first: a document with no unresolved entry would make the iff below
    /// true of nothing.
    #[test]
    fn an_unresolved_reference_names_its_id_and_a_resolved_one_does_not() {
        let (d, file) =
            crate::agg::tests::multilink_session_declaring_after_the_reference_with_file();
        let unresolved = fields_json(&d, &file, None, None);
        let (d, file) =
            crate::agg::tests::multilink_session_declaring_on_the_later_link_carrying_with_file(
                crate::agg::tests::push_for_item_713(),
            );
        let later_link = fields_json(&d, &file, None, None);
        let (d, file) = crate::agg::tests::orphan_flow_session_with_file();
        let own_flow = fields_json(&d, &file, None, None);

        let triples = carried_triples(&unresolved);
        assert!(
            triples
                .iter()
                .any(|(k, c, _)| *k == "null" && *c == "\"no_declaration\""),
            "the capture must hold an unresolved reference: {triples:?}"
        );
        assert_eq!(
            triples
                .iter()
                .filter(|(k, c, i)| *k == "null" && *c == "\"no_declaration\"" && *i == "7")
                .count(),
            1,
            "the unresolved reference must name id 7, as a bare number: {triples:?}"
        );
        for (name, doc) in [
            ("a reference before its declaration", &unresolved),
            ("a declaration on the later link", &later_link),
            ("a handshakeless flow", &own_flow),
        ] {
            let triples = carried_triples(doc);
            assert!(!triples.is_empty(), "{name}: no carried entry at all");
            for (key, cause, id) in &triples {
                assert_ne!(*id, "<absent>", "{name}: an entry has no `keyexpr_id` key");
                assert_eq!(
                    *cause == "null",
                    *id == "null",
                    "{name}: the id is present exactly when the cause is: \
                     {key} {cause} {id}"
                );
                assert!(
                    *key == "null" || *id == "null",
                    "{name}: a key that resolved names no id: {key} {cause} {id}"
                );
            }
        }
        // Resolved entries really do exist in the two controls, or the loop above
        // only graded unresolved ones.
        assert!(
            carried_triples(&later_link)
                .iter()
                .any(|(k, _, i)| *k == "\"demo/temp\"" && *i == "null"),
            "a resolved entry must write `keyexpr_id` as null"
        );
    }

    /// Every `(keyexpr_cause, keyexpr_id, keyexpr_suffix)` triple the document
    /// carries, raw, with `"<absent>"` for a suffix key that is not there.
    fn carried_suffixes(doc: &str) -> Vec<(&str, &str, &str)> {
        crate::doc_revision::object_scopes(doc)
            .into_iter()
            .filter_map(|scope| {
                let cause = scope.iter().find(|(k, _)| *k == "keyexpr_cause")?.1;
                let id = scope.iter().find(|(k, _)| *k == "keyexpr_id")?.1;
                let suffix = scope
                    .iter()
                    .find(|(k, _)| *k == "keyexpr_suffix")
                    .map_or("<absent>", |(_, v)| *v);
                Some((cause, id, suffix))
            })
            .collect()
    }

    /// AN UNRESOLVED REFERENCE NAMES ITS SUFFIX TOO (revision 58), verbatim.
    ///
    /// A sender with fixed key ids names `<id>` and `<id>/@sidecar` with one id,
    /// and the id alone reads the two as one reference. The same capture is
    /// written twice, its reference carrying a suffix and carrying none:
    ///
    /// * with one, the unresolved entry says `7` AND `"/@sidecar"`;
    /// * with none, it says `7` and `null`, which is a value and not an absence;
    /// * in both, every entry has the key, and no entry that is not a miss
    ///   carries a suffix: a resolved key has its suffix appended already.
    #[test]
    fn an_unresolved_reference_names_the_suffix_it_wrote_after_its_id() {
        let (d, file) =
            crate::agg::tests::multilink_session_declaring_after_the_reference_carrying_with_file(
                crate::agg::tests::push_for_item_713_with_suffix("/@sidecar"),
            );
        let suffixed = fields_json(&d, &file, None, None);
        let (d, file) =
            crate::agg::tests::multilink_session_declaring_after_the_reference_with_file();
        let bare = fields_json(&d, &file, None, None);

        fn misses(doc: &str) -> Vec<(&str, &str, &str)> {
            carried_suffixes(doc)
                .into_iter()
                .filter(|(c, _, _)| *c != "null")
                .collect()
        }
        assert_eq!(
            misses(&suffixed),
            vec![("\"no_declaration\"", "7", "\"/@sidecar\"")],
            "the unresolved reference must name id 7 and its suffix: {suffixed}"
        );
        assert_eq!(
            misses(&bare),
            vec![("\"no_declaration\"", "7", "null")],
            "a reference that wrote no suffix says null: {bare}"
        );
        for (name, doc) in [("suffixed", &suffixed), ("bare", &bare)] {
            let all = carried_suffixes(doc);
            assert!(!all.is_empty(), "{name}: no carried entry at all");
            for (cause, id, suffix) in &all {
                assert_ne!(
                    *suffix, "<absent>",
                    "{name}: an entry has no `keyexpr_suffix`"
                );
                assert!(
                    *cause != "null" || *suffix == "null",
                    "{name}: only a miss carries a suffix: {cause} {id} {suffix}"
                );
            }
        }
    }

    /// Every `Push` entry's `(keyexpr, keyexpr_cause, keyexpr_carriage)`, raw,
    /// with `"<absent>"` for a carriage key that is not there.
    fn push_carriages(doc: &str) -> Vec<(&str, &str, &str)> {
        crate::doc_revision::object_scopes(doc)
            .into_iter()
            .filter(|scope| {
                scope
                    .iter()
                    .any(|(k, v)| *k == "message" && *v == "\"Push\"")
            })
            .filter_map(|scope| {
                let key = scope.iter().find(|(k, _)| *k == "keyexpr")?.1;
                let cause = scope.iter().find(|(k, _)| *k == "keyexpr_cause")?.1;
                let carriage = scope
                    .iter()
                    .find(|(k, _)| *k == "keyexpr_carriage")
                    .map_or("<absent>", |(_, v)| *v);
                Some((key, cause, carriage))
            })
            .collect()
    }

    /// HOW THE WIRE CARRIED THE KEY IS WRITTEN RESOLVED OR NOT (revision 65).
    ///
    /// `keyexpr_id` and `keyexpr_suffix` are written only on a miss, so a
    /// resolved `demo/temp` said nothing about whether the sender wrote it
    /// whole, as the id it declared, or as that id and a suffix; a reader with
    /// no tree could not tell. Each way is one capture here, with the id
    /// declared before the reference (resolved) and after it (a miss):
    ///
    /// * scope 0 and a suffix is `whole_key`;
    /// * id 7 alone is `id`, resolved and missed alike;
    /// * id 7 and a suffix is `id_and_suffix`, resolved and missed alike.
    ///
    /// Every other entry carries the key too: an entry with a reference names
    /// its carriage and an entry with none says `null`.
    #[test]
    fn how_the_wire_carried_a_key_is_written_whether_it_resolved_or_not() {
        use crate::agg::tests::{
            multilink_session_declaring_after_the_reference_carrying_with_file as missed,
            multilink_session_declaring_on_the_later_link_carrying_with_file as declared,
            push_naming,
        };
        let cases = [
            (
                "a whole key",
                declared(push_naming(0, Some("demo/whole"))),
                ("\"demo/whole\"", "null", "\"whole_key\""),
            ),
            (
                "a declared id",
                declared(push_naming(7, None)),
                ("\"demo/temp\"", "null", "\"id\""),
            ),
            (
                "a declared id and a suffix",
                declared(push_naming(7, Some("/x"))),
                ("\"demo/temp/x\"", "null", "\"id_and_suffix\""),
            ),
            (
                "an id the tables do not answer",
                missed(push_naming(7, None)),
                ("null", "\"no_declaration\"", "\"id\""),
            ),
            (
                "an id and a suffix the tables do not answer",
                missed(push_naming(7, Some("/@sidecar"))),
                ("null", "\"no_declaration\"", "\"id_and_suffix\""),
            ),
        ];
        for (name, (d, file), want) in cases {
            let doc = fields_json(&d, &file, None, None);
            assert_eq!(push_carriages(&doc), vec![want], "{name}: {doc}");
            let scopes = crate::doc_revision::object_scopes(&doc);
            let entries: Vec<_> = scopes
                .iter()
                .filter(|scope| scope.iter().any(|(k, _)| *k == "keyexpr_source"))
                .collect();
            assert!(
                entries.len() > 1,
                "{name}: only the Push was written: {doc}"
            );
            for scope in entries {
                let get = |key: &str| scope.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
                let carriage = get("keyexpr_carriage");
                assert!(
                    carriage.is_some(),
                    "{name}: an entry has no carriage: {scope:?}"
                );
                let referenced =
                    get("keyexpr") != Some("null") || get("keyexpr_cause") != Some("null");
                assert_eq!(
                    carriage != Some("null"),
                    referenced,
                    "{name}: a carriage is written exactly where a key is referenced: {scope:?}"
                );
            }
        }
    }

    /// THE PROPERTY THE PER-FLOW RULE PROTECTED, kept in this document: a flow
    /// whose session is unknown still resolves its OWN declarations.
    ///
    /// The fallback is not "give up", it is "the pre-R2458 reach". Without this
    /// the `no_session` arm above would be satisfied by a build that had simply
    /// stopped resolving on unattributed flows — a regression wearing the new
    /// word as a costume.
    #[test]
    fn a_field_row_on_a_handshakeless_flow_still_resolves_its_own_declaration() {
        let (d, file) = crate::agg::tests::orphan_flow_session_with_file();
        let doc = fields_json(&d, &file, None, None);
        let pairs = carried_keys(&doc);
        let resolved = pairs
            .iter()
            .filter(|(key, _)| *key == "\"orphan/topic\"")
            .count();
        assert!(
            resolved >= 2,
            "the flow declared `orphan/topic` and referenced it, and both \
             entries must name it: {pairs:?} in {doc}"
        );
        assert!(
            pairs.iter().all(|(_, cause)| *cause == "null"),
            "nothing on this flow is unresolved, so no entry says why: {pairs:?}"
        );
    }

    /// R2100 (open-debt item 509) — THE FIELD DOCUMENT'S KEY SET IS PINNED
    /// AGAINST ITS REVISION.
    ///
    /// The census document got this at R311y923 and this one did not, which is
    /// half of what item 509 measured: `fields_json.rs` was named in the same
    /// breath as `census_json.rs` and had neither a revision nor a pin. A
    /// consumer of `wz_dissect_pcap_fields` had no way to be told a key had
    /// moved and the author had nothing that would notice.
    ///
    /// # The fixture is the RICH one, on purpose
    ///
    /// `census_json::tests::every_plane_capture_with_file` carries declares,
    /// interests, a Put, a Query and its closing Reply — so the document it
    /// produces reaches the row renderers rather than one KeepAlive's worth of
    /// them. A pin taken over a thin capture silently stops covering every key
    /// that capture never reaches, which is a gate that reads green while the
    /// keys it was written for go unwatched.
    ///
    /// ⚠ R2175 (open-debt item 552) — THE `declarations: None` READING WAS
    /// WRONG, and it is corrected here rather than argued with.
    ///
    /// This test used to drive the mapping argument as `None`, on the note that
    /// "a payload map is the operator's input, not the capture's, and the keys
    /// it adds belong to a revision that declares them". The first half is
    /// true; the second described something that had not happened. MEASURED:
    /// with a mapping supplied the document gains fifteen keys —
    /// `payload_decode`, `state`, `descriptor_bytes`, `under`, `wrong` and the
    /// rest — and revision 1 declared not one of them. So the subtree was
    /// emitted to consumers, pinned by nothing, and two rounds (R2025 item 285,
    /// R2170 item 546) added keys to it with no number moving. The pin's own
    /// paragraph above — "a pin taken over a thin capture silently stops
    /// covering every key that capture never reaches" — was true of this test.
    ///
    /// Both branches now, which is `wz-capi-dissect`'s ruling for the two
    /// verdict documents applied here: a pin over one branch leaves the other's
    /// keys unwatched, and that is a gate reading green over half a contract.
    /// The union is compared against `newest`, not against `FIELDS_R1_KEYS` by
    /// name — R2123's correction on the census, which this test had not had.
    ///
    /// R2211 (open-debt item 565) — THE MARKER NAMES REACH THE FIELD DOCUMENT,
    /// and this is the half of that item that was already true.
    ///
    /// # Why nobody could see it
    ///
    /// Item 565 was filed as "the `First` / `Drop` markers do not go out to the
    /// consumption surface", on a sweep that read `fields_json.rs`,
    /// `census_json.rs` and `doc_revision.rs` for the words. Neither emitter
    /// spells them and no document key is named for them, so the sweep found an
    /// absence — and the names were arriving all along, from
    /// `ext_name::FRAGMENT`'s rows (`0x2 -> "first"`, `0x3 -> "drop"`) through
    /// `dissect::walk_ext_entry`, which pushes the row's name as an `ext_name`
    /// FIELD. A value, in a tree, produced by a table one crate over: the one
    /// shape a grep for the word cannot reach.
    ///
    /// So this test exists to make the fact ASKABLE rather than re-derivable.
    /// The half that genuinely had no surface — what the markers CAUSED — is
    /// the census's `fragment_chains` object, added the same round.
    ///
    /// # The control
    ///
    /// The same fixture with no ext chain at all. It must render neither name,
    /// or this test would pass on a document that names every extension it has
    /// ever heard of regardless of what the capture carried.
    /// R2706 — A COMPLETED CHAIN'S RECORDS REACH THIS DOCUMENT, WITH NO OFFSET.
    ///
    /// The reporting consumer measured the gap this closes: 85 of 99 rows in
    /// its frozen capture were `Fragment`s, the census attributed the 5 `Push`es
    /// those chains carried (`unlocatable_records = 5`), and the field document
    /// had no row from which a reader could learn that any of them happened.
    /// Not an empty answer — an absent one, which a consumer cannot tell from
    /// "this traffic carried nothing".
    ///
    /// # What is asserted, and what deliberately is not
    ///
    /// That the record arrives NAMED, with its key, and with its location
    /// declared absent rather than fabricated. The span is NOT asserted to be
    /// anything, because there is nothing in the capture for it to be: the
    /// buffer those bytes were joined in exists only inside the reader, and
    /// `PassiveFrame::batch_offset`'s own doc gives the rule this follows —
    /// "handing out the buffer's offset is how a fabricated coordinate gets
    /// read as a measured one". `a_reassembled_record_declines_the_offset it
    /// never had` is the same verdict one plane over, where the selector
    /// answers `undecided`.
    ///
    /// # The control
    ///
    /// The same record contiguous on the wire. It must name the `Push` too, or
    /// this test would pass on an emitter that prints the word for every
    /// capture; and its entry must carry a span, or "the location is absent"
    /// would be this document's answer everywhere and say nothing here.
    #[test]
    fn a_completed_chains_records_are_named_in_the_field_document() {
        use crate::datagram_tests::{push, sender_space};
        let record = push(sender_space(0, Some("split/across")), &[0u8; 8]);
        let (d, file) = crate::datagram_tests::reassembled_record_dissection_with_file(&record);

        // ANTI-VACUITY: the chain really completed, measured by the plane that
        // already answers for it. Without this, a capture whose fragments never
        // joined would leave the assertion below with no subject.
        let census = crate::agg::aggregate(&d);
        assert_eq!(
            census.records(),
            1,
            "the fragment chain must complete, or this fixture is not the subject"
        );

        // `(message, keyexpr)` off the same `object_scopes` walk `carried_keys`
        // uses, rather than a `doc.contains`: a substring would be satisfied by
        // the word appearing anywhere in the document, including inside the
        // `fields` tree of a row that carried nothing.
        // `top_level_entries` hands back the RAW value slice, quotes included,
        // so the words are unquoted here rather than compared against quoted
        // literals -- which would read as a typo the first time one was wrong.
        let named = |doc: &str| -> Vec<(String, String)> {
            let unquote = |v: &str| v.trim_matches('"').to_string();
            crate::doc_revision::object_scopes(doc)
                .into_iter()
                .filter_map(|scope| {
                    let message = scope.iter().find(|(k, _)| *k == "message")?.1;
                    let key = scope.iter().find(|(k, _)| *k == "keyexpr")?.1;
                    Some((unquote(message), unquote(key)))
                })
                .collect()
        };

        let doc = fields_json(&d, &file, None, None);
        let pairs = named(&doc);
        assert!(
            pairs.iter().any(|(m, _)| m == "Push"),
            "the record a completed chain carried must be NAMED in the field \
             document; the census attributes it and this document did not \
             mention it: {doc}"
        );
        assert!(
            pairs
                .iter()
                .any(|(m, k)| m == "Push" && k == "split/across"),
            "and it must carry the key it travelled under: {doc}"
        );

        // THE CONTROL: the same session and the same record, carried in ONE
        // frame. It must name the Push under the ORDINARY `carried` of a walked
        // row -- so the claim above is about a chain rather than about an
        // emitter that prints the word for every capture -- and its row must
        // report `carried_state: batch`, which is what makes `reassembled` a
        // measured verdict rather than this document's only answer.
        let (contiguous, control_file) =
            crate::datagram_tests::contiguous_record_dissection_with_file(&record);
        let control = fields_json(&contiguous, &control_file, None, None);
        assert!(
            named(&control).iter().any(|(m, _)| m == "Push"),
            "the control must name the Push: {control}"
        );
        assert!(
            control.contains("\"carried_state\":\"batch\""),
            "the control's frame must report the ordinary batch state: {control}"
        );
        assert!(
            !control.contains("\"carried_state\":\"reassembled\""),
            "and nothing in it was reassembled: {control}"
        );
    }

    /// R2706 — A BODY THE SESSION COULD NOT DECOMPRESS SAYS SO.
    ///
    /// The reporting consumer asked what this document does with a `Frame` on a
    /// session that negotiated compression, and said it could not produce such
    /// a capture to find out. This tree has had one since R311y621; what it did
    /// not have was this document rendered over it.
    ///
    /// The answer WAS: `dissect_batch` carries no lz4 (`grep -ci decompress`
    /// over `dissect.rs` answers 0), so it walked the compressed bytes and
    /// halted at whatever record first failed — reporting a MID word that a
    /// reader cannot tell apart from one this build's wire vintage genuinely
    /// does not know. The bytes were there and unreadable, and the document
    /// said something else.
    ///
    /// The answer IS `undecompressible`, from the session that negotiated the
    /// compression and knows.
    ///
    /// # The control
    ///
    /// The same shape of session WITHOUT the compression offer. Its frame must
    /// report `batch`, or this test would pass on a document that says
    /// `undecompressible` about every frame it cannot walk.
    #[test]
    fn a_body_the_session_could_not_decompress_says_so_in_the_field_document() {
        let (d, file) = crate::datagram_tests::compressed_session_dissection_with_file();
        let doc = fields_json(&d, &file, None, None);
        assert!(
            doc.contains("\"carried_state\":\"undecompressible\""),
            "a frame whose body the session could not open must say so: {doc}"
        );
        // AND THE WALK FABRICATED NOTHING, which is the half of the consumer's
        // question that was about damage rather than absence: "it walks the
        // compressed bytes and reports whatever records fall out of them" would
        // be worse than silence.
        //
        // The batch is now in upstream's shape, header byte first,
        // and the session stands ONE record for the whole unopened batch. The
        // second walk over those wire bytes must DECLINE rather than name a
        // tree: they are a header and lz4, not a message.
        assert!(
            doc.contains("\"declined\":"),
            "the row over an unopened lz4 batch must be declined: {doc}"
        );
        assert!(
            !doc.contains("\"message\":\"Push\"") && !doc.contains("\"message\":\"Declare\""),
            "and it must invent no network record out of compressed bytes: {doc}"
        );

        // THE CONTROL: the same handshake without the offer, carrying a record
        // this build CAN read.
        let record = crate::datagram_tests::push(
            crate::datagram_tests::sender_space(0, Some("plain/text")),
            &[0u8; 8],
        );
        let (plain_d, plain_file) =
            crate::datagram_tests::contiguous_record_dissection_with_file(&record);
        let control = fields_json(&plain_d, &plain_file, None, None);
        assert!(
            control.contains("\"carried_state\":\"batch\""),
            "the control's frame must read as an ordinary batch: {control}"
        );
        assert!(
            !control.contains("\"carried_state\":\"undecompressible\""),
            "and nothing in it was undecompressible: {control}"
        );
    }

    /// An lz4 BLOCK holding `bytes` as one literal run, and nothing else.
    ///
    /// Written from the block format rather than produced by `lz4_flex`, so the
    /// input these tests hand the reader does not come from the library that
    /// reads it: a token whose high nibble is the literal length (15 meaning
    /// "more follows, in 255-steps"), then the literals. A block that ends in a
    /// literal run is the format's own required tail, so this is a complete and
    /// valid block — larger than its input, which upstream would never SEND
    /// (it keeps the raw form then) and which a receiver decodes all the same.
    fn lz4_literal_block(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let n = bytes.len();
        if n < 15 {
            out.push((n as u8) << 4);
        } else {
            out.push(0xF0);
            let mut rest = n - 15;
            while rest >= 255 {
                out.push(255);
                rest -= 255;
            }
            out.push(rest as u8);
        }
        out.extend_from_slice(bytes);
        out
    }

    /// A COMPRESSION-NEGOTIATED LINK PUTS A BATCH HEADER IN FRONT
    /// OF EVERY BATCH, and the reader must strip it before it reads a message.
    ///
    /// Upstream: once a side has sent its `Open`, every batch it sends on a
    /// link that negotiated compression is `[BatchHeader][payload]`, and bit 0
    /// of the header says whether the WHOLE payload is lz4:
    ///
    /// `io/zenoh-transport/src/common/batch.rs` @ `let zslice = self.decompress(p, buff)?;`
    ///
    /// This is the bit-CLEAR arm: the payload is the batch as it would otherwise be,
    /// so the record must be read with no lz4 in the build at all. Reading the
    /// header byte as a transport MID is the failure this names.
    #[test]
    fn a_raw_batch_behind_a_clear_batch_header_is_read_as_the_batch() {
        let record = crate::datagram_tests::push(
            crate::datagram_tests::sender_space(0, Some("zip/raw")),
            &[1u8; 8],
        );
        let mut unit = alloc::vec![0x00u8];
        unit.extend_from_slice(&crate::datagram_tests::frame_datagram(&record));
        let (d, file) = crate::datagram_tests::compressed_session_with_unit(unit);
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(
            scoped(&doc, "message", &["message", "keyexpr"])
                .iter()
                .filter(|e| e[..] == ["Push", "zip/raw"])
                .count(),
            1,
            "the Push behind a clear batch header must be read: {doc}"
        );
    }

    /// AND THE BIT-SET ARM: the whole batch is lz4, and a build
    /// whose decoder opens lz4 reads the records inside it, while a build that
    /// cannot says `undecompressible` and invents nothing.
    ///
    /// The arm is the decoder's (`OPENS_LZ4_BATCHES`), not this crate's
    /// `compression`: a test build of several crates can turn the decoder's on
    /// through another crate's graph while this crate's stays off.
    ///
    /// The body is a literal-only lz4 block built from the format, see
    /// [`lz4_literal_block`].
    #[test]
    fn an_lz4_batch_is_read_when_this_build_has_lz4_and_named_when_it_does_not() {
        let record = crate::datagram_tests::push(
            crate::datagram_tests::sender_space(0, Some("zip/ped")),
            &[2u8; 8],
        );
        let mut unit = alloc::vec![0x01u8];
        unit.extend_from_slice(&lz4_literal_block(&crate::datagram_tests::frame_datagram(
            &record,
        )));
        let (d, file) = crate::datagram_tests::compressed_session_with_unit(unit);
        let doc = fields_json(&d, &file, None, None);
        let pushes = scoped(&doc, "message", &["message", "keyexpr"])
            .iter()
            .filter(|e| e[..] == ["Push", "zip/ped"])
            .count();
        if wz_session_core::passive::OPENS_LZ4_BATCHES {
            assert_eq!(
                pushes, 1,
                "lz4 is in this build, so the Push is read: {doc}"
            );
            assert!(
                !doc.contains("\"carried_state\":\"undecompressible\""),
                "{doc}"
            );
        } else {
            assert_eq!(pushes, 0, "no lz4 here, so nothing is read: {doc}");
            assert!(
                doc.contains("\"carried_state\":\"undecompressible\""),
                "and the row says why: {doc}"
            );
        }
    }

    #[test]
    fn a_fragments_chain_boundary_markers_are_named_in_the_field_document() {
        let (d, file) =
            crate::datagram_tests::marked_fragment_dissection_with_file(&[(0, true, true, true)]);
        let doc = fields_json(&d, &file, None, None);
        assert!(
            doc.contains("\"first\""),
            "the `0x2 First` marker must reach the field document by NAME: {doc}"
        );
        assert!(doc.contains("\"drop\""), "and so must `0x3 Drop`: {doc}");

        let (plain, plain_file) =
            crate::datagram_tests::marked_fragment_dissection_with_file(&[(0, true, false, false)]);
        let control = fields_json(&plain, &plain_file, None, None);
        assert!(
            !control.contains("\"first\"") && !control.contains("\"drop\""),
            "a Fragment carrying no ext chain must name neither, or the \
             assertion above is about the emitter's vocabulary rather than \
             about this capture: {control}"
        );
    }

    /// Revision 69 — a `First` that restarts its key says on its row which
    /// chain it ended, and the stranded chain is listed as superseded.
    ///
    /// The control is the same capture with the second marker left off: the
    /// fragment then continues the chain, and no row says `displaced`.
    #[test]
    fn a_restart_names_the_chain_it_displaced_on_its_row() {
        let displaced_words = |doc: &str| -> Vec<String> {
            crate::doc_revision::json_string_values(doc)
                .into_iter()
                .filter(|(k, _)| *k == "displaced")
                .map(|(_, v)| String::from(v))
                .collect()
        };
        let (d, file) = crate::datagram_tests::marked_fragment_dissection_with_file(&[
            (0, true, true, false),
            (1, true, true, false),
        ]);
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(
            displaced_words(&doc),
            ["superseded"],
            "the restarting row, and only it, names the chain it ended: {doc}"
        );
        assert!(
            doc.contains(
                "\"outcome\":\"begun\",\"reason\":null,\"chain_id\":1,\
                 \"index\":0,\"offset\":0,\"length\":2"
            ),
            "the restart's own outcome is its new chain's: {doc}"
        );
        assert!(
            doc.contains("\"chain_id\":0,\"ending\":\"superseded\",\"reason\":null"),
            "the stranded chain is listed as superseded: {doc}"
        );

        let (plain, plain_file) = crate::datagram_tests::marked_fragment_dissection_with_file(&[
            (0, true, true, false),
            (1, true, false, false),
        ]);
        let control = fields_json(&plain, &plain_file, None, None);
        assert!(
            displaced_words(&control).is_empty(),
            "a continuation displaces nothing: {control}"
        );
        assert!(
            control.contains("\"displaced\":null"),
            "and the key is written on every chain object: {control}"
        );
        assert!(!control.contains("\"ending\":\"superseded\""), "{control}");
    }

    /// Revision 70 — each half says what origin its `Open` announced and
    /// whether that is zenoh's derivation over the two zids. A, the low side,
    /// announces the derived origin; B announces a constant, the control.
    #[test]
    fn a_halfs_announced_origin_is_judged_against_zenohs_derivation() {
        use crate::datagram_tests::{init_datagram, open_datagram_announcing, udp_packet};
        let capture = |messages: &[(bool, Vec<u8>)]| {
            let packets: Vec<Vec<u8>> = messages
                .iter()
                .map(|(from_low, message)| {
                    if *from_low {
                        udp_packet([10, 0, 0, 1], 43210, [10, 0, 0, 2], 7447, message)
                    } else {
                        udp_packet([10, 0, 0, 2], 7447, [10, 0, 0, 1], 43210, message)
                    }
                })
                .collect();
            let refs: Vec<(u32, u32, &[u8])> = packets
                .iter()
                .enumerate()
                .map(|(i, p)| (i as u32, 0u32, p.as_slice()))
                .collect();
            let file = crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &refs);
            let d = crate::Dissection::from_capture(&file).expect("the capture reads");
            (d, file)
        };
        let inits = [
            (true, init_datagram(false, &[])),
            (false, init_datagram(true, &[])),
        ];
        let (d, _) = capture(&inits);
        let mask = d.datagram_flows()[0]
            .session
            .context()
            .sn_mask()
            .expect("the InitAck states the ring");
        // Both Inits state the zid `AA AA AA AA`.
        let derived = wz_session_core::initial_sn::zenoh_initial_sn(&[0xAA; 4], &[0xAA; 4], mask);
        let constant = if derived == 0 { 1 } else { 0 };
        let mut messages = inits.to_vec();
        messages.push((true, open_datagram_announcing(false, derived)));
        messages.push((false, open_datagram_announcing(true, constant)));
        let (d, file) = capture(&messages);
        let doc = fields_json(&d, &file, None, None);
        let words: Vec<&str> = crate::doc_revision::json_string_values(&doc)
            .into_iter()
            .filter(|(k, _)| *k == "initial_sn_derivation")
            .map(|(_, v)| v)
            .collect();
        assert_eq!(words, ["derived", "not_derived"], "a then b: {doc}");
        assert!(
            doc.contains(&alloc::format!("\"initial_sn\":{derived},")),
            "the announced origin is written: {doc}"
        );

        // Before any Open, nothing is announced and nothing is judged.
        let (d, file) = capture(&inits);
        let doc = fields_json(&d, &file, None, None);
        assert!(
            doc.contains("\"initial_sn\":null,\"initial_sn_derivation\":null"),
            "{doc}"
        );
    }

    /// Revision 69 — a `First` with no more to follow, on a key whose chain is
    /// open, ends that chain and is a whole chain of its own: it is not joined
    /// to the chain it stranded.
    #[test]
    fn a_restart_that_is_its_whole_chain_does_not_join_the_chain_it_ended() {
        let (d, file) = crate::datagram_tests::marked_fragment_dissection_with_file(&[
            (0, true, true, false),
            (1, false, true, false),
        ]);
        let doc = fields_json(&d, &file, None, None);
        assert!(
            doc.contains(
                "\"outcome\":\"reassembled\",\"reason\":null,\"chain_id\":1,\
                 \"index\":0,\"offset\":0,\"length\":2"
            ),
            "the restart is chain 1 from its first byte: {doc}"
        );
        assert!(
            doc.contains("\"chain_id\":0,\"ending\":\"superseded\",\"reason\":null"),
            "and chain 0 ended superseded: {doc}"
        );
        let words: Vec<&str> = crate::doc_revision::json_string_values(&doc)
            .into_iter()
            .filter(|(k, _)| *k == "displaced")
            .map(|(_, v)| v)
            .collect();
        assert_eq!(words, ["superseded"], "{doc}");
    }

    /// The row and flow objects revision 14 added, RENDERED FROM
    /// THEIR OWN TYPES, one per word.
    ///
    /// The rule `the_field_documents_payload_plane_is_pinned_over_every_arm`
    /// states, applied to five new families: no one capture reaches every SN
    /// verdict, every router outcome and reason, every band and every phase,
    /// and a fixture that stopped reaching one would take that word out of the
    /// pinned population in silence. Each walk is bound to an exhaustive
    /// match, so a variant added later joins here at `cargo build`.
    /// What a writer of an object's members writes after a member, as the
    /// text a document holds it: each key with the comma before it.
    fn members(write: impl FnOnce(&mut JsonOut)) -> String {
        let mut out = String::new();
        JsonOut::members_onto(&mut out, write);
        out
    }

    /// What a writer writes onto `opened`, which ends where a value or the
    /// first member of an object belongs.
    fn onto(opened: &str, write: impl FnOnce(&mut JsonOut)) -> String {
        let mut out = String::from(opened);
        JsonOut::value_onto(&mut out, write);
        out
    }

    fn session_arms() -> Vec<String> {
        use wz_session_core::passive::{FlowContext, SessionPhase};
        use wz_session_core::qos::Priority;
        let mut arms = Vec::new();
        let mut verdict = Some(SnVerdictWord::Baseline);
        let mut band = 0u8;
        while let Some(word) = verdict {
            // Every band too, cycled across the verdicts and then finished off
            // below, so both walks are rendered in full.
            let row = SessionRow {
                sn: Some(SnRow {
                    verdict: word,
                    missing: matches!(word, SnVerdictWord::Gap).then_some(1),
                    hole: match word {
                        SnVerdictWord::Gap => SnHole {
                            hole: Some(1),
                            ..SnHole::default()
                        },
                        SnVerdictWord::Reordered => SnHole {
                            hole: Some(1),
                            filled_sn: Some(2),
                            remaining: Some(0),
                        },
                        _ => SnHole::default(),
                    },
                    direction: Direction::A,
                    priority: Priority::from_wire(band),
                    reliable: true,
                }),
                chain: None,
            };
            arms.push(members(|out| push_session_row(&row, out)));
            band += 1;
            verdict = word.next();
        }
        while usize::from(band) < Priority::NUM {
            let row = SessionRow {
                sn: Some(SnRow {
                    verdict: SnVerdictWord::Continuous,
                    missing: None,
                    hole: SnHole::default(),
                    direction: Direction::B,
                    priority: Priority::from_wire(band),
                    reliable: false,
                }),
                chain: None,
            };
            arms.push(members(|out| push_session_row(&row, out)));
            band += 1;
        }
        let mut outcome = Some(ChainOutcome::Aborted);
        while let Some(word) = outcome {
            let row = SessionRow {
                sn: None,
                chain: Some(ChainRow {
                    outcome: word,
                    reason: None,
                    chain_id: Some(0),
                    placed: Some((0, 0, 4)),
                    sns: None,
                    held: None,
                    displaced: None,
                }),
            };
            arms.push(members(|out| push_session_row(&row, out)));
            outcome = word.next();
        }
        let mut reason = Some(ChainReason::CapacityOverflow);
        while let Some(word) = reason {
            let row = SessionRow {
                sn: None,
                chain: Some(ChainRow {
                    outcome: ChainOutcome::Aborted,
                    reason: Some(word),
                    chain_id: None,
                    placed: None,
                    sns: Some((Some(1), 3)),
                    held: Some((1, 4)),
                    displaced: None,
                }),
            };
            arms.push(members(|out| push_session_row(&row, out)));
            reason = word.next();
        }
        // Revision 69 — every `displaced` word, on the row whose fragment
        // began a chain in the place of the one it ended.
        let mut displaced = Some(DisplacedWord::Evicted);
        while let Some(word) = displaced {
            let row = SessionRow {
                sn: None,
                chain: Some(ChainRow {
                    outcome: ChainOutcome::Begun,
                    reason: None,
                    chain_id: Some(1),
                    placed: Some((0, 0, 4)),
                    sns: None,
                    held: None,
                    displaced: Some(word),
                }),
            };
            arms.push(members(|out| push_session_row(&row, out)));
            displaced = word.next();
        }
        // The phases are the session's own enum, so they are listed here and
        // held to the word walk by COUNT: a sixth `SessionPhase` fails
        // `phase_word`'s match, and a sixth word fails this assertion.
        let phases = [
            SessionPhase::Unseen,
            SessionPhase::HalfInit,
            SessionPhase::InitComplete,
            SessionPhase::Established,
            SessionPhase::Closed,
        ];
        assert_eq!(phases.len(), PhaseWord::names().len());
        for phase in phases {
            let mut out = String::new();
            // Field by field: the capabilities are private to the session's
            // crate, so a struct-update literal cannot be written here.
            let mut context = FlowContext::default();
            context.phase = phase;
            push_context(&context, &ParameterGrounds::of_context(&context), &mut out);
            arms.push(out);
        }
        // Revision 76 — every `unreachable` word on a flow's errors, and every
        // `what` word in the document's membership.
        {
            use crate::control::{
                ControlKind, ControlMessage, ControlPlane, FlowError, FlowErrors, Membership,
                Unreachable,
            };
            let at = crate::link::Endpoint::new(&[10, 0, 0, 1], 0);
            let mut errors = FlowErrors::default();
            for why in Unreachable::all() {
                errors.observe(FlowError {
                    why,
                    packet: 1,
                    from: at,
                    mtu: Some(1400),
                });
            }
            arms.push(members(|out| write_icmp_errors(&errors, out)));
            let mut plane = ControlPlane::default();
            for what in [Membership::Query, Membership::Report, Membership::Leave] {
                plane.observe(ControlMessage {
                    from: at,
                    to: at,
                    packet: 2,
                    kind: ControlKind::Membership {
                        what,
                        groups: alloc::vec![alloc::vec![224, 0, 0, 224]],
                    },
                });
            }
            arms.push(members(|out| write_membership(&plane, out)));
        }
        // Revision 78 — a TCP flow's `tcp`, with every word, and `null` for a
        // flow that is not TCP.
        {
            arms.push(members(|out| write_tcp(None, out)));
            for facts in crate::tcp_facts::tests::every_word() {
                arms.push(members(|out| write_tcp(Some(&facts), out)));
            }
        }
        // Revision 80 — the document's `dns`, with every word and an address
        // a later SYN connected to.
        {
            let plane = crate::dns::tests::every_word();
            let opened = [(crate::link::Endpoint::new(&[10, 0, 0, 2], 7447), 50)];
            arms.push(members(|out| write_dns(&plane, &opened, out)));
            let empty = crate::dns::DnsPlane::default();
            arms.push(members(|out| write_dns(&empty, &[], out)));
        }
        // Revision 79 — a flow's `handshake`: TLS with every word, WebSocket
        // with a Ping and a Pong, QUIC answered and not, and `null`.
        {
            arms.push(members(|out| write_handshake(Handshakes::default(), out)));
            for tls in crate::tls_handshake::tests::every_word() {
                arms.push(members(|out| {
                    write_handshake(
                        Handshakes {
                            tls: Some(&tls),
                            ..Handshakes::default()
                        },
                        out,
                    )
                }));
            }
            let [client, server] = crate::ws::tests::a_subprotocol_mismatch();
            arms.push(members(|out| {
                write_handshake(
                    Handshakes {
                        websocket: Some([&client, &server]),
                        ..Handshakes::default()
                    },
                    out,
                )
            }));
            for opener in [0usize, 1] {
                let quic = crate::quic::QuicCensus {
                    opener: Some(opener),
                    answered: opener == 1,
                    initials_before_answer: 2,
                    ..Default::default()
                };
                arms.push(members(|out| {
                    write_handshake(
                        Handshakes {
                            quic: Some(&quic),
                            ..Handshakes::default()
                        },
                        out,
                    )
                }));
            }
        }
        // Revision 77 — a pcapng capture's interfaces; revision 91, the packet
        // each one's section begins at.
        {
            let pcapng = crate::pcapng::write(&[(crate::link::LINKTYPE_ETHERNET, 6)], &[]);
            arms.push(members(|out| {
                write_capture_interfaces(&WholeContainer::of(&pcapng).notes, 0, out)
            }));
            let classic = [
                crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &[(1, 0, &[1][..])]),
                crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &[]),
            ]
            .concat();
            arms.push(members(|out| {
                write_capture_interfaces(&WholeContainer::of(&classic).notes, 0, out)
            }));
        }
        // Revision 81 — a comment object, which a capture whose packets carry
        // no comment never opens.
        arms.push(members(|out| {
            out.key("packet_comments");
            out.open_array();
            crate::report::write_comment(&crate::pcapng::Comment::of(b"note"), out);
            out.close_array();
        }));
        // Revision 82 — how a format was chosen, each word on a decoding that
        // read the payload and on one that was refused, an encoding schema
        // present on one and absent on the other.
        for chosen_by in crate::payload_decode::ChosenBy::ALL {
            let decoded = crate::payload_decode::PayloadDecoding::Decoded {
                keyexpr: String::from("demo/a"),
                rule: demo_rule(),
                format: String::from("json"),
                fields: Vec::new(),
                despite_encoding: None,
                typed: true,
                schema: None,
                type_hash: None,
                chosen_by,
                encoding_schema: Some(String::from("pkg.Reading")),
                sized: false,
            };
            let refused = crate::payload_decode::PayloadDecoding::Refused {
                keyexpr: String::from("demo/a"),
                rule: demo_rule(),
                format: String::from("text"),
                why: String::from("byte 0: not UTF-8"),
                chosen_by,
                encoding_schema: None,
            };
            for decoding in [decoded, refused] {
                arms.push(members(|out| {
                    out.key("payload_decode");
                    write_decoding(&decoding, out);
                }));
            }
        }
        // Revision 74 — every `open_syn` and `open_ack` word, on a context.
        {
            use wz_session_core::passive::{ShmExtEncoding, ShmHandshake};
            let mut words = alloc::collections::BTreeSet::new();
            for open in [
                None,
                Some(ShmExtEncoding::Unit),
                Some(ShmExtEncoding::Z64),
                Some(ShmExtEncoding::ZBuf),
                Some(ShmExtEncoding::Reserved),
            ] {
                let mut context = FlowContext::default();
                context.shm = ShmHandshake {
                    init_syn: Some(true),
                    init_ack: Some(true),
                    open_syn: Some(open),
                    open_ack: Some(open),
                };
                words.insert(ShmExtWord::of(open).name());
                let mut out = String::new();
                push_context(&context, &ParameterGrounds::of_context(&context), &mut out);
                arms.push(out);
            }
            assert_eq!(words.into_iter().collect::<Vec<_>>(), ShmExtWord::names());
        }
        // Every `batch_header` word, on a half.
        for header in [
            wz_session_core::passive::BatchHeader::Absent,
            wz_session_core::passive::BatchHeader::Negotiated,
            wz_session_core::passive::BatchHeader::Inferred,
        ] {
            let half = crate::HalfObservation {
                batch_header: header,
                ..crate::HalfObservation::default()
            };
            arms.push(members(|out| push_halves(&half, &half, out)));
        }
        // Revision 70 — every `initial_sn_derivation` word, on a half.
        for derivation in [
            wz_session_core::passive::InitialSnDerivation::Derived,
            wz_session_core::passive::InitialSnDerivation::NotDerived,
        ] {
            let half = crate::HalfObservation {
                initial_sn: Some(1),
                initial_sn_derivation: Some(derivation),
                ..crate::HalfObservation::default()
            };
            arms.push(members(|out| push_halves(&half, &half, out)));
        }
        // Every `basis` word, on a compression reading that carries evidence
        // wherever the word allows it, so the evidence keys are written too.
        {
            use wz_session_core::passive::{Basis, BatchHeaderEvidence, FloorReading, Reading};
            let seen = BatchHeaderEvidence {
                headed_units: 1,
                plain_units: 1,
                headed_resyncs: 1,
                plain_resyncs: 1,
            };
            let mut words = alloc::collections::BTreeSet::new();
            for (value, basis) in [
                (Some(true), Basis::Stated),
                (Some(false), Basis::Inferred),
                (None, Basis::Conflicting),
                (None, Basis::Absent),
            ] {
                words.insert(BasisWord::of(basis).name());
                let grounds = ParameterGrounds {
                    reading: Reading { value, basis },
                    evidence: [seen, seen],
                    batch_size: FloorReading::of(None, None),
                    sn_mask: FloorReading::of(None, None),
                };
                let mut out = onto("{", |out| push_compression(&grounds, out));
                out.push('}');
                arms.push(out);
            }
            assert_eq!(words.into_iter().collect::<Vec<_>>(), BasisWord::names());
        }
        // Revision 47 — every shape of a floored entry: stated, absent with a
        // floor (`at_least`), absent with none, and conflicting (`evidence`).
        {
            use wz_session_core::passive::FloorReading;
            for (stated, floor) in [
                (Some(1000), None),
                (Some(1000), Some(900)),
                (None, Some(1398)),
                (None, None),
                (Some(1000), Some(70_000)),
            ] {
                let mut out = onto("{", |out| {
                    floored("batch_size", FloorReading::of(stated, floor), out)
                });
                out.push('}');
                arms.push(out);
            }
        }
        // Every `zenoh` and `announced_version` word, from the evidence that
        // decides it, and every check with both sides observed, so the check,
        // strength and basis words are all written.
        {
            use crate::session_table::{AnnouncedVersion, ZenohVerdict};
            use crate::zenoh_evidence::tests::{crossed_no, every_check_both_ways};
            use crate::zenoh_evidence::{Observation, ZenohEvidence};
            let every_check = every_check_both_ways();
            let mut yes = ZenohEvidence::default();
            yes.observe(Observation::CookieEcho { matched: Some(8) }, 0);
            let no = crossed_no();
            let mut zenoh_words = alloc::collections::BTreeSet::new();
            let mut version_words = alloc::collections::BTreeSet::new();
            let versions = [(0, 0), (1, 0), (0, 1), (1, 1)];
            for (i, evidence) in [yes, no, every_check, ZenohEvidence::default()]
                .iter()
                .enumerate()
            {
                let (own_version, foreign_version) = versions[i];
                let versions = wz_session_core::passive::VersionEvidence {
                    own_version,
                    foreign_version,
                };
                zenoh_words.insert(ZenohVerdict::of(evidence).name());
                version_words.insert(AnnouncedVersion::of(versions).name());
                let mut out = String::new();
                push_zenoh(versions, evidence, &mut out);
                arms.push(out);
            }
            assert_eq!(
                zenoh_words.into_iter().collect::<Vec<_>>(),
                ZenohVerdict::names()
            );
            assert_eq!(
                version_words.into_iter().collect::<Vec<_>>(),
                AnnouncedVersion::names()
            );
        }
        // Revision 73 — `foreign_zenoh` null, and once per exchange, with every
        // witness word among the witnesses.
        {
            use crate::foreign_zenoh::{Recognition, RecognizedBy, Witness, WitnessKind};
            use wz_session_core::foreign_version::VersionBearing;
            arms.push(members(|out| write_foreign_zenoh(None, out)));
            let mut kinds = VersionBearing::all()
                .into_iter()
                .map(WitnessKind::Message)
                .chain([WitnessKind::Close]);
            let mut witness_words = alloc::collections::BTreeSet::new();
            for recognized_by in RecognizedBy::all() {
                let witnesses: Vec<Witness> = kinds
                    .by_ref()
                    .take(2)
                    .map(|kind| Witness {
                        kind,
                        direction: Direction::A,
                        packet: 0,
                    })
                    .collect();
                witness_words.extend(witnesses.iter().map(|w| w.kind.name()));
                let r = Recognition {
                    version: 0x08,
                    recognized_by,
                    witnesses,
                };
                arms.push(members(|out| write_foreign_zenoh(Some(&r), out)));
            }
            assert_eq!(
                witness_words.into_iter().collect::<Vec<_>>(),
                WitnessKind::names()
            );
        }
        arms.push(members(|out| {
            push_first_byte(
                Some(FirstByte {
                    packet: 0,
                    payload_offset: 0,
                    read_off: None,
                }),
                None,
                out,
            );
            push_l2(
                Some(crate::link::EthernetHeader {
                    src: [2, 0, 0, 0, 0, 1],
                    dst: [2, 0, 0, 0, 0, 2],
                    frame_offset: 0,
                    length: crate::link::ETHERNET_HEADER_LEN,
                }),
                out,
            );
        }));
        arms
    }

    /// Every object in `doc` carrying `key`, each read as the values of
    /// `fields` in that order, quotes stripped. `object_scopes` reads each
    /// object at its OWN depth, so a key is never credited to the object it is
    /// nested in.
    fn scoped<'a>(doc: &'a str, key: &str, fields: &[&str]) -> Vec<Vec<&'a str>> {
        crate::doc_revision::object_scopes(doc)
            .into_iter()
            .filter(|scope| scope.iter().any(|(k, _)| *k == key))
            .map(|scope| {
                fields
                    .iter()
                    .map(|f| {
                        scope
                            .iter()
                            .find(|(k, _)| k == f)
                            .map_or("<absent>", |(_, v)| v.trim_matches('"'))
                    })
                    .collect()
            })
            .collect()
    }

    /// R3011 — A SEQUENCE GAP THAT A JSON NUMBER WOULD MISREAD IS A STRING.
    ///
    /// `sn.missing` is the number of sequence numbers a gap skipped, read off the
    /// wire as a distance in the session's window. At the widest window (63
    /// bits) that is up to 2^62 - 2, which no host limit bounds and a reader on
    /// doubles cannot hold, so a gap past 2^53 - 1 is the digits in a string
    /// and a small one stays a number. Both are asserted on the RAW text:
    /// `scoped` strips quotes, so it cannot tell the two apart.
    #[test]
    fn a_gap_past_the_exact_integer_line_is_a_string_and_a_small_one_a_number() {
        let wide = 1u64 << 60;
        let (d, file) =
            crate::datagram_tests::wide_sn_dissection_with_file(&[1, 1 + wide, 1 + wide + 2]);
        assert_eq!(
            d.framing_health().sn_without_resolution,
            0,
            "the handshake must have resolved the numbering"
        );
        let doc = fields_json(&d, &file, None, None);
        assert!(
            doc.contains("\"missing\":\"1152921504606846975\""),
            "a gap of 2^60 - 1 is past the line: {doc}"
        );
        assert!(
            doc.contains("\"missing\":1,"),
            "a gap of one stays a bare number: {doc}"
        );
        // The rule arrived with revision 23, so the document must say a revision
        // at or past it, and say it as the envelope the table declares rather than
        // as a literal that every later revision would have to chase.
        assert!(
            crate::doc_revision::revision(crate::doc_revision::FIELDS) >= Some(23),
            "the integer rule is a revision 23 fact"
        );
        assert!(
            doc.starts_with(&alloc::format!(
                "{{{}",
                crate::doc_revision::envelope(crate::doc_revision::FIELDS)
            )),
            "and the document says the revision the table declares: {doc}"
        );
    }

    /// A LATE FRAME INTO A GAP'S HOLE IS `reordered` AND NAMES THE GAP'S HOLE.
    ///
    /// The gap row names the hole its skipped SNs make, each late frame names
    /// the same hole with the SN it filled and what the hole still lacks, a
    /// second copy of a filled SN is `out_of_window`, and every other row
    /// carries the three keys as `null`. The second hole is past the exact
    /// integer line, so its SN and its remainder are strings. Asserted on the
    /// raw text, so the key order and the integer door are both held.
    #[test]
    fn a_late_frame_into_a_gaps_hole_is_a_reordered_row_naming_the_hole() {
        let wide = 1u64 << 60;
        let (d, file) =
            crate::datagram_tests::wide_sn_dissection_with_file(&[1, 4, 2, 3, 3, 1 + wide, wide]);
        let doc = fields_json(&d, &file, None, None);
        for row in [
            r#""verdict":"baseline","missing":null,"hole":null,"filled_sn":null,"hole_remaining":null"#,
            r#""verdict":"gap","missing":2,"hole":1,"filled_sn":null,"hole_remaining":null"#,
            r#""verdict":"reordered","missing":null,"hole":1,"filled_sn":2,"hole_remaining":1"#,
            r#""verdict":"reordered","missing":null,"hole":1,"filled_sn":3,"hole_remaining":0"#,
            r#""verdict":"out_of_window","missing":null,"hole":null,"filled_sn":null,"hole_remaining":null"#,
            r#""verdict":"reordered","missing":null,"hole":2,"filled_sn":"1152921504606846976","hole_remaining":"1152921504606846971""#,
        ] {
            assert!(doc.contains(row), "{row} in {doc}");
        }
        let health = d.framing_health();
        assert_eq!(
            (
                health.sn_reordered,
                health.sn_out_of_window,
                health.sn_pending
            ),
            (3, 1, wide - 5),
            "{health:?}"
        );
        assert_eq!(
            health.sn_missing,
            health.sn_reordered + health.sn_unfilled + health.sn_pending + health.sn_untracked,
            "the parts of missing add up to it: {health:?}"
        );
    }

    /// Open-debt item 924, D9 — THE PACKET A WALK THAT SKIPPED ROWS INHERITS is
    /// the one a walk over them would have carried: at every position of every
    /// stream list, read back from the rows before it, for the row's own offset
    /// (pass one) and for its first byte (the capture-order key). Under byte
    /// ceilings, so that rows whose bytes went name no packet and the answer is
    /// an inherited one; the count of such rows is the anti-vacuity.
    #[cfg(feature = "fixtures")]
    #[test]
    fn a_packet_read_back_from_the_rows_before_is_the_one_a_walk_carries() {
        let file = crate::fixtures::stream_chain_sequence_capture(20);
        let mut unnamed = 0usize;
        for keep in [None, Some(9), Some(40), Some(120)] {
            let limits = crate::DissectionLimits {
                stream_bytes_per_direction: keep,
                ..crate::DissectionLimits::default()
            };
            let d = Dissection::from_pcap_declaring_bounded(&file, &[], &[], limits)
                .expect("the capture reads");
            for flow in d.flows() {
                let (mut carried, mut carried_order) = (0usize, 0usize);
                for (position, head) in flow.frames().heads_from(0).enumerate() {
                    assert_eq!(
                        inherited_packet(flow, 0, position).unwrap_or(0),
                        carried,
                        "{keep:?}: pass one's packet at {position}"
                    );
                    assert_eq!(
                        inherited_order_packet(flow, 0, position).unwrap_or(0),
                        carried_order,
                        "{keep:?}: the order key's packet at {position}"
                    );
                    match flow.packet_for(head.direction, head.stream_offset) {
                        Some(packet) => carried = packet,
                        None => unnamed += 1,
                    }
                    carried_order = flow
                        .packet_for(head.direction, crate::FlowDissection::first_byte(&head))
                        .unwrap_or(carried_order);
                }
            }
        }
        assert!(unnamed > 0, "no row lost the packet it names");
    }

    /// EVERY FRAGMENT ROW NAMES WHAT THE ROUTER DID WITH IT, and
    /// the rows of one chain share one identity.
    ///
    /// The sequence is chosen so each outcome the router reaches on a live
    /// chain arrives once, and so the identity is exercised across the one
    /// transition that makes it non-trivial: a `First` restart ends chain 0
    /// WITHOUT a row of its own, so an identity that followed rows rather than
    /// the router's key would run the two chains together.
    ///
    /// The SN half rides the same capture: the refused fragment is still
    /// numbered by its sender, so skipping sn 4 is a gap of one on the SAME
    /// conduit the others were judged on — the router refusing a fragment and
    /// the SN tracker counting it are two verdicts about one frame.
    #[test]
    fn each_fragment_row_names_its_chains_outcome_and_identity() {
        let (d, file) = crate::datagram_tests::marked_fragment_dissection_with_file(&[
            // (sn, more, first, drop)
            (0, true, true, false),
            (1, true, false, false),
            (2, true, true, false),
            (3, true, false, true),
            (5, true, false, false),
        ]);
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(
            scoped(&doc, "outcome", &["outcome", "reason", "chain_id"]),
            alloc::vec![
                alloc::vec!["begun", "null", "0"],
                alloc::vec!["continued", "null", "0"],
                alloc::vec!["begun", "null", "1"],
                alloc::vec!["aborted", "sender_dropped", "1"],
                alloc::vec!["refused", "missing_start_marker", "null"],
            ],
            "{doc}"
        );
        assert_eq!(
            scoped(&doc, "verdict", &["verdict", "missing"]),
            alloc::vec![
                alloc::vec!["baseline", "null"],
                alloc::vec!["continuous", "null"],
                alloc::vec!["continuous", "null"],
                alloc::vec!["continuous", "null"],
                alloc::vec!["gap", "1"],
            ],
            "{doc}"
        );
        // The conduit is the one the fixture's fragments were sent on: the `R`
        // flag set, no `ext_qos` (so the upstream default band), from the low
        // endpoint.
        // Five rows, and (revision 63) the two chains of the five that never
        // closed, listed under `ended_chains` on the same conduit. Scoped by
        // `priority`, which a conduit carries and a row's `transport_header`
        // (revision 64, which also says `reliable`) does not.
        let conduits = scoped(&doc, "priority", &["direction", "priority", "reliable"]);
        assert_eq!(conduits.len(), 7, "{doc}");
        for conduit in &conduits {
            assert_eq!(
                conduit,
                &alloc::vec!["a", wz_session_core::qos::Priority::DEFAULT.name(), "true"],
                "{doc}"
            );
        }
        // And the handshake rows, which carry no SN and touched no chain, say
        // so as `null` rather than by omitting the key.
        assert!(
            doc.matches("\"sn\":null,\"chain\":null").count() >= 4,
            "the four handshake rows must carry both keys as null: {doc}"
        );
    }

    /// AND A COMPLETED CHAIN CLOSES UNDER THE IDENTITY IT BEGAN
    /// WITH, while a chain the capture stopped inside is counted by the
    /// top-level `reassembly` group, which is the only place a chain with no
    /// closing row can be accounted for.
    #[test]
    fn a_completed_chain_closes_under_its_identity_and_an_open_one_is_counted() {
        use crate::datagram_tests::{push, sender_space};
        let record = push(sender_space(0, Some("split/across")), &[0u8; 8]);
        let (d, file) = crate::datagram_tests::reassembled_record_dissection_with_file(&record);
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(
            scoped(&doc, "outcome", &["outcome", "chain_id"]),
            alloc::vec![alloc::vec!["begun", "0"], alloc::vec!["reassembled", "0"]],
            "{doc}"
        );
        assert_eq!(
            scoped(&doc, "abandoned_at_end", &["abandoned_at_end"]),
            alloc::vec![alloc::vec!["0"]],
            "{doc}"
        );

        let (mut open, open_file) =
            crate::datagram_tests::marked_fragment_dissection_with_file(&[(0, true, true, false)]);
        // The fixture feeds packets and stops; ending the capture is the
        // caller's verb, and it is where a still-open chain is booked. Every
        // door that reads a whole file calls it.
        open.finish();
        assert!(
            open.abandoned_chains() >= 1,
            "the fixture must leave a chain open at the end, or the count below \
             has no subject"
        );
        let open_doc = fields_json(&open, &open_file, None, None);
        assert_eq!(
            scoped(&open_doc, "abandoned_at_end", &["abandoned_at_end"]),
            alloc::vec![alloc::vec![
                alloc::format!("{}", open.abandoned_chains()).as_str()
            ]],
            "{open_doc}"
        );
    }

    /// THE FLOW SAYS WHAT ITS HANDSHAKE NEGOTIATED, and a flow
    /// whose handshake this capture never saw says THAT rather than reporting
    /// the `&=` fold's starting `true` as an agreement.
    #[test]
    fn a_flows_context_is_its_negotiation_and_null_where_none_was_seen() {
        let (d, file) =
            crate::datagram_tests::marked_fragment_dissection_with_file(&[(0, true, true, false)]);
        let doc = fields_json(&d, &file, None, None);
        let fields = [
            "phase",
            "negotiated",
            "lowlatency",
            "compression",
            "qos",
            "sn_mask",
            "version",
        ];
        let context = scoped(&doc, "phase", &fields);
        assert_eq!(context.len(), 1, "one flow, one context: {doc}");
        let mask = d.datagram_flows()[0]
            .session
            .context()
            .sn_mask()
            .expect("the fixture's InitAck names a resolution");
        assert_eq!(context[0][0], "established", "{doc}");
        assert_eq!(context[0][1], "true", "{doc}");
        assert_eq!(context[0][5], alloc::format!("{mask}"), "{doc}");
        // The byte the fixture's two Inits were BUILT with (`init_datagram`
        // writes `0x09`), which is the one number here the library did not
        // produce.
        assert_eq!(
            context[0][6], "9",
            "the version the handshake announced: {doc}"
        );
        for capability in &context[0][2..5] {
            assert!(
                *capability == "true" || *capability == "false",
                "a negotiated capability is a boolean: {doc}"
            );
        }

        let (unseen, unseen_file) =
            crate::datagram_tests::midsession_fragment_dissection_with_file();
        let unseen_doc = fields_json(&unseen, &unseen_file, None, None);
        let context = scoped(&unseen_doc, "phase", &fields);
        assert!(!context.is_empty(), "{unseen_doc}");
        for flow in &context {
            assert_eq!(
                flow,
                &alloc::vec!["unseen", "false", "null", "null", "null", "null", "null"],
                "no Init was seen, so nothing was agreed and no version was announced: \
                 {unseen_doc}"
            );
        }
    }

    /// The establishment extension chain that OFFERS each capability in `ids`,
    /// one unit entry per id, built from the ext codec's own types.
    ///
    /// The continuation `Z` bit is set on every entry but the last, as
    /// `marker_chain` in the crate's datagram tests does and for the same
    /// reason: the chain serialiser is private to the crate below.
    fn capability_offers(ids: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            let entry: wz_codecs::ext_entry::ExtEntryOwned = wz_codecs::ext_entry::ExtEntryOwned {
                header: *id,
                body: wz_codecs::ext_entry::ExtEntryOwnedVariant::CodecZenohExtUnit(
                    wz_codecs::ext_unit::ExtUnit::default(),
                ),
            };
            let mut bytes = entry.as_borrowed().encode_to_vec();
            if i + 1 < ids.len() {
                bytes[0] |= wz_session_core::ext_header::EXT_FLAG_Z;
            }
            out.extend_from_slice(&bytes);
        }
        out
    }

    /// One session-scope `Close` with reason 0, the shape a peer writes when it
    /// ends a session: header `T_MID_CLOSE` with the S flag, then the reason.
    fn close_message() -> Vec<u8> {
        let mut wire = alloc::vec![
            wz_session_core::wire_const::T_MID_CLOSE | wz_codecs::wire_const::FLAG_T_CLOSE_S
        ];
        wire.extend_from_slice(&wz_codecs::close::Close { reason: 0 }.encode_to_vec());
        wire
    }

    /// One TCP stream flow as the dissection and the pcap FILE: each step is a
    /// transport message and the end that sent it (`true` is the low address),
    /// carried behind zenoh's two-byte stream length.
    fn tcp_stream_capture(steps: &[(bool, Vec<u8>)]) -> (Dissection, Vec<u8>) {
        use crate::datagram_tests::tcp_packet_reverse;

        let (mut seq_low, mut seq_high) = (1_000u32, 5_000u32);
        let mut packets: Vec<Vec<u8>> = Vec::new();
        for (from_low, message) in steps {
            let mut payload = (message.len() as u16).to_le_bytes().to_vec();
            payload.extend_from_slice(message);
            if *from_low {
                packets.push(tcp_packet(seq_low, &payload));
                seq_low += payload.len() as u32;
            } else {
                packets.push(tcp_packet_reverse(seq_high, &payload));
                seq_high += payload.len() as u32;
            }
        }
        let mut d = Dissection::new();
        let mut rows: Vec<(u32, u32, &[u8])> = Vec::new();
        for (i, packet) in packets.iter().enumerate() {
            d.push_packet(LINKTYPE_ETHERNET, i, packet);
            rows.push((0, (i as u32) * 1_000, packet.as_slice()));
        }
        let file = crate::pcap::write(LINKTYPE_ETHERNET, &rows);
        (d, file)
    }

    /// The FLAT cells of each flow's `context` object in `doc`, exactly as
    /// written and closed as an object: every key ahead of the `shm` object
    /// revision 74 added, which is held by its own tests
    /// (`session_table_tests`), and of the `parameters` object revision 45
    /// added after it, which restates them with their basis and is held by its
    /// own tests (`context_parameters`).
    fn context_objects(doc: &str) -> Vec<String> {
        const KEY: &str = "\"context\":";
        doc.match_indices(KEY)
            .map(|(at, _)| {
                let rest = &doc[at + KEY.len()..];
                let flat = rest
                    .find(",\"shm\":")
                    .expect("a context object carries its shared memory");
                alloc::format!("{}}}", &rest[..flat])
            })
            .collect()
    }

    /// The `parameters` object of each flow's `context` in `doc`, exactly as
    /// written.
    fn context_parameters(doc: &str) -> Vec<&str> {
        const KEY: &str = "\"context\":";
        doc.match_indices(KEY)
            .map(|(at, _)| {
                let rest = &doc[at + KEY.len()..];
                let from = rest
                    .find("\"parameters\":")
                    .expect("a context carries parameters")
                    + "\"parameters\":".len();
                let body = &rest[from..];
                let mut depth = 0usize;
                let end = body
                    .char_indices()
                    .find_map(|(i, c)| {
                        match c {
                            '{' => depth += 1,
                            '}' => {
                                depth -= 1;
                                if depth == 0 {
                                    return Some(i);
                                }
                            }
                            _ => {}
                        }
                        None
                    })
                    .expect("the parameters object closes");
                &body[..=end]
            })
            .collect()
    }

    /// `(name, carried_state)` of each row of `doc`, in the order written.
    ///
    /// A row starts at its `message_at` key. The row's own `name` is the first
    /// one after it, ahead of the tree whose entries also carry a `name`.
    fn rows(doc: &str) -> Vec<(&str, &str)> {
        fn after<'a>(text: &'a str, key: &str) -> &'a str {
            let at = text.find(key).expect("a row carries the key") + key.len();
            &text[at..at + text[at..].find('"').expect("a string closes")]
        }
        doc.split("\"message_at\":")
            .skip(1)
            .map(|row| {
                (
                    after(row, "\"name\":\""),
                    after(row, "\"carried_state\":\""),
                )
            })
            .collect()
    }

    /// What `context` says of a flow whose handshake was never seen and which
    /// ended in a `Close`: the session is over, nothing was negotiated, and
    /// every cell the handshake would have settled is unknown.
    const CLOSED_WITHOUT_A_HANDSHAKE: &str = "{\"phase\":\"closed\",\"negotiated\":false,\
         \"lowlatency\":null,\"compression\":null,\"qos\":null,\"patch\":null,\
         \"sn_mask\":null,\"batch_size\":null,\"version\":null}";

    /// A FLOW THAT BEGINS AT A CLOSE NEGOTIATED NOTHING, in either direction.
    ///
    /// The capture is one packet, one `Close`. `phase` is `closed` because a
    /// Close was read; `negotiated` is `false` and the three capabilities are
    /// `null` because no Init was. Before the fix the `Close` moved the phase
    /// to `closed`, and `negotiated` was read off the phase: it said `true`,
    /// and the capabilities took the starting value of the `&=` fold, `true`.
    #[test]
    fn a_flow_that_begins_at_a_close_negotiated_nothing_in_either_direction() {
        for from_low in [true, false] {
            let (d, file) = tcp_stream_capture(&[(from_low, close_message())]);
            let doc = fields_json(&d, &file, None, None);
            assert_eq!(
                context_objects(&doc),
                alloc::vec![CLOSED_WITHOUT_A_HANDSHAKE],
                "the Close came from the {} end: {doc}",
                if from_low { "low" } else { "high" }
            );
            assert_eq!(rows(&doc), alloc::vec![("Close", "nothing")], "{doc}");
        }
    }

    /// A CAPTURE THAT JOINED AFTER THE HANDSHAKE and ended in a `Close` reports
    /// no negotiation either, AND READS ITS FRAMES EXACTLY AS BEFORE.
    ///
    /// Two halves, because only the first moved. The context is the reported
    /// half: no Init was seen, so `negotiated` is `false` and the capabilities
    /// are `null` even though the session closed. The messages are the read
    /// half: the Frames of a session joined mid-way decode under the universal
    /// framing, as they did, and the second assertion is what holds that line.
    /// The two Fragments are consecutive, so their chain is followed with no ring
    /// (never a guess at a mask) and closes: `fragment`, then `reassembled`. They
    /// read `fragment_without_resolution` before the router was told the ring was
    /// unknown rather than skipped.
    #[test]
    fn a_capture_joined_after_the_handshake_reports_no_negotiation_and_reads_as_before() {
        let frame = |sn: u8| {
            let mut wire = alloc::vec![
                wz_session_core::wire_const::T_MID_FRAME
                    | wz_session_core::wire_const::FLAG_T_FRAME_R,
                sn,
            ];
            wire.extend_from_slice(&crate::datagram_tests::TWO_OAM_RECORDS);
            wire
        };
        let fragment = |sn: u8, more: bool| {
            alloc::vec![
                wz_session_core::wire_const::T_MID_FRAGMENT
                    | wz_codecs::wire_const::FLAG_T_FRAGMENT_R
                    | if more {
                        wz_codecs::wire_const::FLAG_T_FRAGMENT_M
                    } else {
                        0
                    },
                sn,
                0xAB,
                0xCD,
            ]
        };
        let (d, file) = tcp_stream_capture(&[
            (true, frame(0)),
            (false, frame(0)),
            (true, fragment(1, true)),
            (true, fragment(2, false)),
            (
                true,
                alloc::vec![wz_session_core::wire_const::T_MID_KEEP_ALIVE],
            ),
            (false, close_message()),
            (true, close_message()),
        ]);
        let doc = fields_json(&d, &file, None, None);

        assert_eq!(
            context_objects(&doc),
            alloc::vec![CLOSED_WITHOUT_A_HANDSHAKE],
            "{doc}"
        );
        // Revision 45 — what the flat cells cannot say: with no Init, the bytes
        // say the batches carry no header, so compression is `off`, inferred,
        // on the seven units, each of which reads whole only as it stands. The
        // other parameters only a handshake states are absent.
        assert_eq!(
            context_parameters(&doc),
            alloc::vec![
                "{\"compression\":{\"value\":\"off\",\"basis\":\"inferred\",\"evidence\":\
                 {\"halves\":[{\"direction\":\"a\",\"headed_units\":0,\"plain_units\":5,\
                 \"headed_resyncs\":0,\"plain_resyncs\":0},{\"direction\":\"b\",\
                 \"headed_units\":0,\"plain_units\":2,\"headed_resyncs\":0,\
                 \"plain_resyncs\":0}]}},\
                 \"lowlatency\":{\"value\":null,\"basis\":\"absent\"},\
                 \"qos\":{\"value\":null,\"basis\":\"absent\"},\
                 \"patch\":{\"value\":null,\"basis\":\"absent\"},\
                 \"sn_mask\":{\"value\":null,\"basis\":\"absent\"},\
                 \"batch_size\":{\"value\":null,\"basis\":\"absent\",\"at_least\":6},\
                 \"version\":{\"value\":null,\"basis\":\"absent\"}}"
            ],
            "{doc}"
        );
        // In capture order. The Frames and the rest read as they always did; the
        // chain the two Fragments make is followed and closes.
        assert_eq!(
            rows(&doc),
            alloc::vec![
                ("Frame", "batch"),
                ("Frame", "batch"),
                ("Fragment", "fragment"),
                ("Fragment", "reassembled"),
                ("KeepAlive", "nothing"),
                ("Close", "nothing"),
                ("Close", "nothing"),
            ],
            "{doc}"
        );
    }

    /// The four handshake messages of one session, from the low end and back:
    /// `A` offers QoS and compression, `B` offers QoS and lowlatency, so the
    /// three capabilities take three DIFFERENT outcomes under the `&=` fold
    /// (`qos` agreed, `lowlatency` and `compression` each offered by one side
    /// only). A reader that took them from either Init alone gets one of the
    /// two wrong.
    fn asymmetric_handshake() -> [(bool, Vec<u8>); 4] {
        use crate::datagram_tests::{init_datagram, open_datagram};
        use wz_session_core::ext_header::establishment_ext_id as ext;

        [
            (
                true,
                init_datagram(false, &capability_offers(&[ext::QOS, ext::COMPRESSION])),
            ),
            (
                false,
                init_datagram(true, &capability_offers(&[ext::QOS, ext::LOWLATENCY])),
            ),
            (true, open_datagram(false)),
            (false, open_datagram(true)),
        ]
    }

    /// ONE INIT NEGOTIATES NOTHING, and a `Close` after it does not change that.
    ///
    /// The session's capabilities are the `&=` of BOTH Inits' offers, so an
    /// InitSyn alone leaves them unsettled: `half_init`, `negotiated: false`,
    /// `null`. What the one Init did announce stays reported (`version`,
    /// `patch`). A `Close` that follows moves the phase and settles nothing.
    #[test]
    fn one_init_alone_negotiates_nothing_and_a_close_after_it_settles_nothing() {
        let [syn, ..] = asymmetric_handshake();
        let (d, file) = tcp_stream_capture(core::slice::from_ref(&syn));
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(
            context_objects(&doc),
            alloc::vec![
                "{\"phase\":\"half_init\",\"negotiated\":false,\"lowlatency\":null,\
                 \"compression\":null,\"qos\":null,\"patch\":0,\"sn_mask\":null,\
                 \"batch_size\":null,\"version\":9}"
            ],
            "{doc}"
        );

        let (d, file) = tcp_stream_capture(&[syn, (false, close_message())]);
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(
            context_objects(&doc),
            alloc::vec![
                "{\"phase\":\"closed\",\"negotiated\":false,\"lowlatency\":null,\
                 \"compression\":null,\"qos\":null,\"patch\":0,\"sn_mask\":null,\
                 \"batch_size\":null,\"version\":9}"
            ],
            "{doc}"
        );
    }

    /// THE INIT EXCHANGE IS THE NEGOTIATION. Both Inits seen settles every
    /// cell the context reports, with no `Open` yet, and a `Close` afterwards
    /// retracts none of it.
    ///
    /// This is the sentence the header carries, pinned on the partial
    /// handshake: `negotiated` is `true` from the second Init on, `phase` says
    /// how far the session got (`init_complete`, then `closed`), and the three
    /// capabilities are the `&=` of the two offers.
    #[test]
    fn an_init_pair_without_an_open_is_negotiated_and_a_close_after_it_keeps_it() {
        let [syn, ack, ..] = asymmetric_handshake();
        let settled = "\"negotiated\":true,\"lowlatency\":false,\"compression\":false,\
             \"qos\":true,\"patch\":0,\"sn_mask\":268435455,\"batch_size\":65535,\
             \"version\":9}";

        let (d, file) = tcp_stream_capture(&[syn.clone(), ack.clone()]);
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(
            context_objects(&doc),
            alloc::vec![alloc::format!("{{\"phase\":\"init_complete\",{settled}")],
            "{doc}"
        );

        let (d, file) = tcp_stream_capture(&[syn, ack, (true, close_message())]);
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(
            context_objects(&doc),
            alloc::vec![alloc::format!("{{\"phase\":\"closed\",{settled}")],
            "{doc}"
        );
    }

    /// THE CONTROL: a session captured from its start reports what it always
    /// did, through the `Close` that ends it.
    ///
    /// The expected text was taken from the library BEFORE the negotiation fix,
    /// so a fix that moved a cell it was not asked to move fails here and not
    /// in a consumer. Both a handshake with no offers (the shape of a stock
    /// capture) and the asymmetric one are held.
    #[test]
    fn a_session_captured_from_its_start_reports_its_negotiation_through_the_close() {
        use crate::datagram_tests::{init_datagram, open_datagram};

        let plain = alloc::vec![
            (true, init_datagram(false, &[])),
            (false, init_datagram(true, &[])),
            (true, open_datagram(false)),
            (false, open_datagram(true)),
            (false, close_message()),
        ];
        let (d, file) = tcp_stream_capture(&plain);
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(
            context_objects(&doc),
            alloc::vec![
                "{\"phase\":\"closed\",\"negotiated\":true,\"lowlatency\":false,\
                 \"compression\":false,\"qos\":false,\"patch\":0,\"sn_mask\":268435455,\
                 \"batch_size\":65535,\"version\":9}"
            ],
            "{doc}"
        );

        let mut asymmetric = asymmetric_handshake().to_vec();
        asymmetric.push((false, close_message()));
        let (d, file) = tcp_stream_capture(&asymmetric);
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(
            context_objects(&doc),
            alloc::vec![
                "{\"phase\":\"closed\",\"negotiated\":true,\"lowlatency\":false,\
                 \"compression\":false,\"qos\":true,\"patch\":0,\"sn_mask\":268435455,\
                 \"batch_size\":65535,\"version\":9}"
            ],
            "{doc}"
        );
    }

    /// How one Init carries its QoS offer: not at all, as upstream's unit
    /// `QoS`, or as its z64 `QoSLink` with a body.
    #[derive(Clone, Copy)]
    enum QosOffer {
        Absent,
        Unit,
        Link(u64),
    }

    /// One Init datagram carrying `offer`, the entry built out of the ext
    /// codec's own types at the id `wz-session-core` names (the one-entry chain
    /// needs no continuation bit).
    fn init_offering(is_ack: bool, offer: QosOffer) -> Vec<u8> {
        use crate::datagram_tests::init_datagram;
        use wz_session_core::ext_header::{establishment_ext_id as ext, EXT_ENC_Z64};

        let chain = match offer {
            QosOffer::Absent => Vec::new(),
            QosOffer::Unit => capability_offers(&[ext::QOS]),
            QosOffer::Link(value) => {
                let entry: wz_codecs::ext_entry::ExtEntryOwned =
                    wz_codecs::ext_entry::ExtEntryOwned {
                        header: ext::QOS | EXT_ENC_Z64,
                        body: wz_codecs::ext_entry::ExtEntryOwnedVariant::CodecZenohExtZint(
                            wz_codecs::ext_zint::ExtZint { value },
                        ),
                    };
                entry.as_borrowed().encode_to_vec()
            }
        };
        init_datagram(is_ack, &chain)
    }

    /// The flow's `context` object for a handshake whose Inits carry `syn` and
    /// `ack`, with nothing after the Init pair.
    fn context_of_inits(syn: QosOffer, ack: QosOffer) -> String {
        let (d, file) = tcp_stream_capture(&[
            (true, init_offering(false, syn)),
            (false, init_offering(true, ack)),
        ]);
        let doc = fields_json(&d, &file, None, None);
        let contexts = context_objects(&doc);
        assert_eq!(contexts.len(), 1, "{doc}");
        contexts[0].to_string()
    }

    /// A `QoSLink` body with a band: RealTime(1) to DataHigh(4), the tag bit 1
    /// and the bytes at shifts 3 and 11, which is what upstream's `to_u64`
    /// writes for an endpoint carrying `prio=1-4`.
    const BAND_BODY: u64 = 0b010 | (1 << 3) | (4 << 11);

    /// A SESSION WHOSE INITS CARRY QOS AS THE Z64 `QoSLink` READS `qos: true`.
    ///
    /// Upstream sends the z64 form when the endpoint has `prio=` or `rel=`
    /// metadata, and an acceptor answers a unit offer with the z64 form when it
    /// has metadata of its own. The fold counted only the unit form, so a
    /// session that negotiated QoS read `negotiated: true` beside `qos: false`.
    /// All four pairings of the two forms are the same session.
    ///
    /// The control is the unit pair, whose text was taken from the library
    /// BEFORE the fix: a fix that moved a cell it was not asked to move fails
    /// there.
    #[test]
    fn a_session_whose_inits_carry_qos_in_either_form_reads_qos_true() {
        let qos_agreed = "{\"phase\":\"init_complete\",\"negotiated\":true,\
             \"lowlatency\":false,\"compression\":false,\"qos\":true,\"patch\":0,\
             \"sn_mask\":268435455,\"batch_size\":65535,\"version\":9}";
        for (syn, ack, shape) in [
            (QosOffer::Unit, QosOffer::Unit, "unit / unit (the control)"),
            (
                QosOffer::Link(BAND_BODY),
                QosOffer::Link(BAND_BODY),
                "QoSLink / QoSLink",
            ),
            (QosOffer::Unit, QosOffer::Link(BAND_BODY), "unit / QoSLink"),
            (QosOffer::Link(BAND_BODY), QosOffer::Unit, "QoSLink / unit"),
        ] {
            assert_eq!(context_of_inits(syn, ack), qos_agreed, "{shape}");
        }
    }

    /// WHAT A `QoSLink` OFFERS IS ITS BODY, not its header. Upstream reads a
    /// body of `0` as `NoQoS`, so a session whose `QoSLink` says that reads
    /// `qos: false`; and an offer from only one side, in either form, is not an
    /// agreement.
    #[test]
    fn a_qoslink_with_the_no_qos_body_and_a_one_sided_offer_read_qos_false() {
        let qos_not_agreed = "{\"phase\":\"init_complete\",\"negotiated\":true,\
             \"lowlatency\":false,\"compression\":false,\"qos\":false,\"patch\":0,\
             \"sn_mask\":268435455,\"batch_size\":65535,\"version\":9}";
        for (syn, ack, shape) in [
            (
                QosOffer::Link(0),
                QosOffer::Link(0),
                "QoSLink of body 0 on both",
            ),
            (
                QosOffer::Link(BAND_BODY),
                QosOffer::Link(0),
                "ack says NoQoS",
            ),
            (
                QosOffer::Link(0),
                QosOffer::Link(BAND_BODY),
                "syn says NoQoS",
            ),
            (
                QosOffer::Link(BAND_BODY),
                QosOffer::Absent,
                "QoSLink / none",
            ),
            (
                QosOffer::Absent,
                QosOffer::Link(BAND_BODY),
                "none / QoSLink",
            ),
            (QosOffer::Unit, QosOffer::Absent, "unit / none"),
            (QosOffer::Absent, QosOffer::Unit, "none / unit"),
        ] {
            assert_eq!(context_of_inits(syn, ack), qos_not_agreed, "{shape}");
        }
    }

    /// ONE INIT SETTLES NOTHING WHATEVER FORM IT OFFERS: with only the InitSyn
    /// seen, `qos` is `null` for a `QoSLink` as for the unit form.
    #[test]
    fn one_init_offering_a_qoslink_leaves_qos_unknown() {
        let (d, file) =
            tcp_stream_capture(&[(true, init_offering(false, QosOffer::Link(BAND_BODY)))]);
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(
            context_objects(&doc),
            alloc::vec![
                "{\"phase\":\"half_init\",\"negotiated\":false,\"lowlatency\":null,\
                 \"compression\":null,\"qos\":null,\"patch\":0,\"sn_mask\":null,\
                 \"batch_size\":null,\"version\":9}"
            ],
            "{doc}"
        );
    }

    /// R3054 — EACH DIRECTION OF A TCP FLOW REPORTS WHAT ITS SENDER HAS DONE.
    ///
    /// The two directions are driven APART on purpose: different leases in
    /// their own `Open`s, different last instants, a `Close` and an RST on one
    /// and a FIN on the other. A cell read from the session as a whole, or
    /// copied between the two entries, would still satisfy a fixture where they
    /// agree. The last instant of `a` stays at its `Open`: the FIN that follows
    /// carries no message, and it does not move it.
    #[test]
    fn a_tcp_flows_halves_report_lease_last_seen_close_fin_and_rst_per_direction() {
        use crate::datagram_tests::{
            init_datagram, open_datagram_leased, tcp_packet, tcp_packet_reverse,
        };
        use crate::link::LINKTYPE_ETHERNET;

        let framed = |message: &[u8]| {
            let mut wire = (message.len() as u16).to_le_bytes().to_vec();
            wire.extend_from_slice(message);
            wire
        };
        let close = [wz_session_core::wire_const::T_MID_CLOSE, 0x00];
        // (from the low end, capture instant in ms, the segment's payload)
        let steps: [(bool, u64, Vec<u8>); 5] = [
            (true, 1_000, framed(&init_datagram(false, &[]))),
            (false, 1_500, framed(&init_datagram(true, &[]))),
            (true, 2_000, framed(&open_datagram_leased(false, 10_000))),
            (false, 2_500, framed(&open_datagram_leased(true, 20_000))),
            (false, 9_000, framed(&close)),
        ];
        let (mut seq_a, mut seq_b) = (1_000u32, 5_000u32);
        let mut packets: Vec<(u64, Vec<u8>)> = Vec::new();
        for (from_low, at, payload) in &steps {
            let packet = if *from_low {
                let p = tcp_packet(seq_a, payload);
                seq_a += payload.len() as u32;
                p
            } else {
                let p = tcp_packet_reverse(seq_b, payload);
                seq_b += payload.len() as u32;
                p
            };
            packets.push((*at, packet));
        }
        // A's FIN and B's RST: no payload, only the flag byte of the TCP header
        // (14 bytes of Ethernet and 20 of IPv4 ahead of it, 13 into the header).
        let mut fin = tcp_packet(seq_a, &[]);
        fin[34 + 13] = 0x11;
        packets.push((9_500, fin));
        let mut rst = tcp_packet_reverse(seq_b, &[]);
        rst[34 + 13] = 0x14;
        packets.push((9_800, rst));

        let mut d = Dissection::new();
        let mut rows: Vec<(u32, u32, &[u8])> = Vec::new();
        for (i, (at, packet)) in packets.iter().enumerate() {
            d.push_packet_at(LINKTYPE_ETHERNET, i, Some(*at), packet);
            rows.push(((*at / 1_000) as u32, 0, packet.as_slice()));
        }
        let file = crate::pcap::write(LINKTYPE_ETHERNET, &rows);
        let doc = fields_json(&d, &file, None, None);

        assert_eq!(d.flows().len(), 1, "one TCP flow: {doc}");
        // Scoped by a key only a half carries: `lease_ms` names
        // `parameters`' entry too.
        let halves = scoped(
            &doc,
            "last_seen_ts_ns",
            &[
                "direction",
                "lease_ms",
                "last_seen_ts_ns",
                "close_seen",
                "fin_seen",
                "rst_seen",
            ],
        );
        assert_eq!(
            halves,
            alloc::vec![
                alloc::vec!["a", "10000", "2000000000", "false", "true", "false"],
                alloc::vec!["b", "20000", "9000000000", "true", "false", "true"],
            ],
            "{doc}"
        );
    }

    /// R3054 — A DATAGRAM FLOW HAS NO TCP FLAG, and the two integer cells
    /// follow the integer rule.
    ///
    /// `fin_seen` and `rst_seen` are `null` there and never `false`: a flag that
    /// could not have been looked for was not looked for and found absent. The
    /// lease is `2^53`, one past the exact line, so it is a string; the instant
    /// is a real clock's, past the line by two orders, so it is a string too; a
    /// small value staying a bare number is the sibling test's.
    #[test]
    fn a_datagram_flows_halves_have_no_tcp_flags_and_follow_the_integer_rule() {
        use crate::datagram_tests::{init_datagram, open_datagram_leased, udp_packet};
        use crate::link::LINKTYPE_ETHERNET;

        let at = 1_700_000_000_000u64;
        let packets = [
            (
                at,
                udp_packet(
                    [10, 0, 0, 1],
                    7447,
                    [10, 0, 0, 2],
                    7447,
                    &init_datagram(false, &[]),
                ),
            ),
            (
                at + 1,
                udp_packet(
                    [10, 0, 0, 1],
                    7447,
                    [10, 0, 0, 2],
                    7447,
                    &open_datagram_leased(false, 1u64 << 53),
                ),
            ),
        ];
        let mut d = Dissection::new();
        let mut rows: Vec<(u32, u32, &[u8])> = Vec::new();
        for (i, (instant, packet)) in packets.iter().enumerate() {
            d.push_packet_at(LINKTYPE_ETHERNET, i, Some(*instant), packet);
            rows.push(((*instant / 1_000) as u32, 0, packet.as_slice()));
        }
        let file = crate::pcap::write(LINKTYPE_ETHERNET, &rows);
        let doc = fields_json(&d, &file, None, None);

        assert_eq!(d.datagram_flows().len(), 1, "one datagram flow: {doc}");
        assert_eq!(
            doc.matches("\"fin_seen\":null,\"rst_seen\":null").count(),
            2,
            "both directions, and neither says false for a flag UDP does not have: {doc}"
        );
        assert!(
            doc.contains("\"lease_ms\":\"9007199254740992\""),
            "a lease of 2^53 is past the exact line: {doc}"
        );
        assert!(
            doc.contains("\"last_seen_ts_ns\":\"1700000000001000000\""),
            "a real clock's nanoseconds are past the exact line: {doc}"
        );
        assert!(
            doc.contains("\"lease_ms\":null,\"last_seen_ts_ns\":null,\"close_seen\":false"),
            "the direction that sent nothing has no lease and no instant: {doc}"
        );
    }

    /// A STREAM ROW NAMES THE PACKET HOLDING ITS FIRST BYTE, and
    /// the offset it gives is the byte, read back out of the capture file.
    ///
    /// Judged against the FILE and not against this module's own arithmetic:
    /// `frame_offset` is only worth publishing if a reader holding the packet
    /// finds the message's first byte there without parsing a header. Every
    /// stream row is checked, and a length-prefixed stream puts every message
    /// at least two bytes into its segment, so a locator that ignored the
    /// prefix or the segment boundary would miss on every row.
    #[test]
    fn a_stream_rows_first_byte_is_the_byte_the_capture_holds_there() {
        let (d, file) =
            crate::census_json::fed_tests::every_plane_capture_with_file("demo/temp", None, false);
        let doc = fields_json(&d, &file, None, None);
        let pcap = crate::pcap::parse(&file).expect("the fixture writes a readable capture");
        let rows = scoped(
            &doc,
            "payload_offset",
            &["packet", "payload_offset", "frame_offset"],
        );
        let frames: Vec<(&crate::FlowDissection, crate::messages::Row<'_>)> = d
            .flows()
            .iter()
            .flat_map(|flow| flow.frames().iter().map(move |frame| (flow, frame)))
            .collect();
        assert!(
            frames.len() >= 2 && rows.len() >= frames.len(),
            "the stream rows lead the document, one first_byte each: {doc}"
        );
        // `l2` is the Ethernet header of the SAME packet, both addresses, row
        // by row: every stream row here carries one, so the two lists align.
        let l2 = scoped(&doc, "src", &["src", "dst"]);
        let mac = |b: &[u8]| {
            b.iter()
                .map(|x| alloc::format!("{x:02x}"))
                .collect::<Vec<_>>()
                .join(":")
        };
        for (((flow, frame), row), link) in frames.iter().zip(&rows).zip(&l2) {
            let message = flow
                .message_bytes(frame)
                .expect("every fixture message is sliceable");
            let packet: usize = row[0].parse().expect("a packet index");
            let payload_offset: usize = row[1].parse().expect("a payload offset");
            let frame_offset: usize = row[2]
                .parse()
                .expect("an Ethernet/IPv4/TCP frame is locatable");
            assert!(
                payload_offset >= frame.prefix_width,
                "a message follows its length prefix: {row:?}"
            );
            let data = &pcap.packets[packet].data;
            assert_eq!(
                data.get(frame_offset),
                message.first(),
                "row {row:?} does not point at its message's first byte"
            );
            assert_eq!(
                link,
                &alloc::vec![mac(&data[6..12]).as_str(), mac(&data[0..6]).as_str()],
                "row {row:?} names the wrong link addresses"
            );
        }
        assert_eq!(
            l2.len(),
            rows.len(),
            "every row read off Ethernet names both: {doc}"
        );
    }

    /// `l2` PLACES THE ETHERNET HEADER in the frame, and the place is what the
    /// capture file holds there.
    ///
    /// Judged against the FILE, on the rule the sibling above sets for
    /// `frame_offset`: the span is only worth publishing if a reader that draws
    /// bytes `frame_offset .. frame_offset + length` finds exactly the header
    /// there, with no arithmetic of its own. So the span is read back out of the
    /// packet's bytes and required to hold, in order, the destination, the source
    /// and the EtherType field, the addresses named by the row's own `src` and
    /// `dst`.
    ///
    /// # Two frames, one tagged
    ///
    /// The second frame carries an 802.1Q tag between the addresses and the
    /// EtherType. The span must still be fourteen bytes and must END on the tag's
    /// protocol id (`0x8100`, which is what the header's EtherType field reads
    /// when a tag follows), and the tag itself is asserted to lie OUTSIDE it. A
    /// `length` of eighteen would have been the header plus a layer this object
    /// does not describe; the fourteen is written as a literal so the constant
    /// does not grade itself.
    #[test]
    fn l2_places_the_ethernet_header_and_holds_no_vlan_tag() {
        use crate::datagram_tests::{init_message, udp_packet};

        let dst = [0xd0u8, 0xd1, 0xd2, 0xd3, 0xd4, 0xd5];
        let src = [0x5au8, 0x5b, 0x5c, 0x5d, 0x5e, 0x5f];
        let mut plain = udp_packet([10, 0, 0, 1], 40001, [10, 0, 0, 2], 7447, &init_message());
        plain[0..6].copy_from_slice(&dst);
        plain[6..12].copy_from_slice(&src);
        let mut base = udp_packet([10, 0, 0, 3], 40002, [10, 0, 0, 4], 7447, &init_message());
        base[0..6].copy_from_slice(&dst);
        base[6..12].copy_from_slice(&src);
        let mut tagged = base[..12].to_vec();
        tagged.extend_from_slice(&[0x81, 0x00, 0x00, 0x64]);
        tagged.extend_from_slice(&base[12..]);

        let mut d = Dissection::new();
        d.push_packet_at(LINKTYPE_ETHERNET, 0, Some(0), &plain);
        d.push_packet_at(LINKTYPE_ETHERNET, 1, Some(1), &tagged);
        d.finish();
        assert_eq!(
            d.datagram_flows().len(),
            2,
            "the untagged and the tagged datagram must each be a flow, or the \
             half below that reads them grades nothing"
        );
        let file = crate::pcap::write(
            LINKTYPE_ETHERNET,
            &[(0, 0, plain.as_slice()), (1, 0, tagged.as_slice())],
        );
        let pcap = crate::pcap::parse(&file).expect("the fixture writes a readable capture");
        let doc = fields_json(&d, &file, None, None);

        let l2 = scoped(&doc, "src", &["src", "dst", "frame_offset", "length"]);
        assert_eq!(l2.len(), 2, "one l2 object per row, two rows: {doc}");
        let mac = |b: &[u8]| {
            b.iter()
                .map(|x| alloc::format!("{x:02x}"))
                .collect::<Vec<_>>()
                .join(":")
        };
        for (i, object) in l2.iter().enumerate() {
            let frame = &pcap.packets[i].data;
            let at: usize = object[2].parse().expect("a frame offset");
            let length: usize = object[3].parse().expect("a length");
            assert_eq!(
                (at, length),
                (0, 14),
                "packet {i}: the header is the fourteen bytes at the start of the \
                 frame: {object:?}"
            );
            let span = &frame[at..at + length];
            assert_eq!(
                &span[0..6],
                &dst,
                "packet {i}: the span opens with the destination"
            );
            assert_eq!(&span[6..12], &src, "packet {i}: then the source");
            assert_eq!(
                object[0],
                mac(&src),
                "packet {i}: the row names that source"
            );
            assert_eq!(object[1], mac(&dst), "packet {i}: and that destination");
        }

        // The EtherType field is the span's last two bytes: IPv4's on the plain
        // frame, and the tag's protocol id on the tagged one — which is how the
        // tag is shown to lie OUTSIDE the span rather than inside it.
        assert_eq!(&pcap.packets[0].data[12..14], &[0x08, 0x00]);
        assert_eq!(
            &pcap.packets[1].data[12..14],
            &[0x81, 0x00],
            "the tagged frame's header ends on the tag's protocol id"
        );
        assert_eq!(
            &pcap.packets[1].data[14..18],
            &[0x00, 0x64, 0x08, 0x00],
            "and the tag is the four bytes after the span, not part of it"
        );
    }

    /// A CONTAINER CUT INSIDE A RECORD READS AS ITS WHOLE RECORDS DO.
    ///
    /// The bug this grades: the second read of the capture parsed the WHOLE
    /// file and gave up on the first cut record, so a prefix ending a few bytes
    /// into the next record reported `capture_reread: false` and wrote every
    /// row without `frame_offset` and `l2`, which the same rows carry a moment
    /// later once the record completes. A consumer that follows a growing file
    /// meets exactly that prefix at every step that lands mid-record.
    ///
    /// # The oracle is the boundary document
    ///
    /// The dissection is built from the prefix that ends ON a record boundary,
    /// and the document rendered over it is the answer. Every cut inside the
    /// NEXT record, at every length from its first byte to one short of its
    /// last, must render the SAME document over the same dissection: the extra
    /// bytes are a record the dissection has not decoded and the document must
    /// not react to them. Equality of whole documents is deliberate and the
    /// strongest form: a repair that restored `frame_offset` and lost some other
    /// cell would still fail.
    ///
    /// # Boundaries come from the writers' layout, not from the reader
    ///
    /// A classic pcap is a 24-byte header and then 16 bytes and the data per
    /// record; a pcapng file is a 28-byte section header, 32 bytes per interface
    /// and 32 bytes plus the data padded to four per packet. The reader under
    /// test is never asked where a record ends.
    ///
    /// # Anti-vacuity, both ways
    ///
    /// The boundary document must actually carry `capture_reread: true` and an
    /// `l2` object, or equality would hold between two empty documents. And each
    /// cut prefix is asserted to be one the whole-file parser REFUSES, which is
    /// the precondition that makes this a test of the failure and not of a
    /// prefix that never had one.
    #[test]
    fn a_container_cut_inside_a_record_reads_as_its_whole_records_do() {
        use crate::datagram_tests::{init_message, udp_packet};

        let packets: Vec<Vec<u8>> = (0u8..4)
            .map(|i| {
                udp_packet(
                    [10, 0, 0, 1 + i],
                    43210 + u16::from(i),
                    [10, 0, 1, 1 + i],
                    7447,
                    &init_message(),
                )
            })
            .collect();

        let classic_refs: Vec<(u32, u32, &[u8])> =
            packets.iter().map(|p| (0u32, 0u32, p.as_slice())).collect();
        let classic = crate::pcap::write(LINKTYPE_ETHERNET, &classic_refs);
        let mut at = 24usize;
        let mut classic_bounds = vec![at];
        for p in &packets {
            at += 16 + p.len();
            classic_bounds.push(at);
        }

        let ng_refs: Vec<(u32, u64, &[u8])> = packets
            .iter()
            .enumerate()
            .map(|(i, p)| (0u32, 1_000_000 + i as u64 * 100, p.as_slice()))
            .collect();
        let ng = crate::pcapng::write(&[(LINKTYPE_ETHERNET, 6)], &ng_refs);
        let mut at = 28usize + 32;
        let mut ng_bounds = vec![at];
        for p in &packets {
            at += 32 + p.len() + (4 - p.len() % 4) % 4;
            ng_bounds.push(at);
        }

        for (name, file, bounds) in [
            ("classic pcap", &classic, &classic_bounds),
            ("pcapng", &ng, &ng_bounds),
        ] {
            assert_eq!(*bounds.last().expect("boundaries"), file.len(), "{name}");
            let mut cuts_checked = 0usize;
            // Packet-holding boundaries only: the first is the header with no
            // record, which has no row to compare.
            for window in bounds.windows(2).skip(1) {
                let (whole, next_end) = (window[0], window[1]);
                let d = Dissection::from_capture(&file[..whole]).expect("the prefix reads");
                let expected = fields_json(&d, &file[..whole], None, None);
                assert!(
                    expected.contains("\"capture_reread\":true") && expected.contains("\"l2\":{"),
                    "{name}, boundary {whole}: the boundary document must hold an l2 \
                     object, or the equality below compares two documents with nothing \
                     in them: {expected}"
                );
                for cut in whole + 1..next_end {
                    let prefix = &file[..cut];
                    let refused = if name == "pcapng" {
                        crate::pcapng::parse(prefix).is_err()
                    } else {
                        crate::pcap::parse(prefix).is_err()
                    };
                    assert!(
                        refused,
                        "{name}, cut {cut}: the whole-file parser must refuse this prefix, \
                         or this is not the case the test is for"
                    );
                    let got = fields_json(&d, prefix, None, None);
                    assert_eq!(
                        got,
                        expected,
                        "{name}: a prefix of {cut} bytes ends {} byte(s) into a record the \
                         dissection has not decoded, and must render what the {whole}-byte \
                         boundary renders",
                        cut - whole
                    );
                    cuts_checked += 1;
                }
            }
            // The count the walk MUST have made, from the layout: every length
            // strictly between two boundaries, for each packet-holding one. A
            // loop that stopped early, or a boundary list that lost a record,
            // shows here and not as a smaller number that still looks large.
            let expected_cuts: usize = bounds.windows(2).skip(1).map(|w| w[1] - w[0] - 1).sum();
            assert_eq!(
                cuts_checked, expected_cuts,
                "{name}: every cut inside a record after the first must be checked"
            );
            assert!(
                cuts_checked > 3 * 40,
                "{name}: {cuts_checked} cuts is too few to have reached both the record \
                 header and the data of each record"
            );
        }

        // WHERE THE REPAIR STOPS. A prefix that ends before the classic file
        // header is whole is not yet a container, and says so: a document over
        // it reads `capture_reread: false`, as a file that is not a capture at
        // all does. The cursor judges a short header as "not all there yet" and
        // the guard on the second read is what keeps eighteen bytes of text from
        // being reported as a capture that was read and held no packets.
        let d = Dissection::from_capture(&classic[..classic_bounds[1]]).expect("the prefix reads");
        for cut in 4..24 {
            let got = fields_json(&d, &classic[..cut], None, None);
            assert!(
                got.contains("\"capture_reread\":false"),
                "a prefix of {cut} bytes is inside the file header and is not yet a \
                 capture: {got}"
            );
        }
    }

    /// THE JOIN: the packet number a row names is a number the door
    /// hands a frame out for, and `frame_offset` is the message's first byte IN
    /// THAT FRAME.
    ///
    /// The two halves each have a test of their own (a row's coordinates against
    /// the capture file above, the door against the whole-file parsers in
    /// `captured_frame_tests`); this is the seam between them, and it is the
    /// only claim the consumer's bytes column stands on: it draws the frame the
    /// door returns and highlights at the offset the row gave. A door that
    /// numbered packets one way and a row that anchored another would pass both
    /// halves and fail here.
    ///
    /// Every stream row is checked, and every packet of the capture is handed
    /// out and compared with what `pcap::parse` holds for it, link header
    /// included.
    #[test]
    fn a_rows_packet_number_names_the_frame_the_door_hands_out() {
        let (d, file) =
            crate::census_json::fed_tests::every_plane_capture_with_file("demo/temp", None, false);
        let doc = fields_json(&d, &file, None, None);
        let pcap = crate::pcap::parse(&file).expect("the fixture writes a readable capture");
        let rows = scoped(
            &doc,
            "payload_offset",
            &["packet", "payload_offset", "frame_offset"],
        );
        let frames: Vec<(&crate::FlowDissection, crate::messages::Row<'_>)> = d
            .flows()
            .iter()
            .flat_map(|flow| flow.frames().iter().map(move |frame| (flow, frame)))
            .collect();
        assert!(
            frames.len() >= 2 && rows.len() >= frames.len(),
            "the stream rows lead the document, one first_byte each: {doc}"
        );

        for (i, packet) in pcap.packets.iter().enumerate() {
            let handed = crate::captured_frame(&file, i).expect("every packet of the capture");
            assert_eq!(handed.index, i);
            assert_eq!(
                handed.data,
                packet.data.as_slice(),
                "packet {i}: the door hands out other bytes than the capture holds"
            );
        }

        for ((flow, frame), row) in frames.iter().zip(&rows) {
            let message = flow
                .message_bytes(frame)
                .expect("every fixture message is sliceable");
            let packet: usize = row[0].parse().expect("a packet index");
            let frame_offset: usize = row[2]
                .parse()
                .expect("an Ethernet/IPv4/TCP frame is locatable");
            let handed = crate::captured_frame(&file, packet)
                .expect("the number a row names resolves against the container that made it");
            assert_eq!(
                handed.data.get(frame_offset),
                message.first(),
                "row {row:?}: the byte at frame_offset in the frame the door hands \
                 out is not the message's first byte"
            );
        }
    }

    /// Revision 81 — A PACKET'S COMMENTS ARE ON THE ROWS IT HOLDS THE FIRST
    /// BYTE OF, every one in its block's order, a value that is not UTF-8
    /// carried replaced and marked. A packet with none says `[]`. A datagram
    /// row whose packet the document cannot re-read is not written at all (it
    /// is named under `disagreements`), so it carries no comments to get wrong;
    /// the stream row whose bytes were discarded, which does say `null`, is the
    /// C ABI's row-change test's.
    #[test]
    fn a_packets_comments_reach_the_rows_it_holds_the_first_byte_of() {
        use crate::datagram_tests::{init_datagram, udp_packet};
        use crate::pcapng::{write_with_options, ByteOrder, PacketSpec, OPT_COMMENT};
        let syn = udp_packet(
            [10, 0, 0, 1],
            43210,
            [10, 0, 0, 2],
            7447,
            &init_datagram(false, &[]),
        );
        let ack = udp_packet(
            [10, 0, 0, 2],
            7447,
            [10, 0, 0, 1],
            43210,
            &init_datagram(true, &[]),
        );
        let commented = PacketSpec {
            interface: 0,
            ticks: 1_000_000,
            data: &syn,
            options: &[(OPT_COMMENT, b"slow reply"), (OPT_COMMENT, b"\xff")],
        };
        let plain = PacketSpec {
            interface: 0,
            ticks: 2_000_000,
            data: &ack,
            options: &[],
        };
        let ifaces = [(LINKTYPE_ETHERNET, 6u8)];
        let capture = write_with_options(ByteOrder::Little, &ifaces, &[commented, plain]);
        let d = Dissection::from_capture(&capture).expect("the capture reads");
        let doc = fields_json(&d, &capture, None, None);
        let marked = "\"packet_comments\":[{\"text\":\"slow reply\",\"utf8\":true},\
                      {\"text\":\"\u{fffd}\",\"utf8\":false}]";
        assert_eq!(doc.matches(marked).count(), 1, "{doc}");
        assert_eq!(doc.matches("\"packet_comments\":[]").count(), 1, "{doc}");

        // The same two rows against a container holding only the first packet:
        // the commented row still carries its comments, and the other is named
        // rather than written.
        let first_only = write_with_options(ByteOrder::Little, &ifaces, &[commented]);
        let doc = fields_json(&d, &first_only, None, None);
        assert_eq!(doc.matches(marked).count(), 1, "{doc}");
        assert_eq!(doc.matches("\"packet_comments\"").count(), 1, "{doc}");
        assert!(
            doc.contains("\"named\":[{\"at\":1,\"why\":\"absent\"}]"),
            "{doc}"
        );

        // A classic pcap has no options: every row says none.
        let classic = crate::pcap::write(
            LINKTYPE_ETHERNET,
            &[(0, 0, syn.as_slice()), (1, 0, ack.as_slice())],
        );
        let d = Dissection::from_capture(&classic).expect("the capture reads");
        let doc = fields_json(&d, &classic, None, None);
        assert_eq!(doc.matches("\"packet_comments\":[]").count(), 2, "{doc}");
    }

    /// Revision 91 — A CLASSIC PCAP LISTS ITS SECTIONS, AND EVERY SECTION SAYS
    /// WHERE ITS PACKETS BEGIN. Classic files joined end to end are one entry
    /// per file header, each with its own link type and clock; a file that
    /// holds no packet says `null`; the numbers follow the container's first
    /// packet; a pcapng's second section begins where its first ends.
    #[test]
    fn capture_interfaces_list_each_section_and_the_packet_it_begins_at() {
        fn entry(section: usize, link_type: u32, resolution: u8, first: Option<usize>) -> String {
            let first = first.map_or(String::from("null"), |p| alloc::format!("{p}"));
            alloc::format!(
                "{{\"section\":{section},\"id\":0,\"link_type\":{link_type},\"name\":null,\
                 \"ts_resolution\":{resolution},\"ts_offset_s\":0,\"comments\":[],\
                 \"section_first_packet\":{first}}}"
            )
        }
        fn listed(capture: &[u8], first_packet: usize) -> String {
            let notes = WholeContainer::of(capture).notes;
            members(|out| write_capture_interfaces(&notes, first_packet, out))
        }
        let single = crate::pcap::write(LINKTYPE_ETHERNET, &[(1, 0, &[1, 2][..])]);
        assert_eq!(
            listed(&single, 0),
            alloc::format!(
                ",\"capture_interfaces\":[{}]",
                entry(0, LINKTYPE_ETHERNET, 6, Some(0))
            )
        );

        let joined = [
            crate::pcap::write(LINKTYPE_ETHERNET, &[(1, 0, &[1][..]), (2, 0, &[2][..])]),
            crate::pcap::write(LINKTYPE_ETHERNET, &[]),
            crate::pcap::write_as(
                true,
                crate::pcap::TimestampUnit::Nanoseconds,
                101,
                &[(3, 0, &[3][..])],
            ),
        ]
        .concat();
        for first_packet in [0, 10] {
            assert_eq!(
                listed(&joined, first_packet),
                alloc::format!(
                    ",\"capture_interfaces\":[{},{},{}]",
                    entry(0, LINKTYPE_ETHERNET, 6, Some(first_packet)),
                    entry(1, LINKTYPE_ETHERNET, 6, None),
                    entry(2, 101, 9, Some(first_packet + 2)),
                ),
                "first packet {first_packet}"
            );
        }

        let sections = [
            crate::pcapng::write(
                &[(LINKTYPE_ETHERNET, 6)],
                &[(0, 1, &[1][..]), (0, 2, &[2][..])],
            ),
            crate::pcapng::write(&[(LINKTYPE_ETHERNET, 6)], &[(0, 3, &[3][..])]),
        ]
        .concat();
        assert_eq!(
            listed(&sections, 0),
            alloc::format!(
                ",\"capture_interfaces\":[{},{}]",
                entry(0, LINKTYPE_ETHERNET, 6, Some(0)),
                entry(1, LINKTYPE_ETHERNET, 6, Some(2)),
            )
        );
    }

    /// Revision 85 — A COMMENTED PACKET THAT CARRIES NO ROW'S FIRST BYTE IS
    /// CARRIED ON ITS FLOW. A bare acknowledgement and the segment holding only
    /// a message's length prefix are the flow's `unrowed_comments`, in packet
    /// order; the packets that carry a first byte keep their comments on those
    /// rows and are not listed again. A datagram flow whose commented packet is
    /// a row's lists nothing, and a container that cannot be read again says
    /// `null`.
    #[test]
    fn a_commented_packet_no_row_begins_in_is_carried_on_its_flow() {
        use crate::datagram_tests::{
            framed_keepalive, init_datagram, tcp_packet, tcp_packet_reverse, udp_packet,
        };
        use crate::pcapng::{write_with_options, ByteOrder, PacketSpec, OPT_COMMENT};
        let first = tcp_packet(0, &framed_keepalive());
        let ack = tcp_packet_reverse(0, &[]);
        // The second KeepAlive split after its length prefix: the message's
        // first byte, its MID, is in the second segment.
        let prefix = tcp_packet(3, &[1, 0]);
        let mid = tcp_packet(5, &[wz_session_core::wire_const::T_MID_KEEP_ALIVE]);
        let packets = [
            PacketSpec {
                interface: 0,
                ticks: 1_000_000,
                data: &first,
                options: &[(OPT_COMMENT, b"on a row")],
            },
            PacketSpec {
                interface: 0,
                ticks: 2_000_000,
                data: &ack,
                options: &[(OPT_COMMENT, b"bare ack")],
            },
            PacketSpec {
                interface: 0,
                ticks: 3_000_000,
                data: &prefix,
                options: &[(OPT_COMMENT, b"prefix")],
            },
            PacketSpec {
                interface: 0,
                ticks: 4_000_000,
                data: &mid,
                options: &[(OPT_COMMENT, b"first byte")],
            },
        ];
        let ifaces = [(LINKTYPE_ETHERNET, 6u8)];
        let capture = write_with_options(ByteOrder::Little, &ifaces, &packets);
        let d = Dissection::from_capture(&capture).expect("the capture reads");
        let doc = fields_json(&d, &capture, None, None);
        assert_eq!(
            doc.matches(
                "\"unrowed_comments\":[{\"packet\":1,\"comments\":[{\"text\":\"bare ack\",\
                 \"utf8\":true}]},{\"packet\":2,\"comments\":[{\"text\":\"prefix\",\
                 \"utf8\":true}]}]"
            )
            .count(),
            1,
            "{doc}"
        );
        for on_a_row in ["on a row", "first byte"] {
            let row =
                alloc::format!("\"packet_comments\":[{{\"text\":\"{on_a_row}\",\"utf8\":true}}]");
            assert_eq!(doc.matches(row.as_str()).count(), 1, "{on_a_row}: {doc}");
        }

        // A datagram flow whose one commented packet holds its Init's row.
        let init = udp_packet(
            [10, 0, 0, 1],
            43210,
            [10, 0, 0, 2],
            7447,
            &init_datagram(false, &[]),
        );
        let datagram = write_with_options(
            ByteOrder::Little,
            &ifaces,
            &[PacketSpec {
                interface: 0,
                ticks: 1_000_000,
                data: &init,
                options: &[(OPT_COMMENT, b"init")],
            }],
        );
        let d = Dissection::from_capture(&datagram).expect("the capture reads");
        let doc = fields_json(&d, &datagram, None, None);
        assert!(doc.contains("\"unrowed_comments\":[]"), "{doc}");
        assert_eq!(
            doc.matches("{\"text\":\"init\",\"utf8\":true}").count(),
            1,
            "{doc}"
        );

        // Nothing to read the container's packets from: not known.
        let doc = fields_json(&d, &[], None, None);
        assert!(doc.contains("\"unrowed_comments\":null"), "{doc}");
    }

    #[test]
    fn the_field_documents_key_set_is_pinned() {
        use crate::payload::formats::FormatMap;
        use crate::payload_decode::Declarations;
        let (d, file) =
            crate::census_json::fed_tests::every_plane_capture_with_file("demo/temp", None, false);
        let mut map = FormatMap::new();
        map.declare("demo/**=json").expect("a keyexpr pattern");
        let run = Declarations::new(&map);

        let mut seen: Vec<&str> = Vec::new();
        let with = fields_json(&d, &file, None, Some(&run));
        let without = fields_json(&d, &file, None, None);
        for doc in [&with, &without] {
            seen.extend(crate::doc_revision::key_set(doc));
        }
        seen.sort_unstable();
        seen.dedup();
        // A SUBSET, and the sibling test is what makes that sound: this fixture
        // reaches two of the eight decode states, so the arms it does not take
        // are pinned by `the_field_documents_payload_plane_is_pinned_over_every_arm`
        // instead. Asserting equality here would force this capture to produce
        // every arm, which is the fixture nobody can keep whole.
        let pinned: Vec<&str> = crate::doc_revision::newest(crate::doc_revision::FIELDS)
            .expect("the field document has a revision")
            .keys
            .to_vec();
        let stray: Vec<&&str> = seen.iter().filter(|k| !pinned.contains(k)).collect();
        assert!(
            stray.is_empty(),
            "the field document emits {stray:?}, which no revision declares; if that \
             is deliberate, APPEND a revision to `doc_revision::DOCUMENT_HISTORY` \
             carrying the new set — and if a key is going away, announce it in the \
             previous revision's `retiring` first"
        );
        assert!(
            seen.len() >= crate::doc_revision::FIELDS_R1_KEYS.len(),
            "this fixture reached {} keys, fewer than revision 1's own set; a pin \
             over a capture that stopped rendering is a gate measuring nothing",
            seen.len()
        );
    }

    /// A numbering that numbers every list, standing in for a live
    /// handle's in a test that only needs the coordinate keys to appear.
    struct EveryListNumbered;

    impl RowCoordinates for EveryListNumbered {
        fn list_id(&self, list: usize) -> Option<u64> {
            Some(list as u64)
        }

        fn scouting_list_id(&self, _flow: &crate::link::FlowKey) -> Option<u64> {
            Some(u64::MAX)
        }

        /// A row's number is its produced-index plus one: at least 1, so a
        /// cursor of 0 passes over nothing, and distinct within a list.
        fn row_seq(&self, _list: usize, produced: u64) -> Option<u64> {
            Some(produced + 1)
        }

        fn scouting_row_seq(&self, _flow: &crate::link::FlowKey, produced: u64) -> Option<u64> {
            Some(produced + 1)
        }
    }

    /// A field document whose datagram flow names a frame in `disagreements`:
    /// three frames dissected, and the container they came from cut after the
    /// first, so the second read finds no packet for the others.
    fn named_disagreement_document() -> String {
        let (d, _) = crate::datagram_tests::wide_sn_dissection_with_file(&[1, 2, 3]);
        let (_, cut) = crate::datagram_tests::wide_sn_dissection_with_file(&[1]);
        let doc = fields_json(&d, &cut, None, None);
        assert!(
            doc.contains("\"named\":[{\"at\":"),
            "the fixture must name a frame its second read did not walk: {doc}"
        );
        doc
    }

    /// R2175 (open-debt item 552) — THE PAYLOAD PLANE OF THIS DOCUMENT,
    /// RENDERED FROM ITS OWN TYPES RATHER THAN FROM WHATEVER A CAPTURE REACHED.
    ///
    /// # What the pin above could not see, measured
    ///
    /// `the_field_documents_key_set_is_pinned` drives `declarations: None`, on
    /// the reading that "a payload map is the operator's input, not the
    /// capture's". The consequence was not stated and is this: with a mapping
    /// supplied the document gains FIFTEEN keys — `payload_decode`, `state`,
    /// `descriptor_bytes` and the rest — and revision 1 pins none of them. So
    /// R2170 added `descriptor_bytes` to a shipped document and no revision
    /// moved, because no revision had ever covered the subtree it landed in.
    ///
    /// # Why the renderers and not a richer capture
    ///
    /// Eight `PayloadDecoding` states, three `RefusedUnder` and two `Misbound`
    /// are reachable by rendering the TYPE; making one capture produce all
    /// thirteen would be a fixture nobody can keep whole, and a fixture that
    /// stopped reaching an arm would take the arm's keys out of the pin
    /// silently — which is the failure this test exists to end. The walks
    /// (`PayloadDecoding::all`, `RefusedUnder::names`, `Misbound::names`) are
    /// each bound to an exhaustive match, so a variant added later joins this
    /// population at `cargo build` rather than when someone remembers.
    ///
    /// The union of the document AND the renderings, because neither alone is
    /// the document a consumer reads: the capture supplies the surrounding
    /// rows, the renderings supply the arms it did not take.
    #[test]
    fn the_field_documents_payload_plane_is_pinned_over_every_arm() {
        use crate::doc_revision as rev;
        let rendered = pinned_documents();

        let mut seen: Vec<&str> = Vec::new();
        for doc in &rendered {
            seen.extend(rev::key_set(doc));
        }
        seen.sort_unstable();
        seen.dedup();
        let expected: Vec<&str> = rev::newest(rev::FIELDS)
            .expect("the field document has a revision")
            .keys
            .to_vec();
        assert_eq!(
            seen, expected,
            "the field document's key set moved once the payload plane is counted; \
             if that is deliberate, APPEND a revision to \
             `doc_revision::DOCUMENT_HISTORY` carrying the new set"
        );

        // The row-facts document over the same population, as its door writes
        // each state: the field document's keys without the ones only a tree
        // carries, which is the set its revision lists.
        let mut facts: Vec<String> = rendered
            .iter()
            .map(|doc| crate::row_facts_tests::as_row_facts(doc))
            .collect();
        // Revision 38 — `keys`, which only a document written with numbered
        // keys carries: the every-plane capture in that form, read back with
        // its table kept.
        let (d, file) =
            crate::census_json::fed_tests::every_plane_capture_with_file("demo/temp", None, false);
        let numbered = crate::numbered_keys::tests::row_facts(
            &d,
            &file,
            None,
            "",
            crate::numbered_keys::Keys::Numbered,
        );
        facts.push(
            crate::cbor_of_json::json_of_cbor(
                &crate::numbered_keys::tests::expand(&numbered, true).document,
            )
            .expect("one item"),
        );
        let mut seen_facts: Vec<&str> = facts.iter().flat_map(|doc| rev::key_set(doc)).collect();
        seen_facts.sort_unstable();
        seen_facts.dedup();
        let expected_facts: Vec<&str> = rev::newest(rev::ROW_FACTS)
            .expect("the row-facts document has a revision")
            .keys
            .to_vec();
        assert_eq!(
            seen_facts, expected_facts,
            "the row-facts document's key set is not the one its rows write; \
             APPEND a revision to `doc_revision::DOCUMENT_HISTORY` carrying the new set"
        );
    }

    /// THE PIN POPULATION of the field document: the every-plane capture through
    /// each door that writes it, and every arm a row can take rendered from its
    /// type. `the_field_documents_payload_plane_is_pinned_over_every_arm` says
    /// why each is in it.
    pub(crate) fn pinned_documents() -> Vec<String> {
        use crate::payload::formats::FormatMap;
        use crate::payload_decode::{
            push_decoding, push_misbinding, push_refusal, Declarations, Misbinding, Misbound,
            PayloadDecoding, RefusedUnder,
        };

        let (d, file) =
            crate::census_json::fed_tests::every_plane_capture_with_file("demo/temp", None, false);
        let mut map = FormatMap::new();
        map.declare("demo/**=json").expect("a keyexpr pattern");
        let run = Declarations::new(&map);

        let mut rendered = alloc::vec![fields_json(&d, &file, None, Some(&run))];
        // AND THE SAME CAPTURE THROUGH THE SELECTOR DOOR. Revision 13
        // declared `selected` and this population never rendered a row that
        // carries it, so the equality below failed from the round that
        // declared it; a selector is the only input that emits the key.
        let selector = crate::filter::Filter::parse("bytes > 6").expect("a selector");
        rendered.push(fields_json_where(&d, &file, None, Some(&run), &selector));
        // And through the live door's coordinated rendering, the
        // only one that writes `list_id`, `anchor` and `batch_index` (revision
        // 15). Without it those keys would be declared and pinned by nothing.
        rendered.push(fields_json_where_coordinated(
            &d,
            &file,
            None,
            Some(&run),
            &selector,
            &EveryListNumbered,
        ));
        // And through the since door, the only one that writes `window` and its
        // two members, and which carries `seq` on every row it writes. Without
        // it the keys revision 19 added would be declared and pinned by nothing.
        rendered.push(fields_json_since_coordinated(
            &d,
            &file,
            Some(&run),
            &EveryListNumbered,
            Since {
                after_seq: 0,
                // Past every row of the capture: the window is not under test here,
                // and a smaller number would cut the rows whose keys this pins.
                through_seq: 1_000,
            },
        ));
        // And the documents that carry `closes` (revision 37): a stream and a
        // datagram link, a put request and a query request each closed, and a
        // final whose request the capture does not hold.
        rendered.extend(crate::closes_tests::pin_documents());
        // And the documents that carry `payload_size` (revision 55) under each
        // of its three words, `at_most_bytes` among them.
        rendered.extend(crate::payload_size_tests::pin_documents());
        // And the documents that carry `declined` and `declined_by` (revision
        // 104), which only a row whose body went has.
        rendered.extend(crate::let_go_tests::pin_documents());
        let states = PayloadDecoding::all();
        assert_eq!(
            states.len(),
            PayloadDecoding::STATES.len(),
            "the variant walk and the word list must stay the same length, or this \
             population is short by however many arms the walk stopped at"
        );
        for state in &states {
            let mut out = String::new();
            push_decoding(state, &mut out);
            rendered.push(out);
        }
        // THE ONE SHAPE THE WALK CANNOT SUPPLY, and it is a discriminant walk's
        // structural limit rather than an omission. `PayloadDecoding::next`
        // builds each variant with EMPTY payloads — its own doc says the data
        // is furniture there — so the `Decoded` arm it yields carries no
        // decoded field, and `fields[]`'s own object never opens. `path` is
        // emitted only from inside it. Measured: without this the union is 51
        // keys and `path` is not one of them, so a key a consumer receives
        // would have been pinned by nothing for the second time in one
        // document.
        rendered.push({
            let mut out = String::new();
            push_decoding(
                &PayloadDecoding::Decoded {
                    keyexpr: String::from("demo/**"),
                    rule: demo_rule(),
                    format: String::from("json"),
                    fields: alloc::vec![crate::payload::formats::PayloadField {
                        path: String::from("$.a"),
                        name: None,
                        value: String::from("1"),
                        start: 0,
                        end: 1,
                        typed: None,
                        size: Some(crate::value_limit::ValueSize {
                            whole_bytes: 1,
                            cut: false,
                        }),
                    }],
                    despite_encoding: None,
                    typed: false,
                    schema: None,
                    type_hash: None,
                    chosen_by: crate::payload_decode::ChosenBy::Rule,
                    encoding_schema: None,
                    sized: true,
                },
                &mut out,
            );
            out
        });

        // Constructed rather than captured, for the reason the doc gives: the
        // WALK is the population, and each variant only has to be RENDERED for
        // its keys and its word to join the pin.
        for under in [
            RefusedUnder::Corroborated,
            RefusedUnder::Unclaimed,
            RefusedUnder::Refuted,
        ] {
            let mut out = String::new();
            push_refusal(
                &crate::payload_decode::Refusal {
                    keyexpr: String::from("demo/**"),
                    format: String::from("json"),
                    under,
                    samples: 1,
                    example: String::from("byte 0"),
                    rule: demo_rule(),
                },
                &mut out,
            );
            rendered.push(out);
        }
        for wrong in [Misbound::Rule, Misbound::Publisher] {
            let mut out = String::new();
            push_misbinding(
                &Misbinding {
                    keyexpr: String::from("demo/**"),
                    format: String::from("json"),
                    declared: String::from("text/plain"),
                    wrong,
                    publisher: None,
                    samples: 1,
                    rule: demo_rule(),
                },
                &mut out,
            );
            rendered.push(out);
        }
        // The two arms above are written out, so the count is asserted against
        // the walks that ARE compiler-bound: a fourth `RefusedUnder` or a third
        // `Misbound` fails here rather than quietly leaving its word unpinned.
        assert_eq!(
            RefusedUnder::names().len(),
            3,
            "a RefusedUnder arm was added"
        );
        assert_eq!(Misbound::names().len(), 2, "a Misbound arm was added");
        // The row and flow objects revision 14 added.
        rendered.extend(session_arms());
        // Revision 34 — the end-to-end block, which only a declared profile
        // brings. Documents that reach each of its arms, for the reason the arms
        // above are rendered from their types: this fixture declares no profile.
        rendered.extend(crate::e2e_row_tests::pin_documents());
        // Revision 59 — the `segment` block, which only a declared segment
        // profile brings, over every place and every reason a piece joins
        // nothing.
        rendered.extend(crate::segment_row_tests::pin_documents());
        // Revision 100 — a message of a described transfer.
        rendered.extend(crate::transfer_row_tests::pin_documents());
        // Revision 66 — a reply's pieces and frames, which only a reply under a
        // declared rule brings: `unjudged_reason` says `reply` there.
        rendered.extend(crate::reply_segment_tests::pin_documents());
        // Revision 60 — a datagram flow's `disagreements` group with a frame
        // named in it: the dissection of three frames, and a container cut after
        // the first, so the second read of the later ones finds no packet.
        rendered.push(named_disagreement_document());
        // Revision 63 — a flow's `ended_chains` with an entry in it, which only a
        // chain that never closed brings.
        rendered.extend(crate::unresolved_chain_tests::ended_chain_documents());
        // Revision 67 — `schema_hex`, which only a schema that is not UTF-8
        // brings.
        rendered.push(schema_document());
        // Revision 97 — `head_unchanged`, which only a since-door that leaves
        // out the heads its consumer holds brings.
        rendered.extend(crate::heads_tests::pin_documents());
        rendered
    }

    /// R2175 (open-debt item 552) — A DECLARED VOCABULARY IS THE LIBRARY'S OWN,
    /// AND WIDENING ONE COSTS A REVISION.
    ///
    /// # The defect, restated as the thing this asserts
    ///
    /// R2170 added `not_on_the_wire` as an eighth `payload_decode.state` and
    /// the header says it REPLACES what used to be reported as `no_payload`.
    /// Same key, same document revision, a different answer about the same
    /// record. Nothing moved, and nothing could have: the key-set pin sees keys,
    /// and a consumer's `switch` reads the string inside one. The consuming
    /// surface that reported this found it while moving its own pin, not from
    /// any signal wz sent.
    ///
    /// # Why this compares against the WALK and not against a second list
    ///
    /// `PayloadDecoding::STATES`, `RefusedUnder::names` and `Misbound::names`
    /// are each bound to an exhaustive match, so they are what the library
    /// actually emits. The `DOCUMENT_HISTORY` row is a SNAPSHOT of that, written
    /// out per revision — see [`crate::doc_revision::ValueFamily::values`] for
    /// why it must not simply point at the constant. This test is the joint: a
    /// word added to a walk fails here, and the only way to pass is to append a
    /// revision that carries it, which is exactly the notice a consumer needs.
    ///
    /// The three arms are COLLECTED rather than asserted where they are read: an
    /// arm that panics leaves the later ones unmeasured, and unmeasured must not
    /// read as passed.
    #[test]
    fn the_declared_value_families_match_the_librarys_own_vocabularies() {
        use crate::doc_revision as rev;
        use crate::payload_decode::{Misbound, PayloadDecoding, RefusedUnder};

        let vocabulary = |document: &str, key: &str| -> (u32, Vec<&'static str>) {
            let newest = rev::newest(document).expect("the document has a revision");
            let family = newest
                .families
                .iter()
                .find(|f| f.key == key)
                .unwrap_or_else(|| {
                    panic!(
                        "the {document} document declares no family for {key:?}; a key \
                         a consumer switches on with no declared vocabulary is the \
                         whole of item 552"
                    )
                });
            (newest.revision, family.values.to_vec())
        };
        let sorted = |mut v: Vec<&'static str>| {
            v.sort_unstable();
            v
        };

        // Every family in the table, against the walk that produces its words.
        // BOTH documents, because a gate over one document would leave the
        // other's unwatched — the half-a-contract shape `wz-capi-dissect`'s
        // verdict pins already name.
        //
        // R2182 (open-debt item 555) — `fields.kind` joins as the first row,
        // and it is the row that made this table's population question real:
        // the walk behind it, `FieldValue::kind_words`, did not exist in the
        // library at all until this round. It was a successor chain inside
        // `wz-session-core`'s own `mod tests`, so the eight words were held
        // against a rename and against each other and against NOTHING a
        // consumer could read.
        let mut failures: Vec<String> = Vec::new();
        let live: [(&str, &str, Vec<&'static str>); 135] = [
            // The node a `payload` range is the span of: the walk over the
            // closed set its writer's word comes from.
            (
                rev::FIELDS,
                "span_of",
                crate::payload_decode::SlotSpan::ALL
                    .iter()
                    .map(|s| s.word())
                    .collect(),
            ),
            // What reading a record's payload came to, on the values document:
            // the walk over its emitter's own outcomes.
            (
                rev::FIELD_VALUES,
                "state",
                crate::field_values::state_names(),
            ),
            // On what grounds a session parameter's value is known.
            // Why a content a document would have read is not there: the one
            // constant every writer of the word takes it from.
            (rev::FIELDS, "declined_by", alloc::vec![crate::RETIRED]),
            (rev::SELECTION, "undecided_by", alloc::vec![crate::RETIRED]),
            (
                rev::SELECTION_SINCE,
                "undecided_by",
                alloc::vec![crate::RETIRED],
            ),
            (rev::FIELDS, "basis", BasisWord::names()),
            // The session's per-frame verdicts, each held to the
            // walk its emitter's exhaustive match is bound to.
            (rev::FIELDS, "verdict", SnVerdictWord::names()),
            (rev::FIELDS, "outcome", ChainOutcome::names()),
            (rev::FIELDS, "reason", ChainReason::names()),
            (rev::FIELDS, "displaced", DisplacedWord::names()),
            (
                rev::FIELDS,
                "initial_sn_derivation",
                DerivationWord::names(),
            ),
            // Whether a flow is zenoh of another version: the exchange and the
            // witness, each an exhaustive match.
            (
                rev::FIELDS,
                "recognized_by",
                crate::foreign_zenoh::RecognizedBy::names(),
            ),
            (
                rev::FIELDS,
                "witness",
                crate::foreign_zenoh::WitnessKind::names(),
            ),
            // How each Open's `Shm` extension was encoded (revision 74).
            (rev::FIELDS, "open_syn", ShmExtWord::names()),
            (rev::FIELDS, "open_ack", ShmExtWord::names()),
            // The network's word about a flow (revision 76).
            (
                rev::FIELDS,
                "unreachable",
                crate::control::Unreachable::names(),
            ),
            (rev::FIELDS, "what", crate::control::Membership::names()),
            // A TCP connection's attempt answers and retransmission kinds
            // (revision 78).
            (rev::FIELDS, "answer", crate::tcp_facts::SynAnswer::names()),
            (
                rev::FIELDS,
                "retransmit",
                crate::tcp_facts::Retransmit::names(),
            ),
            // A handshake's completion, the side that opened it, and a
            // WebSocket control frame's kind (revision 79).
            (
                rev::FIELDS,
                "completed",
                crate::tls_handshake::Completion::names(),
            ),
            (
                rev::FIELDS,
                "client",
                alloc::vec![dir_name(Direction::A), dir_name(Direction::B)],
            ),
            (rev::FIELDS, "control", alloc::vec!["ping", "pong"]),
            // A name lookup's question type and its answer's rcode (revision
            // 80).
            (rev::FIELDS, "qtype", crate::dns::QueryType::names()),
            (rev::FIELDS, "rcode", crate::dns::Rcode::names()),
            // How a payload's format was chosen (revision 82).
            (
                rev::FIELDS,
                "chosen_by",
                crate::payload_decode::ChosenBy::names(),
            ),
            (rev::FIELDS, "phase", PhaseWord::names()),
            // The band's NAME is `Priority::name`, an exhaustive match over the
            // eight variants; `from_wire` is total over the 3-bit field, so the
            // walk over `0..NUM` reaches each exactly once.
            (
                rev::FIELDS,
                "priority",
                (0..wz_session_core::qos::Priority::NUM as u8)
                    .map(|b| wz_session_core::qos::Priority::from_wire(b).name())
                    .collect(),
            ),
            // R2457 (open-debt item 702) — WHY a keyexpr reference did not
            // resolve. A key a consumer switches on precisely because the two
            // words send it to different places: `no_session` says the
            // declaration may be one flow over, `no_declaration` says it is not
            // in this capture at all.
            (rev::CENSUS, "cause", crate::agg::UnresolvedCause::names()),
            // R2458 (open-debt item 703) — the SAME enum on the field document,
            // under the key that names its subject there. Two declarations of
            // one vocabulary, each at its own document's revision, and both
            // held to the one walk: that is the joint the `link` pair below
            // makes the argument for.
            (
                rev::FIELDS,
                "keyexpr_cause",
                crate::agg::UnresolvedCause::names(),
            ),
            (
                rev::FIELDS,
                "kind",
                wz_session_core::dissect::FieldValue::kind_words(),
            ),
            // Round 2447 (open-debt item 696) — `link` on BOTH documents, and
            // both rows take the same walk. That is the point rather than a
            // duplicate: the two documents declare the vocabulary separately,
            // at their own revisions, and holding each declaration to the ONE
            // walk is what keeps them from drifting into two answers about one
            // enum.
            (rev::FIELDS, "link", crate::link::LinkKind::names()),
            (rev::CENSUS, "link", crate::link::LinkKind::names()),
            // `family` on BOTH documents for the same reason: the endpoint
            // writer is shared, the declarations are separate, and each is held
            // to the one enum walk.
            (rev::FIELDS, "family", crate::link::AddrFamily::names()),
            (rev::CENSUS, "family", crate::link::AddrFamily::names()),
            // Census revision 20 — which end of a flow a node sent from. The
            // words are the flow object's own key names; the walk is the enum
            // the node plane writes them from.
            (rev::CENSUS, "sender_end", crate::link::FlowEnd::names()),
            // R2223 (open-debt item 573) — the message vocabulary, and the row
            // whose walk is held to something outside itself. The others here
            // are successor chains checked against a derive or against each
            // other; `MessageName::names` is checked against what the two
            // DISPATCHERS produce over all thirty-two values a MID can take,
            // because the defect this row closes was a list that drifted from
            // the walkers and stayed drifted until traffic revealed it.
            (
                rev::FIELDS,
                "message",
                wz_session_core::dissect::MessageName::names(),
            ),
            // Revision 33 — the body a network message carries. The walk is the
            // type the walkers build the tree's branches with, so a branch a
            // walker names that this list lacks cannot be built.
            (
                rev::FIELDS,
                "body",
                wz_session_core::dissect::BodyName::names(),
            ),
            (rev::FIELDS, "state", PayloadDecoding::STATES.to_vec()),
            // Revision 34 — why a frame's counter was judged as it was. The walk
            // is the judge's own enum, whose word is an exhaustive match.
            (
                rev::FIELDS,
                "counter_reason",
                crate::e2e_judge::CounterReason::ALL
                    .iter()
                    .map(|r| r.word())
                    .collect(),
            ),
            // Revision 35 — why a payload a profile rule covers was not read as a
            // frame. The walk is the ledger's own enum, whose word is an
            // exhaustive match.
            (
                rev::FIELDS,
                "unopened_reason",
                crate::e2e_slots::Unopened::ALL
                    .iter()
                    .map(|r| r.word())
                    .collect(),
            ),
            // Revision 66 — why a frame that was read was not judged for its
            // counter. The walk is the ledger's own enum, whose word is an
            // exhaustive match.
            (
                rev::FIELDS,
                "unjudged_reason",
                crate::e2e_slots::Unjudged::ALL
                    .iter()
                    .map(|r| r.word())
                    .collect(),
            ),
            // Revision 66 — what ended a transfer before it completed. The
            // walk is the ledger's own enum.
            (
                rev::FIELDS,
                "ended_by",
                crate::segment_chain::Ending::ALL
                    .iter()
                    .map(|e| e.word())
                    .collect(),
            ),
            // Revision 59 — where a piece sits in its transfer, and why a piece
            // joined none. The walks are the ledger's own enums, whose words are
            // exhaustive matches.
            (
                rev::FIELDS,
                "place",
                crate::segment_chain::Place::ALL
                    .iter()
                    .map(|p| p.word())
                    .collect(),
            ),
            // A message of a described transfer (fields revision 100).
            (
                rev::FIELDS,
                "class",
                crate::transfer_protocol::Class::ALL
                    .iter()
                    .map(|c| c.word())
                    .collect(),
            ),
            (
                rev::FIELDS,
                "answered_as",
                crate::transfer_protocol::Answered::ALL
                    .iter()
                    .map(|a| a.word())
                    .collect(),
            ),
            (
                rev::FIELDS,
                "role",
                crate::transfer_protocol::Role::ALL
                    .iter()
                    .map(|r| r.word())
                    .collect(),
            ),
            (
                rev::FIELDS,
                "fault",
                crate::transfer_ledger::Fault::ALL
                    .iter()
                    .map(|f| f.word())
                    .collect(),
            ),
            (
                rev::FIELDS,
                "target_cause",
                crate::transfer_ledger::NoKey::ALL
                    .iter()
                    .map(|c| c.word())
                    .collect(),
            ),
            (
                rev::FIELDS,
                "unjoined",
                crate::segment_chain::Unjoined::ALL
                    .iter()
                    .map(|u| u.word())
                    .collect(),
            ),
            // Revision 63 — how a chain that never closed ended: the walk is
            // the list's own enum.
            (
                rev::FIELDS,
                "ending",
                wz_session_core::passive_messages::ChainEnding::ALL
                    .iter()
                    .map(|e| e.word())
                    .collect(),
            ),
            // Revision 61 — where the key an entry is read under came from.
            (
                rev::FIELDS,
                "keyexpr_source",
                crate::payload_decode::KeySource::ALL
                    .iter()
                    .map(|s| s.word())
                    .collect(),
            ),
            // Revision 65 — how the wire carried the key. The walk is the
            // reference's own enum, whose word is an exhaustive match.
            (
                rev::FIELDS,
                "keyexpr_carriage",
                crate::payload_decode::KeyCarriage::ALL
                    .iter()
                    .map(|c| c.word())
                    .collect(),
            ),
            // Revision 89 — whose table the wire id is an entry of: the
            // reference's own enum, read off the `M` flag.
            (
                rev::FIELDS,
                "keyexpr_mapping",
                crate::payload_decode::KeyMapping::ALL
                    .iter()
                    .map(|m| m.word())
                    .collect(),
            ),
            // The values document's revision 2 carries the same three words
            // of a piece and a key, from the same enums.
            (
                rev::FIELD_VALUES,
                "keyexpr_source",
                crate::payload_decode::KeySource::ALL
                    .iter()
                    .map(|s| s.word())
                    .collect(),
            ),
            (
                rev::FIELD_VALUES,
                "place",
                crate::segment_chain::Place::ALL
                    .iter()
                    .map(|p| p.word())
                    .collect(),
            ),
            (
                rev::FIELD_VALUES,
                "unjoined",
                crate::segment_chain::Unjoined::ALL
                    .iter()
                    .map(|u| u.word())
                    .collect(),
            ),
            // What is wrong with a piece of a transfer, and why its message's
            // key is not known (values revision 6).
            (
                rev::FIELD_VALUES,
                "fault",
                crate::transfer_ledger::Fault::ALL
                    .iter()
                    .map(|f| f.word())
                    .collect(),
            ),
            (
                rev::FIELD_VALUES,
                "target_cause",
                crate::transfer_ledger::NoKey::ALL
                    .iter()
                    .map(|c| c.word())
                    .collect(),
            ),
            // How a record's format was chosen (values revision 4), the field
            // document's walk.
            (
                rev::FIELD_VALUES,
                "chosen_by",
                crate::payload_decode::ChosenBy::names(),
            ),
            // R2706 — the session's verdict words. The walk is the successor
            // chain on `CarriedState`; what holds it to `Carried` itself is
            // `carried_state`'s exhaustive match, which a new variant breaks.
            (rev::FIELDS, "carried_state", CarriedState::names()),
            // Revision 55 — the census's size verdict. The walk is the census's
            // own `PayloadSize`, whose word is an exhaustive match.
            (
                rev::FIELDS,
                "size_verdict",
                crate::agg::PayloadSize::names(),
            ),
            (rev::FIELDS, "under", RefusedUnder::names()),
            (rev::FIELDS, "wrong", Misbound::names()),
            (rev::FIELDS, "offset_space", crate::AnchorSpace::names()),
            // The selector door's per-row verdict. It wrote these
            // four words from R2766 on with no family declaring them, so a
            // consumer's switch had no revision to pin and nothing here to
            // break when a fifth word arrived.
            (
                rev::FIELDS,
                "selected",
                crate::fields_json::RowVerdict::names(),
            ),
            // The kind of the request a `ResponseFinal` closed, in the selector
            // grammar's words (revision 37). One walk behind it and behind the
            // grammar's `kind` field, so a kind added to the grammar reaches this
            // family at `cargo build`.
            (
                rev::FIELDS,
                "request_kind",
                crate::filter::RecordKind::names(),
            ),
            (
                rev::FIELDS,
                "direction",
                crate::census_json::direction_names(),
            ),
            (rev::CENSUS, "kind", crate::interest::InterestKind::names()),
            (rev::CENSUS, "mode", crate::interest::InterestMode::names()),
            (rev::CENSUS, "offset_space", crate::AnchorSpace::names()),
            // The lexer's token classes, the first family on the
            // selector verdict. Its walk is `TokenClass::names`, held to the
            // lexer by the exhaustive `TokenClass::of`.
            (
                rev::SELECTOR_DIAGNOSE,
                "kind",
                crate::filter::TokenClass::names(),
            ),
            // The parser's roles, the second family on the selector verdict,
            // walked from the enum `diagnose_json` writes them through.
            (
                rev::SELECTOR_DIAGNOSE,
                "role",
                crate::filter::TokenRole::names(),
            ),
            // The binder verdict's refusal words, walked from the enum the
            // emitter writes them through.
            (
                rev::SELECTOR_BIND,
                "refusal",
                crate::filter::bind_refusal_words(),
            ),
            // The node sentence's refusal words, walked from the enum the
            // emitter writes them through.
            (
                rev::SELECTOR_TERM,
                "refusal",
                crate::selector_term::term_refusal_words(),
            ),
            // A path's kind on the field list: the dissection's own kind words,
            // walked by `FieldValue::kind_words`, which a test holds to every
            // variant the type has.
            (
                rev::SELECTOR_FIELDS,
                "kind",
                wz_session_core::dissect::FieldValue::kind_words(),
            ),
            // The declaration verdict's two families and the key-expression
            // verdict's one. The kinds are `DeclarationKind::word` over its
            // `ALL`, and the reasons are `KeyexprFault::word` over its `ALL`:
            // both words are bound to an exhaustive match, and the reason
            // vocabulary is declared on TWO documents and held to the ONE walk,
            // which is what keeps the declaration door and the key-expression
            // door from drifting into two answers about the same eight words.
            (
                rev::DECLARATIONS_DIAGNOSE,
                "kind",
                crate::payload::formats::DeclarationKind::ALL
                    .iter()
                    .map(|k| k.word())
                    .collect(),
            ),
            (
                rev::DECLARATIONS_DIAGNOSE,
                "reason",
                wz_session_core::keyexpr_canon::KeyexprFault::ALL
                    .iter()
                    .map(|f| f.word())
                    .collect(),
            ),
            (
                rev::KEYEXPR_DIAGNOSE,
                "reason",
                wz_session_core::keyexpr_canon::KeyexprFault::ALL
                    .iter()
                    .map(|f| f.word())
                    .collect(),
            ),
            // The relation and the match verdicts. Both carry the fault words,
            // and each is held to the SAME walk the key-expression verdict is,
            // so three declarations of one vocabulary cannot become three
            // answers. `which` is the refused side for the relation and the
            // refused input for the match; each is the list the emitter's own
            // constant gives.
            (
                rev::KEYEXPR_RELATE,
                "reason",
                wz_session_core::keyexpr_canon::KeyexprFault::ALL
                    .iter()
                    .map(|f| f.word())
                    .collect(),
            ),
            (
                rev::KEYEXPR_RELATE,
                "which",
                crate::diagnose_json::RELATE_SIDES.to_vec(),
            ),
            (
                rev::DECLARATIONS_MATCH,
                "reason",
                wz_session_core::keyexpr_canon::KeyexprFault::ALL
                    .iter()
                    .map(|f| f.word())
                    .collect(),
            ),
            (
                rev::DECLARATIONS_MATCH,
                "which",
                crate::diagnose_json::MATCH_REFUSALS.to_vec(),
            ),
            // The schema description's four, each held to the walk the reader
            // exposes: the type words are the scalar keywords and the three
            // that name a structure, a map's key is the scalar kinds a map may
            // be keyed by, and the label and syntax lists are the reader's own.
            (rev::PROTO_MESSAGE, "type", {
                let mut words = crate::proto_describe::type_words();
                words.sort_unstable();
                words
            }),
            (
                rev::PROTO_MESSAGE,
                "key",
                crate::proto_describe::map_key_words(),
            ),
            // How an option's value was written, held to the reader's own list.
            (rev::PROTO_MESSAGE, "kind", {
                let mut words = crate::proto_describe::OPTION_KIND_WORDS.to_vec();
                words.sort_unstable();
                words
            }),
            (
                rev::PROTO_MESSAGE,
                "label",
                crate::proto_describe::LABEL_WORDS.to_vec(),
            ),
            (
                rev::PROTO_MESSAGE,
                "syntax",
                crate::proto_describe::SYNTAX_WORDS.to_vec(),
            ),
            // Where an option is defined, held to the reader's own list.
            (rev::PROTO_MESSAGE, "class", {
                let mut words = crate::proto_describe::ORIGIN_CLASS_WORDS.to_vec();
                words.sort_unstable();
                words
            }),
            // The reasons a message has no nanopb size, one per refusal the
            // arithmetic can give.
            (rev::PROTO_MESSAGE, "max_encoded_size_reason", {
                let mut words = crate::proto_nanopb::REFUSAL_WORDS.to_vec();
                words.sort_unstable();
                words
            }),
            // Where a field's integer range comes from, and why a field has
            // none, each held to the range judge's own list.
            (rev::PROTO_MESSAGE, "source", {
                let mut words = crate::proto_range::source_words().to_vec();
                words.sort_unstable();
                words
            }),
            (rev::PROTO_MESSAGE, "value_range_refusal", {
                let mut words = crate::proto_range::refusal_words().to_vec();
                words.sort_unstable();
                words
            }),
            // The transport build document's three: what a layout row IS, how
            // its integer is laid out, and what its offset counts from. Each
            // walk is the type the report is built with, so a word a row can
            // carry that this list lacks cannot be built. The build door builds
            // transport messages, so `kind` and `encoding` are held to the
            // words a transport message's rows take.
            (
                rev::TRANSPORT_BUILD,
                "kind",
                crate::transport_layout::Kind::transport_names(),
            ),
            (
                rev::TRANSPORT_BUILD,
                "encoding",
                crate::transport_layout::Encoding::transport_names(),
            ),
            (
                rev::TRANSPORT_BUILD,
                "relative_to",
                crate::transport_layout::RelativeTo::names(),
            ),
            // The same three, declared again by the layout document that reports
            // bytes which already exist, held to the whole walk: it also reports
            // a protected frame's rows, whose CRC is a `checksum` and whose
            // integers are `big_endian`.
            (
                rev::TRANSPORT_LAYOUT,
                "kind",
                crate::transport_layout::Kind::names(),
            ),
            (
                rev::TRANSPORT_LAYOUT,
                "encoding",
                crate::transport_layout::Encoding::names(),
            ),
            (
                rev::TRANSPORT_LAYOUT,
                "relative_to",
                crate::transport_layout::RelativeTo::names(),
            ),
            // The session table's ten. `link`, `family` and `phase` are the
            // walks the census and the field document are held to, on a third
            // document that renders the same flow object and the same phase;
            // `cell` and `reason` are the two keys of an `unstated` entry, held
            // to the cell list and to the reason enum, so a reason added to
            // either is not a word a consumer's switch learns of by falling
            // through.
            (
                rev::SESSION_TABLE,
                "cell",
                crate::session_table::Cell::names(),
            ),
            (
                rev::SESSION_TABLE,
                "encrypted",
                crate::session_table::Encryption::names(),
            ),
            // What the decryption pass made of a flow, and where the secrets
            // that opened it came from: each held to the enum that writes it.
            (
                rev::SESSION_TABLE,
                "decryption",
                crate::session_table::DecryptionOutcome::names(),
            ),
            (
                rev::SESSION_TABLE,
                "key_source",
                crate::tls::KeySource::names(),
            ),
            // How a flow's halves were told apart: the enum that writes it.
            (
                rev::SESSION_TABLE,
                "direction_basis",
                crate::session_table::DirectionBasis::names(),
            ),
            (
                rev::SESSION_TABLE,
                "family",
                crate::link::AddrFamily::names(),
            ),
            (rev::SESSION_TABLE, "link", crate::link::LinkKind::names()),
            (rev::TRANSFERS, "link", crate::link::LinkKind::names()),
            (rev::TRANSFERS, "family", crate::link::AddrFamily::names()),
            (
                rev::TRANSFERS,
                "sender_end",
                crate::census_json::direction_names(),
            ),
            (
                rev::TRANSFERS,
                "given_up_by",
                crate::transfer_ledger::Side::ALL
                    .iter()
                    .map(|w| w.word())
                    .collect(),
            ),
            (
                rev::TRANSFERS,
                "ended_as",
                crate::transfer_part::EndedAs::ALL
                    .iter()
                    .map(|w| w.word())
                    .collect(),
            ),
            (
                rev::TRANSFERS,
                "role",
                crate::transfer_protocol::Role::ALL
                    .iter()
                    .map(|w| w.word())
                    .collect(),
            ),
            (
                rev::TRANSFERS,
                "state",
                crate::transfer_ledger::State::ALL
                    .iter()
                    .map(|w| w.word())
                    .collect(),
            ),
            (
                rev::TRANSFERS,
                "target_cause",
                crate::transfer_ledger::NoKey::ALL
                    .iter()
                    .map(|w| w.word())
                    .collect(),
            ),
            (rev::SESSION_TABLE, "phase", PhaseWord::names()),
            (
                rev::SESSION_TABLE,
                "reason",
                crate::session_table::Unstated::names(),
            ),
            (
                rev::SESSION_TABLE,
                "refusal",
                crate::session_table_json::Refusal::names(),
            ),
            (
                rev::SESSION_TABLE,
                "why",
                crate::session_table::Why::names(),
            ),
            // Whether a flow is zenoh, what its versions announced, and the words
            // of the test's evidence, declared by both documents that carry them
            // and each held to the one enum that writes it. `q_basis` and
            // `eps_basis` are two keys of one vocabulary.
            (
                rev::SESSION_TABLE,
                "zenoh",
                crate::session_table::ZenohVerdict::names(),
            ),
            (
                rev::FIELDS,
                "zenoh",
                crate::session_table::ZenohVerdict::names(),
            ),
            (
                rev::SESSION_TABLE,
                "announced_version",
                crate::session_table::AnnouncedVersion::names(),
            ),
            (
                rev::FIELDS,
                "announced_version",
                crate::session_table::AnnouncedVersion::names(),
            ),
            // Whether a direction's batches open with a header, and why.
            (rev::FIELDS, "batch_header", BatchHeaderWord::names()),
            (
                rev::SESSION_TABLE,
                "check",
                crate::zenoh_evidence::Check::names(),
            ),
            (rev::FIELDS, "check", crate::zenoh_evidence::Check::names()),
            (
                rev::SESSION_TABLE,
                "strength",
                crate::zenoh_evidence::Strength::names(),
            ),
            (
                rev::FIELDS,
                "strength",
                crate::zenoh_evidence::Strength::names(),
            ),
            (
                rev::SESSION_TABLE,
                "q_basis",
                crate::zenoh_evidence::Basis::names(),
            ),
            (
                rev::FIELDS,
                "q_basis",
                crate::zenoh_evidence::Basis::names(),
            ),
            (
                rev::SESSION_TABLE,
                "eps_basis",
                crate::zenoh_evidence::Check::eps_basis_names(),
            ),
            (
                rev::FIELDS,
                "eps_basis",
                crate::zenoh_evidence::Check::eps_basis_names(),
            ),
            // The verdict document's two families, each held to the
            // SAME walk the field document's is. Two declarations of one
            // vocabulary at their own documents' revisions, and one walk behind
            // both: that is what keeps the verdict document from drifting into a
            // second answer about the four words.
            (
                rev::SELECTION,
                "selected",
                crate::fields_json::RowVerdict::names(),
            ),
            (
                rev::SELECTION,
                "direction",
                crate::census_json::direction_names(),
            ),
            // The since document draws from the same walks: its two word keys
            // are the verdict's four words, and `was` is the word a row read
            // before, so it is the same vocabulary.
            (
                rev::SELECTION_SINCE,
                "selected",
                crate::fields_json::RowVerdict::names(),
            ),
            (
                rev::SELECTION_SINCE,
                "was",
                crate::fields_json::RowVerdict::names(),
            ),
            (
                rev::SELECTION_SINCE,
                "direction",
                crate::census_json::direction_names(),
            ),
            // The wire type of a body field the schema does not know, on the
            // open door's document from revision 2. The walk is the reader's
            // own type, whose word is an exhaustive match.
            (
                rev::E2E_OPEN,
                "wire_type",
                crate::proto_decode::Unknown::wire_type_names(),
            ),
        ];
        // R2185 — what this table ACTUALLY held, collected as it is walked
        // rather than counted afterwards, so the closing comparison cannot
        // disagree with the loop that fed it.
        let mut names_checked: Vec<(&str, &str)> = Vec::new();
        // The row-facts document writes the field document's rows, so every
        // field family but those only a tree carries is a row-facts family held
        // to the same walk.
        let row_facts: Vec<(&str, &str, Vec<&'static str>)> = live
            .iter()
            .filter(|(document, key, _)| {
                *document == rev::FIELDS && !rev::ROW_FACTS_TREE_ONLY_FAMILIES.contains(key)
            })
            .map(|(_, key, words)| (rev::ROW_FACTS, *key, words.clone()))
            .collect();
        for (document, key, words) in live.into_iter().chain(row_facts) {
            names_checked.push((document, key));
            // A walk that came back empty would make the comparison below
            // trivially true, which is this workspace's most expensive
            // recurring defect in its smallest form.
            assert!(
                !words.is_empty(),
                "the walk for {document}.{key:?} produced no words"
            );
            let (revision, declared) = vocabulary(document, key);
            if declared != sorted(words.clone()) {
                failures.push(alloc::format!(
                    "{document}.{key}: the library emits {:?} and revision {revision} \
                     declares {declared:?}. A value vocabulary that widened without a \
                     revision is item 552 happening again: APPEND a revision to \
                     `doc_revision::DOCUMENT_HISTORY` carrying the new set, so a \
                     consumer pinned to the old one is told its switch is no longer \
                     exhaustive.",
                    sorted(words),
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n\n"));

        // The `asker` / `declarer` pair carries the endpoint vocabulary too and
        // is checked here rather than in the table above, because listing one
        // walk under three keys would make the count read as three
        // independent facts.
        let endpoints = sorted(crate::census_json::direction_names());
        for key in ["asker", "declarer"] {
            let (_, declared) = vocabulary(rev::CENSUS, key);
            assert_eq!(declared, endpoints, "census.{key}");
        }

        // AND NO FAMILY ESCAPED THIS GATE — the population DERIVED rather than
        // counted.
        //
        // ⚠ R2185 — this was `census.families.len() + fields.families.len() ==
        // 11`, which is two defects in one line and both are recorded classes.
        // It is a CARDINAL beside the list it counts (R2176 struck one of these
        // in `doc_revision` for the same reason), and it names the two
        // documents by hand, so a family on a THIRD was invisible to it.
        // PROBED on 2026-08-30: a family declared on the SUMMARY document
        // passed this whole crate at exit 0, and three hand-written lines in
        // `wz_dissect.h` then satisfied the two gates that had caught it — a
        // vocabulary joined to no walk, shipped.
        //
        // The set is compared, not its size, and the declared side comes from
        // `declared_families`, which reads the newest revision of EVERY
        // document. A family anywhere that this test does not name fails here.
        let mut held: Vec<(&str, &str)> = names_checked;
        for key in ["asker", "declarer"] {
            held.push((rev::CENSUS, key));
        }
        held.sort_unstable();
        held.dedup();
        assert_eq!(
            held,
            rev::declared_families(),
            "a family was declared without joining this gate. Every family this \
             library emits today must be held to a WALK, whichever document it \
             is on; the one that is not is a vocabulary that can widen in \
             silence again, which is item 552 happening a second time"
        );
    }

    /// R2223 (open-debt item 573) — AND THE MESSAGE WORDS REACH THE DOCUMENT,
    /// read back off one this library actually emitted.
    ///
    /// The `kind` sibling below makes the argument for both: the vocabulary
    /// gate holds two Rust constants against each other and neither has been
    /// near a capture, so a walk could report a word `push_carried` never
    /// writes, or write it under a key no document carries.
    ///
    /// A SUBSET with a floor, for the reason that sibling gives. This fixture
    /// is one capture and the vocabulary is every message the wire defines;
    /// `Join` is the standing example of a word no unicast capture can reach,
    /// and the exact reason the family comes from a walk and not from an
    /// artifact. What is asserted here is that the words which DO arrive are
    /// declared, that enough of them arrive for the comparison to mean
    /// something, and that a word this capture cannot produce is nevertheless
    /// declared — the last being the check that would fail if anyone ever
    /// derived this family from observation.
    #[test]
    fn the_field_documents_message_words_are_all_declared() {
        use crate::payload::formats::FormatMap;
        use crate::payload_decode::Declarations;

        let (d, file) =
            crate::census_json::fed_tests::every_plane_capture_with_file("demo/temp", None, false);
        let mut map = FormatMap::new();
        map.declare("demo/**=json").expect("a keyexpr pattern");
        let run = Declarations::new(&map);

        let declared = crate::doc_revision::newest(crate::doc_revision::FIELDS)
            .expect("the field document has a revision")
            .families
            .iter()
            .find(|f| f.key == "message")
            .expect("revision 5 declares the message family")
            .values;

        let mut seen: Vec<&str> = Vec::new();
        let with = fields_json(&d, &file, None, Some(&run));
        let without = fields_json(&d, &file, None, None);
        for doc in [&with, &without] {
            seen.extend(
                crate::doc_revision::json_string_values(doc)
                    .into_iter()
                    .filter(|(k, _)| *k == "message")
                    .map(|(_, v)| v),
            );
        }
        seen.sort_unstable();
        seen.dedup();

        let stray: Vec<&&str> = seen.iter().filter(|w| !declared.contains(w)).collect();
        assert!(
            stray.is_empty(),
            "the field document emits the `message` word(s) {stray:?}, which no \
             revision declares. A value that ARRIVES is the break — see \
             `ValueFamily` for the asymmetry — so APPEND a revision to \
             `doc_revision::DOCUMENT_HISTORY` carrying the widened set"
        );
        assert_eq!(
            seen.len(),
            8,
            "this fixture reached {} of the declared message words ({seen:?}); it \
             reached eight of fourteen when the family was written — `Declare`, \
             `Frame`, `Init`, `Interest`, `Push`, `Request`, `Response`, \
             `ResponseFinal` — and a capture that stopped producing rows would \
             make the subset above true by having nothing to compare",
            seen.len()
        );
        assert!(
            !seen.contains(&"Join") && declared.contains(&"Join"),
            "`Join` is declared and this capture does not produce it, which is the \
             measurement that decides where this vocabulary comes from. It is also \
             the exact word R2050 shipped a list without, for exactly this reason: \
             a Join is a MULTICAST announcement and every witness read a unicast \
             capture. If a fixture now DOES reach it, that is good news and this \
             assertion is what should change — but the family must keep coming \
             from `MessageName`, never from what a capture happened to show"
        );
    }

    /// R2182 (open-debt item 555) — AND THE WORDS REACH THE DOCUMENT, read back
    /// off one this library actually emitted.
    ///
    /// # Why the sibling above is not enough on its own
    ///
    /// `the_declared_value_families_match_the_librarys_own_vocabularies` holds
    /// the declaration against the WALK. Both halves of that are Rust constants
    /// this crate compiles, and neither has been near a capture: a walk could
    /// report a word `push_json` never writes, or write it under a key the
    /// document does not carry, and that gate would agree with itself. What a
    /// consumer receives is the document.
    ///
    /// # And why the walk is still the population, which this test MEASURES
    ///
    /// The check here is a SUBSET, and the number below is why it must be. The
    /// every-plane fixture — the richest capture this crate can build — reaches
    /// SEVEN of the eight words. The eighth is `opaque`, and it is the one the
    /// consuming surface that filed item 555 was missing. So a vocabulary
    /// derived from an artifact alone would have been derived with the very hole
    /// it was meant to close, which is the population-from-observation failure
    /// this workspace pays for repeatedly, in its exact shape.
    ///
    /// The floor is asserted so this cannot decay into a gate over an empty
    /// listing: a fixture that stopped rendering rows would otherwise make the
    /// subset trivially true.
    #[test]
    fn the_field_documents_kind_words_are_all_declared() {
        use crate::payload::formats::FormatMap;
        use crate::payload_decode::Declarations;

        let (d, file) =
            crate::census_json::fed_tests::every_plane_capture_with_file("demo/temp", None, false);
        let mut map = FormatMap::new();
        map.declare("demo/**=json").expect("a keyexpr pattern");
        let run = Declarations::new(&map);

        let declared = crate::doc_revision::newest(crate::doc_revision::FIELDS)
            .expect("the field document has a revision")
            .families
            .iter()
            .find(|f| f.key == "kind")
            .expect("revision 3 declares the kind family")
            .values;

        let mut seen: Vec<&str> = Vec::new();
        let with = fields_json(&d, &file, None, Some(&run));
        let without = fields_json(&d, &file, None, None);
        for doc in [&with, &without] {
            seen.extend(
                crate::doc_revision::json_string_values(doc)
                    .into_iter()
                    .filter(|(k, _)| *k == "kind")
                    .map(|(_, v)| v),
            );
        }
        seen.sort_unstable();
        seen.dedup();

        let stray: Vec<&&str> = seen.iter().filter(|w| !declared.contains(w)).collect();
        assert!(
            stray.is_empty(),
            "the field document emits the `kind` word(s) {stray:?}, which no \
             revision declares. A value that ARRIVES is the break — see \
             `ValueFamily` for the asymmetry — so APPEND a revision to \
             `doc_revision::DOCUMENT_HISTORY` carrying the widened set, which is \
             the notice a consumer's switch needs"
        );
        // EIGHT now. The fixture's two Init frames each carry a `zid`,
        // and that field is `kind: "zid"` since revision 17, so the word joined
        // the ones this capture reaches without the capture changing. It
        // reached seven when the family was written; the extra word is a
        // consequence of the family widening by exactly the word the fixture
        // already exercised.
        assert_eq!(
            seen.len(),
            8,
            "this fixture reached {} of the declared kind words ({seen:?}); it \
             reached eight when `zid` joined the family, and a capture that \
             stopped producing rows would make the subset above true by having \
             nothing to compare",
            seen.len()
        );
        assert!(
            seen.contains(&"zid"),
            "the fixture's handshakes carry a zid, so the new word must be one \
             this capture reaches: {seen:?}"
        );
        assert!(
            !seen.contains(&"opaque") && declared.contains(&"opaque"),
            "`opaque` is declared and this capture does not produce it, which is \
             the measurement that decides where this vocabulary comes from. If a \
             fixture now DOES reach it, that is good news and this assertion is \
             what should change — but the family must keep coming from \
             `FieldValue::kind_words`, never from what a capture happened to show"
        );
    }

    /// R2184 (open-debt item 556) — WHICH KEYS ARRIVE BESIDE A VALUE, DERIVED
    /// FROM WHAT THE EMITTERS RENDER AND HELD AGAINST WHAT THE REVISION
    /// DECLARES.
    ///
    /// # The hole, and why neither sibling gate could see it
    ///
    /// `the_field_documents_key_set_is_pinned` pins a UNION over the whole
    /// document, so it cannot express "sometimes absent" at all.
    /// `the_declared_value_families_match_the_librarys_own_vocabularies` sees
    /// the WORD and stops. The sentence a consumer needs — *if `kind` is
    /// `opaque`, do not look for `value`* — was expressible in neither, so it
    /// was read off today's rendering. That is item 556.
    ///
    /// # The classification is DERIVED, and it is a total function
    ///
    /// `doc_revision::companions` reports one entry per OCCURRENCE. Group them
    /// by word and there are exactly three answers:
    ///
    /// * every word in ONE shape, two or more shapes overall → DISCRIMINANT;
    /// * some word in TWO shapes, or every word in one common shape →
    ///   PASSENGER;
    /// * one word, one shape → UNMEASURED, which is a FAILURE and not a pass.
    ///   Nothing in such a population could have contradicted either verdict,
    ///   and a claim nothing could falsify is not a measurement.
    ///
    /// The third case is why `interest_pair_capture` exists: `census.asker` and
    /// `census.mode` are reached by the every-plane capture with a single word
    /// each.
    ///
    /// # Why per-occurrence and not per-word
    ///
    /// MEASURED while deriving this: a union per word reports
    /// `fields[].direction == "a"` carrying both `packet` and `message_at`,
    /// because `a` occurs in a datagram row and in a stream row. A union
    /// therefore makes a PASSENGER look like a discriminant, and it destroys
    /// the very observation — one word in two shapes — that proves passage.
    ///
    /// # What the population is
    ///
    /// The captures for the surrounding rows, and the TYPES' own arms for
    /// everything a capture cannot reach: eight payload states, three
    /// `RefusedUnder`, two `Misbound` and eight `FieldValue` kinds, each walk
    /// bound to an exhaustive match. `opaque` is the word no capture in this
    /// tree produces — item 555's measurement — and it is the one whose object
    /// carries nothing at all, so a population taken from captures alone would
    /// have been derived with exactly the hole this axis exists to close.
    #[test]
    fn the_declared_carries_axis_is_the_one_the_emitters_render() {
        use crate::doc_revision as rev;
        use crate::payload::formats::FormatMap;
        use crate::payload_decode::{
            push_decoding, push_misbinding, push_refusal, Declarations, Misbinding, Misbound,
            PayloadDecoding, RefusedUnder,
        };
        let (d, file) =
            crate::census_json::fed_tests::every_plane_capture_with_file("demo/temp", None, true);
        let (dl, filel) = crate::census_json::fed_tests::every_plane_capture_with_file(
            "demo/temp",
            Some("tcp/127.0.0.1:7447"),
            true,
        );
        let mut map = FormatMap::new();
        map.declare("demo/**=json").expect("a keyexpr pattern");
        let run = Declarations::new(&map);
        let with = fields_json(&d, &file, None, Some(&run));
        let without = fields_json(&d, &file, None, None);
        let withl = fields_json(&dl, &filel, None, Some(&run));
        let dgram_packet = udp_packet(
            [10, 0, 0, 1],
            43210,
            [10, 0, 0, 2],
            7447,
            &[wz_session_core::wire_const::T_MID_KEEP_ALIVE],
        );
        let mut dg = Dissection::new();
        dg.push_packet(LINKTYPE_ETHERNET, 0, &dgram_packet);
        dg.finish();
        let dgfile = crate::pcap::write(1, &[(0, 0, dgram_packet.as_slice())]);
        let dgram = fields_json(&dg, &dgfile, None, None);
        // The capture that renders the SECOND word of `family`. Every capture
        // above is IPv4, so the family would be judged over a population of one
        // word, which is the verdict this axis refuses: with `ipv4` alone no
        // observation could contradict either a passenger or a discriminant.
        // This one is an IPv6 datagram, so `ipv6` arrives beside the same `addr`
        // and `port` and the two words are seen in ONE shape.
        let v6_packet = crate::datagram_tests::udp_packet_v6(
            [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01],
            43210,
            [
                0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0x01, 0, 0, 0, 0, 0, 0x01,
            ],
            7447,
            // An INIT and not a keep-alive: the census document holds only the
            // flows that reach one of its planes, and a keep-alive reaches none,
            // so the IPv6 endpoints would be in the field document and absent
            // from this one.
            &crate::datagram_tests::init_message(),
        );
        let mut v6d = Dissection::new();
        v6d.push_packet(LINKTYPE_ETHERNET, 0, &v6_packet);
        v6d.finish();
        let v6file = crate::pcap::write(1, &[(0, 0, v6_packet.as_slice())]);
        let v6_fields = fields_json(&v6d, &v6file, None, None);
        let v6_census = crate::census_json::census_json(&v6d);
        // The selector's document, so `selected` is measured and
        // not only declared: a selector that matches the capture's key and one
        // that does not, which between them reach `yes`, `no` and `unjudged`.
        let hit = crate::filter::Filter::parse("key == demo/temp").expect("parses");
        let miss = crate::filter::Filter::parse("key == elsewhere/x").expect("parses");
        let where_hit = fields_json_where(&d, &file, None, None, &hit);
        let where_miss = fields_json_where(&d, &file, None, None, &miss);
        let census = crate::census_json::census_json(&d);
        let censusl = crate::census_json::census_json(&dl);
        let censusdg = crate::census_json::census_json(&dg);
        // THE ARMS THE CAPTURES CANNOT REACH, rendered from their own types on
        // the rule `the_field_documents_payload_plane_is_pinned_over_every_arm`
        // states: making one capture produce all thirteen payload states would
        // be a fixture nobody can keep whole, and a fixture that stopped
        // reaching an arm would take that arm's answer out of the population in
        // silence. Each walk is bound to an exhaustive match, so an arm added
        // later joins this population at `cargo build`.
        let mut arms: Vec<String> = Vec::new();
        for state in &PayloadDecoding::all() {
            let mut out = String::new();
            push_decoding(state, &mut out);
            arms.push(out);
        }
        for under in [
            RefusedUnder::Corroborated,
            RefusedUnder::Unclaimed,
            RefusedUnder::Refuted,
        ] {
            let mut out = String::new();
            push_refusal(
                &crate::payload_decode::Refusal {
                    keyexpr: String::from("demo/**"),
                    format: String::from("json"),
                    under,
                    samples: 1,
                    example: String::from("byte 0"),
                    rule: demo_rule(),
                },
                &mut out,
            );
            arms.push(out);
        }
        for wrong in [Misbound::Rule, Misbound::Publisher] {
            let mut out = String::new();
            push_misbinding(
                &Misbinding {
                    keyexpr: String::from("demo/**"),
                    format: String::from("json"),
                    declared: String::from("text/plain"),
                    wrong,
                    publisher: None,
                    samples: 1,
                    rule: demo_rule(),
                },
                &mut out,
            );
            arms.push(out);
        }
        // `opaque` is the word no capture in this tree produces, which is the
        // measurement item 555 recorded and the reason the population is the
        // WALK. `kind_representatives` is that walk carrying values rather than
        // words, so each arm can be RENDERED and its object read.
        for value in wz_session_core::dissect::FieldValue::kind_representatives() {
            arms.push(wz_session_core::dissect::to_json(
                &wz_session_core::dissect::Field {
                    name: "m".into(),
                    span: wz_session_core::dissect::Span { start: 0, end: 1 },
                    value,
                },
            ));
        }
        let interests = crate::census_json::census_json(
            &crate::census_json::fed_tests::interest_pair_capture(),
        );
        // R2457 (open-debt item 702) — the capture that renders BOTH words of
        // `cause`, which nothing else here does.
        //
        // This axis refused the family on the round it landed, and correctly:
        // the four census documents above hold no unattributed flow, so every
        // `unresolved[]` row they carry says `no_declaration` and the verdict
        // would have been reached over a population of one word. The multilink
        // fixture holds a NAMED session and a handshake-less flow in one
        // capture, so it renders `no_declaration` and `no_session` together —
        // which is the only shape that can grade the boundary between them.
        let multilink = crate::census_json::census_json(&crate::agg::tests::multilink_session());
        // R2458 (open-debt item 703) — the SAME capture through THIS document,
        // for the same reason one line up. `keyexpr_cause` arrives on the field
        // document at revision 9 and nothing else rendered here holds an
        // unattributable flow, so without this the family would be measured
        // over `no_declaration` alone — the population-of-one verdict this axis
        // refused at R2457, one document over.
        let (multilink_d, multilink_file) = crate::agg::tests::multilink_session_with_file();
        let multilink_fields = fields_json(&multilink_d, &multilink_file, None, None);
        // R2706 — the capture that renders `carried_state = reassembled`, and
        // the same argument the two entries above make: every other document
        // here carries `batch`, `nothing` and `fragment`, all of which arrive
        // with an EMPTY companion set, so the family would be judged a
        // PASSENGER over a population that holds no discriminating word. This
        // one completes a chain, which is the only shape whose object brings
        // `carried` and `fields`.
        let (chain_d, chain_file) = crate::datagram_tests::reassembled_record_dissection_with_file(
            &crate::datagram_tests::push(
                crate::datagram_tests::sender_space(0, Some("split/across")),
                &[0u8; 8],
            ),
        );
        let chain_fields = fields_json(&chain_d, &chain_file, None, None);
        // R2706 — and the two states no other fixture reaches. Every word this
        // family declares must be RENDERED by something here, which is the rule
        // that found both of these: a shape asserted by nobody is a declaration
        // a consumer parses by and nothing checks.
        let (midsession_d, midsession_file) =
            crate::datagram_tests::midsession_fragment_dissection_with_file();
        let midsession_fields = fields_json(&midsession_d, &midsession_file, None, None);
        let (compressed_d, compressed_file) =
            crate::datagram_tests::compressed_session_dissection_with_file();
        let compressed_fields = fields_json(&compressed_d, &compressed_file, None, None);
        // Revision 89 — `keyexpr_mapping` over both its words: a session whose
        // two sides declare the same id and reference it under each `M` bit.
        // Every capture above references ids in the sender's table only.
        let (two_sided_d, two_sided_file) = mapping_and_direction::two_sided_session();
        let two_sided_fields = fields_json(&two_sided_d, &two_sided_file, None, None);
        // The five families revision 14 added, each word rendered
        // from its own type; see `session_arms`.
        arms.extend(session_arms());

        // Revision 34 — the documents that carry the end-to-end block, which only
        // a declared profile brings and no capture above declares.
        let mut e2e_docs = crate::e2e_row_tests::pin_documents();
        // Revision 59 — the documents that carry the `segment` block and the
        // payload state `segment_piece`.
        e2e_docs.extend(crate::segment_row_tests::pin_documents());
        // Revision 100 — the documents that carry `transfer_message`.
        e2e_docs.extend(crate::transfer_row_tests::pin_documents());
        // Revision 66 — `unjudged_reason` over both its words: `reply` here and
        // `sender_unknown` in the end-to-end documents above, each beside a
        // rule that names a body schema, so the two are measured in one shape.
        e2e_docs.extend(crate::reply_segment_tests::pin_documents());
        // Revision 37 — the documents that carry `closes`, and `request_kind` over
        // two of its words.
        let mut closes_docs = crate::closes_tests::pin_documents();
        closes_docs.extend(crate::closes_tests::datagram_pin_documents());
        // Revision 55 — `size_verdict` over all three of its words, on both links.
        closes_docs.extend(crate::payload_size_tests::pin_documents());
        closes_docs.extend(crate::payload_size_tests::datagram_pin_documents());
        // Revision 63 — a flow's `ended_chains`, with two of its endings.
        closes_docs.extend(crate::unresolved_chain_tests::ended_chain_documents());
        // Revision 104 — the rows whose body went, on both links.
        closes_docs.extend(crate::let_go_tests::pin_documents());
        let mut fields_docs: Vec<&String> = alloc::vec![
            &with,
            &without,
            &withl,
            &dgram,
            &v6_fields,
            &multilink_fields,
            &compressed_fields,
            &two_sided_fields,
            &where_hit,
            &where_miss
        ];
        fields_docs.extend(e2e_docs.iter());
        fields_docs.extend(closes_docs.iter());
        // EVERY capture above through the two other doors as well:
        // the selector's (rows gain `selected`) and the live door's (rows gain
        // `selected` and the record coordinates). The optional keys compose
        // with a word's own shapes independently, so the population has to be
        // the same product the declaration states — a door rendered over only
        // some captures would leave some products unmeasured and declared.
        //
        // A NON-EMPTY selector, and that is the point of the line. This
        // used to be the empty one, which judged every row and so put a `selected`
        // word on each; the empty selector now asks nothing and writes none, so
        // the population that measures the verdict's products has to ask a
        // question. `bytes >= 0` is the weakest one the language has: it drops no
        // row, and it still makes every row say which of the four words it is.
        let every = crate::filter::Filter::parse("bytes >= 0").expect("a selector that asks");
        let mut through: Vec<(&Dissection, &[u8], Option<&Declarations<'_>>)> = alloc::vec![
            (&d, &file[..], Some(&run)),
            (&d, &file[..], None),
            (&dl, &filel[..], Some(&run)),
            (&dg, &dgfile[..], None),
            (&multilink_d, &multilink_file[..], None),
            (&compressed_d, &compressed_file[..], None),
        ];
        through.push((&chain_d, &chain_file[..], None));
        through.push((&midsession_d, &midsession_file[..], None));
        // And a selector a record cannot decide on a plane that does not
        // correlate exchanges (`replies == 0` over a Push), since the row plane
        // judges the rows with no record: `bytes >= 0` decides those rows now,
        // so without this one `undecided` reached only the stream rows its
        // unresolved keyexprs leave, and the population read a word the
        // fixtures happen to keep apart as a word that decides the shape.
        let undecidable = crate::filter::Filter::parse("replies == 0").expect("parses");
        let mut widened: Vec<String> = Vec::new();
        for &(dissection, capture, decl) in &through {
            for selector in [&every, &undecidable] {
                widened.push(fields_json_where(dissection, capture, None, decl, selector));
                widened.push(fields_json_where_coordinated(
                    dissection,
                    capture,
                    None,
                    decl,
                    selector,
                    &EveryListNumbered,
                ));
            }
        }
        fields_docs.extend(widened.iter());
        // THE VERDICT DOCUMENT, over every capture the field document
        // is rendered over and under the selectors that between them reach the
        // words: one that keeps every row, one that matches this capture's key
        // and one that does not. Plus the empty selector, which is the shape the
        // other three never write — rows with their coordinates and no verdict
        // at all — so a declaration that forgot the key can be absent is
        // measured against a document where it is.
        let asked_nothing = crate::filter::Filter::parse("").expect("parses");
        let mut verdict_docs: Vec<String> = Vec::new();
        for &(dissection, _, _) in &through {
            for selector in [&every, &hit, &miss, &asked_nothing] {
                verdict_docs.push(crate::selection_json::selection_json_where_coordinated(
                    dissection,
                    selector,
                    None,
                    &EveryListNumbered,
                ));
            }
        }
        // The selector verdict, over selectors that between them
        // reach every token class, on both branches. The last two hold every
        // class twice over, once read by the parser and once lexed and never
        // parsed (the unclosed quote stops the lexer), so every class arrives
        // both with a `role` and without one, and every role word arrives.
        let diagnoses: Vec<String> = [
            "(key == 'a b') && not size >= 3",
            "x != 1 || !y < 2 and z > 3 or w <= 4",
            "key == \"unclosed",
            "(kind == \"put\") && ! key == a || kind in {put, del} and \
             len(put.payload) > 0 or not size < 3",
            "(kind == \"put\") && ! key == a || kind in {put, del} and \
             len(put.payload) > 0 or not size < 3 \"unclosed",
        ]
        .into_iter()
        .map(crate::filter::diagnose_json)
        .collect();
        // The binder verdict, over one selector per word of its `refusal` and a
        // success that rewrites two terms: the refusals carry different keys,
        // so this is the population that shows a word and its shape agree.
        let names = r#"{"cam":"ff0eedd0c0b0a0908070605040302011","lidar":"a1b2"}"#;
        // The rule binder's three words, which only it writes: a rule that does
        // not read, and a date its clock skips and one it shows twice.
        let cet = "CET-1CEST,M3.5.0,M10.5.0/3";
        let bind_verdicts: Vec<String> = alloc::vec![
            crate::filter::bind_json("kind == put", None),
            crate::filter::bind_json(r#"node == cam or not node != lidar"#, Some(names)),
            crate::filter::bind_json(r#"node == radar"#, Some(names)),
            crate::filter::bind_json(r#"node == twin"#, Some(r#"{"twin":"a1b2","twin":"c3d4"}"#),),
            crate::filter::bind_json("node ==", Some(names)),
            crate::filter::bind_json("node == cam", Some("[]")),
            crate::filter::bind_json_in_tz("time > 12:04", None, cet),
            crate::filter::bind_json_in_tz("time > 12:04", None, "CET-1CEST"),
            crate::filter::bind_json_in_tz("time > 2026-03-29T02:30", None, cet),
            crate::filter::bind_json_in_tz("time > 2026-10-25T02:30", None, cet),
        ];
        // The node sentence, over a success and one node per word of its
        // `refusal`, for the binder's reason.
        let sn = r#"{"selector_path":"Frame.sn","kind":"uint","value":9}"#;
        let term_verdicts: Vec<String> = alloc::vec![
            crate::selector_term::term_json(sn, crate::selector_term::Verb::Add, "kind == put"),
            crate::selector_term::term_json("[]", crate::selector_term::Verb::Filter, ""),
            crate::selector_term::term_json(sn, crate::selector_term::Verb::Add, "kind =="),
            crate::selector_term::term_json(
                r#"{"selector_path":"Scout.zid","kind":"zid","value":"a1"}"#,
                crate::selector_term::Verb::Filter,
                "",
            ),
            crate::selector_term::term_json(
                r#"{"selector_path":null,"kind":"nested","fields":[]}"#,
                crate::selector_term::Verb::Filter,
                "",
            ),
            crate::selector_term::term_json(
                r#"{"selector_path":"Frame.nosuch","kind":"uint","value":1}"#,
                crate::selector_term::Verb::Filter,
                "",
            ),
        ];
        // The two verdicts on a typed text, over one text per FAULT so every
        // `reason` word is rendered, and (for the declaration verdict) a success
        // with a line of each kind so every `kind` word is.
        //
        // `("…", "…")` is a key expression that commits exactly that fault.
        let fault_examples: [(&str, &str); 8] = [
            ("empty_chunk", "a//b"),
            ("star_in_chunk", "a*b"),
            ("single_star_after_double_star", "**/*"),
            ("double_star_after_double_star", "**/**"),
            ("lone_dollar_star", "a/$*"),
            ("dollar_after_dollar", "a$*$b"),
            ("sharp_or_question_mark", "a?b"),
            ("unbound_dollar", "a$b"),
        ];
        let mut declaration_verdicts: Vec<String> = alloc::vec![
            crate::diagnose_json::declarations_diagnose_json(
                "demo/a=protobuf\ndemo/a:1=name\n#profile=a:u8\ndemo/b=profile\n\
                 #@m.proto=\"syntax = \\\"proto3\\\"; message M { int32 a = 1; }\"\n\
                 demo/c=protobuf@M"
            ),
            crate::diagnose_json::declarations_diagnose_json("not a declaration"),
            // Revision 4 — a segment profile and the segment rule that binds it.
            crate::diagnose_json::declarations_diagnose_json(&alloc::format!(
                "#{name}={profile}\n**={name}",
                name = crate::segment_profile::synthetic::NAME,
                profile = crate::segment_profile::synthetic::PROFILE,
            )),
            // Revision 5 — a key binding.
            crate::diagnose_json::declarations_diagnose_json("#%7=demo/fixed"),
            // Revision 7 — a transfer protocol, a key table and channels.
            crate::diagnose_json::declarations_diagnose_json(
                &crate::transfer_rule_tests::declarations(),
            ),
            // Revision 6 — ROS definition files of each kind, whose lines carry
            // `types` beside `line`.
            crate::diagnose_json::declarations_diagnose_json(
                "#@demo/msg/Point.msg=\"float64 x\"\n\
                 #@demo/srv/Add.srv=\"int64 a\\n---\\nint64 sum\"\n\
                 #@demo/action/Fib.action=\"int32 order\\n---\\nint32[] seq\\n---\\nint32[] part\""
            ),
        ];
        let mut keyexpr_verdicts: Vec<String> =
            alloc::vec![crate::diagnose_json::keyexpr_diagnose_json("demo/**")];
        for (word, example) in fault_examples {
            let verdict = crate::diagnose_json::keyexpr_diagnose_json(example);
            // The example commits the fault it is listed under, or the walk of
            // words below would be measured over the wrong population.
            assert!(
                verdict.contains(&alloc::format!("\"reason\":\"{word}\"")),
                "{example:?} was meant to be `{word}`: {verdict}"
            );
            keyexpr_verdicts.push(verdict);
            declaration_verdicts.push(crate::diagnose_json::declarations_diagnose_json(
                &alloc::format!("{example}=protobuf"),
            ));
        }
        fields_docs.push(&chain_fields);
        fields_docs.push(&midsession_fields);
        fields_docs.extend(arms.iter());
        // The transport build document, over every message the door builds in
        // every framing: the rows carry one shape, so the three families it
        // declares must measure as passengers, and this is the population that
        // would show a row that did not.
        let transport_docs = crate::transport_build_tests::documents_for_the_carries_gate();
        // The layout document over the same population: every unit the build
        // door makes, fed back through the door that reads existing bytes.
        let layout_docs = crate::transport_layout_json_tests::documents_for_the_carries_gate();
        // The open door's document with a body read by its schema, over fields
        // the schema does not know in each of the four wire types: the field
        // carries the same keys whatever its wire type, so the family must
        // measure as a passenger, over all four words.
        let open_docs = crate::proto_decode_tests::documents_for_the_carries_gate();
        // The session table, over every shape of row (each reason a cell can
        // carry, each finding about the transport, a refusal of each kind): a
        // word of one of its eight families must not bring keys another word
        // lacks, and this is the population that would show it.
        let session_docs = crate::session_table_tests::documents_for_the_carries_gate();
        // The relation and the match documents, over one pair per fault so that
        // every `reason` word is rendered on each, a success of each kind, and
        // each branch of a refusal. They carry no state, so nothing else is
        // needed to reach their words.
        let mut relate_verdicts: Vec<String> = alloc::vec![
            crate::diagnose_json::keyexpr_relate_json("demo/**", "demo/a"),
            crate::diagnose_json::keyexpr_relate_json("demo/a", "demo/b"),
        ];
        let mut match_verdicts: Vec<String> = alloc::vec![
            crate::diagnose_json::declarations_match_json("demo/**=protobuf", "demo/a"),
            crate::diagnose_json::declarations_match_json("demo/a=json", "other/x"),
            crate::diagnose_json::declarations_match_json("demo/**=protobuf", "demo/*"),
            crate::diagnose_json::declarations_match_json("not a declaration", "demo/a"),
        ];
        for (_, example) in fault_examples {
            relate_verdicts.push(crate::diagnose_json::keyexpr_relate_json(example, "demo/a"));
            relate_verdicts.push(crate::diagnose_json::keyexpr_relate_json("demo/a", example));
            // A key that is not a key expression, and a declaration whose own
            // key is the fault: the `reason` words under both branches.
            match_verdicts.push(crate::diagnose_json::declarations_match_json(
                "demo/a=json",
                example,
            ));
            match_verdicts.push(crate::diagnose_json::declarations_match_json(
                &alloc::format!("{example}=protobuf"),
                "demo/a",
            ));
        }
        // The description document, over a schema with every type word, label
        // and syntax, and one of each shape of refusal.
        let describe_docs = crate::proto_describe_tests::documents_for_the_carries_gate();
        let mut since_docs = crate::selection_json::tests::since_documents_for_the_gates();
        // The rows that are undecided because their body went, in both the
        // documents that say so.
        let [verdict, since] = crate::let_go_tests::selection_documents_for_the_gates();
        verdict_docs.push(verdict);
        since_docs.push(since);
        let field_list = crate::filter::selector_fields_json();
        let transfer_docs = crate::transfers_tests::documents_for_the_gates();
        // The values document, one per record state.
        let values_docs = crate::field_values_tests::documents_for_the_gates();
        // The row-facts document over the same population: every field
        // document above as the row-facts door writes it for that state.
        let facts_docs: Vec<String> = fields_docs
            .iter()
            .map(|doc| crate::row_facts_tests::as_row_facts(doc))
            .collect();
        let docs: [(&str, Vec<&String>); 20] = [
            (rev::FIELD_VALUES, values_docs.iter().collect()),
            (rev::ROW_FACTS, facts_docs.iter().collect()),
            (rev::FIELDS, fields_docs),
            (
                rev::CENSUS,
                alloc::vec![&census, &censusl, &censusdg, &v6_census, &interests, &multilink],
            ),
            (rev::SELECTOR_DIAGNOSE, diagnoses.iter().collect()),
            (rev::SELECTOR_BIND, bind_verdicts.iter().collect()),
            (rev::SELECTOR_TERM, term_verdicts.iter().collect()),
            (rev::SELECTOR_FIELDS, alloc::vec![&field_list]),
            (rev::SELECTION, verdict_docs.iter().collect()),
            (rev::SELECTION_SINCE, since_docs.iter().collect()),
            (
                rev::DECLARATIONS_DIAGNOSE,
                declaration_verdicts.iter().collect(),
            ),
            (rev::KEYEXPR_DIAGNOSE, keyexpr_verdicts.iter().collect()),
            (rev::KEYEXPR_RELATE, relate_verdicts.iter().collect()),
            (rev::DECLARATIONS_MATCH, match_verdicts.iter().collect()),
            (rev::PROTO_MESSAGE, describe_docs.iter().collect()),
            (rev::TRANSPORT_BUILD, transport_docs.iter().collect()),
            (rev::TRANSPORT_LAYOUT, layout_docs.iter().collect()),
            (rev::E2E_OPEN, open_docs.iter().collect()),
            (rev::SESSION_TABLE, session_docs.iter().collect()),
            (rev::TRANSFERS, transfer_docs.iter().collect()),
        ];

        // ⚠ R2185 — THE DOCUMENTS THIS GATE RENDERS ARE THE DOCUMENTS THAT
        // DECLARE FAMILIES, and that is asserted rather than assumed.
        //
        // The table above names two documents by hand. PROBED on 2026-08-30: a
        // family plus a `carries` row added to the SUMMARY document passed this
        // whole crate at exit 0 — this loop never looked at it, because it
        // iterates the table and not the declaration. `wz_dissect.h`'s two
        // marker gates did catch it, and three hand-written header lines then
        // silenced them, so the verdict shipped derived from no document at
        // all. That is `DocumentShape::planes`' own history one axis over, and
        // the repair is R2181's: derive the population.
        let rendered: Vec<&str> = docs.iter().map(|(name, _)| *name).collect();
        let mut sorted_rendered = rendered.clone();
        sorted_rendered.sort_unstable();
        assert_eq!(
            sorted_rendered,
            rev::documents_declaring_families(),
            "this gate renders {rendered:?} and the library declares families on \
             {:?}. A document whose families this gate does not render has a \
             carries verdict nothing derives; render it here, or it is a claim \
             with no measurement behind it",
            rev::documents_declaring_families()
        );

        let mut failures: Vec<String> = Vec::new();
        // The two verdicts, counted SEPARATELY. R2181's lesson, and it bites
        // exactly here: three families are discriminants and eight are
        // passengers, so a single total stays at eleven while either arm could
        // be holding over an empty set.
        let (mut discriminants, mut passengers) = (0usize, 0usize);
        // R2185 — and every family CLASSIFIED, collected as the loop runs, so
        // the closing comparison is over what actually happened.
        let mut classified: Vec<(&str, &str)> = Vec::new();
        for (name, rendered) in docs {
            let shape = rev::newest(name).expect("a revision");
            for family in shape.families {
                // word -> the DISTINCT companion sets it was seen with, one
                // entry per shape and not a union. See `rev::companions`: a
                // union per word makes a passenger look like a discriminant,
                // measured on `fields.direction`.
                let mut seen: Vec<(String, Vec<Vec<String>>)> = Vec::new();
                for doc in &rendered {
                    for (word, beside) in rev::companions(doc, family.key) {
                        let beside: Vec<String> = beside.iter().map(|s| s.to_string()).collect();
                        let row = match seen.iter_mut().find(|(w, _)| w == word) {
                            Some(row) => row,
                            None => {
                                seen.push((word.to_string(), Vec::new()));
                                seen.last_mut().expect("just pushed")
                            }
                        };
                        if !row.1.contains(&beside) {
                            row.1.push(beside);
                        }
                    }
                }
                seen.sort();
                let stray: Vec<&String> = seen
                    .iter()
                    .map(|(w, _)| w)
                    .filter(|w| !family.values.contains(&w.as_str()))
                    .collect();
                if !stray.is_empty() {
                    failures.push(alloc::format!(
                        "{name}.{}: the documents carry the word(s) {stray:?} that no \
                         revision declares",
                        family.key
                    ));
                    continue;
                }
                // UNMEASURED IS A FAILURE, NOT A PASS. With fewer than two
                // distinct words nothing observed here could have contradicted
                // either verdict — the family would be classified on the
                // strength of having looked at one thing. That is the
                // population-of-one pass this axis exists to refuse, and it is
                // why `interest_pair_capture` was built.
                //
                // A family its revision declares with ONE word is the exception
                // that is not a population's fault: no second word exists to
                // contradict either verdict, the keys beside it are the same
                // under every word it can take, and it is a passenger by
                // construction (model 3's `eps_basis`).
                if family.values.len() == 1 {
                    match shape.carries.iter().find(|c| c.key == family.key) {
                        Some(c) if matches!(c.shape, rev::CarriesShape::Passenger) => {
                            passengers += 1;
                            classified.push((name, family.key));
                        }
                        _ => failures.push(alloc::format!(
                            "{name}.{} declares one word and is not declared a \
                             PASSENGER, which a family of one word is by construction",
                            family.key
                        )),
                    }
                    continue;
                }
                if seen.len() < 2 {
                    failures.push(alloc::format!(
                        "{name}.{} is UNMEASURED by this population: {seen:?}. Fewer \
                         than two words arrived, so no observation here could have \
                         contradicted either verdict. Widen the population",
                        family.key
                    ));
                    continue;
                }
                // The SAME predicate the table is audited by, applied to what
                // the emitters actually rendered. Two rules would let the
                // declaration and the document be judged differently.
                let derived_discriminant = seen.iter().any(|(w1, shapes1)| {
                    let always: Vec<&String> = match shapes1.first() {
                        Some(first) => first
                            .iter()
                            .filter(|k| shapes1.iter().all(|s| s.contains(k)))
                            .collect(),
                        None => Vec::new(),
                    };
                    seen.iter().any(|(w2, shapes2)| {
                        w2 != w1
                            && always
                                .iter()
                                .any(|k| !shapes2.iter().any(|s| s.contains(k)))
                    })
                });
                let declared = shape
                    .carries
                    .iter()
                    .find(|c| c.key == family.key)
                    .map(|c| &c.shape);
                let Some(declared) = declared else {
                    failures.push(alloc::format!(
                        "{name}.{}: the newest revision declares no carries row, which \
                         `audit` should have refused before this test ran",
                        family.key
                    ));
                    continue;
                };
                match (declared, derived_discriminant) {
                    (rev::CarriesShape::Discriminant(rows), true) => {
                        discriminants += 1;
                        classified.push((name, family.key));
                        // EVERY declared word rendered, each with exactly the
                        // shapes the table names. A word the population never
                        // reached is not a pass: it is a row of the declaration
                        // that nothing measured.
                        for row in *rows {
                            let Some((_, shapes)) = seen.iter().find(|(w, _)| w == row.word) else {
                                failures.push(alloc::format!(
                                    "{name}.{} declares the word {:?} and nothing in this \
                                     population rendered it, so the shapes it declares are \
                                     asserted by nobody",
                                    family.key,
                                    row.word
                                ));
                                continue;
                            };
                            let mut got: Vec<Vec<String>> = shapes.clone();
                            got.sort();
                            let mut want: Vec<Vec<String>> = row
                                .shapes
                                .iter()
                                .map(|s| s.iter().map(|k| k.to_string()).collect())
                                .collect();
                            want.sort();
                            if got != want {
                                failures.push(alloc::format!(
                                    "{name}.{} = {:?} arrives in the shape(s) {got:?} and \
                                     the revision declares {want:?}. The keys a word \
                                     brings are a parse contract a consumer writes by \
                                     hand; APPEND a revision to \
                                     `doc_revision::DOCUMENT_HISTORY` carrying the new map",
                                    family.key,
                                    row.word
                                ));
                            }
                        }
                    }
                    (rev::CarriesShape::Passenger, false) => {
                        passengers += 1;
                        classified.push((name, family.key));
                    }
                    (declared, _) => failures.push(alloc::format!(
                        "{name}.{} is declared {} and these emitters render {}: {seen:?}. \
                         A key one word ALWAYS brings and another NEVER does is what makes \
                         a DISCRIMINANT; anything else is a PASSENGER, and the declaration \
                         is what a consumer parses by",
                        family.key,
                        match declared {
                            rev::CarriesShape::Passenger => "a PASSENGER",
                            rev::CarriesShape::Discriminant(_) => "a DISCRIMINANT",
                        },
                        if derived_discriminant {
                            "a discriminant"
                        } else {
                            "a passenger"
                        }
                    )),
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n\n"));
        assert!(
            discriminants >= 1 && passengers >= 1,
            "the carries axis classified {discriminants} discriminant(s) and \
             {passengers} passenger(s); an axis where every family answers the same \
             way says nothing the key set did not already say, and a count of zero \
             on either arm means that arm held over an empty set"
        );
        // R2185 — AND EVERY DECLARED FAMILY REACHED A VERDICT HERE. The
        // document-level assertion above cannot say this on its own: a document
        // may be rendered and a family on it still slip past, because the loop
        // walks `shape.families` and the verdict arms are not the only exits.
        classified.sort_unstable();
        assert_eq!(
            classified,
            rev::declared_families(),
            "the carries axis classified {classified:?} and the library declares \
             {:?}. A declared verdict that no rendering reached is a claim with \
             nothing behind it, which is the state this axis was added to abolish",
            rev::declared_families()
        );
    }

    /// One framed KeepAlive: a two-byte length prefix and the message.
    fn framed_keepalive() -> Vec<u8> {
        vec![1, 0, wz_session_core::wire_const::T_MID_KEEP_ALIVE]
    }

    /// R311y855 — A STREAM MESSAGE CROSSES AS A TREE PLUS THE OFFSET IT WAS
    /// TAKEN AT, which is the pair that makes a span usable.
    ///
    /// A tree alone is not enough to highlight bytes in a capture: every span
    /// inside it is message-relative, so a reader needs the message's own
    /// coordinate AND to know which space that coordinate is in. Both are
    /// asserted here, and the `offset_space` is what stops a packet index and a
    /// byte offset being told apart by inspection.
    #[test]
    fn a_stream_message_carries_its_tree_and_the_offset_it_was_taken_at() {
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &tcp_packet(1000, &framed_keepalive()));
        d.finish();

        let file = crate::pcap::write(
            1,
            &[(0, 0, tcp_packet(1000, &framed_keepalive()).as_slice())],
        );
        let json = fields_json(&d, &file, None, None);

        assert!(
            json.contains("\"offset_space\":\"stream_byte\""),
            "a stream row's number is a BYTE OFFSET and must say so: {json}"
        );
        assert!(
            json.contains("\"name\":\"KeepAlive\""),
            "the walker named the message: {json}"
        );
        assert!(
            json.contains("\"fields\":{\"name\":\"KeepAlive\""),
            "and handed back the TREE, which is what a span comes from: {json}"
        );
        // The framing prefix is 2 bytes, so the message begins at 2 -- not at
        // the unit's own offset. A `message_at` that pointed at the prefix
        // would put every span two bytes early, which is exactly the class of
        // error a coordinate is for.
        assert!(
            json.contains("\"message_at\":2"),
            "the offset must skip the framing prefix: {json}"
        );
        assert!(
            json.contains("\"shown\":1,\"omitted\":0"),
            "one message, none held back: {json}"
        );
    }

    /// One framed `Frame` whose extension chain carries the mandatory transport
    /// QoS — `transport::frame::ext::QoS`, `zextz64!(0x1, true)`, so the header
    /// byte is the id, the MANDATORY flag and the `Z64` encoding.
    fn framed_frame_with_qos() -> Vec<u8> {
        let msg = vec![
            wz_session_core::wire_const::T_MID_FRAME | 0x80,
            0x01, // sn
            0x01 | 0x10 | 0x20,
            0x03, // the z64 body
        ];
        let mut out = vec![msg.len() as u8, 0];
        out.extend_from_slice(&msg);
        out
    }

    /// THE EXTENSION'S NAME REACHES THE CONSUMED SURFACE, not just the tree.
    ///
    /// `ext_name` is resolved down in the field walker, and a name that stopped
    /// there would be a finding with no plane: the analyzer's readers consume
    /// this JSON, so the label has to survive `to_json`'s rendering to be worth
    /// anything. That is what this asserts, and it also exercises the TRANSPORT
    /// carrier mapping, which the walker's own tests do not reach.
    ///
    /// The value matters as much as the presence: `0x1` is `qos` on a `Frame`
    /// and `qos` on an `Init` too, but a `Frame` declares it MANDATORY where
    /// `Init` does not, so a table that dropped that bit would name this nothing.
    #[test]
    fn an_extensions_name_reaches_the_json_a_reader_consumes() {
        let packet = tcp_packet(1000, &framed_frame_with_qos());
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &packet);
        d.finish();

        let file = crate::pcap::write(1, &[(0, 0, packet.as_slice())]);
        let json = fields_json(&d, &file, None, None);

        assert!(
            json.contains("\"name\":\"Frame\""),
            "the row must be a walked Frame, not a decline: {json}"
        );
        assert!(
            json.contains(
                "\"name\":\"ext_name\",\"start\":2,\"end\":3,\
                           \"selector_path\":\"Frame.qos.ext.ext_name\",\
                           \"kind\":\"label\",\"value\":\"qos\""
            ),
            "the extension must reach the reader NAMED, aliasing its header \
             byte's own span: {json}"
        );
        assert!(
            json.contains(
                "\"name\":\"ext_id\",\"start\":2,\"end\":3,\
                           \"selector_path\":\"Frame.qos.ext.ext_id\",\
                           \"kind\":\"bits\",\"value\":1"
            ),
            "and its id must be the four bits zenoh gives it, not five: {json}"
        );
        assert!(
            json.contains(
                "\"name\":\"m\",\"start\":2,\"end\":3,\
                           \"selector_path\":\"Frame.qos.ext.m\",\
                           \"kind\":\"flag\",\"value\":true"
            ),
            "and the mandatory bit must be its own field: {json}"
        );
    }

    /// R2756 (open debt 789) — THE EXTENSION'S DECODED VALUE REACHES THE
    /// CONSUMED SURFACE, and not merely its name.
    ///
    /// The sibling above pins the NAME. A document that named `qos` and then
    /// dropped what its z64 body says would satisfy that test while telling a
    /// reader nothing about the message's priority — and a consumer reported
    /// exactly that absence, on a claim this witness is what refutes.
    ///
    /// ⚠ THE DECODE HAD NO WITNESS AT THIS CARRIER, which is why the claim
    /// stood. `walk_ext_z64_body`'s `(Frame | Fragment | TransportOam, "qos")`
    /// arm reaches `read_transport_qos_z64`, and the two tests that did assert
    /// on a decoded qos both sit at OTHER carriers (a `Join`'s per-priority sn
    /// table, a `Push`'s priority/congestion/express). Nothing ran the transport
    /// arm, so "the document does not carry priority" could not be contradicted
    /// by anything but a reading.
    ///
    /// BOTH HALVES ARE PINNED BECAUSE THE SPAN IS THE CLAIM: the label ALIASES
    /// the `value` field's own span rather than replacing it, which is
    /// `walk_ext_entry`'s stated rule for a Z64 body (R311y898). A reading that
    /// consumed the span would leave the raw number invisible, and a test that
    /// checked only the label would not notice.
    #[test]
    fn a_frames_qos_extension_carries_its_decoded_priority_into_the_document() {
        let packet = tcp_packet(1000, &framed_frame_with_qos());
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &packet);
        d.finish();

        let file = crate::pcap::write(1, &[(0, 0, packet.as_slice())]);
        let json = fields_json(&d, &file, None, None);

        assert!(
            json.contains(
                "\"name\":\"value\",\"start\":3,\"end\":4,\
                 \"selector_path\":\"Frame.qos.value\",\
                 \"kind\":\"uint\",\"value\":3"
            ),
            "the z64 body must stay visible as the number it is: {json}"
        );
        assert!(
            json.contains(
                "\"name\":\"priority\",\"start\":3,\"end\":4,\
                 \"selector_path\":\"Frame.qos.priority\",\
                 \"kind\":\"label\",\"value\":\"InteractiveLow\""
            ),
            "and its decoding must reach the reader, aliasing that same \
             span: {json}"
        );
    }

    /// R311y855 — THE BOUND HOLDS BACK ROWS AND SAYS HOW MANY.
    ///
    /// An unbounded listing over a session-sized capture is the shape the
    /// summary's own doc refuses. What matters is that the held-back rows are
    /// COUNTED: a listing that silently stopped would read as a capture that
    /// ended.
    #[test]
    fn the_bound_holds_rows_back_and_counts_them() {
        let mut stream = Vec::new();
        for _ in 0..5 {
            stream.extend_from_slice(&framed_keepalive());
        }
        let packet = tcp_packet(1000, &stream);
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &packet);
        d.finish();
        let file = crate::pcap::write(1, &[(0, 0, packet.as_slice())]);

        let all = fields_json(&d, &file, None, None);
        assert!(
            all.contains("\"shown\":5,\"omitted\":0"),
            "the unbounded arm must show every message, or the bound below \
             proves nothing: {all}"
        );

        let bounded = fields_json(&d, &file, Some(2), None);
        assert!(
            bounded.contains("\"shown\":2,\"omitted\":3"),
            "the bound must hold rows back AND count them: {bounded}"
        );
    }

    /// R311y855 — A DATAGRAM MESSAGE IS WALKED TOO, AND ITS NUMBER IS A PACKET
    /// INDEX RATHER THAN AN OFFSET.
    ///
    /// The datagram half is the one that needs the capture a second time, and
    /// it is the half a listing quietly omits when nobody looks: a flows() walk
    /// that names only the stream side is this crate's own recorded failure
    /// (R311y679, and three rounds after it).
    #[test]
    fn a_datagram_message_is_walked_and_its_number_is_a_packet_index() {
        let packet = udp_packet(
            [10, 0, 0, 1],
            43210,
            [10, 0, 0, 2],
            7447,
            &[wz_session_core::wire_const::T_MID_KEEP_ALIVE],
        );
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &packet);
        d.finish();
        let file = crate::pcap::write(1, &[(0, 0, packet.as_slice())]);

        let json = fields_json(&d, &file, None, None);
        assert!(
            json.contains("\"capture_reread\":true"),
            "the second read is what the datagram half runs on: {json}"
        );
        assert!(
            json.contains("\"offset_space\":\"packet\",\"packet\":0"),
            "a datagram row's number is a packet INDEX, and adding a span to it \
             would be meaningless: {json}"
        );
        assert!(
            json.contains("\"name\":\"KeepAlive\""),
            "the datagram half walks its messages, it does not merely count \
             them: {json}"
        );
        assert!(
            json.contains("\"disagreements\":{\"count\":0"),
            "and the two reads agreed about every one: {json}"
        );
    }

    /// R311y855 — A CAPTURE THIS READER CANNOT PARSE A SECOND TIME SAYS SO.
    ///
    /// The honesty valve on the row above. Handing back an empty datagram
    /// listing would read as "this capture had no datagram traffic", which is a
    /// statement about the capture made on the evidence of the reader.
    #[test]
    fn a_capture_that_cannot_be_reread_is_reported_rather_than_left_empty() {
        let packet = udp_packet(
            [10, 0, 0, 1],
            43210,
            [10, 0, 0, 2],
            7447,
            &[wz_session_core::wire_const::T_MID_KEEP_ALIVE],
        );
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &packet);
        d.finish();

        // The dissection is real and the BYTES handed to the walker are not a
        // capture at all, which is the only way to reach this arm.
        let json = fields_json(&d, b"not a capture file", None, None);
        assert!(
            json.contains("\"capture_reread\":false"),
            "the reader must admit it could not re-read the file: {json}"
        );
        assert!(
            json.contains("\"shown\":0"),
            "and show nothing rather than inventing rows: {json}"
        );
    }

    /// A LATER CONTAINER OF ONE CAPTURE IS READ AGAIN BY THE NUMBERS ITS PACKETS
    /// TOOK. A live handle that went on into a capture's next container numbers
    /// its packets on from the first container's; the second read finds a packet
    /// by that number whether it walks the whole container or its checkpoints,
    /// and finds none for a number from an earlier container.
    #[test]
    fn a_later_container_is_reread_by_the_numbers_its_packets_took() {
        let packets: Vec<Vec<u8>> = (0..3u16)
            .map(|i| {
                udp_packet(
                    [10, 0, 0, 1],
                    43210 + i,
                    [10, 0, 0, 2],
                    7447,
                    &[wz_session_core::wire_const::T_MID_KEEP_ALIVE],
                )
            })
            .collect();
        let rows: Vec<(u32, u32, &[u8])> = packets.iter().map(|p| (0, 0, p.as_slice())).collect();
        let file = crate::pcap::write(LINKTYPE_ETHERNET, &rows);
        let mut kept = RereadResume::new();
        assert!(kept.advance(&file), "the container walks to its end");
        let read = WholeContainer::of(&file);
        let whole = read.reread(7).expect("the container reads");
        let chunked = Reread::indexed(&file, &kept, 7);
        for reread in [&whole, &chunked] {
            assert!(reread.packet(6).is_none(), "6 was an earlier container's");
            for (i, packet) in packets.iter().enumerate() {
                let found = reread.packet(7 + i).expect("a packet of this container");
                assert_eq!(found.index, 7 + i);
                assert_eq!(found.data, packet.as_slice());
            }
            assert!(reread.packet(10).is_none(), "the container holds three");
        }
    }

    /// A call that reads more chunks than it keeps gives the oldest up for room
    /// and reads it again when asked; every chunk it keeps holds its own packets
    /// and no other's, whichever buffer it was read into.
    #[test]
    fn a_chunk_given_up_for_room_reads_again_as_it_was() {
        let count = REREAD_CHUNK * (REREAD_CHUNKS_KEPT + 1);
        let packets: Vec<Vec<u8>> = (0..count)
            .map(|i| {
                udp_packet(
                    [10, 0, 0, 1],
                    40000 + i as u16,
                    [10, 0, 0, 2],
                    7447,
                    &[wz_session_core::wire_const::T_MID_KEEP_ALIVE],
                )
            })
            .collect();
        let rows: Vec<(u32, u32, &[u8])> = packets.iter().map(|p| (0, 0, p.as_slice())).collect();
        let file = crate::pcap::write(LINKTYPE_ETHERNET, &rows);
        let mut kept = RereadResume::new();
        assert!(kept.advance(&file), "the container walks to its end");
        let chunked = Reread::indexed(&file, &kept, 0);
        // Every chunk once, the first given up for the last, then the first again.
        for chunk in (0..=REREAD_CHUNKS_KEPT).chain([0]) {
            let index = chunk * REREAD_CHUNK + 1;
            let found = chunked.packet(index).expect("a packet of the container");
            assert_eq!(found.index, index);
            assert_eq!(found.data, packets[index].as_slice());
        }
        let RereadPackets::Chunked { loaded, .. } = &chunked.packets else {
            panic!("an indexed reread reads by chunk");
        };
        let loaded = loaded.borrow();
        assert_eq!(loaded.len(), REREAD_CHUNKS_KEPT);
        for (chunk, frames) in loaded.iter() {
            assert_eq!(frames.len(), REREAD_CHUNK, "chunk {chunk}");
            assert!(
                frames.iter().all(|f| f.index / REREAD_CHUNK == *chunk),
                "chunk {chunk} holds another chunk's packets"
            );
        }
    }

    /// R311y855 — THE WALK IS CHECKED AGAINST THE SESSION, AND A DISAGREEMENT
    /// IS A NAMED DECLINE RATHER THAN A CONFIDENT TREE.
    ///
    /// This is the guarantee that must not be dropped in porting the field
    /// layer to a second surface. R311y687 found a live misread with it -- a
    /// batched unit's second message walked as its first -- and a tree emitted
    /// from a coordinate that names the wrong message is worse than no tree:
    /// it is a confident answer about bytes nobody asked about.
    ///
    /// Reached through the RETENTION cap, which is the shape that actually
    /// occurs: a bounded reader trims the stream behind it, so a message the
    /// session framed early has bytes nobody kept.
    ///
    /// The first cut used a truncated framing prefix instead and PASSED ON ZERO
    /// ROWS -- the session never framed that unit at all, so there was nothing
    /// to decline and the negative assertion held vacuously. Measured rather
    /// than reasoned: the fixture was dumped and its message list was empty.
    /// The assertions below are positive for that reason.
    #[test]
    fn a_row_the_stream_cannot_supply_is_declined_with_the_reason() {
        let mut stream = Vec::new();
        for _ in 0..40 {
            let unit = crate::datagram_tests::frame_carrying(&crate::datagram_tests::push(
                crate::datagram_tests::sender_space(0, Some("demo/a")),
                &[7u8; 64],
            ));
            stream.extend_from_slice(&(unit.len() as u16).to_le_bytes());
            stream.extend_from_slice(&unit);
        }
        let packet = tcp_packet(1000, &stream);
        let file = crate::pcap::write(1, &[(0, 0, packet.as_slice())]);

        // Keep far fewer bytes than the stream holds, so the early messages'
        // bytes are gone while their frames remain.
        let limits = crate::DissectionLimits {
            stream_bytes_total: Some(400),
            ..Default::default()
        };
        let d = crate::Dissection::from_capture_bounded(&file, limits).expect("the capture reads");

        let json = fields_json(&d, &file, None, None);
        assert!(
            json.contains(&alloc::format!(
                "\"declined\":\"{}\",\"declined_by\":\"retired\"",
                crate::LET_GO
            )),
            "a message whose bytes were trimmed must be DECLINED with the \
             reason -- not dropped, and not walked from whatever happens to sit \
             at that offset now: {json}"
        );
        // And the listing is not ALL declines: messages still inside the window
        // walk. Without this the test would pass against an emitter that
        // declined everything, which is the same vacuity in the other
        // direction.
        assert!(
            json.contains("\"fields\":{\"name\":\"Frame\""),
            "the messages still inside the retained window must still walk: {json}"
        );
    }

    /// R311y856 — A DECLARED FORMAT DECODES THE PAYLOAD IN *THIS* EMIT, which
    /// is what the C ABI links and could not do.
    ///
    /// # What makes this a discriminator rather than an observation
    ///
    /// Three arms over ONE capture, and the assertion is the DIFFERENCE between
    /// them, not that any single one printed something:
    ///
    /// - no declarations -> no `payload_decode` key at all. Without this arm a
    ///   renderer that always emitted a block would pass;
    /// - a rule that does not cover this topic -> `no_rule`, carrying the
    ///   keyexpr that WAS tested. Without this arm a renderer that decoded
    ///   every payload regardless of the mapping would pass, which is the
    ///   failure a schemaless decoder makes silently: run over the wrong topic
    ///   it does not fail, it produces fields;
    /// - the covering rule -> `decoded`, with the DECLARED name and spans in
    ///   the MESSAGE's coordinates.
    ///
    /// The span is the sharpest of the four claims. `Protobuf` hands back
    /// payload-relative offsets, so a walker that forgot to rebase would report
    /// `start: 0` -- a number that is in range, looks plausible beside every
    /// other span in the row, and points at the message header.
    #[test]
    fn the_misbinding_counts_say_they_are_a_floor_when_a_cap_bit() {
        use crate::payload::formats::FormatMap;
        use crate::payload_decode::Declarations;

        // THREE samples on one topic, all under a rule that is wrong for them:
        // declared JSON, and the rule says protobuf. Three so a cap of one has
        // two messages to hold back.
        let payload = br#"{"a":1}"#;
        let mut framed = Vec::new();
        for _ in 0..3 {
            let push = crate::datagram_tests::frame_carrying(
                &crate::payload::tests_support::push_declaring("demo/sensor", 5, payload),
            );
            framed.push(push.len() as u8);
            framed.push(0);
            framed.extend_from_slice(&push);
        }
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &tcp_packet(1000, &framed));
        d.finish();
        let file = crate::pcap::write(1, &[(0, 0, tcp_packet(1000, &framed).as_slice())]);

        let mut map = FormatMap::new();
        map.declare("demo/**=protobuf").expect("a keyexpr pattern");

        // UNCAPPED: every message walked, so the count beside the finding is
        // the whole answer.
        let whole = Declarations::new(&map);
        let out = fields_json(&d, &file, None, Some(&whole));
        assert_eq!(whole.unwalked(), 0, "nothing was held back: {out}");
        assert!(whole.counts_are_exact(), "so the counts are exact: {out}");
        assert!(
            out.contains("\"payload_mapping_counts_exact\":true"),
            "and the document says so: {out}"
        );
        // THE POPULATION. Without a finding to qualify, everything above and
        // below is true of an empty array.
        let found = whole.misbindings();
        assert_eq!(found.len(), 1, "one rule is misbound: {found:?}");
        assert_eq!(found[0].samples, 3, "over all three samples: {found:?}");

        // CAPPED AT ONE: two messages are never walked, so no rule is applied
        // to them and the count is a floor.
        let capped = Declarations::new(&map);
        let out = fields_json(&d, &file, Some(1), Some(&capped));
        assert_eq!(
            capped.unwalked(),
            2,
            "the cap held two messages back: {out}"
        );
        assert!(!capped.counts_are_exact());
        assert!(
            out.contains("\"payload_mapping_counts_exact\":false"),
            "and the document must SAY the counts are a floor -- this is item \
             298: {out}"
        );
        // ⚠ THE FINDING SURVIVES AND THE NUMBER DOES NOT. That asymmetry is
        // the whole reason the flag is worth having: a reader who saw
        // `samples: 1` with nothing beside it would take a three-sample
        // misbinding for a one-off.
        let found = capped.misbindings();
        assert_eq!(found.len(), 1, "the rule is still named: {found:?}");
        assert_eq!(found[0].samples, 1, "but the count is short: {found:?}");
    }

    /// R2209 (open-debt item 563) — A READER WHO DECLARED NOTHING IS STILL TOLD
    /// WHICH RECORD WAS NOT ON THE WIRE.
    ///
    /// # The gap, as the tree itself had already written it down
    ///
    /// `payload::tests`'s `the_descriptor_count_is_a_row_total_and_cannot_name_\
    /// which_record` asserts the census row is consistent with either record
    /// having been the descriptor, and says in as many words that attributing
    /// it needs the per-message plane. That plane existed and its answer could
    /// not be reached: `push_walk` asked for a decoding only when a caller
    /// supplied a mapping, so a consuming surface that declared no format got
    /// `payloads.descriptors` -- how many -- and never WHICH.
    ///
    /// R2170 had already made the argument one level down, moving the SHM
    /// question ahead of the declaration check inside `decode_payload` because
    /// "whether a record's data crossed this wire has nothing to do with what
    /// formats the reader declared". The emitter did not inherit it.
    ///
    /// # Why the CONTROL is the half that matters
    ///
    /// The rule this changes is a real one and is still in force: a reader who
    /// declared nothing is not lectured about payloads they did not ask about.
    /// So the same document, from the same call, must carry NO `payload_decode`
    /// for the ordinary record beside the SHM one. Without that arm this test
    /// is satisfied by an emitter that reverted to a block on every row, which
    /// is the change item 563 does NOT ask for.
    #[test]
    fn an_shm_record_names_itself_to_a_reader_that_declared_no_format() {
        // TWO records in one capture on one topic: one whose payload slot holds
        // an SHM descriptor, one ordinary. Same topic on purpose -- the census
        // folds both onto one row, which is exactly why the row cannot name
        // either of them.
        let mut framed = Vec::new();
        for push in [
            crate::payload::tests_support::push_with_shm_descriptor(
                "shm/topic",
                5,
                &[0x01, 0x00, 0x2A],
            ),
            crate::payload::tests_support::push_declaring("shm/topic", 5, br#"{"a":1}"#),
        ] {
            let wire = crate::datagram_tests::frame_carrying(&push);
            framed.push(wire.len() as u8);
            framed.push(0);
            framed.extend_from_slice(&wire);
        }
        let packet = tcp_packet(1000, &framed);
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &packet);
        d.finish();
        let file = crate::pcap::write(1, &[(0, 0, packet.as_slice())]);

        // NO DECLARATIONS. This is the door a consuming surface reaches for
        // when it has no format to declare, and the one item 563 is about.
        let out = fields_json(&d, &file, None, None);

        let blocks = out.matches("\"payload_decode\"").count();
        assert_eq!(
            blocks, 1,
            "exactly one of the two records may carry a payload_decode block \
             with no declarations -- the SHM one. {blocks} did: {out}"
        );
        assert!(
            out.contains("\"payload_decode\":{\"state\":\"not_on_the_wire\""),
            "and the block must carry the state that names the fact, since a \
             consuming surface counting `payloads.descriptors` can already see \
             HOW MANY and needs WHICH: {out}"
        );
        // THE CONTROL, on the number rather than on a second string: the
        // ordinary record shares this document and this call, and it is the
        // record that must still be told nothing.
        //
        // R2440 (open-debt item 691) — COUNTED OVER `carried`, which is emitted
        // once per WALKED row, and it used to be `out.contains("\"keyexpr\"")`.
        // That string was reached only through the SHM block when this was
        // written, and item 691 put a resolved `keyexpr` on every carried entry
        // of every row: the old control would now hold over a document whose
        // payload plane emitted nothing at all. A witness whose subject moves
        // under it is a green that read nothing.
        let rows = out.matches("\"carried\":[").count();
        assert_eq!(
            rows, 2,
            "both records must reach the walked rows, or the count above is \
             over a document holding one of them: {out}"
        );
    }

    /// ITEM 298, THE DATAGRAM DOOR — both listings cap, so both must say so.
    ///
    /// # Why this leg exists, as what happened rather than as a principle
    ///
    /// The stream witness above landed green, and removing the datagram
    /// listing's `note_unwalked` SURVIVED the whole suite. Four rounds running
    /// now, the first witness has been written against whichever door was
    /// convenient and the other has gone unasked — 2013 at `push_fragment`,
    /// 2014 at the reassembly door, 2019 at the space check, and this.
    ///
    /// A UDP deployment is not the exotic case here: multicast scouting and
    /// every `udp/...` link land in this listing, so a capture of one would
    /// have reported exact counts it did not have.
    #[test]
    fn the_datagram_listing_says_its_counts_are_a_floor_too() {
        use crate::payload::formats::FormatMap;
        use crate::payload_decode::Declarations;

        // Three samples on one topic, each its own datagram, all declared JSON
        // under a protobuf rule.
        let payload = br#"{"a":1}"#;
        let mut packets = Vec::new();
        for _ in 0..3 {
            packets.push(udp_packet(
                [10, 0, 0, 1],
                43210,
                [10, 0, 0, 2],
                7447,
                &crate::datagram_tests::frame_carrying(
                    &crate::payload::tests_support::push_declaring("demo/sensor", 5, payload),
                ),
            ));
        }
        let mut d = Dissection::new();
        for (i, p) in packets.iter().enumerate() {
            d.push_packet(LINKTYPE_ETHERNET, i, p);
        }
        d.finish();
        let refs: Vec<(u32, u32, &[u8])> = packets
            .iter()
            .enumerate()
            .map(|(i, p)| (i as u32, 0u32, p.as_slice()))
            .collect();
        let file = crate::pcap::write(1, &refs);

        let mut map = FormatMap::new();
        map.declare("demo/**=protobuf").expect("a keyexpr pattern");

        // THE POPULATION FIRST, on the uncapped run: without three misbound
        // samples in the DATAGRAM listing this leg is about nothing.
        let whole = Declarations::new(&map);
        let out = fields_json(&d, &file, None, Some(&whole));
        let found = whole.misbindings();
        assert_eq!(found.len(), 1, "one rule is misbound: {found:?}\n{out}");
        assert_eq!(found[0].samples, 3, "over all three: {found:?}");
        assert_eq!(whole.unwalked(), 0);

        let capped = Declarations::new(&map);
        let out = fields_json(&d, &file, Some(1), Some(&capped));
        assert_eq!(capped.unwalked(), 2, "the cap held two back: {out}");
        assert!(
            out.contains("\"payload_mapping_counts_exact\":false"),
            "the datagram listing must say its counts are a floor too: {out}"
        );
    }

    #[test]
    fn a_declared_format_decodes_the_payload_and_the_spans_are_the_messages() {
        use crate::payload::formats::FormatMap;
        use crate::payload_decode::Declarations;

        // `{ 1: 150 }`, which the walker reads as one varint field spanning
        // three bytes of the PAYLOAD.
        let payload = [0x08u8, 0x96, 0x01];
        // A `Push` is a NETWORK message and rides inside a transport `Frame`;
        // the length prefix is the stream link's framing on top of that.
        let push = crate::datagram_tests::frame_carrying(
            &crate::payload::tests_support::push_declaring("demo/sensor", 0, &payload),
        );
        let mut framed = vec![push.len() as u8, 0];
        framed.extend_from_slice(&push);

        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &tcp_packet(1000, &framed));
        d.finish();
        let file = crate::pcap::write(1, &[(0, 0, tcp_packet(1000, &framed).as_slice())]);

        let undeclared = fields_json(&d, &file, None, None);
        assert!(
            !undeclared.contains("payload_decode"),
            "a caller that declared nothing is told nothing about payloads: \
             {undeclared}"
        );

        let miss = FormatMap::new();
        let mut miss = miss;
        miss.declare("other/topic=protobuf")
            .expect("a literal pattern and a built-in format");
        let missed = fields_json(&d, &file, None, Some(&Declarations::new(&miss)));
        assert!(
            missed.contains(
                "\"payload_decode\":{\"state\":\"no_rule\",\
                             \"keyexpr\":\"demo/sensor\",\"matched_rule\":null}"
            ),
            "a rule that covers no topic here must say so AND name the keyexpr \
             it was tested against, with no rule as the winner: {missed}"
        );

        let mut map = FormatMap::new();
        map.declare("demo/sensor=protobuf")
            .expect("a literal pattern and a built-in format");
        map.declare("demo/sensor:1=temperature")
            .expect("a field-name declaration");
        let declarations = Declarations::new(&map);
        let decoded = fields_json(&d, &file, None, Some(&declarations));

        let at = decoded
            .find("\"payload_decode\":")
            .unwrap_or_else(|| panic!("the row must carry a payload block: {decoded}"));
        let block = &decoded[at..];
        assert!(
            block.starts_with(
                "\"payload_decode\":{\"state\":\"decoded\",\"keyexpr\":\"demo/sensor\",\
                 \"matched_rule\":{\"index\":0,\"pattern\":\"demo/sensor\"},\
                 \"typed\":false,\"schema\":null,\"type_hash\":null,\
                 \"despite_encoding\":null,\"format\":\"protobuf\",\"fields\":["
            ),
            "the covering rule must DECODE, naming the topic and the decoder: {block}"
        );
        assert!(
            block.contains("\"path\":\"1\",\"name\":\"temperature\",\"value\":\"varint 150\""),
            "the DECLARED name must be attached -- protobuf's wire format \
             carries none, so this is the only place one can come from: {block}"
        );

        // The rebase. The payload's three bytes are the LAST three of the
        // message, so a message-relative span ends where the message does and
        // begins three bytes earlier; `start: 0` is what a missing rebase
        // prints and it is in range.
        let end = push.len();
        let start = end - payload.len();
        assert!(
            block.contains(&alloc::format!("\"start\":{start},\"end\":{end}")),
            "the span must be in the MESSAGE's coordinates ({start}..{end}), \
             not the payload's (0..{}): {block}",
            payload.len()
        );

        // And the ledger saw both declarations apply, which is the half a
        // reader acts on when a rule binds nothing.
        assert!(
            declarations.unused().is_empty(),
            "both declarations applied: {:?}",
            declarations.unused()
        );
    }

    /// The raw values of every object of `doc` that holds `marker`, read by the
    /// library's own scope walker so a test never reads a nested group as its
    /// parent.
    fn objects_holding<'a>(doc: &'a str, marker: &str) -> Vec<Vec<(&'a str, &'a str)>> {
        crate::doc_revision::object_scopes(doc)
            .into_iter()
            .filter(|scope| scope.iter().any(|(key, _)| *key == marker))
            .collect()
    }

    fn raw<'a>(scope: &[(&'a str, &'a str)], key: &str) -> &'a str {
        scope
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| *v)
            .unwrap_or_else(|| panic!("no `{key}` in {scope:?}"))
    }

    /// A record the chain joined is decoded as the SAME record is when it rides
    /// whole in one frame.
    ///
    /// The twin is the control the fixture pair was built to be: one session,
    /// one record, and the only difference is whether its bytes were ever
    /// contiguous on the wire. Everything a reader switches on agrees between
    /// the two; what differs is the coordinate space of the spans, which here
    /// index the joined buffer and so run from the record's own first byte.
    #[test]
    fn a_chains_record_decodes_its_payload_as_its_contiguous_twin_does() {
        use crate::payload::formats::FormatMap;
        use crate::payload_decode::Declarations;

        // `{ 1: 150 }`: one varint field spanning the payload's three bytes.
        let payload = [0x08u8, 0x96, 0x01];
        let record = crate::payload::tests_support::push_declaring("demo/sensor", 0, &payload);
        let (chain_d, chain_file) =
            crate::datagram_tests::reassembled_record_dissection_with_file(&record);
        let (twin_d, twin_file) =
            crate::datagram_tests::contiguous_record_dissection_with_file(&record);
        let mut map = FormatMap::new();
        map.declare("demo/sensor=protobuf").expect("a rule");
        map.declare("demo/sensor:1=temperature").expect("a name");
        let chain = fields_json(&chain_d, &chain_file, None, Some(&Declarations::new(&map)));
        let twin = fields_json(&twin_d, &twin_file, None, Some(&Declarations::new(&map)));

        let chain_blocks = objects_holding(&chain, "despite_encoding");
        let twin_blocks = objects_holding(&twin, "despite_encoding");
        assert_eq!(
            chain_blocks.len(),
            1,
            "one decoded record in the chain: {chain}"
        );
        assert_eq!(twin_blocks.len(), 1, "and one in its twin: {twin}");
        for key in ["state", "keyexpr", "despite_encoding", "format"] {
            assert_eq!(
                raw(&chain_blocks[0], key),
                raw(&twin_blocks[0], key),
                "`{key}` must be the word the whole record gets"
            );
        }
        assert_eq!(raw(&chain_blocks[0], "state"), "\"decoded\"");

        let chain_fields = objects_holding(&chain, "path");
        let twin_fields = objects_holding(&twin, "path");
        assert_eq!(chain_fields.len(), 1, "one decoded field: {chain}");
        for key in ["path", "name", "value"] {
            assert_eq!(
                raw(&chain_fields[0], key),
                raw(&twin_fields[0], key),
                "the decoded field's `{key}`"
            );
        }
        assert_eq!(raw(&chain_fields[0], "name"), "\"temperature\"");
        // The payload is the LAST three bytes of the record, and the joined
        // buffer is the record itself.
        let start = (record.len() - payload.len()).to_string();
        let end = record.len().to_string();
        assert_eq!(
            (raw(&chain_fields[0], "start"), raw(&chain_fields[0], "end")),
            (start.as_str(), end.as_str()),
            "spans in the joined buffer's coordinates"
        );
        // Placed beside the entry's own key, which is where a reader that
        // walks `above_transport.carried` looks. The entry's `payload` sits
        // between the key and the decode, in the JOINED buffer's coordinates,
        // and says the encoding the sample carried (id 0, named explicitly).
        assert!(
            chain.contains(&alloc::format!(
                "\"keyexpr_cause\":null,\"keyexpr_id\":null,\"keyexpr_suffix\":null,\
                 \"keyexpr_source\":\"wire\",\"keyexpr_carriage\":\"whole_key\",\
                 \"keyexpr_wire_id\":null,\"keyexpr_wire_suffix\":\"demo/sensor\",\
                 \"keyexpr_mapping\":null,\
                 \"payload\":{{\"start\":{start},\"end\":{end},\
                 \"encoding\":\"zenoh/bytes\",\"shm_descriptor\":false,\
                 \"span_of\":\"payload\"}},\
                 \"payload_size\":{{\"size_verdict\":\"measured\",\"bytes\":{bytes},\
                 \"at_most_bytes\":null}},\"declared_id\":null,\"timestamp_ntp64\":null,\
                 \"payload_decode\":{{\"state\":\"decoded\",\
                 \"keyexpr\":\"demo/sensor\"",
                bytes = payload.len()
            )),
            "under the carried entry: {chain}"
        );
    }

    /// A reader that declared nothing is told nothing about a chain's payloads,
    /// as for a row's own message.
    #[test]
    fn a_chains_record_says_nothing_of_payloads_to_a_reader_who_declared_none() {
        let record =
            crate::payload::tests_support::push_declaring("demo/sensor", 0, &[0x08, 0x96, 0x01]);
        let (d, file) = crate::datagram_tests::reassembled_record_dissection_with_file(&record);
        let doc = fields_json(&d, &file, None, None);
        assert!(
            doc.contains("\"carried_state\":\"reassembled\"") && doc.contains("\"keyexpr\":"),
            "the fixture must complete a chain and name its record: {doc}"
        );
        assert!(!doc.contains("payload_decode"), "{doc}");
    }

    /// A chain that joined two messages decodes each under its own key, and the
    /// row's own block, which names the first message that has a key and a
    /// payload, does not speak for the second.
    #[test]
    fn each_record_of_a_chain_is_decoded_under_its_own_key() {
        use crate::payload::formats::FormatMap;
        use crate::payload_decode::Declarations;

        let payload = [0x08u8, 0x96, 0x01];
        let mut batch = crate::payload::tests_support::push_declaring("demo/a", 0, &payload);
        batch.extend_from_slice(&crate::payload::tests_support::push_declaring(
            "demo/b", 0, &payload,
        ));
        let (chain_d, chain_file) =
            crate::datagram_tests::reassembled_record_dissection_with_file(&batch);
        let (twin_d, twin_file) =
            crate::datagram_tests::contiguous_record_dissection_with_file(&batch);
        // A rule for the first topic and none for the second.
        let mut map = FormatMap::new();
        map.declare("demo/a=protobuf").expect("a rule");
        let chain = fields_json(&chain_d, &chain_file, None, Some(&Declarations::new(&map)));
        let twin = fields_json(&twin_d, &twin_file, None, Some(&Declarations::new(&map)));

        assert!(
            chain.contains("\"payload_decode\":{\"state\":\"decoded\",\"keyexpr\":\"demo/a\"")
                && chain.contains(
                    "\"payload_decode\":{\"state\":\"no_rule\",\"keyexpr\":\"demo/b\",\
                     \"matched_rule\":null}"
                ),
            "each record, in its own state: {chain}"
        );
        // The frame's own block is one block for the whole frame, the first
        // record's. (The handshake rows beside it each carry a block too, saying
        // `no_payload`, which is why the count is not the claim.)
        assert!(
            twin.contains("\"payload_decode\":{\"state\":\"decoded\",\"keyexpr\":\"demo/a\""),
            "the first record's decode: {twin}"
        );
        assert!(
            !twin.contains("\"keyexpr\":\"demo/b\",\"matched_rule\"")
                && !twin.contains("\"state\":\"no_rule\",\"keyexpr\":\"demo/b\""),
            "and nothing in the row speaks for the second: {twin}"
        );
    }

    /// A chain record's decode is tallied where a row's own is: a rule the
    /// record's bytes refuse reaches the document's `payload_refusals`.
    ///
    /// The tally is fed by the decodes a document performs, so giving chain
    /// records a decode also gives the tally their refusals. Before revision 22
    /// a capture whose only refused samples were reassembled wrote an empty
    /// array and said `payload_mapping_counts_exact: true`.
    #[test]
    fn a_chains_refused_decode_reaches_the_documents_refusal_tally() {
        use crate::payload::formats::FormatMap;
        use crate::payload_decode::Declarations;

        // Plain text, which a JSON rule refuses.
        let record =
            crate::payload::tests_support::push_declaring("demo/sensor", 0, b"not json at all");
        let (d, file) = crate::datagram_tests::reassembled_record_dissection_with_file(&record);
        let mut map = FormatMap::new();
        map.declare("demo/sensor=json").expect("a rule");
        let declarations = Declarations::new(&map);
        let doc = fields_json(&d, &file, None, Some(&declarations));

        assert!(
            doc.contains("\"payload_decode\":{\"state\":\"refused\",\"keyexpr\":\"demo/sensor\""),
            "the entry says its bytes were refused: {doc}"
        );
        let tally = declarations.refusals();
        assert_eq!(tally.len(), 1, "one rule refused one topic: {tally:?}");
        assert_eq!(tally[0].samples, 1, "once: {tally:?}");
        assert!(
            doc.contains("\"payload_refusals\":[{\"keyexpr\":\"demo/sensor\""),
            "and the document says so: {doc}"
        );
    }

    /// A record whose key is an id nobody declared says so, which is the state
    /// that changes when a declaration is decoded late.
    #[test]
    fn a_chains_record_under_an_undeclared_id_is_unresolved() {
        use crate::payload::formats::FormatMap;
        use crate::payload_decode::Declarations;

        let record =
            crate::payload::tests_support::push_declaring_aliased(7, 0, &[0x08, 0x96, 0x01]);
        let (d, file) = crate::datagram_tests::reassembled_record_dissection_with_file(&record);
        let mut map = FormatMap::new();
        map.declare("demo/**=protobuf").expect("a rule");
        let doc = fields_json(&d, &file, None, Some(&Declarations::new(&map)));
        // Beside the entry's own `keyexpr` and the cause it has none, which is
        // where a reader of `above_transport.carried` finds it, and the id that
        // could not be resolved is beside them: the record references id 7, and
        // the entry has to say so because a list of rows has nothing else to
        // print where it would print the key. The placement is
        // the claim: the fragment rows' OWN blocks say `keyexpr_unresolved` too,
        // because a Fragment's raw body is the only payload their walk finds, so
        // the bare word appears in rows that are not this record.
        //
        // The entry's `payload` is there all the same: a payload slot does not
        // need a resolved key, which is the case an editor opening a capture
        // that began after the declarations is in.
        let (start, end) = (record.len() - 3, record.len());
        assert!(
            doc.contains(&alloc::format!(
                "\"keyexpr\":null,\"keyexpr_cause\":\"no_session\",\"keyexpr_id\":7,\
                 \"keyexpr_suffix\":null,\"keyexpr_source\":null,\
                 \"keyexpr_carriage\":\"id\",\"keyexpr_wire_id\":7,\
                 \"keyexpr_wire_suffix\":null,\"keyexpr_mapping\":\"sender\",\
                 \"payload\":{{\"start\":{start},\"end\":{end},\
                 \"encoding\":\"zenoh/bytes\",\"shm_descriptor\":false,\
                 \"span_of\":\"payload\"}},\
                 \"payload_size\":{{\"size_verdict\":\"measured\",\"bytes\":3,\
                 \"at_most_bytes\":null}},\"declared_id\":null,\"timestamp_ntp64\":null,\
                 \"payload_decode\":{{\"state\":\"keyexpr_unresolved\"}}"
            )),
            "{doc}"
        );
    }

    /// R2440 (open-debt item 691) — THE RESOLVED KEYEXPR REACHES A READER THAT
    /// DECLARED NO PAYLOAD FORMAT.
    ///
    /// # The coupling, as the consumer reported it
    ///
    /// The value was already computed for every frame — the id table is folded
    /// in frame order, ahead of the display cap — and the only place it left the
    /// library was `payload_decode.keyexpr`, a block emitted only when the
    /// caller declared a payload FORMAT. So a reader that declared nothing got
    /// `state: "no_rules"` and no key, and a reader that declared anything at
    /// all — even a rule matching nothing — got a key. Whether a captured sample
    /// could be REPUBLISHED therefore turned on whether its reader had opinions
    /// about payload encodings, and a replay tool had to hand over a decoder
    /// mapping it would never read purely as a side channel. That is the item,
    /// and it is a coupling rather than a defect: the resolver, the
    /// refuse-rather-than-guess rule and the payload block are each right about
    /// their own subject.
    ///
    /// ⚠ The "just pass an empty mapping" answer is not even available, which is
    /// worth stating because it is the first thing a reader tries:
    /// [`fields_json`] folds an empty [`Declarations`] to `None` on its first
    /// line, so the side channel demanded a mapping with a real rule in it.
    ///
    /// # The population is DERIVED from the document
    ///
    /// Not from a list of rows this test knows about: every JSON object in the
    /// document that carries a `message` key IS a carried entry — that key is
    /// emitted nowhere else — so the population comes from the shape of what was
    /// rendered. A floor refuses to grade an empty one: a claim that every entry
    /// carries a key is free when there are no entries.
    ///
    /// # And the value is one NEITHER shortcut produces
    ///
    /// The fixture's sample names its key by id against an inline declaration,
    /// so the answer is `demo/sensor/temp`. Reading the suffix alone gives
    /// `/temp` — asserted absent, because that is a WRONG key rather than a
    /// missing one and a republisher would send live traffic to it — and the
    /// `id == 0` literal path is not taken at all. A gate over the every-plane
    /// capture, whose records are `id 0` plus a suffix, would pass on a build
    /// holding no table.
    #[test]
    fn every_carried_entry_names_its_key_without_a_payload_format() {
        use crate::doc_revision::object_scopes;

        let (d, file) = crate::census_json::fed_tests::id_named_keyexpr_capture();

        // NO DECLARATIONS. This is the door the reporting consumer reaches for,
        // and the one the key used to be behind.
        let out = fields_json(&d, &file, None, None);

        assert!(
            !out.contains("\"payload_decode\""),
            "this reader declared no format, so no payload plane may be emitted \
             -- otherwise the key below could be arriving through the very side \
             channel this witness is about: {out}"
        );

        // THE POPULATION, derived: every object carrying `message` is a carried
        // entry, and `message` is emitted in no other object.
        let entries: Vec<Vec<(&str, &str)>> = object_scopes(&out)
            .into_iter()
            .filter(|scope| scope.iter().any(|(k, _)| *k == "message"))
            .collect();
        assert!(
            entries.len() >= 3,
            "the fixture must render the Init, the Declare's frame and the \
             Push's -- {} carried entr(ies) reached this gate, and a claim over \
             an empty population is free: {out}",
            entries.len()
        );

        let missing: Vec<&str> = entries
            .iter()
            .filter(|scope| !scope.iter().any(|(k, _)| *k == "keyexpr"))
            .filter_map(|scope| scope.iter().find(|(k, _)| *k == "message").map(|(_, v)| *v))
            .collect();
        assert!(
            missing.is_empty(),
            "every carried entry names its key or says `null`; {missing:?} \
             carried neither, so a consumer cannot tell a message with no key \
             from a build that stopped emitting one: {out}"
        );

        let keys: Vec<&str> = entries
            .iter()
            .filter_map(|scope| scope.iter().find(|(k, _)| *k == "keyexpr").map(|(_, v)| *v))
            .collect();
        assert!(
            keys.contains(&"\"demo/sensor/temp\""),
            "the sample's key is named by id against the inline declaration, so \
             the resolved answer is `demo/sensor/temp`: {keys:?} in {out}"
        );
        assert!(
            !keys.contains(&"\"/temp\""),
            "`/temp` is what reading the suffix alone reports for a record \
             published under `demo/sensor/temp` -- a WRONG key rather than a \
             missing one, and live traffic sent to the wrong topic for anybody \
             replaying it: {keys:?} in {out}"
        );
        assert!(
            keys.contains(&"null"),
            "the Init names no key at all and must say so as `null` rather than \
             by omission, which is what keeps `message` a passenger: {keys:?} \
             in {out}"
        );
    }

    /// Round 2443 (open-debt item 694) — A RAWETH FLOW RENDERS ITS MESSAGES,
    /// BESIDE A UDP ONE.
    ///
    /// # The fixture MIXES the two link kinds, and that is the whole design
    ///
    /// The word `raweth` occurred ZERO times in this file before this round, so
    /// the edit that widens the re-read had nothing here to grade it. The item
    /// that reported this said so and named the trap by name: a population that
    /// never mixes two conditions cannot grade the rule governing their
    /// boundary — R2441 paid for that lesson one crate over, where a rule
    /// written down since R311y703 turned out to be graded by nothing because
    /// every fixture held capture times that were all present or all absent.
    ///
    /// So this capture carries BOTH: a UDP scout and a raweth INIT, in one
    /// file, read by one call. A raweth-only fixture would pass just as well
    /// against a build that had stopped reading UDP.
    ///
    /// # What it would have caught
    ///
    /// Before the widening the raweth flow went out as `"messages":[]` with a
    /// `not_udp` disagreement, while `summary` counted the same frame and
    /// `census` read the node's zid off it. One capture, three doors, two
    /// answers.
    #[test]
    fn a_raweth_flow_renders_its_messages_beside_a_udp_flow() {
        use crate::datagram_tests::{init_message, raweth_packet};

        // THE SAME MESSAGE ON BOTH LINKS, so the only thing that differs is the
        // link kind. A first cut put a SCOUT on the UDP side, and until R2629
        // (open-debt item 744) that rendered no message row at all, which would
        // have made the UDP half of this fixture prove nothing. It renders one
        // now, but out of a different list and MID space than the raweth INIT,
        // so it still could not grade the link-kind boundary this test is for.
        let udp = udp_packet(
            [192, 168, 1, 5],
            43210,
            [192, 168, 1, 9],
            7447,
            &init_message(),
        );
        let eth = raweth_packet(&init_message());

        let mut d = Dissection::new();
        d.push_packet_at(LINKTYPE_ETHERNET, 0, Some(0), &udp);
        d.push_packet_at(LINKTYPE_ETHERNET, 1, Some(1), &eth);
        d.finish();

        assert_eq!(
            d.datagram_flows().len(),
            2,
            "the fixture must MIX the two link kinds; one of them alone cannot \
             grade the boundary this test exists for"
        );

        let file = crate::pcap::write(
            LINKTYPE_ETHERNET,
            &[(0, 0, udp.as_slice()), (1, 0, eth.as_slice())],
        );
        let out = fields_json(&d, &file, None, None);

        assert!(
            !out.contains("not_datagram"),
            "both frames ARE datagrams -- one UDP, one raweth -- so neither may \
             be refused by the second read: {out}"
        );
        assert!(
            !out.contains("\"messages\":[]"),
            "every datagram flow here carries a message, so an empty listing is \
             the defect this test was written for: {out}"
        );
    }

    /// R2629 (open-debt item 744) — A SCOUTING DATAGRAM IS A ROW, NAMED IN ITS
    /// OWN MID SPACE.
    ///
    /// # The defect
    ///
    /// The first pass keeps a datagram flow's scouting messages in
    /// `DatagramDissection::scouting`, apart from `frames`, because the two MID
    /// spaces collide: `S_MID_SCOUT` and `T_MID_INIT` are both `0x01`. The
    /// summary has counted that list since R311y608 and the census folds it,
    /// while this document walked `frames` alone — so a discovery capture
    /// crossed the C ABI as `"messages":[]` with no disagreement named, beside a
    /// summary reporting `"scouting":1`. One capture, two doors, two answers:
    /// item 694's shape, on a list this document did not read at all.
    ///
    /// # The misread it has to refuse, not only the absence
    ///
    /// The two bytes are `0x01` and `0x02`, so a row that reused the transport
    /// lookup would carry `Init` and `Open` with every key in place. A test
    /// asserting only that SOME row exists would pass against that renderer,
    /// which is why the transport words are named below.
    #[test]
    fn a_scouting_datagram_is_a_row_named_in_its_own_mid_space() {
        use crate::datagram_tests::{hello_with_locators, scout_message, SCOUT_GROUP};

        let asker = [192, 168, 1, 5];
        let asker_port = 43210;
        let scout = udp_packet(asker, asker_port, SCOUT_GROUP, 7446, &scout_message());
        let hello = udp_packet(
            [192, 168, 1, 9],
            7447,
            asker,
            asker_port,
            &hello_with_locators(),
        );

        let mut d = Dissection::new();
        d.push_packet_at(LINKTYPE_ETHERNET, 0, Some(0), &scout);
        d.push_packet_at(LINKTYPE_ETHERNET, 1, Some(1), &hello);
        d.finish();

        // The population this test grades: both messages in the SCOUTING list
        // and nothing in `frames`, so every row below can only have come from
        // the list the defect left unread.
        let lists: Vec<(usize, usize)> = d
            .datagram_flows()
            .iter()
            .map(|f| (f.frames.len(), f.scouting.len()))
            .collect();
        assert_eq!(
            lists,
            [(0, 1), (0, 1)],
            "the fixture must hold one scouting message per flow and no transport \
             frame, or the rows below are graded against something else"
        );

        let file = crate::pcap::write(
            LINKTYPE_ETHERNET,
            &[(0, 0, scout.as_slice()), (1, 0, hello.as_slice())],
        );
        let out = fields_json(&d, &file, None, None);

        for word in ["Scout", "Hello"] {
            let row = alloc::format!("\"name\":\"{word}\",\"fields\":");
            let entry =
                alloc::format!("\"carried\":[{{\"message\":\"{word}\",\"body\":null,\"start\":0,");
            assert_eq!(
                (out.matches(&row).count(), out.matches(&entry).count()),
                (1, 1),
                "the {word} datagram must render exactly one walked row whose \
                 `carried` word is read in the scouting MID space: {out}"
            );
        }
        for misread in ["\"message\":\"Init\"", "\"message\":\"Open\""] {
            assert!(
                !out.contains(misread),
                "{misread} is `0x01`/`0x02` read in the TRANSPORT space, which is \
                 the confident wrong answer the scouting list exists to prevent: {out}"
            );
        }
        assert!(
            !out.contains("\"declined\":"),
            "both readers agree on both messages, so no row may be declined: {out}"
        );
        assert_eq!(
            out.matches("\"disagreements\":{\"count\":0,").count(),
            2,
            "both second reads agree with the first, on both flows: {out}"
        );
    }

    /// Round 2447 (open-debt item 696) — A FLOW ROW SAYS WHICH LINK IT WAS READ
    /// OFF, AND ITS ENDPOINTS ARE SPELLED THE WAY THAT LINK SPELLS ADDRESSES.
    ///
    /// # The defect, which is the consumer report's second claim
    ///
    /// The reader knew the answer and threw it away. `DatagramLink::RawEth` is
    /// chosen in `Dissection::push_packet_at`, whose own comment calls that the
    /// last place that knows, and it reached exactly one question — whether the
    /// link has a handshake. Nothing downstream carried it, so the document
    /// emitted a flow whose two endpoints are 6-byte MACs and whose only
    /// discriminator was `Endpoint::is_ipv4`. The `false` that answers sent
    /// them down the IPv6 branch, and pico's source MAC `30:03:c8:37:25:a1`
    /// went out as `"addr":"3003:c837:25a1","port":0` — three hex groups that
    /// read as a truncated address, beside no key saying otherwise.
    ///
    /// # Why the fixture MIXES, and what each half grades
    ///
    /// R2443 wrote the mixing rule for the sibling above and this test needs it
    /// twice over. A raweth-only capture cannot tell "the row says raweth" from
    /// "the row says raweth for everything", and it cannot tell a MAC spelled
    /// correctly from an address renderer that has stopped spelling IPv4. Both
    /// halves are asserted here, on ONE document, so the repair cannot be a
    /// widening that lost the other kind.
    ///
    /// # The discriminator is NOT the endpoint shape, and this is where that is
    /// checked
    ///
    /// The report asked for that in its own words, and the reason is in this
    /// crate one layer up: `link_handshake` exists precisely because pico's
    /// default DMAC has a clear I/G bit, so an address rule reads its whole
    /// deployment as a unicast link and is wrong about every frame. The same
    /// mistake in a renderer is what this closes. What the document carries is
    /// `crate::link::LinkKind`, written by the strip that decapsulated the
    /// frame — so a MAC that happened to be four bytes long, or an IPv4 address
    /// that happened to be six, would still be named correctly.
    #[test]
    fn a_datagram_flow_row_says_which_link_it_was_read_off() {
        use crate::datagram_tests::{init_message, raweth_packet};

        let udp = udp_packet(
            [192, 168, 1, 5],
            43210,
            [192, 168, 1, 9],
            7447,
            &init_message(),
        );
        let eth = raweth_packet(&init_message());

        let mut d = Dissection::new();
        d.push_packet_at(LINKTYPE_ETHERNET, 0, Some(0), &udp);
        d.push_packet_at(LINKTYPE_ETHERNET, 1, Some(1), &eth);
        d.finish();
        assert_eq!(
            d.datagram_flows().len(),
            2,
            "the fixture must MIX the two link kinds, or neither half below \
             grades anything"
        );

        let file = crate::pcap::write(
            LINKTYPE_ETHERNET,
            &[(0, 0, udp.as_slice()), (1, 0, eth.as_slice())],
        );
        let out = fields_json(&d, &file, None, None);

        // THE KEY, both words, from one document.
        assert!(
            out.contains("\"link\":\"raweth\""),
            "the raweth flow's row must say which link it is: {out}"
        );
        assert!(
            out.contains("\"link\":\"udp\""),
            "and the UDP flow's row must still say udp -- a repair that named \
             every flow raweth would satisfy the assertion above: {out}"
        );

        // THE SPELLING, both families. The MACs are `raweth_packet`'s own:
        // pico's default destination mapping and the source it lays.
        for mac in [
            "\"addr\":\"30:03:c8:37:25:a1\",\"port\":0,\"family\":null",
            "\"addr\":\"aa:bb:cc:dd:ee:ff\",\"port\":0,\"family\":null",
        ] {
            assert!(
                out.contains(mac),
                "a raweth endpoint is a MAC, must be spelled as one, and has no \
                 address family ({mac}): {out}"
            );
        }
        assert!(
            !out.contains("3003:c837:25a1"),
            "and the three-group reading the consumer reported must be gone, \
             not merely joined by a second one: {out}"
        );
        for ip in [
            "\"addr\":\"192.168.1.5\",\"port\":43210,\"family\":\"ipv4\"",
            "\"addr\":\"192.168.1.9\",\"port\":7447,\"family\":\"ipv4\"",
        ] {
            assert!(
                out.contains(ip),
                "the UDP flow's endpoints are IPv4 and must still read as \
                 dotted quads ({ip}) -- this is the arm a MAC-shaped repair \
                 would break: {out}"
            );
        }
    }

    /// An IPv6 flow's `addr` in the field document is RFC 5952 text.
    ///
    /// The sibling above grades the LINK-dependent spelling, and this one grades
    /// what the IP arm itself writes for sixteen bytes. The two endpoints are
    /// chosen for the two rules a renderer that merely dropped leading zeros
    /// gets wrong: `fe80::1` needs a run compressed, and `2001:db8:0:0:1:0:0:1`
    /// is a TIE between two runs of two, where the FIRST is the one that
    /// compresses. The old reading of them was eight groups each, with no `::`.
    ///
    /// The fixture MIXES an IPv4 datagram in, as its siblings do, because a
    /// repair that spelled every four-byte address through `Ipv6Addr` would
    /// satisfy the IPv6 half of this test and still be wrong.
    #[test]
    fn an_ipv6_flow_reaches_the_field_document_in_rfc_5952_text() {
        use crate::datagram_tests::{init_message, udp_packet, udp_packet_v6};

        let a = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01];
        let b = [
            0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0x01, 0, 0, 0, 0, 0, 0x01,
        ];
        let v6 = udp_packet_v6(a, 43210, b, 7447, &init_message());
        let v4 = udp_packet(
            [192, 168, 1, 5],
            43210,
            [192, 168, 1, 9],
            7447,
            &init_message(),
        );

        let mut d = Dissection::new();
        d.push_packet_at(LINKTYPE_ETHERNET, 0, Some(0), &v6);
        d.push_packet_at(LINKTYPE_ETHERNET, 1, Some(1), &v4);
        d.finish();
        assert_eq!(
            d.datagram_flows().len(),
            2,
            "the IPv6 and the IPv4 datagram must each be a flow, or the half \
             below that reads them grades nothing"
        );

        let file = crate::pcap::write(
            LINKTYPE_ETHERNET,
            &[(0, 0, v6.as_slice()), (1, 0, v4.as_slice())],
        );
        let out = fields_json(&d, &file, None, None);

        for ip in [
            "\"addr\":\"fe80::1\",\"port\":43210,\"family\":\"ipv6\"",
            "\"addr\":\"2001:db8::1:0:0:1\",\"port\":7447,\"family\":\"ipv6\"",
        ] {
            assert!(
                out.contains(ip),
                "an IPv6 endpoint is spelled the way RFC 5952 spells it and says \
                 it is IPv6 ({ip}): {out}"
            );
        }
        for old in ["fe80:0:0:0:0:0:0:1", "2001:db8:0:0:1:0:0:1"] {
            assert!(
                !out.contains(old),
                "and the eight-group reading ({old}) is GONE, not merely joined \
                 by a second one: {out}"
            );
        }
        for ip in [
            "\"addr\":\"192.168.1.5\",\"port\":43210,\"family\":\"ipv4\"",
            "\"addr\":\"192.168.1.9\",\"port\":7447,\"family\":\"ipv4\"",
        ] {
            assert!(
                out.contains(ip),
                "the IPv4 datagram keeps its dotted quads ({ip}) and is IPv4 -- \
                 the arm a repair that spelled every address as IPv6 would \
                 break: {out}"
            );
        }
    }

    /// R2454 (open-debt item 698) — the sibling above, one family over: a
    /// VSOCK endpoint's `addr` is the context id the operator's locator names,
    /// not four hex groups of its little-endian bytes.
    ///
    /// # What was wrong, measured before the repair
    ///
    /// Item 696 gave every flow object `link`, so a consumer could tell a MAC
    /// from an address — and it left the vsock SPELLING alone and said so. The
    /// row for a `vsock/2:7447` session read
    /// `{"addr":"200:0:0:0","port":7447}`: `Endpoint::vsock_cid` had the
    /// answer, `Endpoint::is_ipv4` said `false` for an 8-byte address, and the
    /// IPv6 branch read the cid's little-endian bytes as four `u16` groups.
    /// `2` came out as `200:0:0:0`, which is a well-formed IPv6 address and
    /// therefore the kind of wrong a consumer cannot detect.
    ///
    /// # Why this fixture MIXES, exactly as the raweth one does
    ///
    /// A vsock-only capture cannot separate "the vsock row spells a cid" from
    /// "every row spells the first eight bytes as a decimal", and the second
    /// would be a worse defect than the one being repaired. The UDP flow in
    /// this same document is the arm that refuses it.
    ///
    /// # `2` and `3` are the CIDs, and the row reassembles into the locator
    ///
    /// `wz_session_core::locator::parse_vsock_locator` reads `vsock/<CID>:<PORT>`
    /// with the cid as a decimal `u32`, so `"addr":"2","port":7447` is exactly
    /// the string an operator typed, split into the two fields this document
    /// has for it. That is the whole spelling rule, and it is why the assertion
    /// pins the pair rather than the address alone.
    #[test]
    fn a_vsock_flow_row_spells_its_context_id_beside_a_udp_one() {
        use crate::datagram_tests::init_message;
        use crate::link::LINKTYPE_VSOCK;

        /// One `vsockmon` record with no transport header: a 32-byte
        /// transport-independent header (`linux/vsockmon.h`) then the payload.
        /// `op` is 4, `AF_VSOCK_OP_PAYLOAD`, the only op that carries bytes.
        fn vsockmon(
            src_cid: u64,
            src_port: u32,
            dst_cid: u64,
            dst_port: u32,
            body: &[u8],
        ) -> Vec<u8> {
            let mut out = Vec::new();
            out.extend_from_slice(&src_cid.to_le_bytes());
            out.extend_from_slice(&dst_cid.to_le_bytes());
            out.extend_from_slice(&src_port.to_le_bytes());
            out.extend_from_slice(&dst_port.to_le_bytes());
            out.extend_from_slice(&4u16.to_le_bytes());
            out.extend_from_slice(&2u16.to_le_bytes()); // AF_VSOCK_TRANSPORT_VIRTIO
            out.extend_from_slice(&0u16.to_le_bytes()); // no transport header
            out.extend_from_slice(&[0u8, 0]); // reserved
            out.extend_from_slice(body);
            out
        }

        // A vsock link is SOCK_STREAM and carries the same length-prefixed
        // envelope tcp does, so the INIT goes on with its 16-bit prefix.
        let init = init_message();
        let mut framed = alloc::vec![init.len() as u8, 0];
        framed.extend_from_slice(&init);
        let vsock = vsockmon(3, 40000, 2, 7447, &framed);
        let udp = udp_packet(
            [192, 168, 1, 5],
            43210,
            [192, 168, 1, 9],
            7447,
            &init_message(),
        );

        // ONE capture, two interfaces of two link types — the mixing this
        // test's doc requires, expressed in the file rather than assembled by
        // hand, so the dissection and the byte offsets come from one read.
        let file = crate::pcapng::write(
            &[(LINKTYPE_ETHERNET, 6), (LINKTYPE_VSOCK, 6)],
            &[
                (0, 1_000_000, udp.as_slice()),
                (1, 2_000_000, vsock.as_slice()),
            ],
        );
        let d = Dissection::from_capture(&file).expect("the capture reads");
        assert_eq!(
            d.flows().len(),
            1,
            "the vsock session must be a stream flow, or the vsock half grades \
             nothing: {:?}",
            d.skipped()
        );
        assert_eq!(
            d.datagram_flows().len(),
            1,
            "and the UDP datagram must be beside it, or the negative arm does"
        );

        let out = fields_json(&d, &file, None, None);

        assert!(
            out.contains("\"addr\":\"2\",\"port\":7447,\"family\":null")
                && out.contains("\"addr\":\"3\",\"port\":40000,\"family\":null"),
            "both vsock endpoints must read as their decimal context ids, \
             paired with the 32-bit vsock port, and a context id has no \
             address family: {out}"
        );
        assert!(
            !out.contains("200:0:0:0") && !out.contains("300:0:0:0"),
            "and the four-hex-group reading of the little-endian cid must be \
             GONE, not merely joined by a correct one: {out}"
        );
        assert!(
            out.contains("\"link\":\"vsock\""),
            "the row still names the link -- item 696's key is what makes the \
             spelling above readable: {out}"
        );
        for ip in ["\"addr\":\"192.168.1.5\"", "\"addr\":\"192.168.1.9\""] {
            assert!(
                out.contains(ip),
                "the UDP flow keeps its dotted quads ({ip}) -- the arm a \
                 repair that spelled every address as a number would break: \
                 {out}"
            );
        }
    }

    /// THE NEGATIVE ARM: a link kind that genuinely is NOT a datagram is still
    /// refused, and now says so under the honest name.
    ///
    /// Without this, "accept everything" would satisfy the test above. A TCP
    /// segment found where the first pass recorded a datagram flow is a real
    /// disagreement between two reads of one file, and widening the arm must
    /// not have widened it to that.
    #[test]
    fn a_non_datagram_packet_is_still_refused_by_the_second_read() {
        use crate::datagram_tests::init_message;

        // A UDP datagram carrying a real message, so the flow HAS a frame for
        // the second read to disagree about. A first cut used a SCOUT here and
        // the flow had no frames at all, so the loop this test is about ran
        // zero times and the assertion below failed on an empty document —
        // a vacuous control, caught by the assertion rather than by review.
        let udp = udp_packet(
            [192, 168, 1, 5],
            43210,
            [192, 168, 1, 9],
            7447,
            &init_message(),
        );
        let mut d = Dissection::new();
        d.push_packet_at(LINKTYPE_ETHERNET, 0, Some(0), &udp);
        d.finish();

        // The FILE disagrees with the dissection: index 0 holds a TCP segment,
        // which is neither UDP nor raweth. The coordinates were inherited from
        // the first read, so this is exactly the "two reads of one file" case.
        let tcp = tcp_packet(1000, b"not a datagram at all");
        let file = crate::pcap::write(LINKTYPE_ETHERNET, &[(0, 0, tcp.as_slice())]);
        let out = fields_json(&d, &file, None, None);

        assert!(
            out.contains("not_datagram"),
            "a TCP segment where the first read recorded a datagram flow must \
             still be refused, under the name that says what happened: {out}"
        );
    }

    /// One transport `Frame` per record, all in one TCP segment: the dissection,
    /// its capture, and each frame's length (a record rides at the END of its
    /// frame, so a payload's offsets are measured back from it).
    fn one_frame_per_record(records: &[Vec<u8>]) -> (Dissection, Vec<u8>, Vec<usize>) {
        let mut framed = Vec::new();
        let mut lengths = Vec::new();
        for record in records {
            let wire = crate::datagram_tests::frame_carrying(record);
            framed.push(wire.len() as u8);
            framed.push(0);
            framed.extend_from_slice(&wire);
            lengths.push(wire.len());
        }
        let packet = tcp_packet(1000, &framed);
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &packet);
        d.finish();
        let file = crate::pcap::write(1, &[(0, 0, packet.as_slice())]);
        (d, file, lengths)
    }

    /// The `carried` entry of `doc` that names `keyexpr`, whole.
    fn entry_named<'a>(doc: &'a str, keyexpr: &str) -> Vec<(&'a str, &'a str)> {
        let want = alloc::format!("\"{keyexpr}\"");
        objects_holding(doc, "keyexpr_id")
            .into_iter()
            .find(|entry| raw(entry, "keyexpr") == want)
            .unwrap_or_else(|| panic!("no carried entry for {keyexpr}: {doc}"))
    }

    /// A `Push` carrying a `MsgDel` under `keyexpr`: a message with a key and no
    /// payload slot.
    fn push_del(keyexpr: &'static str) -> Vec<u8> {
        wz_codecs::lent::Push {
            header: wz_codecs::lent::Push::default().header | wz_codecs::wire_const::FLAG_N_N,
            keyexpr: crate::exchange::tests::sender_space(0, Some(keyexpr)),
            body: wz_codecs::lent::PushVariant::CodecZenohMsgDel(
                wz_codecs::lent::MsgDel::default(),
            ),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// The table id of an encoding NAME, so a fixture asks for the encoding it
    /// means and not for the number it happens to sit at today.
    fn encoding_id(name: &str) -> u16 {
        wz_codecs::encoding_ids::ENCODING_ID_TO_STR
            .iter()
            .position(|n| *n == name)
            .unwrap_or_else(|| panic!("the table holds no `{name}`")) as u16
    }

    /// A READER THAT DECLARED NOTHING IS STILL TOLD WHERE EACH MESSAGE'S PAYLOAD
    /// IS, WHAT ENCODING IT CARRIED, AND WHETHER IT IS ON THE WIRE.
    ///
    /// # What it was
    ///
    /// A row had `payload_decode` only when a rule matched. With no declaration
    /// the payload's range was inside the field tree and its encoding inside the
    /// tree's `encoding` group, so an editor had to walk the tree to find where
    /// to put its cursor. The population here is every shape the summary has to
    /// tell apart: an inline payload, a Put with NO encoding field, an encoding
    /// with a schema, an encoding id the table lacks, an SHM descriptor, a
    /// payload sent as plain slices, and the messages with no payload slot at all
    /// (a `Del`, a `Query` without a body); plus a `Query` WITH a body, whose
    /// payload lives in an extension.
    ///
    /// Every range is measured back from the end of the frame its record rides
    /// at the end of, and every message is one frame of its own, so the offsets
    /// come from the builders' lengths and not from a second reading of the
    /// document under test.
    #[test]
    fn a_reader_that_declared_nothing_is_told_where_every_payload_is() {
        use crate::exchange::tests as fx;
        use crate::payload::tests_support as build;

        let json = encoding_id("application/json");
        let protobuf = encoding_id("application/protobuf");
        let records: Vec<Vec<u8>> = alloc::vec![
            build::push_declaring("demo/json", json, br#"{"a":1}"#),
            build::push_with_encoding("demo/plain", None, b"xyz"),
            build::push_with_encoding(
                "demo/schema",
                Some((protobuf, Some("pkg.Msg"))),
                b"\x08\x01"
            ),
            build::push_with_encoding("demo/odd", Some((60, None)), b"q"),
            build::push_with_shm_descriptor("demo/shm", json, &[0x01, 0x00, 0x2a]),
            build::push_with_raw_slices("demo/sliced", json, &[b"ab", b"cde"]),
            push_del("demo/del"),
            fx::request_query(7, fx::sender_space(0, Some("demo/query"))),
            crate::agg::tests::request_query_valued_as_upstream_writes_it(
                8,
                fx::sender_space(0, Some("demo/valued")),
                br#"{"q":1}"#,
            ),
        ];
        let (d, file, lengths) = one_frame_per_record(&records);
        let doc = fields_json(&d, &file, None, None);
        assert!(
            !doc.contains("\"payload_decode\":{\"state\":\"decoded\""),
            "nothing was declared, so nothing was decoded: {doc}"
        );

        // (key, the payload as the entry should write it)
        let tail = |frame: usize, length: usize| (lengths[frame] - length, lengths[frame]);
        // Revision 64: `span_of` names the node, and `shm_descriptor` is true
        // exactly when that node is a descriptor.
        let slot = |range: (usize, usize), encoding: &str, span_of: &str| {
            alloc::format!(
                "{{\"start\":{},\"end\":{},\"encoding\":{encoding},\"shm_descriptor\":{},\
                 \"span_of\":\"{span_of}\"}}",
                range.0,
                range.1,
                span_of == "shm_descriptor",
            )
        };
        let want: [(&str, String); 9] = [
            (
                "demo/json",
                slot(tail(0, 7), "\"application/json\"", "payload"),
            ),
            // No `E` bit: the sample carried NO encoding, which is `null` and
            // not the default's name.
            ("demo/plain", slot(tail(1, 3), "null", "payload")),
            (
                "demo/schema",
                slot(tail(2, 2), "\"application/protobuf;pkg.Msg\"", "payload"),
            ),
            // An id past the table's last entry, spelled as upstream spells it.
            ("demo/odd", slot(tail(3, 1), "\"unknown(60)\"", "payload")),
            // The SHM descriptor's own three bytes, flagged as an address.
            (
                "demo/shm",
                slot(tail(4, 3), "\"application/json\"", "shm_descriptor"),
            ),
            // Two plain slices of two and three bytes: each element is a kind
            // byte, a length byte and its bytes, so the group is nine bytes,
            // and the word says the range is the slices, not the payload.
            (
                "demo/sliced",
                slot(tail(5, 9), "\"application/json\"", "slices"),
            ),
            ("demo/del", String::from("null")),
            ("demo/query", String::from("null")),
            // A query's body lives in an extension and has the default encoding
            // written explicitly (id 0).
            (
                "demo/valued",
                slot(tail(8, 7), "\"zenoh/bytes\"", "payload"),
            ),
        ];
        for (key, payload) in &want {
            let entry = entry_named(&doc, key);
            assert_eq!(raw(&entry, "payload"), payload.as_str(), "{key}: {doc}");
        }

        // The control, which is the half that makes the summary a statement
        // about the MESSAGE: the same capture read by a reader that declared
        // rules writes the same `payload` on every entry, because it depends on
        // the bytes and on no declaration.
        let mut map = crate::payload::formats::FormatMap::new();
        map.declare("demo/**=protobuf").expect("a rule");
        let declared = fields_json(&d, &file, None, Some(&Declarations::new(&map)));
        for (key, _) in &want {
            assert_eq!(
                raw(&entry_named(&declared, key), "payload"),
                raw(&entry_named(&doc, key), "payload"),
                "{key}: a declaration moved the payload summary"
            );
        }

        // And a transport message's own entry names none, whatever it carries.
        let frames: Vec<_> = objects_holding(&doc, "keyexpr_id")
            .into_iter()
            .filter(|entry| raw(entry, "message") == "\"Frame\"")
            .collect();
        assert_eq!(frames.len(), records.len(), "one Frame per record: {doc}");
        for frame in &frames {
            assert_eq!(raw(frame, "payload"), "null", "{frame:?}");
        }
    }

    /// The field document of two puts under `application/protobuf`: `demo/text`
    /// with the UTF-8 schema `pkg.Msg`, `demo/raw` with the schema bytes
    /// `ff fe 78`, which are not UTF-8. The only rows that write `schema_hex`.
    fn schema_document() -> String {
        use crate::payload::tests_support as build;

        let protobuf = encoding_id("application/protobuf");
        let records: Vec<Vec<u8>> = alloc::vec![
            build::push_with_schema_bytes(
                "demo/text",
                Some((protobuf, Some(&b"pkg.Msg"[..]))),
                b"x"
            ),
            build::push_with_schema_bytes(
                "demo/raw",
                Some((protobuf, Some(&[0xFF, 0xFE, b'x'][..]))),
                b"y"
            ),
        ];
        let (d, file, _) = one_frame_per_record(&records);
        fields_json(&d, &file, None, None)
    }

    /// Revision 67: an encoding's schema is written in `encoding` when it is
    /// UTF-8, and as `schema_hex` beside an `encoding` that names the id alone
    /// when it is not, which upstream accepts
    /// (`commons/zenoh-protocol/src/core/encoding.rs` @ `pub schema: Option<ZSlice>,`).
    #[test]
    fn a_schema_is_written_as_text_when_it_is_utf8_and_as_hex_when_it_is_not() {
        let doc = schema_document();

        let text = raw(&entry_named(&doc, "demo/text"), "payload");
        assert!(
            text.contains("\"encoding\":\"application/protobuf;pkg.Msg\""),
            "{text}"
        );
        assert!(!text.contains("schema_hex"), "{text}");

        let bytes = raw(&entry_named(&doc, "demo/raw"), "payload");
        assert!(
            bytes.contains("\"encoding\":\"application/protobuf\",\"schema_hex\":\"fffe78\""),
            "{bytes}"
        );
        let arrived = crate::doc_revision::DOCUMENT_HISTORY
            .iter()
            .filter(|s| s.document == crate::doc_revision::FIELDS)
            .filter(|s| s.keys.contains(&"schema_hex"))
            .map(|s| s.revision)
            .min();
        assert_eq!(arrived, Some(67), "the key arrived with its revision");
    }

    /// Revision 82 — A PUBLISHER'S OWN ENCODING CHOOSES THE FORMAT WHERE NO
    /// RULE COVERS THE KEY. Under one encoding rule, an `application/json`
    /// sample is read into fields whose number leaf carries its typed value, and
    /// the decoding says the encoding chose it and names the encoding's schema;
    /// a `text/plain` sample is one string; a sample whose encoding names no
    /// built-in, and one that declared none, are covered by no rule. A key rule
    /// wins over the encoding rule whichever is declared first.
    #[test]
    fn a_declared_encoding_chooses_the_format_where_no_rule_covers_the_key() {
        use crate::payload::formats::FormatMap;
        use crate::payload::tests_support as build;
        let records = [
            build::push_with_encoding(
                "demo/json",
                Some((encoding_id("application/json"), Some("pkg.Reading"))),
                br#"{"t":21.5}"#,
            ),
            build::push_with_encoding("demo/text", Some((encoding_id("text/plain"), None)), b"hi"),
            build::push_with_encoding(
                "demo/raw",
                Some((encoding_id("application/octet-stream"), None)),
                b"\x01",
            ),
            build::push_with_encoding("demo/plain", None, b"xyz"),
        ];
        let (d, file, _) = one_frame_per_record(&records);

        let mut map = FormatMap::new();
        map.declare("**=encoding").expect("an encoding rule");
        let run = Declarations::new(&map);
        let doc = fields_json(&d, &file, None, Some(&run));
        for expected in [
            "\"payload_decode\":{\"state\":\"decoded\",\"keyexpr\":\"demo/json\",\
             \"matched_rule\":{\"index\":0,\"pattern\":\"**\"},\"typed\":true,\
             \"schema\":null,\"type_hash\":null,\"despite_encoding\":null,\"format\":\"json\"",
            "\"type\":\"number\",\"typed_value\":21.5,\"enum_number\":null}],\
             \"chosen_by\":\"encoding\",\"encoding_schema\":\"pkg.Reading\"}",
            "\"format\":\"text\",\"fields\":[{\"path\":\"$\",\"name\":null,\
             \"value\":\"text \\\"hi\\\"\"",
            "\"type\":\"string\",\"typed_value\":\"hi\",\"enum_number\":null}],\
             \"chosen_by\":\"encoding\",\"encoding_schema\":null}",
            "\"payload_decode\":{\"state\":\"no_rule\",\"keyexpr\":\"demo/raw\",\
             \"matched_rule\":null}",
            "\"payload_decode\":{\"state\":\"no_rule\",\"keyexpr\":\"demo/plain\",\
             \"matched_rule\":null}",
        ] {
            assert_eq!(doc.matches(expected).count(), 1, "{expected}\n{doc}");
        }

        for (rules, at) in [
            ("**=encoding\ndemo/json=json", 1),
            ("demo/json=json\n**=encoding", 0),
        ] {
            let mut map = FormatMap::new();
            map.declare_all(rules).expect("two rules");
            let run = Declarations::new(&map);
            let doc = fields_json(&d, &file, None, Some(&run));
            let ruled = alloc::format!(
                "\"keyexpr\":\"demo/json\",\"matched_rule\":{{\"index\":{at},\
                 \"pattern\":\"demo/json\"}}"
            );
            assert_eq!(doc.matches(ruled.as_str()).count(), 1, "{rules}\n{doc}");
            assert_eq!(
                doc.matches("\"chosen_by\":\"rule\",\"encoding_schema\":\"pkg.Reading\"}")
                    .count(),
                1,
                "{rules}\n{doc}"
            );
            assert_eq!(
                doc.matches("\"chosen_by\":\"encoding\",\"encoding_schema\":null}")
                    .count(),
                1,
                "the text sample is still chosen by its encoding: {rules}\n{doc}"
            );
        }
    }

    /// A row whose key does not resolve still names its payload.
    ///
    /// The case an editor opening a capture that began after the declarations is
    /// in: the key is `null` with its cause, and the bytes are exactly where
    /// they would have been. The summary needs the key to be nowhere.
    #[test]
    fn a_row_whose_key_does_not_resolve_still_names_its_payload() {
        let json = encoding_id("application/json");
        let record = crate::payload::tests_support::push_declaring_aliased(7, json, br#"{"a":1}"#);
        let (d, file, lengths) = one_frame_per_record(&[record]);
        let doc = fields_json(&d, &file, None, None);
        let entry = objects_holding(&doc, "keyexpr_id")
            .into_iter()
            .find(|entry| raw(entry, "message") == "\"Push\"")
            .unwrap_or_else(|| panic!("no Push entry: {doc}"));
        assert_eq!(raw(&entry, "keyexpr"), "null", "{entry:?}");
        assert_eq!(raw(&entry, "keyexpr_id"), "7", "{entry:?}");
        assert_eq!(
            raw(&entry, "payload"),
            alloc::format!(
                "{{\"start\":{},\"end\":{},\"encoding\":\"application/json\",\
                 \"shm_descriptor\":false,\"span_of\":\"payload\"}}",
                lengths[0] - 7,
                lengths[0]
            ),
            "{doc}"
        );
    }

    /// THE RULE A ROW NAMES IS THE RULE THE DIAGNOSIS NUMBERS, in either order of
    /// two overlapping rules.
    ///
    /// The consumer showed that two rules of one format gave byte-identical rows
    /// in both orders, so a row could not say which had won. Here the same
    /// capture is read under both orders and the row's `matched_rule` is joined
    /// to the line that installed it through `declarations_diagnose`'s
    /// `rule_index`, by equality and with no counting: the join an editor does
    /// to light up the winning line.
    #[test]
    fn the_rule_a_row_names_is_the_rule_the_diagnosis_numbers() {
        use crate::payload::formats::FormatMap;

        let protobuf = encoding_id("application/protobuf");
        let record = crate::payload::tests_support::push_declaring(
            "demo/robots/1/pose",
            protobuf,
            &[0x08, 0x01],
        );
        let (d, file, _) = one_frame_per_record(&[record]);
        let mut won: Vec<(String, String)> = Vec::new();
        for (text, winner) in [
            (
                "other/**=protobuf\ndemo/**=protobuf\ndemo/robots/1/pose=protobuf",
                "demo/**",
            ),
            (
                "other/**=protobuf\ndemo/robots/1/pose=protobuf\ndemo/**=protobuf",
                "demo/robots/1/pose",
            ),
        ] {
            let mut map = FormatMap::new();
            map.declare_all(text).expect("rules that install");
            let doc = fields_json(&d, &file, None, Some(&Declarations::new(&map)));
            let rows: Vec<_> = objects_holding(&doc, "index");
            assert_eq!(rows.len(), 1, "one decoded row names one rule: {doc}");
            let (index, pattern) = (raw(&rows[0], "index"), raw(&rows[0], "pattern"));
            assert_eq!(pattern, alloc::format!("\"{winner}\""), "{text}: {doc}");

            // The diagnosis numbers the same line the same way.
            let diagnosis = crate::diagnose_json::declarations_diagnose_json(text);
            let numbered: Vec<_> = objects_holding(&diagnosis, "rule_index")
                .into_iter()
                .map(|line| (raw(&line, "pattern"), raw(&line, "rule_index")))
                .collect();
            assert!(
                numbered.contains(&(pattern, index)),
                "{text}: the row names {pattern} as rule {index} and the diagnosis \
                 numbers {numbered:?}"
            );
            won.push((String::from(pattern), String::from(index)));
        }
        // The two orders name DIFFERENT winners, which is the whole of it.
        assert_ne!(won[0], won[1], "{won:?}");
    }

    /// A `Frame` that batches two messages gives each its own payload, range and
    /// encoding: the reason the summary is on the ENTRY and not on the row.
    ///
    /// A row-level summary would have to name one of the two, and the first with
    /// both a key and bytes is the pairing `keyexpr_and_payload` records as the
    /// defect. The second message's range is the last bytes of the frame and the
    /// first's ends where the second record begins.
    #[test]
    fn a_frame_that_batches_two_messages_gives_each_its_own_payload() {
        use crate::payload::tests_support as build;

        let json = encoding_id("application/json");
        let first = build::push_declaring("demo/a", json, br#"{"a":1}"#);
        let second = build::push_with_encoding("demo/b", None, b"zz");
        let mut batch = first.clone();
        batch.extend_from_slice(&second);
        let (d, file) = crate::datagram_tests::contiguous_record_dissection_with_file(&batch);
        let doc = fields_json(&d, &file, None, None);

        let frame = objects_holding(&doc, "keyexpr_id")
            .into_iter()
            .find(|entry| raw(entry, "message") == "\"Frame\"")
            .expect("the data frame's own entry");
        let end: usize = raw(&frame, "end").parse().expect("a number");
        let second_end = end;
        let first_end = end - second.len();
        assert_eq!(
            raw(&entry_named(&doc, "demo/a"), "payload"),
            alloc::format!(
                "{{\"start\":{},\"end\":{first_end},\"encoding\":\"application/json\",\
                 \"shm_descriptor\":false,\"span_of\":\"payload\"}}",
                first_end - 7
            ),
            "{doc}"
        );
        assert_eq!(
            raw(&entry_named(&doc, "demo/b"), "payload"),
            alloc::format!(
                "{{\"start\":{},\"end\":{second_end},\"encoding\":null,\
                 \"shm_descriptor\":false,\"span_of\":\"payload\"}}",
                second_end - 2
            ),
            "{doc}"
        );
        assert_eq!(raw(&frame, "payload"), "null", "{frame:?}");
    }

    /// EVERY entry of a capture with every plane writes `payload`, and exactly
    /// the network messages that carry a body write an object.
    ///
    /// The population is the shared every-plane capture, so this holds over
    /// declarations, interests, queries, replies and the handshake rows the
    /// builders above do not make. A transport message's entry is `null`.
    #[test]
    fn every_carried_entry_writes_a_payload_and_only_a_message_with_a_slot_fills_it() {
        let (d, file) =
            crate::census_json::fed_tests::every_plane_capture_with_file("demo/temp", None, true);
        let doc = fields_json(&d, &file, None, None);
        let network = [
            "Push",
            "Request",
            "Response",
            "ResponseFinal",
            "Interest",
            "Declare",
            "Oam",
        ];
        let entries = objects_holding(&doc, "keyexpr_id");
        let (mut filled, mut empty_network) = (0usize, 0usize);
        for entry in &entries {
            let message = raw(entry, "message").trim_matches('"');
            let payload = raw(entry, "payload");
            if !network.contains(&message) {
                assert_eq!(
                    payload, "null",
                    "a transport message names no payload: {entry:?}"
                );
            } else if payload == "null" {
                empty_network += 1;
            } else {
                filled += 1;
                assert!(payload.starts_with("{\"start\":"), "{entry:?}");
            }
        }
        // Both arms have a population, or the loop above passed over nothing.
        assert!(filled > 0, "no network message carried a payload: {doc}");
        assert!(
            empty_network > 0,
            "no network message was without one: {doc}"
        );
    }

    /// One network record per BODY the codecs can carry, with the message that
    /// carries it and the body name the `carried` entry is expected to give.
    ///
    /// The names are written here as literals, on purpose: they are the
    /// expectation, and the library's own vocabulary is what is graded against
    /// them. Every record is built by its own codec, as `network_census` is, so
    /// the population is the wire's and not a byte string somebody typed. The
    /// messages that have no body (`ResponseFinal`, an `Interest` with or
    /// without its restriction, an `Oam`) are in the list too, because the
    /// claim includes the `null`.
    ///
    /// Gated as its one caller is, which needs the reassembled-chain fixture too.
    fn body_population() -> Vec<(&'static str, Option<&'static str>, Vec<u8>)> {
        use crate::datagram_tests::{push, sender_space};
        use wz_codecs::lent::{
            Declare, DeclareVariant, Reply, ReplyVariant, Request, RequestVariant, Response,
            ResponseVariant,
        };
        use wz_codecs::wire_const::FLAG_N_N;

        let literal = |suffix: &'static str| sender_space(0, Some(suffix));
        let declare = |body: DeclareVariant<'static>| {
            Declare {
                body,
                ..Default::default()
            }
            .encode_to_vec()
        };
        let empty_put = || wz_codecs::lent::MsgPut {
            payload_len: Some(0).into(),
            extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                extensions: None,
                payload: wz_codecs::Bytes::try_from(&[] as &[u8]).unwrap(),
            },
            ..Default::default()
        };
        let request = |body: RequestVariant<'static>| {
            Request {
                header: Request::default().header | FLAG_N_N,
                rid: 1,
                keyexpr: literal("demo/request"),
                body,
                ..Default::default()
            }
            .encode_to_vec()
        };
        let response = |body: ResponseVariant<'static>| {
            Response {
                header: Response::default().header | FLAG_N_N,
                request_id: 1,
                keyexpr: literal("demo/response"),
                body,
                ..Default::default()
            }
            .encode_to_vec()
        };
        let reply = |body: ReplyVariant<'static>| {
            ResponseVariant::CodecZenohReply(Reply {
                body,
                ..Default::default()
            })
        };
        // The id and its key are arbitrary: only the BODY is graded, and a
        // declaration whose key does not resolve is a body all the same.
        let key = || sender_space(7, None);
        vec![
            ("Push", Some("put"), push(literal("demo/put"), b"v")),
            ("Push", Some("del"), push_del("demo/del")),
            (
                "Declare",
                Some("decl_kexpr"),
                declare(DeclareVariant::CodecZenohDeclKexpr(
                    wz_codecs::lent::DeclKexpr {
                        header: wz_session_core::wire_const::D_MID_KEXPR
                            | wz_session_core::wire_const::FLAG_D_N,
                        id: 7,
                        keyexpr: literal("demo/kexpr"),
                        extensions: Default::default(),
                    },
                )),
            ),
            (
                "Declare",
                Some("undecl_kexpr"),
                declare(DeclareVariant::CodecZenohUndeclKexpr(
                    wz_codecs::lent::UndeclKexpr {
                        id: 7,
                        ..Default::default()
                    },
                )),
            ),
            (
                "Declare",
                Some("decl_subscriber"),
                declare(DeclareVariant::CodecZenohDeclSubscriber(
                    wz_codecs::lent::DeclSubscriber {
                        id: 7,
                        keyexpr: key(),
                        ..Default::default()
                    },
                )),
            ),
            (
                "Declare",
                Some("undecl_subscriber"),
                declare(DeclareVariant::CodecZenohUndeclSubscriber(
                    wz_codecs::lent::UndeclSubscriber {
                        id: 7,
                        ..Default::default()
                    },
                )),
            ),
            (
                "Declare",
                Some("decl_queryable"),
                declare(DeclareVariant::CodecZenohDeclQueryable(
                    wz_codecs::lent::DeclQueryable {
                        id: 7,
                        keyexpr: key(),
                        ..Default::default()
                    },
                )),
            ),
            (
                "Declare",
                Some("undecl_queryable"),
                declare(DeclareVariant::CodecZenohUndeclQueryable(
                    wz_codecs::lent::UndeclQueryable {
                        id: 7,
                        ..Default::default()
                    },
                )),
            ),
            (
                "Declare",
                Some("decl_token"),
                declare(DeclareVariant::CodecZenohDeclToken(
                    wz_codecs::lent::DeclToken {
                        id: 7,
                        keyexpr: key(),
                        ..Default::default()
                    },
                )),
            ),
            (
                "Declare",
                Some("undecl_token"),
                declare(DeclareVariant::CodecZenohUndeclToken(
                    wz_codecs::lent::UndeclToken {
                        id: 7,
                        ..Default::default()
                    },
                )),
            ),
            (
                "Declare",
                Some("decl_final"),
                declare(DeclareVariant::CodecZenohDeclFinal(
                    wz_codecs::lent::DeclFinal::default(),
                )),
            ),
            (
                "Request",
                Some("query"),
                request(RequestVariant::CodecZenohQuery(
                    wz_codecs::lent::Query::default(),
                )),
            ),
            (
                "Request",
                Some("put"),
                request(RequestVariant::CodecZenohMsgPut(empty_put())),
            ),
            (
                "Response",
                Some("reply"),
                response(reply(ReplyVariant::CodecZenohMsgPut(empty_put()))),
            ),
            (
                "Response",
                Some("reply"),
                response(reply(ReplyVariant::CodecZenohMsgDel(
                    wz_codecs::lent::MsgDel::default(),
                ))),
            ),
            (
                "Response",
                Some("err"),
                response(ResponseVariant::CodecZenohErr(wz_codecs::lent::Err {
                    payload_len: 2,
                    payload: wz_codecs::Bytes::try_from(b"no" as &[u8]).unwrap(),
                    ..Default::default()
                })),
            ),
            (
                "ResponseFinal",
                None,
                wz_codecs::lent::ResponseFinal {
                    request_id: 1,
                    ..Default::default()
                }
                .encode_to_vec(),
            ),
            (
                "Interest",
                None,
                wz_codecs::lent::Interest {
                    interest_id: 1,
                    header_c_or_f: None,
                    ..Default::default()
                }
                .encode_to_vec(),
            ),
            (
                "Interest",
                None,
                wz_session_core::interest_build::build_interest_subscribers(
                    2,
                    true,
                    false,
                    0,
                    Some("demo/**"),
                )
                .expect("the production interest builder")
                .try_as_borrowed()
                .expect("re-borrow")
                .encode_to_vec(),
            ),
            ("Oam", None, wz_codecs::lent::Oam::default().encode_to_vec()),
        ]
    }

    /// `(message, body)` of every network-message `carried` entry of `doc`, in
    /// document order, `None` for a `null` body. Every entry must carry the key,
    /// and the entry of a TRANSPORT message is checked in passing: its body is
    /// `null`, whatever it carries.
    fn network_entries(doc: &str) -> Vec<(String, Option<String>)> {
        let network = [
            "Push",
            "Request",
            "Response",
            "ResponseFinal",
            "Interest",
            "Declare",
            "Oam",
        ];
        let mut out = Vec::new();
        for entry in objects_holding(doc, "keyexpr_id") {
            let message = raw(&entry, "message").trim_matches('"').to_string();
            let body = match raw(&entry, "body") {
                "null" => None,
                word => Some(word.trim_matches('"').to_string()),
            };
            if network.contains(&message.as_str()) {
                out.push((message, body));
            } else {
                assert_eq!(
                    body, None,
                    "a transport message names no body of its own: {entry:?}"
                );
            }
        }
        out
    }

    /// EVERY `carried` ENTRY NAMES THE BODY ITS MESSAGE CARRIES, PER ENTRY, IN
    /// BOTH LISTS.
    ///
    /// # What it was
    ///
    /// An entry named the outer message (`Push`, `Declare`, `Request`) and the
    /// body it carries (`put`, `decl_final`, `query`) was a branch of the tree
    /// only. A `Declare` whose body has no key (`decl_final`,
    /// `undecl_subscriber`) could not be told from any other `Declare` without
    /// walking the tree of the row it came from.
    ///
    /// # The population
    ///
    /// One record per body the codecs can carry (see [`body_population`]), in
    /// three arrangements: each in a frame of its own, all in ONE frame (so a
    /// single `Frame` has to give each of its items its own answer), and all in
    /// a fragment chain (so the second list, `above_transport.carried`, gives
    /// the same answers). The expectation is the same list each time.
    #[test]
    fn every_carried_entry_names_the_body_it_carries() {
        let population = body_population();
        let expected: Vec<(String, Option<String>)> = population
            .iter()
            .map(|(message, body, _)| (message.to_string(), body.map(str::to_string)))
            .collect();
        assert!(
            expected.iter().filter(|(_, body)| body.is_some()).count() == 16
                && expected.iter().filter(|(_, body)| body.is_none()).count() == 4,
            "the population must hold both the bodies and the bodiless messages: {expected:?}"
        );
        // The population reaches EVERY word of the vocabulary, or the equality
        // below would leave a word nobody built.
        let mut reached: Vec<&str> = population.iter().filter_map(|(_, body, _)| *body).collect();
        reached.sort_unstable();
        reached.dedup();
        let mut vocabulary = wz_session_core::dissect::BodyName::names();
        vocabulary.sort_unstable();
        assert_eq!(
            reached, vocabulary,
            "the fixtures must build every body the library can name"
        );
        let records: Vec<Vec<u8>> = population.into_iter().map(|(_, _, bytes)| bytes).collect();

        // One frame per record: every entry is the only item of its row.
        let (d, file, _) = one_frame_per_record(&records);
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(network_entries(&doc), expected, "one frame each: {doc}");

        // All of them in one frame: one row, many items, one answer EACH.
        let batch = records.concat();
        let (d, file) = crate::datagram_tests::contiguous_record_dissection_with_file(&batch);
        let doc = fields_json(&d, &file, None, None);
        assert_eq!(network_entries(&doc), expected, "one frame: {doc}");

        // The same records behind a fragment chain: the second list.
        let (d, file) = crate::datagram_tests::reassembled_record_dissection_with_file(&batch);
        let doc = fields_json(&d, &file, None, None);
        assert!(
            doc.contains("\"carried_state\":\"reassembled\""),
            "the chain must complete, or the second list is not the subject: {doc}"
        );
        assert_eq!(network_entries(&doc), expected, "a chain: {doc}");
    }

    /// The `mapping` of a key expression, and the half `a` of a flow: what the
    /// document says of each, graded against captures built here.
    mod mapping_and_direction {
        use super::*;
        use crate::datagram_tests::{frame_carrying, init_datagram, push, sender_space};
        use crate::node::tests::init_wire;
        use wz_codecs::lent::{Wireexpr, WireexprNonlocal, WireexprVariant};
        use wz_session_core::json5::{self, Json5Value};

        const LOW: [u8; 4] = [10, 0, 0, 1];
        const HIGH: [u8; 4] = [10, 0, 0, 2];
        const ZID_LOW: &[u8] = &[0xA1, 0xA1, 0xA1, 0xA1];
        const ZID_HIGH: &[u8] = &[0xB2, 0xB2, 0xB2, 0xB2];

        /// `M=0`: the id lives in the RECEIVER's space.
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

        /// A `DeclareKeyExpr` binding `id` to `scope` + `suffix`. The header
        /// carries N and nothing else: this message has no M bit to set.
        fn declare_kexpr(
            id: u64,
            scope: wz_session_core::wire_id::ExprId,
            suffix: &'static str,
        ) -> Vec<u8> {
            wz_codecs::lent::Declare {
                body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(
                    wz_codecs::lent::DeclKexpr {
                        header: wz_session_core::wire_const::D_MID_KEXPR
                            | wz_session_core::wire_const::FLAG_D_N,
                        id,
                        keyexpr: sender_space(scope, Some(suffix)),
                        extensions: Default::default(),
                    },
                ),
                ..Default::default()
            }
            .encode_to_vec()
        }

        /// One datagram: `from_low` says which end of the flow sent it.
        fn datagram(from_low: bool, message: &[u8]) -> Vec<u8> {
            if from_low {
                udp_packet(LOW, 43210, HIGH, 7447, message)
            } else {
                udp_packet(HIGH, 7447, LOW, 43210, message)
            }
        }

        /// A pcapng file of `packets`, 100 microseconds apart.
        fn file_of(packets: &[Vec<u8>]) -> Vec<u8> {
            let refs: Vec<(u32, u64, &[u8])> = packets
                .iter()
                .enumerate()
                .map(|(i, p)| (0u32, 1_000_000 + i as u64 * 100, p.as_slice()))
                .collect();
            crate::pcapng::write(&[(LINKTYPE_ETHERNET, 6)], &refs)
        }

        /// A session whose two sides both declare key expressions, then
        /// reference them, as records after the two Inits. THE SAME ID NUMBER
        /// IS BOUND ON BOTH SIDES, to different literals, which is what makes
        /// the `M` bit matter at all: a capture where only one side declares
        /// cannot tell the two spaces apart.
        ///
        /// Records, in capture order (the expectations below are indexed by
        /// this order):
        ///
        /// ```text
        ///  0 low   declare 5  = x/space
        ///  1 high  declare 5  = y/space
        ///  2 low   declare 20 = x/only            (high has no 20)
        ///  3 high  declare 21 = <20>/leaf         (scope 20: low's space only)
        ///  4 low   declare 30 = <5>/amb           (scope 5: both spaces, differing)
        ///  5 low   push <5>      M=1
        ///  6 low   push <5>      M=0
        ///  7 high  push <5>      M=1
        ///  8 high  push <5>      M=0
        ///  9 high  push <21>     M=1
        /// 10 low   push <30>     M=1
        /// 11 low   push <5>/n    M=1
        /// ```
        pub(super) fn two_sided_session() -> (Dissection, Vec<u8>) {
            session_of(&two_sided_records())
        }

        /// The records [`two_sided_session`] carries, so a test can extend them.
        fn two_sided_records() -> Vec<(bool, Vec<u8>)> {
            vec![
                (true, declare_kexpr(5, 0, "x/space")),
                (false, declare_kexpr(5, 0, "y/space")),
                (true, declare_kexpr(20, 0, "x/only")),
                (false, declare_kexpr(21, 20, "/leaf")),
                (true, declare_kexpr(30, 5, "/amb")),
                (true, push(sender_space(5, None), b"a")),
                (true, push(receiver_space(5, None), b"b")),
                (false, push(sender_space(5, None), b"c")),
                (false, push(receiver_space(5, None), b"d")),
                (false, push(sender_space(21, None), b"e")),
                (true, push(sender_space(30, None), b"f")),
                (true, push(sender_space(5, Some("/n")), b"g")),
            ]
        }

        /// The two Inits and then one Frame per record, `true` for the low end.
        fn session_of(records: &[(bool, Vec<u8>)]) -> (Dissection, Vec<u8>) {
            let mut packets: Vec<Vec<u8>> = vec![
                datagram(true, &init_wire(ZID_LOW)),
                datagram(false, &init_wire(ZID_HIGH)),
            ];
            for (from_low, record) in records {
                packets.push(datagram(*from_low, &frame_carrying(record)));
            }
            let capture = file_of(&packets);
            let d = Dissection::from_capture(&capture).expect("the capture reads");
            (d, capture)
        }

        fn parsed(doc: &str) -> Json5Value {
            json5::parse(doc).unwrap_or_else(|e| panic!("the document is not JSON: {e:?}\n{doc}"))
        }

        /// Every object of `v`, at any depth, whose `name` is `name`.
        fn nodes_named<'a>(v: &'a Json5Value, name: &str, out: &mut Vec<&'a Json5Value>) {
            match v {
                Json5Value::Object(entries) => {
                    if matches!(v.get("name"), Some(Json5Value::String(n)) if n == name) {
                        out.push(v);
                    }
                    for (_, child) in entries {
                        nodes_named(child, name, out);
                    }
                }
                Json5Value::Array(items) => {
                    for child in items {
                        nodes_named(child, name, out);
                    }
                }
                _ => {}
            }
        }

        /// The child of a walked `nested` node that is called `name`.
        fn child<'a>(node: &'a Json5Value, name: &str) -> Option<&'a Json5Value> {
            let Some(Json5Value::Array(items)) = node.get("fields") else {
                return None;
            };
            items
                .iter()
                .find(|c| matches!(c.get("name"), Some(Json5Value::String(n)) if n == name))
        }

        fn text_of(v: Option<&Json5Value>) -> Option<String> {
            match v {
                Some(Json5Value::String(s)) => Some(s.clone()),
                _ => None,
            }
        }

        /// `(message, keyexpr, keyexpr_cause)` of every `carried` entry that
        /// names a `Declare` or a `Push`, in document order. The Frame entries
        /// that wrap them name no key and are left out.
        fn carried_keys(doc: &str) -> Vec<(String, Option<String>, Option<String>)> {
            fn walk(v: &Json5Value, out: &mut Vec<(String, Option<String>, Option<String>)>) {
                match v {
                    Json5Value::Object(entries) => {
                        if let (Some(Json5Value::String(m)), Some(key)) =
                            (v.get("message"), v.get("keyexpr"))
                        {
                            if m == "Declare" || m == "Push" {
                                out.push((
                                    m.clone(),
                                    text_of(Some(key)),
                                    text_of(v.get("keyexpr_cause")),
                                ));
                            }
                        }
                        for (_, child) in entries {
                            walk(child, out);
                        }
                    }
                    Json5Value::Array(items) => {
                        for child in items {
                            walk(child, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            walk(&parsed(doc), &mut out);
            out
        }

        /// A DECLARED KEY EXPRESSION HAS NO `mapping` IN THE DOCUMENT, and the
        /// key expressions that do carry an M bit report it as the bit.
        ///
        /// The pushes alternate the bit and the senders, and the values
        /// recorded are the bits as written: `1`, `0`, `1`, `0`, then `1` for
        /// the three that follow. Before the repair the five declarations
        /// carried a `mapping` of `1` beside an `m` of `0`.
        #[test]
        fn the_document_reports_a_mapping_only_where_the_wire_carries_one() {
            let (d, capture) = two_sided_session();
            let doc = fields_json(&d, &capture, None, None);
            let root = parsed(&doc);

            let mut declarations = Vec::new();
            nodes_named(&root, "decl_kexpr", &mut declarations);
            assert_eq!(declarations.len(), 5, "five declarations were sent: {doc}");
            for declaration in declarations {
                let keyexpr = child(declaration, "keyexpr").expect("the declared key expression");
                assert!(
                    child(keyexpr, "mapping").is_none(),
                    "a DeclareKeyExpr has no M bit, so its key expression has no \
                     `mapping`: {keyexpr:?}"
                );
                assert!(child(keyexpr, "id").is_some(), "the scope id is walked");
            }

            let mut pushes = Vec::new();
            nodes_named(&root, "Push", &mut pushes);
            let mappings: Vec<String> = pushes
                .iter()
                .map(|push| {
                    let keyexpr = child(push, "keyexpr").expect("the push's key expression");
                    match child(keyexpr, "mapping").and_then(|m| m.get("value")) {
                        Some(Json5Value::Number(n)) => n.clone(),
                        other => panic!("a push carries its M bit as `mapping`: {other:?}"),
                    }
                })
                .collect();
            assert_eq!(
                mappings,
                ["1", "0", "1", "0", "1", "1", "1"],
                "the M bit of each of the seven pushes, in capture order"
            );
        }

        /// A KEY EXPRESSION IS RESOLVED THE SAME WAY BY THE ROW THAT DECLARES
        /// IT AND BY THE REFERENCES THAT FOLLOW, for a session where both
        /// sides declare ids.
        ///
        /// The pushes pin the M bit's effect: an `M=1` scope is the sender's
        /// table, an `M=0` scope the receiver's, and the same number `5` reads
        /// `x/space` or `y/space` accordingly, in both directions.
        ///
        /// The declarations pin the part that was wrong. A `DeclareKeyExpr`'s
        /// scope names a space the wire does not say, so the table binds it
        /// through `KeyexprSpaces::resolve_declared_parts`: out of whichever
        /// side knows the id, and not at all when both do under different
        /// literals. The row that CARRIES the declaration used to read the
        /// scope in the declarer's own table only, from the `mapping` of `1`
        /// the walker invented for it, so it disagreed with the binding in
        /// both directions: it named no key for record 3, whose scope only the
        /// other side holds, although push 9 then resolves through the id that
        /// declaration bound; and it named `x/space/amb` for record 4, a key
        /// the table refused to bind, so push 10 correctly finds nothing for
        /// the id the declaration was about.
        #[test]
        fn a_declaration_row_resolves_its_scope_the_way_the_table_binds_it() {
            let (d, capture) = two_sided_session();
            let doc = fields_json(&d, &capture, None, None);
            let keys = carried_keys(&doc);
            let got: Vec<(&str, Option<&str>)> = keys
                .iter()
                .map(|(m, k, _)| (m.as_str(), k.as_deref()))
                .collect();
            assert_eq!(
                got,
                [
                    ("Declare", Some("x/space")),
                    ("Declare", Some("y/space")),
                    ("Declare", Some("x/only")),
                    ("Declare", Some("x/only/leaf")),
                    ("Declare", None),
                    ("Push", Some("x/space")),
                    ("Push", Some("y/space")),
                    ("Push", Some("y/space")),
                    ("Push", Some("x/space")),
                    ("Push", Some("x/only/leaf")),
                    ("Push", None),
                    ("Push", Some("x/space/n")),
                ],
                "the key each record travelled under, in capture order: {doc}"
            );
            for (index, (message, key, cause)) in keys.iter().enumerate() {
                assert_eq!(
                    key.is_none(),
                    cause.is_some(),
                    "record {index} ({message}): a cause comes with exactly the \
                     keys that did not resolve"
                );
            }
            assert_eq!(
                keys[10].2.as_deref(),
                Some("no_declaration"),
                "nothing bound id 30, because its declaration was refused"
            );
        }

        /// The raw `(keyexpr_id, keyexpr_suffix, keyexpr_wire_id,
        /// keyexpr_wire_suffix, keyexpr_mapping)` of every `carried` entry
        /// that names a `Declare` or a `Push`, in document order, with
        /// `"<absent>"` for a key that is not there.
        fn wire_cells(doc: &str) -> Vec<[&str; 5]> {
            crate::doc_revision::object_scopes(doc)
                .into_iter()
                .filter(|scope| {
                    scope
                        .iter()
                        .any(|(k, v)| *k == "message" && (*v == "\"Declare\"" || *v == "\"Push\""))
                })
                .filter(|scope| scope.iter().any(|(k, _)| *k == "keyexpr_carriage"))
                .map(|scope| {
                    let get = |key: &str| {
                        scope
                            .iter()
                            .find(|(k, _)| *k == key)
                            .map_or("<absent>", |(_, v)| *v)
                    };
                    [
                        get("keyexpr_id"),
                        get("keyexpr_suffix"),
                        get("keyexpr_wire_id"),
                        get("keyexpr_wire_suffix"),
                        get("keyexpr_mapping"),
                    ]
                })
                .collect()
        }

        /// THE `WireExpr` AS WRITTEN IS ON EVERY ENTRY, RESOLVED OR NOT
        /// (revision 89), and the miss cells keep their meaning.
        ///
        /// `keyexpr_id` and `keyexpr_suffix` say what the tables did not
        /// answer, so a resolved `x/space` said nothing of the id `5` it was
        /// written as, or of whose table that `5` is: here the same number is
        /// `x/space` in one table and `y/space` in the other. The session is
        /// [`two_sided_session`]'s and one more push, `<5>/r` with `M=0`
        /// from the low end, so every combination is one record:
        ///
        /// * a whole key (the declarations at scope 0) writes no id and no
        ///   mapping, and the key itself as the wire suffix;
        /// * a declaration's scoped key has an id and a suffix and NO mapping,
        ///   because a `DeclareKeyExpr` header carries no `M` flag;
        /// * a resolved id alone and an id with a suffix, under `sender`
        ///   (`M=1`) and under `receiver` (`M=0`), write the id, the
        ///   suffix and the side, and `null` miss cells;
        /// * a miss writes the same id in both, and its mapping.
        #[test]
        fn the_wire_id_suffix_and_mapping_are_written_whether_the_key_resolved_or_not() {
            let mut records = two_sided_records();
            records.push((true, push(receiver_space(5, Some("/r")), b"h")));
            let (d, capture) = session_of(&records);
            let doc = fields_json(&d, &capture, None, None);
            let keys = carried_keys(&doc);
            assert_eq!(
                keys[12].1.as_deref(),
                Some("y/space/r"),
                "the added push resolves in the receiver's table: {doc}"
            );
            let sender = "\"sender\"";
            let receiver = "\"receiver\"";
            assert_eq!(
                wire_cells(&doc),
                [
                    ["null", "null", "null", "\"x/space\"", "null"],
                    ["null", "null", "null", "\"y/space\"", "null"],
                    ["null", "null", "null", "\"x/only\"", "null"],
                    ["null", "null", "20", "\"/leaf\"", "null"],
                    ["5", "\"/amb\"", "5", "\"/amb\"", "null"],
                    ["null", "null", "5", "null", sender],
                    ["null", "null", "5", "null", receiver],
                    ["null", "null", "5", "null", sender],
                    ["null", "null", "5", "null", receiver],
                    ["null", "null", "21", "null", sender],
                    ["30", "null", "30", "null", sender],
                    ["null", "null", "5", "\"/n\"", sender],
                    ["null", "null", "5", "\"/r\"", receiver],
                ],
                "the miss cells and the wire cells of each record, in capture \
                 order: {doc}"
            );
        }

        /// The three wire cells are on EVERY `carried` entry, `null` on an
        /// entry that references no key: the `Frame` entries that wrap the
        /// records here, and the transport messages of the handshake.
        #[test]
        fn an_entry_that_references_no_key_writes_the_wire_cells_null() {
            let (d, capture) = two_sided_session();
            let doc = fields_json(&d, &capture, None, None);
            let mut keyless = 0;
            for scope in crate::doc_revision::object_scopes(&doc) {
                let get = |key: &str| scope.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
                if get("keyexpr_carriage").is_none() {
                    continue;
                }
                for key in ["keyexpr_wire_id", "keyexpr_wire_suffix", "keyexpr_mapping"] {
                    assert!(get(key).is_some(), "an entry has no `{key}`: {scope:?}");
                }
                if get("keyexpr_carriage") == Some("null") {
                    keyless += 1;
                    for key in ["keyexpr_wire_id", "keyexpr_wire_suffix", "keyexpr_mapping"] {
                        assert_eq!(get(key), Some("null"), "{key} of {scope:?}");
                    }
                }
            }
            assert!(keyless > 0, "no entry without a key was written: {doc}");
        }

        /// One side's InitSyn then the other's InitAck, and one Push each way
        /// so that a selector, which judges records, has something to judge.
        fn handshake_and_pushes(client: ([u8; 4], u16), server: ([u8; 4], u16)) -> Vec<u8> {
            let from = |sender: ([u8; 4], u16), receiver: ([u8; 4], u16), message: &[u8]| {
                udp_packet(sender.0, sender.1, receiver.0, receiver.1, message)
            };
            file_of(&[
                from(client, server, &init_datagram(false, &[])),
                from(server, client, &init_datagram(true, &[])),
                from(
                    client,
                    server,
                    &frame_carrying(&push(sender_space(0, Some("c2s")), b"x")),
                ),
                from(
                    server,
                    client,
                    &frame_carrying(&push(sender_space(0, Some("s2c")), b"y")),
                ),
            ])
        }

        /// `(name, direction, selected)` of each message row of `doc`.
        fn direction_rows(doc: &str) -> Vec<(String, String, Option<String>)> {
            fn walk(v: &Json5Value, out: &mut Vec<(String, String, Option<String>)>) {
                match v {
                    Json5Value::Object(entries) => {
                        if let (
                            Some(Json5Value::String(name)),
                            Some(Json5Value::String(direction)),
                            Some(_),
                        ) = (v.get("name"), v.get("direction"), v.get("offset_space"))
                        {
                            out.push((name.clone(), direction.clone(), text_of(v.get("selected"))));
                        }
                        for (_, child) in entries {
                            walk(child, out);
                        }
                    }
                    Json5Value::Array(items) => {
                        for child in items {
                            walk(child, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            walk(&parsed(doc), &mut out);
            out
        }

        /// The first flow object of `v`: the one holding `low` and `high`.
        fn first_flow(v: &Json5Value) -> Option<&Json5Value> {
            match v {
                Json5Value::Object(entries) => {
                    if v.get("low").is_some() && v.get("high").is_some() {
                        return Some(v);
                    }
                    entries.iter().find_map(|(_, c)| first_flow(c))
                }
                Json5Value::Array(items) => items.iter().find_map(first_flow),
                _ => None,
            }
        }

        /// `(addr, port)` of the first flow's `low` and `high` endpoints.
        fn flow_ends(doc: &str) -> [(String, String); 2] {
            let root = parsed(doc);
            let flow = first_flow(&root).expect("the document names a flow");
            let end = |which: &str| {
                let scalar = |key: &str| match flow.get(&alloc::format!("{which}/{key}")) {
                    Some(Json5Value::String(s)) => s.clone(),
                    Some(Json5Value::Number(n)) => n.clone(),
                    other => panic!("{which}.{key} is not a scalar: {other:?}"),
                };
                (scalar("addr"), scalar("port"))
            };
            [end("low"), end("high")]
        }

        fn endpoint_text(addr: [u8; 4], port: u16) -> (String, String) {
            (
                alloc::format!("{}.{}.{}.{}", addr[0], addr[1], addr[2], addr[3]),
                port.to_string(),
            )
        }

        /// DIRECTION `a` IS THE HALF THAT TRAVELS FROM `flow.low` TO
        /// `flow.high`, AND NOT THE INITIATOR'S.
        ///
        /// The endpoints are ordered by address and then by port
        /// (`FlowKey::new`), the same for every packet of a connection, so the
        /// direction is known from the first one and never depends on who
        /// dialled. The four rows differ in which end of the connection sorts
        /// lower: the acceptor on the lower port of one address (the shape of a
        /// router on `7447` and a client on an ephemeral port, which makes `a`
        /// the ACCEPTOR's half), the client on the lower port, and then two
        /// where the ADDRESS decides against the port. `dir == a` selects the
        /// same half.
        #[test]
        fn direction_a_is_the_half_from_the_lower_endpoint_whoever_dialled() {
            type Endpoint = ([u8; 4], u16);
            // (client, server, is the client the lower endpoint?)
            let cases: [(Endpoint, Endpoint, bool); 4] = [
                (([10, 0, 0, 2], 50000), ([10, 0, 0, 2], 7447), false),
                (([10, 0, 0, 2], 5000), ([10, 0, 0, 2], 7447), true),
                (([10, 0, 0, 1], 50000), ([10, 0, 0, 9], 7447), true),
                (([10, 0, 0, 9], 50000), ([10, 0, 0, 1], 7447), false),
            ];
            for (client, server, client_is_low) in cases {
                let label = alloc::format!("client {client:?}, server {server:?}");
                let capture = handshake_and_pushes(client, server);
                let d = Dissection::from_capture(&capture).expect("the capture reads");
                let doc = fields_json(&d, &capture, None, None);

                let [low, high] = flow_ends(&doc);
                let (c, s) = (
                    endpoint_text(client.0, client.1),
                    endpoint_text(server.0, server.1),
                );
                assert_eq!(
                    (&low, &high),
                    if client_is_low { (&c, &s) } else { (&s, &c) },
                    "{label}: the lower endpoint, by address and then port"
                );

                // Rows are InitSyn, InitAck, then the two pushes' Frames.
                let rows = direction_rows(&doc);
                let words: Vec<(&str, &str)> = rows
                    .iter()
                    .map(|(n, dir, _)| (n.as_str(), dir.as_str()))
                    .collect();
                let (client_half, server_half) = if client_is_low {
                    ("a", "b")
                } else {
                    ("b", "a")
                };
                assert_eq!(
                    words,
                    [
                        ("Init", client_half),
                        ("Init", server_half),
                        ("Frame", client_half),
                        ("Frame", server_half),
                    ],
                    "{label}: the InitSyn is the client's and the InitAck the server's, \
                     and each row's half is the direction of its sender: {doc}"
                );

                // The selector's word agrees with the row's: `dir == a` picks
                // the rows of that half, and judges the two records only.
                let filter = crate::filter::Filter::parse("dir == a").expect("parses");
                let judged = fields_json_where(&d, &capture, None, None, &filter);
                let verdicts: Vec<(String, Option<String>)> = direction_rows(&judged)
                    .into_iter()
                    .filter(|(name, _, _)| name == "Frame")
                    .map(|(_, dir, selected)| (dir, selected))
                    .collect();
                let yes_no = |yes: bool| Some(if yes { "yes" } else { "no" }.to_string());
                assert_eq!(
                    verdicts,
                    [
                        (client_half.to_string(), yes_no(client_is_low)),
                        (server_half.to_string(), yes_no(!client_is_low)),
                    ],
                    "{label}: `dir == a` over the two pushes: {judged}"
                );
            }
        }

        /// THE SAME HOLDS ON A TCP STREAM, where the flow is built from
        /// segments rather than datagrams.
        ///
        /// `tcp_stream_capture` fixes the endpoints (its low end is the
        /// `10.0.0.1:1111` side) and takes the sender of each message, so the
        /// two runs differ only in which END speaks the InitSyn. In the first
        /// the low end dials and `a` is the initiator's half; in the second the
        /// high end dials and `a` is the acceptor's, which is the case the
        /// word "initiator" got wrong.
        #[test]
        fn direction_a_on_a_tcp_stream_is_also_the_lower_endpoints() {
            for dialler_is_low in [true, false] {
                let (d, file) = tcp_stream_capture(&[
                    (dialler_is_low, init_datagram(false, &[])),
                    (!dialler_is_low, init_datagram(true, &[])),
                ]);
                let doc = fields_json(&d, &file, None, None);
                let words: Vec<(String, String)> = direction_rows(&doc)
                    .into_iter()
                    .map(|(n, dir, _)| (n, dir))
                    .collect();
                let (syn_half, ack_half) = if dialler_is_low {
                    ("a", "b")
                } else {
                    ("b", "a")
                };
                assert_eq!(
                    words,
                    [
                        ("Init".to_string(), syn_half.to_string()),
                        ("Init".to_string(), ack_half.to_string()),
                    ],
                    "the InitSyn came from the {} end: {doc}",
                    if dialler_is_low { "low" } else { "high" }
                );
            }
        }
    }
}
