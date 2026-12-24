// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y851 (§1.1f) — the ANALYSIS planes as ONE self-describing document.
//!
//! ⚠ R2180 — THE CARDINAL IS GONE FROM THIS LINE ON PURPOSE, and from the two
//! paragraphs below it. It read "the four ANALYSIS planes" and was true when
//! R311y851 wrote it; R311y869 added the interest plane and left every sentence
//! that counted them. R2176 struck a cardinal in `doc_revision` for this exact
//! reason one axis over — a number written beside the list it counts is a
//! second copy with nothing joining it to the first — and open-debt item 554
//! is the bill for the same defect here. The DECLARATION is the count:
//! `doc_revision::CENSUS_R5_PLANES`, which the document itself carries and
//! which `the_declared_planes_are_the_planes_the_document_emits` derives from
//! an emitted census rather than reading back.
//!
//! ## The gap this closes, and it is a gap between SURFACES rather than in a
//! plane
//!
//! wz exports its dissection through two consumption surfaces, and they carry
#![cfg_attr(
    feature = "network-codecs",
    doc = "different halves of it. [`crate::agg`], [`crate::exchange`], [`crate::node`]"
)]
#![cfg_attr(
    not(feature = "network-codecs"),
    doc = "different halves of it. [`crate::agg`], `exchange` (with `network-codecs`), \
           [`crate::node`]"
)]
//! and [`crate::payload`] were reachable ONLY from `wz-analyze`, the command
//! line — a person at a terminal. `wz-capi-dissect`, the C ABI a framework
//! links, could reach a per-flow frame count and the health counters and
//! nothing else: the four NAMED ABOVE were compiled into its dependency graph
//! (this crate is its dependency) and had no symbol. Four is what there were
//! THEN — `crate::interest` joined at R311y869 — and the cardinal is kept here
//! only because this paragraph is an account of R311y851 and names its own
//! four. Nowhere below does it describe today.
//!
//! That is the same class as an atom compiled into a preset with no flag to
//! reach it — the capability is built in and the consumer cannot call it — and the
//! reason it went unmeasured is that nothing compares the two surfaces.
//!
//! ## Why the emit lives HERE and not in either consumer
//!
//! Beside the types, because a plane's serialization is the plane's own
//! business and because two consumers each rendering their own view of the same
//! table is how the two surfaces came to disagree in the first place. A
//! consumer added later reaches one document rather than reimplementing four.
//!
//! Hand-rolled rather than derived: this crate's manifest commits to ZERO
//! third-party dependencies, and `wz-capi-dissect` commits to not forcing a
//! JSON dependency on a caller that only wants a decode out of the library.
//! Strings are escaped through [`wz_session_core::json::escape_into`], the
//! workspace's one escaper — a keyexpr and a locator both come off the wire, so
//! escaping is correctness and not tidiness.
//!
//! ## `null` is a different answer from an empty plane
//!
//! Some of the planes below need the network codecs to have any record to
//! correlate at all, and this crate can be built without them. In that build
//! their keys are emitted as `null` rather than omitted or emitted as an empty
//! table: `exchange`'s own doc states the rule this follows — a plane that
//! cannot be fed is ABSENT rather than empty — and a consumer that saw
//! `{"rows":[]}` would read "this capture had no queries" off a build that
//! could not have seen one.
//!
//! WHICH keys those are is not said here, and that is the repair rather than an
//! omission. This paragraph used to name two of them and call them "the two
//! keys" while three were emitted that way, which is open-debt item 554's own
//! evidence: a list kept in prose is a copy, and this one was stale for as long
//! as the third had existed. The document says it instead — `document.planes`
//! — and the emitters below are gated on the same feature the plane list is
//! checked against.
//!
//! ⚠ `exchanges_json` and the emitters beside it are written as CODE SPANS and
//! NOT as intra-doc links. Written as links they came back unresolved from
//! `cargo doc` even in the build where the items exist, and Layer C1bz counted
//! them; the mechanism is not established here and is deliberately not guessed
//! at in a comment. What is established is the measurement.
//!
//! ## The shape is NOT frozen
//!
//! Keys are this crate's own names and may gain siblings as planes gain
//! columns. Read by name and tolerate unknown keys; that is the same
//! forward-compatibility contract `wz_dissect.h` states, and the reason both
//! surfaces hand back a document instead of a struct.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;

use wz_session_core::doc_out::{DocOut, JsonOut};
use wz_session_core::json::{escape_into, u64_into};
use wz_session_core::passive::Direction;

use crate::agg::{
    KeyexprAggregate, KeyexprCounts, KeyexprSubtree, ThroughputGaps, ThroughputTable,
    UnmeasuredPayloads,
};
use crate::node::NodeCensus;

/// Every plane this crate computes over `d`, as one JSON object.
///
/// Each plane is a SEPARATE walk of every frame — the same cost the command
/// line's `--census` pays and for the same reason: the planes are independent
/// folds and none of them is cheap enough to build unasked.
pub fn census_json(d: &crate::Dissection) -> String {
    census_json_where(d, &crate::filter::Filter::any())
}

/// R311y854 — the same census, narrowed to the records `filter` matches.
///
/// # Two planes are NOT narrowed, and the document says so
///
/// [`crate::node`] and `interest` have no `_where` entry point, so they are
/// built whole here. That is not an omission this function could quietly fix —
/// neither a node nor a declaration is a record the selector's terms (`key`,
/// `kind`, `bytes`, `delay`, …) describe — and it is the same choice the
/// command line makes. What would be a defect is leaving a consumer to infer
/// it: each plane carries `narrowed_by_selector`, so "this table was filtered"
/// is read off the document rather than assumed from the call.
///
/// ⚠ R2180 — this heading read "The node plane is NOT narrowed" over "Three of
/// the four planes take a selector", and BOTH halves had gone stale: R311y869
/// added a fifth plane and a second unnarrowed one, and said so in this
/// function's body while its doc kept counting. `interest` is a code span and
/// not a link on this module's own measured rule — the gated modules come back
/// unresolved from `cargo doc` and Layer C1bz counts them.
///
/// # WHICH top-level keys are planes, and why that needed saying
///
/// R2180 (open-debt item 554). The sentence above put `narrowed_by_selector` to
/// a second use it could not carry: a consumer read it as the MARK OF A PLANE,
/// so a top-level object holding it was one. That works for every plane this
/// build can feed and fails for the rest — a plane with no decoder behind it is
/// emitted as `null`, and a `null` holds no keys at all. The consumer was
/// therefore reading "a top-level `null` is an absent plane", which was true of
/// this library and was promised by nothing.
///
/// So the envelope carries `planes`: the top-level keys that ARE planes, from
/// `doc_revision::DocumentShape::planes`, travelling with the document rather
/// than answerable only by a second door. A key in that list and `null` is an
/// absent plane; a key not in it is not a plane, whatever its value.
///
/// Each narrowed plane also carries its `selection` — matched / rejected /
/// UNDECIDED. The third is the one that matters and the reason it is emitted
/// beside the rows rather than derived: a keyexpr whose declaration went past
/// before the tap started cannot be judged against `key == demo/**`, and
/// counting it as a non-match would make a short total look whole.
///
/// # A `row` term reads the places the documents give the rows
///
/// A census writes no rows, but every record it judges is a row of the field
/// and selection documents, and a `row` term compares the place the selection
/// document writes it at. The selector is read against those places before any
/// plane judges a record ([`crate::filter::Filter::rows_numbered_by`]), so a
/// `row` term is decided here as it is there; a row of a list no document
/// writes has no place and stays undecided.
///
/// # A `zid` prefix that begins more than one node
///
/// A `zid` term may be written as a prefix of eight digits or more, and which
/// node it names is a fact about THIS capture: [`crate::filter`] has the rules.
/// A prefix that begins two or more of the nodes the capture names has no
/// meaning in it, so the selector judges nothing. Every plane that narrows
/// counts its records `undecided`, and the document carries
/// `ambiguous_zid_prefixes` beside them: one object per ambiguous term, with its
/// byte span in the selector, the prefix typed and the candidate zids in the
/// spelling `nodes` prints. The key is ABSENT for a selector that was judged.
pub fn census_json_where(d: &crate::Dissection, filter: &crate::filter::Filter) -> String {
    // Round 2016 (item 268) — built ONCE and lent to every plane that reads it.
    // The interest plane names the zid that declared each row, and a second
    // census built for that would be a second answer to "who is in this
    // capture". The session grouping is derived from it once as well: every
    // plane below is a fold against it, and each used to rebuild the census to
    // get it.
    let nodes = crate::node::nodes(d);
    let grouping = crate::node::SessionGrouping::of(&nodes);
    let read = read_against_the_rows(d, filter);
    let throughput = crate::agg::aggregate_grouped(d, &read, &grouping);
    census_document(
        d,
        filter,
        CensusPlanes {
            // Every plane here is a fold over what the capture holds, so what
            // was observed is what is held.
            observed: crate::ordered_fold::Observed::of(&d.message_frames_in_capture_order()),
            #[cfg(feature = "network-codecs")]
            exchanges: crate::exchange::exchanges_grouped(d, &read, &grouping),
            #[cfg(feature = "network-codecs")]
            payloads: crate::payload::payloads_grouped(d, &read, &grouping),
            #[cfg(feature = "network-codecs")]
            interests: crate::interest::interests_grouped(d, &grouping),
            throughput,
            nodes,
        },
    )
}

/// [`census_json_where`], with the planes that are folds over the messages kept
/// in `memory` between calls, so a census drawn again after a few more packets
/// folds the packets that arrived and not the whole capture.
///
/// THE DOCUMENT IS THE SAME ONE. Each plane is the fold `census_json_where`
/// runs, continued instead of restarted (see [`crate::CensusMemory`] for when it
/// may continue and what it does when it may not), and the document is
/// assembled by the same function from the same planes, so for any capture and
/// any selector the two return the same bytes; a test holds that at every step
/// of a growing capture. `memory` keeps the planes of each selector it has been
/// asked under, up to [`crate::CensusMemory::selector_memories`], one by default:
/// asked under a selector it has no planes for, it begins that selector's, and
/// with one memory that gives up the previous selector's. A selector with a
/// `row` term keeps its planes while the rows the term picks stay where they
/// were, and begins them again when a row was placed before one of them, which
/// moves its place: the planes judged every record they hold by the old places.
///
/// The node census is kept the same way ([`crate::node::NodeMemory`]): it is
/// what the grouping, and so the validity of every other plane's fold, is derived
/// from, so it has to be current before any of them. It continues across a
/// message that names a node: each list is kept apart and the lists are joined
/// at every call, so a handshake re-credits its flow's bytes and numbers a late
/// list's nodes before later ones without folding a message again. Each
/// scouting list is folded once as it grows, and what it named is applied over a
/// copy at every call. The planes go on across a later session's handshake
/// where the grouping only gives a session to lists whose folded messages carry
/// no network message and the selector reads no zid.
///
/// A memory whose census is over its HISTORY (`CensusMemory::over_history`, a
/// live handle's) goes on across a front trim instead of beginning again, so
/// its document is the census of every message folded since the planes began:
/// the one the whole-capture door writes over a capture that kept all of them,
/// with `observed.trimmed` counting the ones this capture no longer holds and
/// `dropped_by_limits` this capture's own.
pub fn census_json_where_resumable(
    d: &crate::Dissection,
    filter: &crate::filter::Filter,
    memory: &mut crate::CensusMemory,
) -> String {
    census_json_where_resumable_progress(d, filter, memory, None)
        .expect("a walk nobody can stop runs to its end")
}

/// [`census_json_where_resumable`], reporting how far each plane's fold has got to
/// `progress` and stopping when it says to: the answer is then `None`, and the
/// plane that was being folded is dropped from `memory` so the next call begins it
/// again (see [`crate::progress`]). The planes that finished before the stop keep
/// what they folded.
///
/// The node census, which every plane's fold is valid against, is brought up first
/// and is not reported on: it is the part of a census that costs little once a
/// memory holds it.
pub fn census_json_where_resumable_progress(
    d: &crate::Dissection,
    filter: &crate::filter::Filter,
    memory: &mut crate::CensusMemory,
    progress: Option<&crate::Progress<'_>>,
) -> Option<String> {
    memory.for_filter(filter, read_against_the_rows(d, filter));
    let (nodes, folded, observed) = memory.census(d, progress)?;
    let document = census_document(
        d,
        filter,
        CensusPlanes {
            observed,
            #[cfg(feature = "network-codecs")]
            exchanges: folded.exchanges.table(),
            #[cfg(feature = "network-codecs")]
            payloads: folded.payloads.census(),
            #[cfg(feature = "network-codecs")]
            interests: folded.interests.census(),
            throughput: folded.keyexprs.table(),
            nodes,
        },
    );
    if let Some(p) = progress {
        p.finish();
    }
    Some(document)
}

/// `filter` with its `row` terms read against the places the documents give
/// the rows of `d` ([`crate::filter::Filter::rows_numbered_by`]), once and
/// before any plane judges a record, as the field and selection doors read
/// them: a census writes no rows of its own, and the place a `row` term
/// compares is the one the selection document writes the row at.
///
/// A build without `dissect` has no document that places a row, so its `row`
/// terms stay as written and judge every row undecided. `flow` terms are not
/// read here: a census is handed no numbering of the lists but their positions.
#[cfg(feature = "dissect")]
fn read_against_the_rows(
    d: &crate::Dissection,
    filter: &crate::filter::Filter,
) -> crate::filter::Filter {
    crate::fields_json::read_against_the_documents(d, filter, None)
}

/// See the `dissect` build's twin: no document places a row here.
#[cfg(not(feature = "dissect"))]
fn read_against_the_rows(
    _d: &crate::Dissection,
    filter: &crate::filter::Filter,
) -> crate::filter::Filter {
    filter.clone()
}

/// The planes of a census document, however they were made.
struct CensusPlanes {
    /// What the planes have folded since they began.
    observed: crate::ordered_fold::Observed,
    throughput: ThroughputTable,
    nodes: NodeCensus,
    #[cfg(feature = "network-codecs")]
    exchanges: crate::exchange::ExchangeTable,
    #[cfg(feature = "network-codecs")]
    payloads: crate::payload::PayloadCensus,
    #[cfg(feature = "network-codecs")]
    interests: crate::interest::InterestCensus,
}

/// The census document over planes already computed: the one assembler both
/// entry points above call, so they cannot write two documents.
fn census_document(
    d: &crate::Dissection,
    filter: &crate::filter::Filter,
    planes: CensusPlanes,
) -> String {
    // R2100 (open-debt item 509) — the document's OWN revision, first key, so
    // a consumer reads it without walking the body. Until this round a key
    // rename here was a break that nothing in the document could express: the
    // ABI revision is defined not to move for a JSON change, and the JSON
    // carried no revision.
    let mut out = String::from("{");
    crate::doc_revision::envelope_into(crate::doc_revision::CENSUS, &mut out);
    observed_into(d, planes.observed, &mut out);
    out.push_str(",\"keyexprs\":");
    out.push_str(&keyexprs_json(&planes.throughput));
    let nodes = &planes.nodes;
    out.push_str(",\"nodes\":");
    out.push_str(&nodes_json(nodes));
    out.push_str(",\"exchanges\":");
    #[cfg(feature = "network-codecs")]
    out.push_str(&exchanges_json(&planes.exchanges));
    // A plane that cannot be fed is absent, not empty — see the module doc.
    #[cfg(not(feature = "network-codecs"))]
    out.push_str("null");
    out.push_str(",\"payloads\":");
    #[cfg(feature = "network-codecs")]
    out.push_str(&payloads_json(&planes.payloads));
    #[cfg(not(feature = "network-codecs"))]
    out.push_str("null");
    // R311y869 — the INTEREST plane, and the SECOND one the selector does not
    // narrow. A declaration is not a record the selector's terms describe, on
    // exactly the argument the node plane above makes; the coverage it is
    // joined against IS narrowed, which is why the plane emits its own
    // `narrowed_by_selector: false` rather than borrowing the keyexpr plane's.
    out.push_str(",\"interests\":");
    #[cfg(feature = "network-codecs")]
    out.push_str(&interests_json(
        &planes.interests,
        &planes.throughput,
        nodes,
    ));
    #[cfg(not(feature = "network-codecs"))]
    out.push_str("null");
    // WHY every narrowed plane above counts its records undecided, when it
    // does: a `zid` prefix of the selector began more than one of the zids THIS
    // capture names. Read against the same node census the planes took their
    // grouping from, so the report and the planes cannot disagree about which
    // zids the capture holds. The key is absent for a selector that was judged.
    push_selector_ambiguities(filter, nodes, &mut out);
    // R311y885 — WHAT THE WALK UNDER THESE PLANES LOST, so a bounded census is
    // not silent about its bound.
    //
    // Every plane above is a fold over ONE `Dissection`, and that dissection
    // may have been built under `DissectionLimits`: a flow evicted by
    // `max_flows_per_table` takes its keyexprs, its samples and its queries out
    // of these tables with it. Without this group the document is short and
    // says nothing about why — indistinguishable from a quiet network, which is
    // the reading that makes a capped tap dangerous rather than merely partial.
    //
    // It is the SAME rendering `health_json` embeds (`report::dropped_by_limits_json`),
    // not a second one, so the two documents cannot drift.
    out.push_str(",\"dropped_by_limits\":");
    out.push_str(&crate::report::dropped_by_limits_json(d));
    out.push('}');
    out
}

/// The `observed` key: the transport messages the planes have folded since they
/// began, how many of those the lists no longer hold, and the `interval` the
/// first and the last of them stand at (`null` when none was folded).
///
/// Every message the lists hold has been folded once the planes are brought up
/// to the capture, so the ones folded and no longer held are the difference.
/// `trimmed` is 0 for a census of what the capture holds, which every census
/// over a capture is; a census that went on across trims (a live handle's)
/// counts there the messages it still counts and a ceiling has taken, and a
/// reader who wants only what is held reads that as the part of the planes that
/// is history.
///
/// `unobserved` is the messages the lists produced since the planes began that a
/// front trim took before any call folded them: a hole in a census that goes on
/// across trims, which opens when it is asked less often than a list turns over.
/// It is 0 for a census of what the capture holds, and for a caller that asks
/// before a ceiling takes what arrived.
///
/// The interval is written in the shape of a keyexpr row's `anchor_intervals`
/// entry, its space named beside it as every anchor's is. Its space is the
/// capture PACKET on every link: the walk the planes fold in resolves a stream
/// message to the packet that carried it, so the pair is never a byte offset,
/// whatever the anchors of the planes beside it are.
fn observed_into(d: &crate::Dissection, observed: crate::ordered_fold::Observed, out: &mut String) {
    let held: u64 = d
        .message_lists_with_origin()
        .map(|(_, _, list)| list.len() as u64)
        .sum();
    out.push_str(",\"observed\":{\"messages\":");
    u64_into(observed.messages, out);
    out.push_str(",\"trimmed\":");
    u64_into(observed.messages.saturating_sub(held), out);
    out.push_str(",\"unobserved\":");
    u64_into(observed.unobserved, out);
    match observed.packets {
        Some((first, last)) => {
            let _ = write!(
                out,
                ",\"interval\":{{\"offset_space\":\"{}\",\"first\":{first},\"last\":{last}}}}}",
                crate::AnchorSpace::PacketIndex.name()
            );
        }
        None => out.push_str(",\"interval\":null}"),
    }
}

/// The `ambiguous_zid_prefixes` key for `filter` over the capture `nodes` was
/// read from, or nothing.
///
/// A `zid` term written as a prefix is judged against the zids the capture
/// names, and a prefix that begins two or more of them judges nothing; the
/// document says so beside the planes it left undecided, in the shape the
/// selection document uses ([`crate::filter::push_ambiguous_zid_prefixes`] is
/// the one writer of both).
fn push_selector_ambiguities(filter: &crate::filter::Filter, nodes: &NodeCensus, out: &mut String) {
    let grouping = crate::node::SessionGrouping::of(nodes);
    let resolved = filter.resolved_against(grouping.named_zids());
    crate::filter::push_ambiguous_zid_prefixes(resolved.ambiguities(), out);
}

/// The INTEREST plane: who declared what, and what their declarations cover.
///
/// Takes the throughput table rather than building one, so the document's
/// coverage is joined against the SAME rows its `keyexprs` object reports. A
/// second aggregation here would be a second answer to "what traffic was
/// there", and the two could differ by a selector.
#[cfg(feature = "network-codecs")]
pub fn interests_json(
    c: &crate::interest::InterestCensus,
    t: &ThroughputTable,
    // Round 2016 (item 268) — the node plane, so a declaration can name WHO
    // made it. A parameter and not a second census built here: this document
    // already renders `nodes` from one the caller composed, and building a
    // second would let the two disagree about how many nodes the capture held.
    nodes: &NodeCensus,
) -> String {
    let coverage = c.coverage(t);
    let mut out = String::from("{\"declarations\":[");
    for (i, d) in c.interests().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"kind\":\"{}\",\"declarer\":\"{}\",\"declarer_zid\":",
            d.kind.name(),
            dir_name(d.declarer),
        );
        // Item 268 — NULL for a flow whose handshake this capture missed, on
        // this document's rule that an empty string is a value. See
        // `NodeCensus::zid_on` for why a guess is worse than a null here.
        match nodes.zid_on(&d.flow, d.declarer) {
            Some(zid) => push_zid(zid, &mut out),
            None => out.push_str("null"),
        }
        // Every id in this document is a `u64` read off the wire, so it goes
        // through the shared integer door: a number while exact, a string past
        // 2^53 - 1 (see `wz_session_core::json::u64_into`).
        out.push_str(",\"id\":");
        u64_into(d.id, &mut out);
        out.push_str(",\"keyexpr\":");
        match &d.keyexpr {
            Some(k) => escape_into(k, &mut out),
            // Not an empty string: a declaration this reader could not name is
            // a finding, and `""` is a keyexpr.
            None => out.push_str("null"),
        }
        out.push_str(",\"unresolved\":");
        match d.unresolved {
            Some((space, id)) => {
                let _ = write!(out, "{{\"space\":\"{}\",\"id\":", dir_name(space));
                u64_into(id, &mut out);
                out.push('}');
            }
            None => out.push_str("null"),
        }
        // R311y919 (item 452) — the SPACE before the numbers, in the field
        // layer's own vocabulary (`AnchorSpace::name`). A reader handed
        // `declared_at: 9` cannot tell a ninth packet from a ninth byte, and
        // this plane's numbers are compared against the traffic rows' by
        // anyone answering "what did this declaration actually cover".
        let _ = write!(
            out,
            ",\"offset_space\":\"{}\",\"declared_at\":{},\"withdrawn_at\":",
            d.anchors.name(),
            d.declared_at
        );
        match d.withdrawn_at {
            Some(at) => {
                let _ = write!(out, "{at}");
            }
            // `null` and not the declaration's own anchor: an interest still
            // open at the end of the capture has no closing coordinate, and a
            // number there would read as one.
            None => out.push_str("null"),
        }
        // R311y870 — WHAT ASKED FOR IT. `null` is the contract state
        // UNSOLICITED and not a missing field; id 0 is a legal interest id, so
        // a zero here would be indistinguishable from one.
        out.push_str(",\"solicited_by\":");
        match d.solicited_by {
            Some(id) => u64_into(id, &mut out),
            None => out.push_str("null"),
        }
        out.push_str(",\"flow\":");
        push_flow(&d.flow, &mut out);
        out.push('}');
    }
    out.push_str("],\"matched\":[");
    for (i, m) in coverage.matched.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"declaration\":{},\"keys\":[", m.interest);
        for (j, key) in m.keys.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            escape_into(key, &mut out);
        }
        out.push_str("],\"totals\":");
        push_counts(&m.totals, &mut out);
        out.push('}');
    }
    out.push_str("],\"silent\":");
    push_indices(&coverage.silent, &mut out);
    out.push_str(",\"undecidable\":");
    push_indices(&coverage.undecidable, &mut out);
    out.push_str(",\"unresolved_declarations\":");
    push_indices(&coverage.unresolved, &mut out);
    out.push_str(",\"unclaimed\":[");
    for (i, key) in coverage.unclaimed.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        escape_into(key, &mut out);
    }
    // R311y870 — the QUESTION half of the exchange, beside the answers rather
    // than in a plane of its own: `zenoh-protocol`'s own message flow makes
    // them one conversation, and a document that split them would leave a
    // consumer to re-derive the correlation this fold already performed.
    out.push_str("],\"requests\":[");
    for (i, r) in c.requests().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            // R311y919 (item 452) — one `offset_space` for the THREE anchors
            // this row carries (`asked_at`, `closed_at`, `cancelled_at`), which
            // share a space because they are all this request's own flow.
            "{{\"asker\":\"{}\",\"id\":",
            dir_name(r.asker),
        );
        u64_into(r.id, &mut out);
        let _ = write!(
            out,
            ",\"mode\":\"{}\",\"answers\":{},\
             \"offset_space\":\"{}\",\"asked_at\":{},\"closed_at\":",
            r.mode.name(),
            r.answers,
            r.anchors.name(),
            r.asked_at,
        );
        match r.closed_at {
            Some(at) => {
                let _ = write!(out, "{at}");
            }
            None => out.push_str("null"),
        }
        out.push_str(",\"cancelled_at\":");
        match r.cancelled_at {
            Some(at) => {
                let _ = write!(out, "{at}");
            }
            None => out.push_str("null"),
        }
        out.push_str(",\"keyexpr\":");
        match &r.keyexpr {
            Some(k) => escape_into(k, &mut out),
            None => out.push_str("null"),
        }
        out.push_str(",\"asks\":");
        match r.scope {
            Some(s) => {
                let _ = write!(
                    out,
                    "{{\"keyexprs\":{},\"subscribers\":{},\"queryables\":{},\
                     \"tokens\":{},\"restricted\":{},\"aggregate\":{}}}",
                    s.keyexprs, s.subscribers, s.queryables, s.tokens, s.restricted, s.aggregate
                );
            }
            // A Final carries no body. An all-false object would say it asked
            // for none of the four; it asked for nothing, being a cancellation.
            None => out.push_str("null"),
        }
        // R311y871 — WHICH answers were not answers to THIS question, as the
        // declaration indices themselves rather than a count: the consumer's
        // next question is always which declaration, and a bare number would
        // send it back to re-deriving the join.
        out.push_str(",\"mismatched\":");
        push_indices(&r.mismatched, &mut out);
        let _ = write!(
            out,
            ",\"unjudged_answers\":{},\"answers_in_scope\":{}",
            r.unjudged_answers(),
            r.answers_in_scope(),
        );
        out.push_str(",\"flow\":");
        push_flow(&r.flow, &mut out);
        out.push('}');
    }
    out.push_str("],\"unanswered\":");
    push_indices(&c.unanswered(), &mut out);
    out.push_str(",\"unclosed\":");
    push_indices(&c.unclosed(), &mut out);
    // Beside the other two findings and not folded into either: a peer that
    // answered wrongly is neither one that stayed silent nor one whose dump was
    // truncated.
    out.push_str(",\"mismatched\":");
    push_indices(&c.mismatched(), &mut out);
    let by = c.by_kind();
    let _ = write!(
        out,
        ",\"unclaimed_exact\":{},\"judged\":{},\"orphan_withdrawals\":{},\
         \"orphan_answers\":{},\"unjudged_answers\":{},\
         \"by_kind\":{{\"subscriber\":{},\"queryable\":{},\"liveliness_token\":{}}},",
        coverage.unclaimed_exact,
        coverage.judged(),
        c.orphan_withdrawals(),
        c.orphan_answers(),
        c.unjudged_answers(),
        by[0],
        by[1],
        by[2],
    );
    push_selection(&crate::filter::Selection::default(), false, &mut out);
    out.push('}');
    out
}

#[cfg(feature = "network-codecs")]
fn push_indices(v: &[usize], out: &mut String) {
    out.push('[');
    for (i, at) in v.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{at}");
    }
    out.push(']');
}

/// The KEYEXPR plane: which key expressions carried the traffic.
pub fn keyexprs_json(t: &ThroughputTable) -> String {
    let mut out = String::from("{\"rows\":[");
    for (i, row) in t.rows().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_row(row, t, &mut out);
    }
    out.push_str("],\"subtrees\":");
    push_subtree(&t.subtrees(), &mut out);
    out.push_str(",\"unresolved\":[");
    for (i, alias) in t.unresolved().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        // R2457 (open-debt item 702) — the CAUSE beside the count. Without it
        // "this capture began mid-session" and "a declaration is missing" are
        // one number and a reader chasing the wrong one searches a capture
        // that never held the answer. See `crate::agg::UnresolvedCause`.
        let _ = write!(out, "{{\"space\":\"{}\",\"id\":", dir_name(alias.space));
        u64_into(alias.id, &mut out);
        let _ = write!(
            out,
            ",\"references\":{},\"cause\":\"{}\"",
            alias.references,
            alias.cause.name()
        );
        // Census revision 27 — where the first miss was, and whether the id was
        // declared after it in the same space: a use seen before its
        // declaration. Packet indices, bare numbers.
        let _ = write!(
            out,
            ",\"first_reference_packet\":{},\"declared_at_packet\":",
            alias.first_reference_packet
        );
        match alias.declared_at_packet {
            Some(packet) => {
                let _ = write!(out, "{packet}");
            }
            None => out.push_str("null"),
        }
        out.push('}');
    }
    let (declared, undeclared) = t.declarations();
    let _ = write!(
        out,
        "],\"records\":{},\"unresolved_records\":{},\"unattributed_records\":{},\
         \"walked_records\":{},\"declarations\":{declared},\"undeclarations\":{undeclared},\
         \"total_payload_bytes\":{},\"payload_bytes_ceiling\":{},\
         \"source_ahead_of_observer\":{},\"unlocatable_records\":{},",
        t.records(),
        t.unresolved_records(),
        t.unattributed_records(),
        t.walked_records(),
        t.total_payload_bytes(),
        t.payload_bytes_ceiling(),
        t.source_ahead_of_observer(),
        t.unlocatable_records(),
    );
    push_unmeasured(&t.unmeasured_payloads(), &mut out);
    out.push(',');
    push_selection(&t.selection(), true, &mut out);
    out.push(',');
    push_gaps(&t.gaps(), &mut out);
    out.push(',');
    push_chains(&t.chains(), &mut out);
    out.push('}');
    out
}

/// A zid as this document writes it: a JSON string holding zenoh's spelling.
///
/// The ONE place the census names a node by text, called by the node
/// plane's `zid` and the interest plane's `declarer_zid`. Both used to write
/// each wire byte in turn, so this document printed `584f1edb…` for a node
/// zenohd logs as `af0b5b89…` (the same bytes reversed), and a consumer joining
/// the two by text found no match. The spelling is
/// [`zid_to_zenoh_hex`](wz_session_core::zid_hex::zid_to_zenoh_hex), which is
/// the recipe every other surface that names a zid now uses.
fn push_zid(zid: &[u8], out: &mut String) {
    out.push('"');
    out.push_str(&wz_session_core::zid_hex::zid_to_zenoh_hex(zid));
    out.push('"');
}

/// The NODE plane: the capture keyed by zid, the links where both ends named
/// themselves, and the ends a discovery message named its sender at.
pub fn nodes_json(c: &NodeCensus) -> String {
    let mut out = String::from("{\"nodes\":[");
    for (i, node) in c.nodes().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"zid\":");
        push_zid(&node.zid, &mut out);
        match node.whatami {
            Some(w) => {
                let _ = write!(out, ",\"whatami\":{w}");
            }
            // A kind of message that states no role is silence, not a role of
            // zero: `whatami` 0 is a legal encoding.
            None => out.push_str(",\"whatami\":null"),
        }
        let e = &node.evidence;
        let _ = write!(
            out,
            // R311y919 (item 452) — `offset_space` BEFORE the anchor keys,
            // because over a stream the OLD name is wrong and this is the only
            // thing that says so.
            //
            // R2119 (open-debt item 455) emitted BOTH keys for one value:
            // `first_anchor` is the name and `first_packet` was what a
            // consumer written against census revision 1 still read. R2123
            // IS THE NEXT REVISION, and this is it dropping the old one —
            // the second step of the dance, taken on the schedule the field's
            // own doc states ("going away in the next revision") rather than
            // left to linger, which is what open-debt item 534 records nothing
            // enforces.
            //
            // Two keys for one fact is exactly the smell this tree distrusts,
            // and it was bounded on purpose: one revision wide, with the
            // expiry written into the table rather than into a comment.
            //
            // R311y920 — AND THIS COMMENT WAS INSIDE THE FORMAT STRING. A
            // line-continuation `\` at the end of a string literal swallows the
            // next line, comment and all, so these five lines were emitted into
            // every census document for a whole round. Every gate passed:
            // `cargo test` because the round's own assertion looked for
            // `"offset_space":"…","first_packet"` and that substring still
            // occurred further along the same literal, Layer C1bo because the C
            // consumer greps for keys, clippy and the doc build because a string
            // is a string. Nothing judged the DOCUMENT, which is open-debt item
            // 380 stated as an accident instead of a sentence.
            // R2456 (open-debt item 701) — `last_anchor` and `anchors_exact`
            // join the pair, in the sibling row's order and spelling. A node
            // never leaves this cumulative plane, so the anchor it was LAST
            // named at is the only thing in the document that can say it
            // stopped appearing; `anchors_exact` is what stops the pair being
            // read as an interval when the two ends are in different spaces.
            // See `crate::node::ObservedNode::last_anchor`.
            ",\"evidence\":{{\"init\":{},\"join\":{},\"hello\":{},\"scout\":{},\
             \"inadmissible\":{},\"admissible\":{}}},\"offset_space\":\"{}\",\
             \"first_anchor\":{},\"last_anchor\":{},\"anchors_exact\":{},\
             \"wire_bytes\":{}",
            e.init,
            e.join,
            e.hello,
            e.scout,
            e.inadmissible,
            e.admissible(),
            node.anchors.name(),
            node.first_anchor,
            node.last_anchor,
            node.anchors_exact,
            node.wire_bytes,
        );
        match c.share_bp(i) {
            Some(bp) => {
                let _ = write!(out, ",\"share_bp\":{bp}");
            }
            // No denominator is not a share of zero — see `unattributed_bytes`.
            None => out.push_str(",\"share_bp\":null"),
        }
        out.push_str(",\"locators\":[");
        for (j, loc) in node.locators.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            escape_into(loc, &mut out);
        }
        out.push_str("],\"flows\":[");
        for (j, flow) in node.flows.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            push_flow(flow, &mut out);
        }
        out.push_str("]}");
    }
    out.push_str("],\"links\":[");
    for (i, link) in c.links().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"a\":{},\"b\":{},\"flow\":", link.a, link.b);
        push_flow(&link.flow, &mut out);
        out.push('}');
    }
    // Census revision 20 — WHICH END OF A FLOW A DISCOVERY MESSAGE WAS SENT
    // FROM, for the flows `links` cannot speak for. `sender_end` is a flow
    // object's own key (`low` or `high`), so `flow[sender_end]` is the endpoint
    // the node sent from. It is not called `end`: revision 19 writes `end` as a
    // number in the ambiguity report.
    // STRUCTURAL like `links`: an empty array is the answer "no message named
    // its sender here", and a consumer never tests for the key. The receiving
    // end has no row and no placeholder; see `crate::node::ObservedEnd`.
    out.push_str("],\"ends\":[");
    for (i, seat) in c.ends().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"node\":{},\"sender_end\":\"{}\",\"flow\":",
            seat.node,
            seat.end.name()
        );
        push_flow(&seat.flow, &mut out);
        out.push('}');
    }
    let _ = write!(
        out,
        "],\"attributed_bytes\":{},\"unattributed_bytes\":{},",
        c.attributed_bytes(),
        c.unattributed_bytes()
    );
    // The one plane a selector does not reach. Stated rather than left to be
    // inferred from an absent `selection`, which would read as "nothing was
    // rejected" — the opposite of the truth on a narrowed census.
    push_selection(&crate::filter::Selection::default(), false, &mut out);
    out.push('}');
    out
}

/// The QUERY plane: requests matched to their replies, and the delay between.
#[cfg(feature = "network-codecs")]
pub fn exchanges_json(t: &crate::exchange::ExchangeTable) -> String {
    let mut out = String::from("{\"rows\":[");
    for (i, row) in t.rows().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"keyexpr\":");
        escape_into(&row.keyexpr, &mut out);
        let _ = write!(
            out,
            ",\"requests\":{},\"completed\":{},\"unclosed\":{},\"replies\":{},\"errs\":{},\
             \"first_reply\":",
            row.requests,
            row.completed,
            row.unclosed(),
            row.replies,
            row.errs,
        );
        push_latency(&row.first_reply, &mut out);
        out.push_str(",\"completion\":");
        push_latency(&row.completion, &mut out);
        out.push('}');
    }
    let (replies, errs) = t.responses();
    let (first_reply, completion) = t.totals();
    let _ = write!(
        out,
        "],\"requests\":{},\"completed\":{},\"unclosed\":{},\"replies\":{replies},\
         \"errs\":{errs},\"first_reply\":",
        t.requests(),
        t.completed(),
        t.unclosed(),
    );
    push_latency(&first_reply, &mut out);
    out.push_str(",\"completion\":");
    push_latency(&completion, &mut out);
    let g = t.gaps();
    let _ = write!(
        out,
        ",\"gaps\":{{\"orphan_responses\":{},\"unstamped\":{},\"non_monotonic\":{},\
         \"unattributed_requests\":{}}},",
        g.orphan_responses, g.unstamped, g.non_monotonic, g.unattributed_requests,
    );
    // Census revision 27 — the ends left unpaired on flows whose session the
    // capture cannot name, whose other end may be on another link of it
    // (`crate::exchange::WithoutSession`). A part of `orphan_responses` and of
    // `unclosed` above.
    let w = t.without_session();
    let _ = write!(
        out,
        "\"maybe_other_link\":{{\"orphan_responses\":{},\"unclosed\":{}}},",
        w.orphan_responses, w.unclosed,
    );
    push_selection(&t.selection(), true, &mut out);
    out.push(',');
    push_gaps_named(&t.unread(), "unread", &mut out);
    out.push('}');
    out
}

/// The PAYLOAD plane: what the samples carry, judged against their own
/// declaration.
#[cfg(feature = "network-codecs")]
pub fn payloads_json(c: &crate::payload::PayloadCensus) -> String {
    let mut out = String::from("{\"rows\":[");
    for (i, row) in c.rows().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"declared\":");
        escape_into(&row.declared, &mut out);
        let _ = write!(
            out,
            ",\"payloads\":{},\"consistent\":{},\"not_as_declared\":{},\
             \"descriptors\":{},\"retired\":{},\"bytes\":{}}}",
            row.payloads,
            row.consistent,
            row.not_as_declared,
            row.descriptors,
            row.retired,
            row.bytes,
        );
    }
    out.push_str("],\"contradictions\":[");
    for (i, bad) in c.contradictions().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"keyexpr\":");
        match &bad.keyexpr {
            Some(k) => escape_into(k, &mut out),
            // The record contradicted its declaration on a key this capture
            // could not resolve; naming none is the honest answer.
            None => out.push_str("null"),
        }
        out.push_str(",\"declared\":");
        escape_into(&bad.declared, &mut out);
        match bad.reason {
            crate::payload::Mismatch::NotUtf8 { at } => {
                let _ = write!(out, ",\"reason\":\"not_utf8\",\"at\":{at}");
            }
            crate::payload::Mismatch::NotJson { at, reason } => {
                let _ = write!(out, ",\"reason\":\"not_json\",\"at\":{at},\"why\":");
                escape_into(reason, &mut out);
            }
            // R311y914 — its own reason word rather than folded into
            // `not_json`: a consumer filtering this stream is asking which
            // FORMAT the publisher contradicted, and two formats sharing one
            // word would make that question unanswerable downstream.
            crate::payload::Mismatch::NotCbor { at, reason } => {
                let _ = write!(out, ",\"reason\":\"not_cbor\",\"at\":{at},\"why\":");
                escape_into(reason, &mut out);
            }
        }
        out.push('}');
    }
    let _ = write!(
        out,
        "],\"payloads\":{},\"unknown_ids\":{},\"descriptors\":{},\"retired\":{},",
        c.payloads(),
        c.unknown_ids(),
        c.descriptors(),
        c.retired(),
    );
    push_selection(&c.selection(), true, &mut out);
    out.push(',');
    push_gaps(&c.gaps(), &mut out);
    out.push('}');
    out
}

fn push_row(row: &KeyexprAggregate, t: &ThroughputTable, out: &mut String) {
    out.push_str("{\"keyexpr\":");
    escape_into(&row.keyexpr, out);
    out.push_str(",\"a_to_b\":");
    push_counts(&row.per_direction[0], out);
    out.push_str(",\"b_to_a\":");
    push_counts(&row.per_direction[1], out);
    out.push_str(",\"totals\":");
    push_counts(&row.totals(), out);
    match t.share_bp(&row.keyexpr) {
        Some(bp) => {
            let _ = write!(out, ",\"share_bp\":{bp}");
        }
        // A capture whose payloads cannot be SIZED has no denominator, and 0
        // would read as "this topic carried nothing".
        None => out.push_str(",\"share_bp\":null"),
    }
    // R311y918 — the pair, and whether it covers the whole row. An anchor is a
    // coordinate in ONE space (`crate::AnchorSpace`) and a row folds every flow
    // and both directions, so `anchors_exact` is what separates an interval
    // over all of this row's records from one over the first space's. Emitted
    // structurally, like `unclaimed_exact` beside it: a consumer that had to
    // test for the key's absence would read it as "exact".
    let _ = write!(
        out,
        ",\"offset_space\":\"{}\",\"first_anchor\":{},\"last_anchor\":{},\
         \"anchors_exact\":{}",
        row.anchors.name(),
        row.first_anchor,
        row.last_anchor,
        row.anchors_exact
    );
    // R2123 (open-debt item 453) — and one extent PER SPACE, so `false` above
    // stops being the whole answer. `anchors_exact` says the pair covers part
    // of the row; this says which parts there are, how far each reaches and
    // how many records are in it, and the counts sum to the row's own message
    // total. A reader who could not tell one stray record from a thousand can
    // now decide what to do about it.
    //
    // STRUCTURAL, like `anchors_exact` beside it: always present, one entry on
    // the ordinary single-space row, so a consumer never reads an absent key
    // as "there was only one".
    out.push_str(",\"anchor_intervals\":[");
    for (i, interval) in row.anchor_intervals.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"offset_space\":\"{}\",\"first\":{},\"last\":{},\"records\":{}}}",
            interval.anchors.name(),
            interval.first,
            interval.last,
            interval.records
        );
    }
    out.push_str("]}");
}

fn push_counts(c: &KeyexprCounts, out: &mut String) {
    let _ = write!(
        out,
        "{{\"puts\":{},\"dels\":{},\"queries\":{},\"replies\":{},\"errs\":{},\
         \"payload_bytes\":{},\"unsized_payloads\":{},\"messages\":{}}}",
        c.puts,
        c.dels,
        c.queries,
        c.replies,
        c.errs,
        c.payload_bytes,
        c.unsized_payloads,
        c.messages(),
    );
}

fn push_subtree(node: &KeyexprSubtree, out: &mut String) {
    out.push_str("{\"prefix\":");
    escape_into(&node.prefix, out);
    out.push_str(",\"totals\":");
    push_counts(&node.totals, out);
    let _ = write!(out, ",\"rows\":{},\"children\":[", node.rows);
    for (i, child) in node.children.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_subtree(child, out);
    }
    out.push_str("]}");
}

/// What the selector did to the records this plane was shown, and whether it
/// reached this plane at all.
///
/// `undecided` is the field the other two exist to be read against: a record
/// the capture did not carry enough to judge is neither matched nor rejected,
/// and folding it into `rejected` would let a short total read as a whole one.
fn push_selection(s: &crate::filter::Selection, narrowed: bool, out: &mut String) {
    let _ = write!(
        out,
        "\"narrowed_by_selector\":{narrowed},\"selection\":{{\"matched\":{},\
         \"rejected\":{},\"undecided\":{}}}",
        s.matched, s.rejected, s.undecided
    );
}

fn push_unmeasured(u: &UnmeasuredPayloads, out: &mut String) {
    let _ = write!(
        out,
        "\"unmeasured_payloads\":{{\"elsewhere\":{},\"unresolved\":{},\"at_most_bytes\":{}}}",
        u.elsewhere, u.unresolved, u.at_most_bytes
    );
}

fn push_gaps(g: &ThroughputGaps, out: &mut String) {
    push_gaps_named(g, "gaps", out);
}

/// R2211 — by DESTRUCTURING, the rule `report::gaps_json` states at length and
/// this twin did not follow: a field added to [`ThroughputGaps`] kept compiling
/// here and this document kept omitting it, silently, in the one place whose
/// whole purpose is that losses are never silent. Repaired in the round that
/// added a sibling object beside it rather than left as a second seam.
fn push_gaps_named(g: &ThroughputGaps, key: &str, out: &mut String) {
    let ThroughputGaps {
        halted_batches,
        unparsed_bytes,
        undecompressible_batches,
        unresolvable_fragments,
    } = *g;
    let _ = write!(
        out,
        "\"{key}\":{{\"halted_batches\":{halted_batches},\"unparsed_bytes\":{unparsed_bytes},\
         \"undecompressible_batches\":{undecompressible_batches},\
         \"unresolvable_fragments\":{unresolvable_fragments}}}"
    );
}

/// R2211 (open-debt item 565) — what the Fragment `First` / `Drop` markers did,
/// on the same destructuring rule as the object above and for the same reason.
///
/// Emitted STRUCTURALLY, every field whatever its value, because a consumer's
/// field lookup must not depend on whether this capture happened to carry a
/// fragmented transfer — the rule `selection_json` states for the selector.
fn push_chains(c: &crate::agg::FragmentChains, out: &mut String) {
    let crate::agg::FragmentChains {
        begun,
        continued,
        completed,
        aborted_out_of_order,
        aborted_capacity_overflow,
        aborted_sender_dropped,
        aborted_superseded,
        aborted_unresolvable,
        refused_peer_quota,
        refused_pool_exhausted,
        refused_missing_start_marker,
    } = *c;
    let _ = write!(
        out,
        "\"fragment_chains\":{{\"begun\":{begun},\"continued\":{continued},\
         \"completed\":{completed},\"aborted_out_of_order\":{aborted_out_of_order},\
         \"aborted_capacity_overflow\":{aborted_capacity_overflow},\
         \"aborted_sender_dropped\":{aborted_sender_dropped},\
         \"aborted_superseded\":{aborted_superseded},\
         \"aborted_unresolvable\":{aborted_unresolvable},\
         \"refused_peer_quota\":{refused_peer_quota},\
         \"refused_pool_exhausted\":{refused_pool_exhausted},\
         \"refused_missing_start_marker\":{refused_missing_start_marker}}}"
    );
}

/// One latency distribution: its `count`, then every figure twice.
///
/// The `*_ms` keys come first and are what they have always been -- whole
/// milliseconds, each interval being the difference of its two ends' MILLISECOND
/// readings -- so a 0.575 ms round trip is a `1` or a `0` there depending on
/// where the millisecond boundary fell. The `*_ns` keys that follow are the
/// same samples as the difference of the two ends' nanosecond readings, with
/// nothing truncated, and a mean taken from them is the mean of the intervals.
/// They follow the integer rule every 64-bit clock cell here follows: a bare
/// number up to 2^53 - 1 and a string of the same digits above it.
///
/// `pub(crate)` so [`crate::report`] writes the same object by the same
/// function: it had its own copy, and two writers of one object is how its
/// keys would have come apart.
#[cfg(feature = "network-codecs")]
pub(crate) fn push_latency(l: &crate::exchange::LatencySamples, out: &mut String) {
    let _ = write!(out, "{{\"count\":{}", l.count());
    for (key, value) in [
        ("min_ms", l.min_ms()),
        ("max_ms", l.max_ms()),
        ("mean_ms", l.mean_ms()),
    ] {
        match value {
            Some(v) => {
                let _ = write!(out, ",\"{key}\":{v}");
            }
            // A floor of 0 on an empty sample set is a number a reader can
            // print, and printing it claims a measurement never taken.
            None => {
                let _ = write!(out, ",\"{key}\":null");
            }
        }
    }
    let _ = write!(out, ",\"total_ms\":{}", l.total_ms());
    for (key, value) in [
        ("min_ns", l.min_ns()),
        ("max_ns", l.max_ns()),
        ("mean_ns", l.mean_ns()),
    ] {
        let _ = write!(out, ",\"{key}\":");
        match value {
            Some(v) => u64_into(v, out),
            None => out.push_str("null"),
        }
    }
    out.push_str(",\"total_ns\":");
    u64_into(l.total_ns(), out);
    out.push('}');
}

/// R311y855 — `pub(crate)` so [`crate::fields_json`] renders a flow key the
/// SAME way this module does. Two renderings of one key is how the two
/// consumption surfaces came to disagree in the first place, one level up.
pub(crate) fn push_flow(flow: &crate::link::FlowKey, out: &mut String) {
    JsonOut::value_onto(out, |w| write_flow(flow, w));
}

/// [`push_flow`] through any [`DocOut`].
pub(crate) fn write_flow<W: DocOut>(flow: &crate::link::FlowKey, out: &mut W) {
    out.open_map();
    out.key("low");
    write_endpoint(&flow.low, flow.link(), out);
    out.key("high");
    write_endpoint(&flow.high, flow.link(), out);
    // Round 2447 (open-debt item 696) — WHICH LINK, on the flow object itself.
    //
    // The consumer report asked for exactly this and said in its own
    // words that it must not be inferred from the endpoint shape: it had a
    // raweth flow whose `addr` read `3003:c837:25a1` and no key that would let
    // it tell a MAC from a truncated IPv6 address. The answer is now a recorded
    // fact on the key (`crate::link::LinkKind`), so every one of this
    // function's callers carries it — including the four planes that hold a
    // flow key and nothing else about the flow behind it.
    //
    // STRUCTURAL, on every flow object of every plane: a key a consumer has to
    // test for cannot be switched on, which is the rule this document set
    // states for `carried` and `keyexpr` one plane over.
    out.key("link");
    out.text(flow.link().name());
    out.close_map();
}

fn write_endpoint<W: DocOut>(e: &crate::link::Endpoint, link: crate::link::LinkKind, out: &mut W) {
    out.open_map();
    out.key("addr");
    // Round 2447 (open-debt item 696) — the spelling comes from the LINK, and
    // it is `Endpoint::addr_text` because two other surfaces spell an address
    // too and all three had the same defect. See that method for what each kind
    // spells and for the residue this leaves named.
    out.text(&e.addr_text(link));
    out.key("port");
    out.uint(u64::from(e.port));
    // The ADDRESS FAMILY, on the endpoint, so a reader that formats an endpoint
    // never has to recover it from the address text. `addr` is the address alone
    // and the port is beside it, so the pair is one join away from ambiguous once
    // the address is compressed: `fe80::1` and 7447 written together read as the
    // longer address `fe80::1:7447`. A consumer that decides that from the colons
    // has a second decoder of a fact this library holds as the address length.
    //
    // STRUCTURAL, on every endpoint of every flow object of every plane, like
    // `link` beside it: a key a consumer has to test for cannot be switched on.
    // The VALUE is a word for an IP link and `null` for one that does not address
    // by IP (a MAC, a context id, no address), which is `Endpoint::family`'s own
    // answer and not a placeholder: those endpoints have no family to name.
    out.key("family");
    out.opt_text(e.family(link).map(|family| family.name()));
    out.close_map();
}

pub(crate) fn dir_name(d: Direction) -> &'static str {
    match d {
        Direction::A => "a",
        Direction::B => "b",
    }
}

/// Every word `dir_name` can return, WALKED rather than written down.
///
/// ⚠ R2176 — `dir_name` IS NAMED WITHOUT BEING LINKED, and that is the fix
/// rather than the omission it looks like. It is `pub(crate)`, so a link from
/// this PUBLIC item's documentation is `rustdoc::private_intra_doc_links`,
/// which Layer C1bz spends a zero budget on for this crate — R2175 wrote the
/// link, every crate test passed, and the push was refused by the doc lane.
/// The two repairs this workspace refuses are also worth naming: an
/// `#[allow(..)]` here would be an escape hatch disabling the lane at exactly
/// the site it fired on, and making `dir_name` public would widen the API for
/// the benefit of a hyperlink. The word stays crate-private; the vocabulary is
/// public through this function, which is the whole point of it existing.
///
/// R2175 (open-debt item 552) — `asker`, `declarer`, `direction` and `space`
/// all carry this vocabulary, and the documents that emit them now DECLARE it
/// per revision. The declaration is joined to a walk over the enum so it cannot
/// be a second opinion about what a direction is called.
///
/// ⚠ THE WORDS ARE ONE CHARACTER LONG, which is why the header gate that holds
/// each word to a mention searches for the BACKTICKED spelling: `HEADER
/// .contains("a")` is true of any English prose, so the plain form would be a
/// check that cannot fail.
pub fn direction_names() -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut cur = Some(Direction::A);
    while let Some(d) = cur {
        out.push(dir_name(d));
        cur = match d {
            Direction::A => Some(Direction::B),
            Direction::B => None,
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datagram_tests::tcp_packet;
    use crate::link::LINKTYPE_ETHERNET;
    use crate::Dissection;

    /// Round 2447 (open-debt item 696) — THE CENSUS DOCUMENT NAMES THE LINK
    /// EACH FLOW WAS READ OFF, AND SPELLS ITS ADDRESSES THAT LINK'S WAY.
    ///
    /// # Where in the document, and it was MEASURED rather than assumed
    ///
    /// A first draft of this test asserted over [`push_flow`] alone, on the
    /// reasoning that a thin raweth capture reaches none of the four census
    /// planes that render a flow key. That reasoning was WRONG and the
    /// measurement is the whole reason it is not still here: this fixture puts
    /// BOTH datagram flows in the routing graph's `nodes[].flows`, because the
    /// zid the raweth INIT carries is evidence enough to place a node even
    /// though the frame is inadmissible on the link. So the assertions below
    /// are over the document a consumer is handed, not over an emitter called
    /// by hand — which is what makes them cover the plane as well as the
    /// rendering.
    ///
    /// # What the third arm is for
    ///
    /// The TCP flow in the fixture does NOT reach a census plane — its payload
    /// decodes to nothing, so no node is placed for it — and it is asserted
    /// through the shared emitter instead. That is stated rather than left to
    /// look like the other two: the kind lives on the KEY, so the stream list
    /// and the datagram list cannot answer differently, and the arm exists to
    /// keep a repair that named every flow `raweth` from passing.
    ///
    /// # The keys are REAL, decapsulated from real frames
    ///
    /// R311y681's rule, and it is load-bearing here: `Endpoint` keeps its bytes
    /// private and `FlowKey` now keeps its link kind private too, so the only
    /// way to hold one is to decode one. A key asserted into existence could
    /// carry a kind no strip would ever have written.
    /// R2454 (open-debt item 698) — AND THE CENSUS DOCUMENT SPELLS A CONTEXT
    /// ID, which is a separate claim from the field document's.
    ///
    /// The two documents share `push_flow`, so it is tempting to grade the
    /// repair once. The sibling above is why that is not enough: it measured
    /// that a thin capture reaches a plane nobody predicted, and the census
    /// document renders a flow key from FOUR planes rather than from a row
    /// emitter. A vsock flow arrives here through the routing graph — both ends
    /// name themselves in an INIT, so a node is placed and the flow is listed
    /// under it — which is a different path to `push_flow` than
    /// `fields_json::push_stream_flow` takes.
    ///
    /// It also grades the revision. Census revision 9 exists for exactly this
    /// value and for nothing else, and a bump no test in this document can see
    /// is a notice about a change nobody checked.
    ///
    /// The negative arm is the UDP flow in the same document, for the mixing
    /// reason its sibling states twice.
    #[test]
    fn the_census_document_spells_a_vsock_context_id_beside_a_udp_address() {
        use crate::datagram_tests::{init_message, udp_packet};
        use crate::link::LINKTYPE_VSOCK;
        use crate::node::tests::framed_init;

        /// One `vsockmon` record (`linux/vsockmon.h`), op 4 =
        /// `AF_VSOCK_OP_PAYLOAD`, with no transport header.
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
            out.extend_from_slice(&2u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&[0u8, 0]);
            out.extend_from_slice(body);
            out
        }

        // BOTH DIRECTIONS name themselves, which is what places a node at each
        // end and puts the flow in the routing graph. One INIT would decode and
        // reach no plane that renders a key.
        let file = crate::pcapng::write(
            &[(LINKTYPE_ETHERNET, 6), (LINKTYPE_VSOCK, 6)],
            &[
                (
                    0,
                    1_000_000,
                    udp_packet(
                        [192, 168, 1, 5],
                        43210,
                        [192, 168, 1, 9],
                        7447,
                        &init_message(),
                    )
                    .as_slice(),
                ),
                (
                    1,
                    2_000_000,
                    vsockmon(3, 40000, 2, 7447, &framed_init(&[0x11, 0x22, 0x33, 0x44])).as_slice(),
                ),
                (
                    1,
                    3_000_000,
                    vsockmon(2, 7447, 3, 40000, &framed_init(&[0x55, 0x66, 0x77, 0x88])).as_slice(),
                ),
            ],
        );
        let d = Dissection::from_capture(&file).expect("the capture reads");
        let doc = census_json(&d);

        // ANTI-VACUITY: the flow must actually be IN the document, or every
        // assertion below is about a string that is not there.
        assert!(
            doc.contains("\"link\":\"vsock\""),
            "the vsock flow must reach a census plane, or this test grades \
             nothing: {doc}"
        );
        assert!(
            doc.contains("{\"addr\":\"2\",\"port\":7447,\"family\":null}")
                && doc.contains("{\"addr\":\"3\",\"port\":40000,\"family\":null}"),
            "both vsock endpoints spell their decimal context ids, and a context \
             id has no address family: {doc}"
        );
        assert!(
            !doc.contains("200:0:0:0") && !doc.contains("300:0:0:0"),
            "and the four-hex-group reading of the little-endian cid is gone \
             from this document too: {doc}"
        );
        assert!(
            doc.contains("{\"addr\":\"192.168.1.5\",\"port\":43210,\"family\":\"ipv4\"}"),
            "while the UDP flow keeps its dotted quad -- the arm a repair that \
             numbered every address would break: {doc}"
        );
        // THE REVISION IS THE ONLY NOTICE this value change has, so the
        // document must actually carry it. Read from the table rather than
        // written down again: a second literal would be one more copy to age.
        let declared = crate::doc_revision::newest(crate::doc_revision::CENSUS)
            .expect("the census document has a revision")
            .revision;
        assert!(
            doc.contains(&alloc::format!("\"revision\":{declared}")),
            "the document announces revision {declared}: {doc}"
        );
        assert!(
            declared >= 9,
            "and it is at least 9 -- the revision this spelling arrived at. A \
             value that moved under a stationary key has no other notice"
        );
    }

    #[test]
    fn the_census_document_names_the_link_and_spells_its_addresses() {
        use crate::datagram_tests::{init_message, raweth_packet, udp_packet};

        let udp = udp_packet(
            [192, 168, 1, 5],
            43210,
            [192, 168, 1, 9],
            7447,
            &init_message(),
        );
        let eth = raweth_packet(&init_message());
        let tcp = tcp_packet(1000, b"hello");

        let mut d = Dissection::new();
        d.push_packet_at(LINKTYPE_ETHERNET, 0, Some(0), &udp);
        d.push_packet_at(LINKTYPE_ETHERNET, 1, Some(1), &eth);
        d.push_packet_at(LINKTYPE_ETHERNET, 2, Some(2), &tcp);
        d.finish();
        assert_eq!(
            d.datagram_flows().len(),
            2,
            "the fixture must MIX the datagram kinds, or neither arm below \
             grades anything"
        );
        assert_eq!(d.flows().len(), 1, "and carry a stream flow beside them");

        let doc = census_json(&d);

        // THE RAWETH FLOW: named, and its MACs spelled as MACs. The addresses
        // are `raweth_packet`'s own -- pico's default destination mapping, and
        // the source it lays.
        assert!(
            doc.contains(
                "{\"low\":{\"addr\":\"30:03:c8:37:25:a1\",\"port\":0,\"family\":null},\
                 \"high\":{\"addr\":\"aa:bb:cc:dd:ee:ff\",\"port\":0,\"family\":null},\
                 \"link\":\"raweth\"}"
            ),
            "the raweth flow must reach the document as a named link with two \
             MACs, and a MAC has no address family; the defect this closes \
             rendered its source MAC as the three-group address \
             `3003:c837:25a1` with no key saying what it was: {doc}"
        );
        assert!(
            !doc.contains("3003:c837:25a1"),
            "and that three-group reading must be GONE, not merely joined by a \
             correct one: {doc}"
        );

        // THE NEGATIVE ARM IN THE SAME DOCUMENT. Without it a renderer that
        // said `raweth` for everything, or that had stopped spelling IPv4,
        // would satisfy the assertion above.
        assert!(
            doc.contains(
                "{\"low\":{\"addr\":\"192.168.1.5\",\"port\":43210,\"family\":\"ipv4\"},\
                 \"high\":{\"addr\":\"192.168.1.9\",\"port\":7447,\"family\":\"ipv4\"},\
                 \"link\":\"udp\"}"
            ),
            "a UDP flow must still be named udp, read as dotted quads and be \
             IPv4: {doc}"
        );

        // THE STREAM ARM, through the emitter, for the reason this test's own
        // doc gives: this fixture's TCP flow reaches no census plane.
        let mut stream = String::new();
        push_flow(&d.flows()[0].flow, &mut stream);
        assert!(
            stream.contains("\"link\":\"tcp\""),
            "a stream flow must be named tcp: {stream}"
        );
        assert_eq!(
            stream.matches("\"family\":\"ipv4\"").count(),
            2,
            "and both of its endpoints are IPv4: {stream}"
        );
    }

    /// An IPv6 flow reaches the census document in RFC 5952 text.
    ///
    /// `addr` is a value a consumer JOINS on, and until this item the census
    /// wrote sixteen bytes as eight hex groups with no `::` — `fe80::1` was
    /// `fe80:0:0:0:0:0:0:1` — so a join against a router's own text, which
    /// carries the compressed form, found no match for one host. The two
    /// endpoints are the two rules a renderer that only dropped leading zeros
    /// gets wrong: a run to compress, and a TIE between two runs where the first
    /// one compresses.
    ///
    /// The IPv4 datagram beside it is the negative arm, for the reason its
    /// siblings give.
    ///
    /// THE REVISION IS THE ONLY NOTICE this value change has — no key moved —
    /// so the document must carry a revision that says so. It is read from the
    /// table and compared with a floor rather than written down again, which is
    /// what the vsock test above does for revision 9.
    #[test]
    fn the_census_document_spells_an_ipv6_flow_the_way_rfc_5952_does() {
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
            "the fixture must carry BOTH families as flows, or one of the arms \
             below grades a string that is not in the document"
        );

        let doc = census_json(&d);

        // Each endpoint on its own: which of the two is `low` is the flow
        // key's decision and not this test's claim.
        for ep in [
            "{\"addr\":\"fe80::1\",\"port\":43210,\"family\":\"ipv6\"}",
            "{\"addr\":\"2001:db8::1:0:0:1\",\"port\":7447,\"family\":\"ipv6\"}",
        ] {
            assert!(
                doc.contains(ep),
                "an IPv6 endpoint is spelled the way RFC 5952 spells it and says \
                 it is IPv6 ({ep}): {doc}"
            );
        }
        for old in ["fe80:0:0:0:0:0:0:1", "2001:db8:0:0:1:0:0:1"] {
            assert!(
                !doc.contains(old),
                "and the eight-group reading ({old}) is GONE from the document, \
                 not merely joined by a second one: {doc}"
            );
        }
        assert!(
            doc.contains("{\"addr\":\"192.168.1.5\",\"port\":43210,\"family\":\"ipv4\"}"),
            "the IPv4 datagram keeps its dotted quad and stays IPv4 -- the arm a \
             repair that spelled every address through IPv6 would break: {doc}"
        );

        let declared = crate::doc_revision::newest(crate::doc_revision::CENSUS)
            .expect("the census document has a revision")
            .revision;
        assert!(
            doc.contains(&alloc::format!("\"revision\":{declared}")),
            "the document announces revision {declared}: {doc}"
        );
        assert!(
            declared >= 14,
            "and it is at least 14 -- the revision this spelling arrived at. A \
             value that moved under a stationary key has no other notice"
        );
        assert!(
            declared >= 15,
            "and at least 15, the revision `family` arrived at: a document that \
             names the family on every endpoint and announces an older revision \
             tells a pinned consumer nothing moved"
        );
    }

    /// R311y851 — the document reports a plane it cannot FEED by answering
    /// `null`, and it reports EVERY such plane that way.
    ///
    /// The claim the module doc makes and nothing tested until this: an absent
    /// plane and an empty one are different answers. Without the network
    /// codecs there is no record to correlate or to judge, so `{"rows":[]}`
    /// would tell a reader this capture held no queries — a statement about the
    /// capture made on the evidence of the build.
    ///
    /// # R2180 (open-debt item 554) — the names are DERIVED, not listed
    ///
    /// This test used to spell three keys out. That literal was a copy of the
    /// plane list, it sat one screen from the module doc that called the same
    /// set "the two keys", and a fourth undecodable plane could have joined
    /// them without either moving. So the population comes from the DOCUMENT:
    /// every top-level key that arrives as `null`, checked against the declared
    /// plane set. A plane that stops being null and a null that is not a plane
    /// are both red, and neither needs a name written here.
    ///
    /// Gated to the arm where it is TRUE rather than written once and made
    /// vague: the fed arm below asserts those same keys carry tables.
    #[cfg(not(feature = "network-codecs"))]
    #[test]
    fn a_build_that_cannot_feed_a_plane_reports_it_absent_rather_than_empty() {
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &tcp_packet(1000, &[1, 0, 0x04]));
        d.finish();

        let json = census_json(&d);
        let absent: Vec<&str> = crate::doc_revision::top_level_entries(&json)
            .into_iter()
            .filter(|(_, v)| *v == "null")
            .map(|(k, _)| k)
            .collect();
        // A build with no codecs that reported no absent plane would pass every
        // assertion below by having nothing to assert about, which is the
        // population-of-zero failure this workspace keeps paying for.
        assert!(
            !absent.is_empty(),
            "a build without the network codecs cannot feed every plane, so at \
             least one must be null: {json}"
        );
        let declared = crate::doc_revision::newest(crate::doc_revision::CENSUS)
            .expect("the census document has a revision")
            .planes;
        for key in &absent {
            assert!(
                declared.contains(key),
                "{key:?} is emitted as null, so a consumer cannot tell an absent \
                 plane from a key that is not one. Declare it in \
                 `doc_revision::CENSUS_R5_PLANES` — or stop emitting null for it: \
                 {json}"
            );
        }
    }

    /// R311y851 — every plane key is present whatever the capture held.
    ///
    /// The control for the fixture-driven assertions below. A consumer indexes
    /// these keys, and one that is absent for an IDLE capture crashes on the
    /// quietest network rather than on the busiest — so the shape must not
    /// depend on the traffic.
    ///
    /// R2180 (open-debt item 554) — the five names it spelled out were the
    /// SECOND copy of the plane list in this module and the third in this
    /// crate. Read from the declaration now, which the document itself carries.
    #[test]
    fn an_empty_capture_still_names_every_plane() {
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &tcp_packet(1000, &[1, 0, 0x04]));
        d.finish();

        let json = census_json(&d);
        let declared = crate::doc_revision::newest(crate::doc_revision::CENSUS)
            .expect("the census document has a revision")
            .planes;
        assert!(
            !declared.is_empty(),
            "the census declares no plane, so this test asserts nothing"
        );
        let top: Vec<&str> = crate::doc_revision::top_level_entries(&json)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        for key in declared {
            assert!(
                top.contains(key),
                "{key} missing from an empty census: {json}"
            );
        }
        assert!(
            json.contains("\"rows\":[]"),
            "an empty plane must be an empty table rather than absent: {json}"
        );
    }

    /// R2180 (open-debt item 554) — THE DECLARED PLANES ARE THE PLANES THE
    /// DOCUMENT EMITS, in a build that feeds them all and in a build that feeds
    /// none.
    ///
    /// # What a consumer could not do, and why the obvious fix is not one
    ///
    /// The consumption surface that filed this reads the census and has to
    /// partition its top-level keys into planes and everything else. It
    /// deliberately keeps no list of plane names of its own — such a list is a
    /// copy of this library's, and this library's grew from four to five when
    /// the interest plane landed. What it used instead was the structural rule
    /// `census_json_where`'s doc states: a plane carries `narrowed_by_selector`.
    /// That rule is exactly right for a plane this build can feed, and a plane
    /// it cannot is `null` — which holds no keys, so there is nothing in it to
    /// recognise. The consumer was left reading "a top-level null is an absent
    /// plane": true here, promised by nothing, and it wrote that distinction
    /// down itself rather than pretend otherwise.
    ///
    /// # Why the population is DERIVED
    ///
    /// A test comparing the declaration against a list written in this file
    /// would be checking a copy against a copy. So the plane set is taken from
    /// an EMITTED census: a top-level key is a plane when it carries the
    /// marker, or when it is `null`. Those two rules cover the same set from
    /// opposite sides of the feature flag — five marked and none null with the
    /// codecs, two marked and three null without — so the SAME assertion runs
    /// in both builds and neither can pass by having nothing to look at.
    ///
    /// Item 554's own filing recorded that a regex over this crate's source had
    /// miscounted the population three times. This reads the document.
    ///
    /// R2181 — the derivation is `doc_revision::emitted_planes` and no longer
    /// lives inline here. It gained a second caller (the C ABI's gate, over all
    /// six documents rather than this one), and two copies of the plane rule is
    /// the defect item 554 is about, one level up from the document.
    ///
    /// # The direction that closes the item
    ///
    /// The last assertion is the one a consumer acts on: a top-level key that
    /// is NOT declared a plane is never `null`. With it, "no `planes` key here
    /// and a null there" stops being a state a consumer has to guess about,
    /// because it cannot be reached.
    #[test]
    fn the_declared_planes_are_the_planes_the_document_emits() {
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &tcp_packet(1000, &[1, 0, 0x04]));
        d.finish();
        let json = census_json(&d);

        let entries = crate::doc_revision::top_level_entries(&json);
        assert!(
            !entries.is_empty(),
            "the census document has no top-level key, so nothing below is \
             measuring anything: {json}"
        );
        let derived = crate::doc_revision::emitted_planes(&json);
        assert!(
            !derived.is_empty(),
            "no top-level key of the census looks like a plane, so the \
             comparison below would hold over an empty set: {json}"
        );

        let declared = crate::doc_revision::newest(crate::doc_revision::CENSUS)
            .expect("the census document has a revision")
            .planes;
        assert_eq!(
            derived,
            declared.to_vec(),
            "the census document's PLANES moved. The document carries this list \
             in its envelope, so a consumer reads it rather than inferring one; \
             if the change is deliberate, APPEND a revision to \
             `doc_revision::DOCUMENT_HISTORY` carrying the new plane set.\n{json}"
        );

        // The half a consumer acts on: an undeclared top-level key is never
        // null, so `null` and "not a plane" cannot arrive together.
        for (key, value) in &entries {
            if declared.contains(key) {
                continue;
            }
            assert_ne!(
                *value, "null",
                "{key:?} is not a declared plane and arrived as null, which \
                 leaves a consumer unable to tell an absent plane from a key \
                 that never was one — the state open-debt item 554 was filed \
                 about: {json}"
            );
        }

        // And the declaration actually REACHES the document. A list a consumer
        // cannot read is the state before this round, spelled differently.
        let mut rendered = String::from("\"planes\":[");
        for (i, plane) in declared.iter().enumerate() {
            if i > 0 {
                rendered.push(',');
            }
            let _ = write!(rendered, "\"{plane}\"");
        }
        rendered.push(']');
        assert!(
            json.contains(&rendered),
            "the census document does not carry its own plane list \
             ({rendered} not found): {json}"
        );
    }

    /// R311y885 — the census says what the walk under it LOST, and says it with
    /// the SAME words the health document uses.
    ///
    /// # Why the two strings are compared rather than each pinned
    ///
    /// The alternative is two format strings that agree today. This module and
    /// `report` would then each own a copy of a five-field layout, and the copy
    /// that gained a sixth axis would be whichever document its author was
    /// looking at — which is the failure `debt-census-emit-two-renderings`
    /// names and the reason `dropped_by_limits_json` was extracted rather than
    /// duplicated. An equality between the two renderings cannot be satisfied
    /// by remembering.
    #[test]
    fn the_census_carries_the_drop_group_the_health_document_renders() {
        let mut d = Dissection::new();
        d.push_packet(LINKTYPE_ETHERNET, 0, &tcp_packet(1000, &[1, 0, 0x04]));
        d.finish();

        let group = crate::report::dropped_by_limits_json(&d);
        assert!(
            group.starts_with('{') && group.contains("\"flows\":"),
            "the shared emitter must render the group as an object: {group}"
        );
        let json = census_json(&d);
        assert!(
            json.contains(&alloc::format!("\"dropped_by_limits\":{group}")),
            "the census must carry the group byte for byte: {json}"
        );
        assert!(
            crate::report::health_json(&d)
                .contains(&alloc::format!("\"dropped_by_limits\":{group}")),
            "and so must the health document, or the two have drifted"
        );
    }
}

/// The planes that need a decoder behind them, driven off a capture that
/// carries real zenoh records.
///
/// Its own module so the whole fixture is gated on the feature that makes it
/// mean anything: without the network codecs a Push inside a frame is an
/// unknown MID, every plane here answers zero HONESTLY, and these assertions
/// would fail for a reason that has nothing to do with the emitter.
// R2100 (open-debt item 509) — `pub(crate)` so `fields_json`'s revision pin can
// build its document over the SAME four-plane capture this module's census pin
// uses. A second fixture over there would be a second opinion about what a rich
// capture contains, and a key-set pin taken over a THIN one silently stops
// covering the keys that capture never reaches. The pattern is already here:
// this module reads `crate::exchange::tests` and `crate::node::tests`.
#[cfg(all(test, feature = "network-codecs"))]
pub(crate) mod fed_tests {
    use super::*;
    use crate::datagram_tests::{push, sender_space, tcp_packet, tcp_packet_reverse};
    use crate::link::LINKTYPE_ETHERNET;
    use crate::node::tests::framed_init;
    use crate::Dissection;

    use alloc::vec;

    const ZID_A: [u8; 4] = [0xA1; 4];
    const ZID_B: [u8; 4] = [0xB2; 4];

    /// One `T_MID_FRAME` at `sn` carrying `records`, length-prefixed for a
    /// stream link.
    ///
    /// R2765 (open debt 788) — `pub(crate)` now, for `crate::fields_json`'s
    /// two-stream-flow fixture. Widened rather than copied: this crate already
    /// spells the frame wrapper three ways (one with a fixed body, one with a
    /// pseudo-random one, this one), and a fourth would be a fourth place for
    /// the length prefix to be got wrong.
    pub(crate) fn framed_frame(sn: u8, records: &[u8]) -> Vec<u8> {
        let mut wire = vec![
            wz_session_core::wire_const::T_MID_FRAME | wz_session_core::wire_const::FLAG_T_FRAME_R,
            sn,
        ];
        wire.extend_from_slice(records);
        let mut out = (wire.len() as u16).to_le_bytes().to_vec();
        out.extend_from_slice(&wire);
        out
    }

    /// A capture that gives EVERY plane something to say: two nodes that named
    /// themselves across one flow, a Put on a literal keyexpr, a query answered
    /// and closed, and a declaration for the interest plane to fold.
    ///
    /// ONE capture rather than one per plane, on purpose. Each plane is a
    /// separate walk of the same frames, and a fixture per plane would let a
    /// document that renders one plane off the WRONG walk pass — the planes
    /// have to be seen disagreeing or agreeing about one capture.
    ///
    /// ⚠ R2180 (open-debt item 554) — this was `four_plane_capture` and gave
    /// five planes something to say. A cardinal in an IDENTIFIER is the same
    /// stale copy as one in prose and is read by every author who writes a test
    /// against it, so the name says the property (`every`) rather than the
    /// count. The plane set itself is declared once, in
    /// `doc_revision::CENSUS_R5_PLANES`, and derived from the document by
    /// `the_declared_planes_are_the_planes_the_document_emits`.
    /// R311y927 (item 456) — the fixture above, plus the CAPTURE FILE those
    /// same packets make and an optional scouting pair carrying `locator`.
    ///
    /// Two things item 456 named needed this. The field document
    /// ([`crate::fields_json`]) takes the capture bytes and the fixture handed
    /// back only a `Dissection`, so no test could ask it to render at all. And
    /// the node plane's `locators` is a second wire-sourced string that the
    /// census writes; the report's own guard covers the REPORT document and
    /// says nothing about this one, which a probe confirmed by deleting the
    /// census locator escaper and watching the well-formedness guard pass.
    ///
    /// `locator` is an Option so every caller of [`every_plane_capture`] sees a
    /// byte-identical capture: passing `None` adds no packets, and the key-set
    /// pin and the plane assertions are measuring what they were. (R2180 struck
    /// "the six callers" from that sentence — there were more than six, and a
    /// count of callers is a copy nothing joins to the callers.)
    pub(crate) fn every_plane_capture_with_file(
        keyexpr: &'static str,
        locator: Option<&str>,
        contradicting: bool,
    ) -> (Dissection, alloc::vec::Vec<u8>) {
        every_plane_capture_with_zids(keyexpr, locator, contradicting, &ZID_A, &ZID_B)
    }

    /// [`every_plane_capture_with_file`] with the two zids the handshakes carry
    /// named by the caller (see [`four_plane_streams_for`]).
    pub(crate) fn every_plane_capture_with_zids(
        keyexpr: &'static str,
        locator: Option<&str>,
        contradicting: bool,
        zid_a: &[u8],
        zid_b: &[u8],
    ) -> (Dissection, alloc::vec::Vec<u8>) {
        let mut packets: alloc::vec::Vec<(u32, u32, alloc::vec::Vec<u8>)> = alloc::vec::Vec::new();
        let mut d = Dissection::new();
        if let Some(locator) = locator {
            // The SCOUT leads: a HELLO is read as an ANSWER, so a capture that
            // carries only the answer names no node at all. `node`'s own
            // fixture states the same ordering, and so does the report's
            // locator guard this mirrors.
            let scout = crate::datagram_tests::udp_packet(
                [192, 168, 1, 5],
                43210,
                crate::datagram_tests::SCOUT_GROUP,
                7446,
                &crate::datagram_tests::scout_message(),
            );
            let hello = crate::datagram_tests::udp_packet(
                [192, 168, 1, 9],
                7447,
                [192, 168, 1, 5],
                43210,
                &hello_wire_with_locator(locator),
            );
            d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &scout);
            d.push_packet(crate::link::LINKTYPE_ETHERNET, 1, &hello);
            packets.push((0, 0, scout));
            packets.push((1, 0, hello));
        }
        let (mut low, high) = four_plane_streams_for(keyexpr, zid_a, zid_b);
        if contradicting {
            low.extend_from_slice(&framed_frame(4, &contradicting_records(keyexpr)));
            low.extend_from_slice(&framed_frame(5, &unresolved_records()));
        }
        let low_packet = tcp_packet(1000, &low);
        let high_packet = tcp_packet_reverse(2000, &high);
        d.push_packet_at(LINKTYPE_ETHERNET, 0, Some(0), &low_packet);
        d.push_packet_at(LINKTYPE_ETHERNET, 1, Some(9), &high_packet);
        d.finish();
        packets.push((0, 0, low_packet));
        packets.push((1, 0, high_packet));
        let refs: alloc::vec::Vec<(u32, u32, &[u8])> = packets
            .iter()
            .map(|(s, u, b)| (*s, *u, b.as_slice()))
            .collect();
        let file = crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &refs);
        (d, file)
    }

    /// A HELLO answer whose single locator is `locator`, on the wire.
    fn hello_wire_with_locator(locator: &str) -> alloc::vec::Vec<u8> {
        use wz_session_core::codec_owned::{owned_bytes, owned_string};
        let zid = [0x55u8, 0x66, 0x77, 0x88];
        let owned: wz_codecs::hello::HelloOwned<wz_codecs::Heap> = wz_codecs::hello::HelloOwned {
            version: 0x09,
            cbyte: (((zid.len() as u8) - 1) << 4) | 0x01,
            zid: owned_bytes(&zid).expect("zid"),
            num_locators: Some(1).into(),
            locators: Some(wz_session_core::held_list::one_entry(
                wz_codecs::locator::LocatorOwned {
                    locator_len: locator.len() as u64,
                    locator: owned_string(locator).expect("locator"),
                },
            ))
            .into(),
        };
        let body = owned
            .try_as_borrowed()
            .expect("borrowed projection")
            .encode_to_vec();
        let mut wire = alloc::vec![
            wz_session_core::wire_const::S_MID_HELLO | wz_session_core::wire_const::FLAG_S_HELLO_L
        ];
        wire.extend_from_slice(&body);
        wire
    }

    fn every_plane_capture(keyexpr: &'static str) -> Dissection {
        every_plane_capture_with_file(keyexpr, None, false).0
    }

    /// R2440 (open-debt item 691) — A CAPTURE WHOSE SAMPLE NAMES ITS KEY BY ID.
    ///
    /// The declaration is INLINE and the `Push` that follows carries `(id 17,
    /// "/temp")` against it, so the key on the wire is `demo/sensor/temp` and
    /// NEITHER shortcut reaches it: reading the suffix alone reports `/temp` —
    /// the wrong-key failure `payload_decode`'s own doc measured, and a wrong
    /// topic rather than a missing one for anybody replaying the sample — and
    /// `id == 0`'s literal path is not taken at all.
    ///
    /// A fixture of its own rather than a widening of [`every_plane_capture`],
    /// on that fixture's own rule: every caller of it sees byte-identical bytes
    /// and the key-set pins are taken over exactly those. It is also the shape
    /// the every-plane capture deliberately does NOT have — its records are
    /// `id 0` plus a suffix, which resolves consulting no table, so a gate over
    /// it alone would pass on a build that had no table at all.
    ///
    /// ⚠ ONE DIRECTION, and that is the point rather than an economy: the
    /// declarer and the publisher are the same side, so the `M` bit names the
    /// SENDER's space and the id resolves through the table this flow built.
    ///
    /// Gated exactly as its ONE caller is, for the reason
    /// [`interest_pair_capture`] states three fixtures down and this one first
    /// shipped without: the caller is the carries gate in `fields_json`, which
    /// the `dissect` feature selects, so a fixture carrying only this module's
    /// `network-codecs` gate is dead code in every DEFAULT build -- `dissect`
    /// is default-off -- and `cargo test -p wz-capture` refuses it under
    /// `-D warnings` before any test runs.
    #[cfg(feature = "dissect")]
    pub(crate) fn id_named_keyexpr_capture() -> (Dissection, Vec<u8>) {
        let declare = framed_frame(
            0,
            &wz_session_core::lent_control::LentDeclaration::Keyexpr {
                mapping_id: core::num::NonZero::new(17).expect("a declared id"),
                suffix: "demo/sensor",
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .to_vec()
            .expect("the one writer's keyexpr-declaration declaration"),
        );
        let put = framed_frame(1, &push(sender_space(17, Some("/temp")), b"hello"));
        let mut low = framed_init(&ZID_A);
        low.extend_from_slice(&declare);
        low.extend_from_slice(&put);
        let packet = tcp_packet(1000, &low);
        let mut d = Dissection::new();
        d.push_packet_at(LINKTYPE_ETHERNET, 0, Some(0), &packet);
        d.finish();
        let file = crate::pcap::write(LINKTYPE_ETHERNET, &[(0, 0, packet.as_slice())]);
        (d, file)
    }

    /// R2184 (open-debt item 556) — TWO INTERESTS, ONE PER DIRECTION, IN TWO
    /// MODES, so the `requests` row is seen more than once with the word
    /// changed.
    ///
    /// A fixture of its own rather than a widening of [`every_plane_capture`],
    /// and the reason is that fixture's own doc: every caller of it sees a
    /// byte-identical capture, and the key-set pins and the plane assertions
    /// are taken over exactly those bytes. Adding a second interest there would
    /// move pins that are measuring something else.
    ///
    /// What it exists for: the carries axis classifies a family by asking
    /// whether the WORD decides the keys beside it, and a family observed with
    /// ONE word cannot answer — the comparison would hold by having nothing to
    /// compare. Three census families are reached by the every-plane capture
    /// with a single word each: `asker` (`a`), `mode` (`current`) and
    /// `offset_space` (`stream_byte`).
    ///
    /// ⚠ OVER UDP, and that is what closes the third. A datagram link has no
    /// stream for an offset to be into, so every record it carries is anchored
    /// by PACKET INDEX — which is the second `offset_space` word, and one no
    /// TCP fixture in this crate can produce. The two interests then supply
    /// `asker` and `mode` from the same rows.
    ///
    /// Gated exactly as its ONE caller is, and not more loosely: the carries
    /// gate lives in `fields_json`, which the `dissect` feature selects, and is
    /// itself `network-codecs`-gated. A fixture whose gate is wider than its
    /// caller's is dead code in every build between the two, which is what
    /// Layer C1bn — `cargo test -p wz-capture` at DEFAULT features, where
    /// `dissect` is off — refuses.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn interest_pair_capture() -> Dissection {
        let ask = |id: u64, current: bool, future: bool| {
            crate::datagram_tests::frame_carrying(
                &wz_session_core::interest_build::build_interest_subscribers(
                    id,
                    current,
                    future,
                    0,
                    Some("demo/**"),
                )
                .expect("the production interest builder")
                .try_as_borrowed()
                .expect("re-borrow")
                .encode_to_vec(),
            )
        };
        const LOW: [u8; 4] = [10, 0, 0, 1];
        const HIGH: [u8; 4] = [10, 0, 0, 2];
        let mut d = Dissection::new();
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::udp_packet(LOW, 43210, HIGH, 7447, &ask(9, true, false)),
        );
        d.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::udp_packet(HIGH, 7447, LOW, 43210, &ask(10, false, true)),
        );
        d.finish();
        d
    }

    /// Round 2001 (item 473) — THE THIRD RENDERING IS THE SAME ROWS.
    ///
    /// `crate::census_csv` exists so a plane can reach a table tool, and the
    /// danger it brings is a third opinion about what a row IS — the family
    /// open-debt item 253 names. This is where that is refused: ONE table, both
    /// renderings, and the CSV's lines must be the JSON's rows in the JSON's
    /// order.
    ///
    /// It lives here rather than in `census_csv` because the fixture does. A
    /// second fixture over there would be a second opinion about what a plane
    /// CONTAINS, which is the same defect one level up.
    ///
    /// Asserted on the keyexpr IN EACH POSITION rather than on a count: a
    /// renderer emitting the right number of wrong rows would satisfy a count,
    /// and reordering is exactly what a second sort would introduce.
    #[test]
    fn the_csv_rendering_is_the_json_rendering_row_for_row() {
        let d = every_plane_capture("demo/a");
        let table = crate::agg::aggregate(&d);
        let csv = crate::census_csv::keyexprs_csv(&table);
        let lines: Vec<&str> = csv.lines().collect();

        assert_eq!(
            lines[0],
            crate::census_csv::KEYEXPR_COLUMNS,
            "the header must be the constant a consumer reads, not a copy"
        );
        // The population is non-zero, asserted rather than assumed: an empty
        // table would make every comparison below vacuously true.
        assert!(
            !table.rows().is_empty(),
            "the fixture must attribute at least one keyexpr"
        );
        assert_eq!(
            lines.len() - 1,
            table.rows().len(),
            "one line per row and no more: {csv}"
        );
        for (line, row) in lines[1..].iter().zip(table.rows()) {
            assert!(
                line.starts_with(&row.keyexpr) || line.starts_with('"'),
                "row order must follow the table's: {line} vs {}",
                row.keyexpr
            );
        }
        // And the JSON is over the SAME table, so every keyexpr the CSV names
        // is a keyexpr that document names. This is the join that makes the two
        // renderings one plane rather than two.
        let json = keyexprs_json(&table);
        for row in table.rows() {
            assert!(
                json.contains(&row.keyexpr),
                "keyexpr {} is in the CSV and not in the JSON: {json}",
                row.keyexpr
            );
        }
    }

    /// The two directions' framed streams, so the fixture above can build both
    /// a dissection and the capture file over the same bytes.
    /// R311y930 (item 465) — a Put DECLARING an encoding its bytes refute, so
    /// the payload census has a CONTRADICTION and the finding clause runs.
    ///
    /// Encoding 6 is `application/json` in the wire table and `[0xff]` is not
    /// UTF-8, so the verdict is `NotUtf8` and the clause writes `reason` and
    /// `at`. `why` needs a body that IS UTF-8 and is not JSON, which the
    /// second record supplies.
    ///
    /// Appended as an Option so the six callers that pass `None` see a
    /// byte-identical capture, which is the property item 456 bought the same
    /// way: a shared fixture widened unconditionally moves what every other
    /// test measures.
    fn contradicting_records(keyexpr: &'static str) -> alloc::vec::Vec<u8> {
        let mut out = alloc::vec::Vec::new();
        // NotUtf8: declared JSON, bytes are a lone 0xff.
        out.extend_from_slice(&crate::payload::tests_support::push_declaring(
            keyexpr,
            6,
            &[0xff],
        ));
        // NotJson: declared JSON, bytes are valid UTF-8 that is not JSON.
        out.extend_from_slice(&crate::payload::tests_support::push_declaring(
            keyexpr,
            6,
            b"not json at all",
        ));
        out
    }

    /// R311y931 (item 465, the half R311y930 left) — a Put addressed to a
    /// keyexpr ID THIS CAPTURE NEVER DECLARES.
    ///
    /// The fixture's own records use id 0 with a suffix, which resolves
    /// without a Declare and so leaves the keyexpr table's `unresolved` list
    /// empty. An id with no suffix and no declaration is what fills it, and
    /// that list is the only writer of `space` and `references`.
    ///
    /// Two records under the same id, because `references` is a COUNT: one
    /// would let a renderer that always wrote `1` pass.
    fn unresolved_records() -> alloc::vec::Vec<u8> {
        let mut out = alloc::vec::Vec::new();
        out.extend_from_slice(&push(sender_space(77, None), b"a"));
        out.extend_from_slice(&push(sender_space(77, None), b"bb"));
        out
    }

    /// The two directions of the every-plane capture, with the two ZIDs the
    /// handshakes carry named by the caller.
    ///
    /// The callers pass [`ZID_A`] and [`ZID_B`], which are `[0xA1; 4]`
    /// and `[0xB2; 4]`: they read the same forwards and backwards, so nothing
    /// built on them could tell a zid printed in wire order from one printed in
    /// zenoh's order, and that is how a consumer's fixtures hid a spelling
    /// defect in the census. The zids became an ARGUMENT rather than the
    /// constants changing, because eight files' worth of expected strings name
    /// them, and a caller that is ADDED cannot move any of those.
    fn four_plane_streams_for(
        keyexpr: &'static str,
        zid_a: &[u8],
        zid_b: &[u8],
    ) -> (alloc::vec::Vec<u8>, alloc::vec::Vec<u8>) {
        // R311y869 — the CONTROL plane, and the reason it is in this fixture
        // rather than in one of its own: the module's own rule above is that
        // the planes have to be seen agreeing about ONE capture, and the
        // interest plane's whole claim is a join against the keyexpr rows the
        // same frames produced. Written by the session's one writer, so
        // a plane that reads a fixture author's idea of the wire fails here.
        //
        // The two sides declare the two things their traffic then does: A
        // subscribes to everything under `demo`, B offers to answer the query
        // that arrives on `demo/q`.
        let declare_sub = framed_frame(
            0,
            &wz_session_core::lent_control::LentDeclaration::Subscriber {
                id: 1,
                mapping_id: 0,
                suffix: Some("demo/**"),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .to_vec()
            .expect("the one writer's subscriber declaration"),
        );
        let declare_qbl = framed_frame(
            0,
            &wz_session_core::lent_control::LentDeclaration::Queryable {
                id: 2,
                mapping_id: 0,
                suffix: Some("demo/q"),
                info: wz_session_core::queryable_info::QueryableInfo::DEFAULT,
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .to_vec()
            .expect("the one writer's queryable declaration"),
        );
        // R311y870 — the QUESTION, and it is deliberately one NOBODY ANSWERS:
        // A asks for B's SUBSCRIBERS and B declares a queryable. That is the
        // finding a census of declarations cannot construct, and putting it in
        // the shared fixture is what makes the request half of this plane
        // visible to the document test rather than only to a unit test.
        let interest = framed_frame(
            1,
            &wz_session_core::interest_build::build_interest_subscribers(
                9,
                true,
                false,
                0,
                Some("demo/**"),
            )
            .expect("the production interest builder")
            .try_as_borrowed()
            .expect("re-borrow")
            .encode_to_vec(),
        );
        // The data plane: a Put under a literal keyexpr (id 0 + suffix, which
        // needs no Declare to resolve).
        let put = framed_frame(2, &push(sender_space(0, Some(keyexpr)), b"hello"));
        // The query plane: a Request, its Reply, and the ResponseFinal that
        // CLOSES it. Without the final the exchange is unclosed and
        // `completion` has no sample -- a row that exists and measures nothing.
        let query = framed_frame(
            3,
            &crate::exchange::tests::request_query(7, sender_space(0, Some("demo/q"))),
        );
        let mut answer =
            crate::exchange::tests::response_reply(7, sender_space(0, Some("demo/q")), b"answer");
        answer.extend_from_slice(&crate::exchange::tests::response_final(7));
        let answer = framed_frame(1, &answer);

        // The handshake rides the front of each direction: without it no
        // direction has an owner and the node plane attributes nothing.
        //
        // The DECLARATION leads each direction's data, as it does on a real
        // session: a subscriber that arrived after the sample would be a
        // capture begun mid-session, which is a different fixture.
        let mut low_to_high = framed_init(zid_a);
        low_to_high.extend_from_slice(&declare_sub);
        low_to_high.extend_from_slice(&interest);
        low_to_high.extend_from_slice(&put);
        low_to_high.extend_from_slice(&query);
        let mut high_to_low = framed_init(zid_b);
        high_to_low.extend_from_slice(&declare_qbl);
        high_to_low.extend_from_slice(&answer);

        // One packet per direction, so the whole of each stream is contiguous
        // and no reassembly gap can stand in for a decode failure. The
        // timestamps are what make the exchange's delay measurable at all.
        (low_to_high, high_to_low)
    }

    /// R311y923 (open-debt item 288) — THE CENSUS DOCUMENT'S KEY SET IS PINNED,
    /// SO A ROUND THAT CHANGES THE SHAPE HAS TO SAY SO.
    ///
    /// # The judgement nothing was making
    ///
    /// `wz_dissect.h` states the rule in prose: the ABI revision moves when a
    /// SYMBOL or the memory rule changes, "never when the JSON gains fields".
    /// Which side of that line a given key change falls on was decided by
    /// reading, every time, and nothing checked the reading — item 288.
    ///
    /// The last four rounds are the evidence. R311y917 added
    /// `dropped_by_limits` to a document, R311y919 added `offset_space` six
    /// times, and each round argued in a comment that an ADDED key is the
    /// widening the read-by-name contract permits. That argument is correct.
    /// What it does not cover is a key REMOVED or RENAMED, which is a break —
    /// and R311y919 came within one edit of renaming `first_packet` on exactly
    /// that prose reading.
    ///
    /// # Why the whole set and not a rule about additions
    ///
    /// A gate that only refused removals would let the shape grow unremarked,
    /// and the growth is what a consumer pinned to a revision has to be told
    /// about. Pinning the SET means both directions land on this table, in the
    /// commit that changes the document, where the author states which side of
    /// the header's line the change is on. It is `capi_abi_pin.py`'s shape one
    /// layer in: that pins the symbol set against the revision, this pins the
    /// document the symbols hand back.
    /// R2211 (open-debt item 565) — A SENDER THAT ABANDONS A CHAIN SAYS SO IN
    /// THE DOCUMENT, and is not filed under the receiver's inference.
    ///
    /// Both halves matter and they are different facts. `aborted_sender_dropped`
    /// is a HEALTHY sender whose TX pipeline could not obtain a batch
    /// mid-fragmentation; `aborted_out_of_order` is a LOSSY LINK. A consumer
    /// drawing a link-health view acts on one and not the other, and a document
    /// that summed them would be reporting a fault where there is none — which
    /// is why the control below asserts the out-of-order counter stayed at zero
    /// rather than only asserting the drop counter moved.
    ///
    /// The marker reaches the wire through `extfragment`'s own encoders and the
    /// session negotiates the patch level that arms it, so what this measures
    /// is the whole path: decode, projection, router verdict, fold, emit.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_sender_that_abandons_a_chain_is_counted_apart_from_a_lossy_link() {
        let d = crate::datagram_tests::marked_fragment_dissection(&[
            // A chain start, marked. Then the sender says it is not finishing.
            (0, true, true, false),
            (1, true, false, true),
        ]);
        let doc = census_json_where(&d, &crate::filter::Filter::any());
        assert!(
            doc.contains("\"begun\":1"),
            "the marked fragment starts a chain: {doc}"
        );
        assert!(
            doc.contains("\"aborted_sender_dropped\":1"),
            "the `0x3 Drop` marker must reach the document: {doc}"
        );
        assert!(
            doc.contains("\"aborted_out_of_order\":0"),
            "and must NOT be filed as a lossy link: {doc}"
        );
        assert!(
            doc.contains("\"refused_missing_start_marker\":0"),
            "nor as a reader that joined mid-chain: {doc}"
        );
    }

    /// R2211 (open-debt item 565) — A READER THAT JOINED MID-CHAIN IS NOT A
    /// RESOURCE SHORTFALL.
    ///
    /// With the markers armed, a fragment that would START a chain and carries
    /// no `0x2 First` is refused. For an OBSERVER that is the ordinary shape of
    /// attaching to a live flow, and summing it with the two pool refusals
    /// would tell a consumer to raise a quota that is not the problem.
    ///
    /// The CONTROL is the same fixture with the marker present: the identical
    /// bytes, one extension apart, must produce `begun` instead — so this test
    /// cannot pass by the fixture simply failing to reach the router.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_reader_that_joined_mid_chain_is_counted_apart_from_a_pool_refusal() {
        let joined = crate::datagram_tests::marked_fragment_dissection(&[(0, true, false, false)]);
        let doc = census_json_where(&joined, &crate::filter::Filter::any());
        assert!(
            doc.contains("\"refused_missing_start_marker\":1"),
            "an unmarked chain start on an armed session is refused: {doc}"
        );
        assert!(
            doc.contains("\"refused_peer_quota\":0")
                && doc.contains("\"refused_pool_exhausted\":0"),
            "and is not a resource shortfall: {doc}"
        );
        assert!(
            doc.contains("\"begun\":0"),
            "nor did it start a chain: {doc}"
        );

        let marked = crate::datagram_tests::marked_fragment_dissection(&[(0, true, true, false)]);
        let control = census_json_where(&marked, &crate::filter::Filter::any());
        assert!(
            control.contains("\"begun\":1")
                && control.contains("\"refused_missing_start_marker\":0"),
            "the control differs by ONE extension and must land in the other \
             counter, or the test above proves only that the fixture is inert: {control}"
        );
    }

    /// Census revision 24 — A RESTART IS COUNTED AS THE CHAIN IT STRANDED.
    ///
    /// The restarting fragment's own outcome is its new chain's (`begun`), so a
    /// count read off that outcome alone stays at 0; the router names the
    /// chain it ended beside it, and that word is what is counted. The control
    /// differs by one marker: the second fragment continues the chain instead.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_restart_is_counted_as_the_chain_it_stranded() {
        let restarted = crate::datagram_tests::marked_fragment_dissection(&[
            (0, true, true, false),
            (1, true, true, false),
        ]);
        let doc = census_json_where(&restarted, &crate::filter::Filter::any());
        assert!(
            doc.contains("\"begun\":2") && doc.contains("\"aborted_superseded\":1"),
            "two chains began and the first was stranded by the second: {doc}"
        );
        assert!(
            doc.contains("\"aborted_out_of_order\":0"),
            "a restart is not a lossy link: {doc}"
        );

        let continued = crate::datagram_tests::marked_fragment_dissection(&[
            (0, true, true, false),
            (1, true, false, false),
        ]);
        let control = census_json_where(&continued, &crate::filter::Filter::any());
        assert!(
            control.contains("\"begun\":1")
                && control.contains("\"continued\":1")
                && control.contains("\"aborted_superseded\":0"),
            "{control}"
        );
    }

    #[test]
    fn the_census_documents_key_set_is_pinned() {
        // R2457 (open-debt item 702) — the fixture CARRIES the contradicting
        // and unresolved records, and until this round it did not.
        //
        // `every_plane_capture` passes `contradicting: false`, so the
        // `unresolved[]` array was emitted EMPTY on every run of this test and
        // the keys of the object inside it reached no axis at all. Measured:
        // `"unresolved"` was in the pinned set and `"space"` and `"references"`
        // — which every row of it has carried since revision 1 — were not. A
        // population of zero reports green, so this pin has been silent about
        // that object for its whole life, and item 702's new `cause` would have
        // joined the same silence.
        //
        // The `contradicting` arm is what reaches it, and it brings the
        // contradiction plane's own keys with it — also previously unpinned,
        // for the same reason and now for neither.
        // Census revision 20 — AND THE FIXTURE CARRIES A SCOUT AND A HELLO. The
        // locator is what adds them, and they are what put a row in `ends[]`:
        // without one the array is emitted EMPTY on every run of this test and
        // the keys of the object inside it (`node`, `sender_end`) reach no axis,
        // which is the silence the paragraph above measured for `unresolved[]`.
        let doc = census_json_where(
            &every_plane_capture_with_file("demo/temp", Some("udp/192.168.1.9:7447"), true).0,
            &crate::filter::Filter::any(),
        );
        let mut seen = json_keys(&doc);
        // The ONE document that carries `ambiguous_zid_prefixes`: a selector
        // whose `zid` prefix begins two nodes of the capture. The key is absent
        // from every other document, so a population without this one would
        // leave the five keys the revision declares unmeasured and the pin
        // would be a claim about a shape nothing renders.
        let ambiguous = census_json_where(
            &crate::selector_zid_tests::twins_and_two_others(),
            &crate::filter::Filter::parse(crate::selector_zid_tests::AMBIGUOUS_SELECTOR)
                .expect("the selector parses"),
        );
        assert!(
            ambiguous.contains("\"ambiguous_zid_prefixes\""),
            "the population must hold the document the key arrives in: {ambiguous}"
        );
        seen.extend(json_keys(&ambiguous));
        seen.sort_unstable();
        seen.dedup();
        // R2100 (open-debt item 509) — the set MOVED to
        // `doc_revision::CENSUS_R1_KEYS`, beside the revision it belongs to.
        // R311y923 wrote it as a literal here, which pinned the shape for the
        // AUTHOR and told the CONSUMER nothing; the revision is what the
        // consumer reads, and a key set pinned in one file with a revision
        // declared in another is two facts that can disagree.
        //
        // MEASURED, not transcribed, at both addresses: this test printed the
        // set it saw and the table was filled from that printout.
        //
        // R2123 (open-debt item 453) — against the NEWEST revision rather than
        // `CENSUS_R1_KEYS` by name. That name was right while revision 2 was
        // an alias of revision 1, and it silently became a pin on a shape the
        // library had stopped emitting the moment a revision changed the set.
        // `newest` is what the four documents in `wz-capi-dissect` already
        // compare against, and the reason is the same: the consumer reads the
        // revision the document declares, not the first one that ever existed.
        let expected: Vec<&str> = crate::doc_revision::newest(crate::doc_revision::CENSUS)
            .expect("the census document has a revision")
            .keys
            .to_vec();
        assert_eq!(
            seen, expected,
            "the census document's key set moved; if that is deliberate, APPEND a \
             revision to `doc_revision::DOCUMENT_HISTORY` carrying the new set — and \
             if a key is going away, announce it in the previous revision's \
             `retiring` first, which is what makes a rename an edit a consumer can \
             follow instead of a break"
        );
    }

    /// THE CENSUS DOCUMENT SAYS WHICH END OF A DISCOVERY FLOW A NODE SENT FROM.
    ///
    /// # The claim, and where it was measured
    ///
    /// A consumer read a Scout and a Hello off one capture and found each zid
    /// under the right flow in `nodes[].flows`, while `links[]` held nothing for
    /// either: `links[]` is the only place the document says which END of a
    /// flow is which node, and it speaks only where both ends opened a
    /// handshake. So "this end of this datagram flow is node X" had no answer.
    ///
    /// # What the fixture is
    ///
    /// The shape of that capture, built here from this crate's own datagram
    /// builders: a SCOUT from `192.168.1.5:43210` to the scouting group, and a
    /// HELLO from `192.168.1.9:7447` back to the asker. The scout's flow is
    /// `{low 192.168.1.5:43210, high 224.0.0.224:7446}` and its sender is the
    /// low end; the hello's flow is `{low 192.168.1.5:43210, high
    /// 192.168.1.9:7447}` and its sender is the HIGH end. The two senders sit
    /// at opposite ends on purpose: a build that always wrote one word would
    /// pass either alone.
    ///
    /// The receiving end of each flow (the group, and the asker) is not in the
    /// document, because neither message names it.
    #[test]
    fn a_discovery_datagram_seats_its_sender_at_one_end_of_its_flow() {
        let (d, _) =
            every_plane_capture_with_file("demo/temp", Some("udp/192.168.1.9:7447"), false);
        let census = crate::node::nodes(&d);
        let doc = nodes_json(&census);
        let index_of = |zid: &[u8]| {
            census
                .nodes()
                .iter()
                .position(|n| n.zid == zid)
                .expect("the capture named this zid")
        };
        let flow_text = |low: ([u8; 4], u32), high: ([u8; 4], u32)| {
            let flow = d
                .datagram_flows()
                .iter()
                .map(|f| f.flow)
                .find(|f| {
                    f.low.port == low.1
                        && f.high.port == high.1
                        && f.low.addr() == low.0
                        && f.high.addr() == high.0
                })
                .expect("the datagram flow is in the capture");
            let mut text = String::new();
            push_flow(&flow, &mut text);
            text
        };
        let scout = alloc::format!(
            "{{\"node\":{},\"sender_end\":\"low\",\"flow\":{}}}",
            index_of(&[0x11, 0x22, 0x33, 0x44]),
            flow_text(([192, 168, 1, 5], 43210), ([224, 0, 0, 224], 7446)),
        );
        let hello = alloc::format!(
            "{{\"node\":{},\"sender_end\":\"high\",\"flow\":{}}}",
            index_of(&[0x55, 0x66, 0x77, 0x88]),
            flow_text(([192, 168, 1, 5], 43210), ([192, 168, 1, 9], 7447)),
        );
        assert!(
            doc.contains(&alloc::format!("\"ends\":[{scout},{hello}]")),
            "the scout's sender is the low end of its flow and the hello's the \
             high end of its own, and nothing else is seated: {doc}"
        );
    }

    // R2100 (open-debt item 509) — `json_keys` MOVED to
    // `crate::doc_revision`, and is `pub` there. Two crates now take key-set
    // pins (`wz-capi-dissect` owns four of the six documents), and a second
    // copy of the extractor over there would be a second opinion about what a
    // KEY is — the same argument this function's own doc makes about parsers.
    use crate::doc_revision::json_keys;

    /// R311y920 (open-debt item 380) — A WIRE STRING FULL OF JSON
    /// METACHARACTERS LEAVES EVERY DOCUMENT WELL-FORMED.
    ///
    /// # Why a property test and not a lint
    ///
    /// Item 380 is the residue of three real leaks (the node plane's
    /// `locators` and two interest keyexprs) and it says why the obvious guard
    /// does not work: a static rule for "a wire string reaches JSON without
    /// `escape_into`" would need an exemption per SAFE site, and today's safe
    /// sites — enum names, hex zids, fixed strings — outnumber the unsafe ones,
    /// so the exemption table would be longer than the findings. R311y889's own
    /// rule refuses a lint in that shape.
    ///
    /// So the guard is the harm instead of its cause: push a hostile string
    /// through the wire and require the DOCUMENT to still parse. That covers
    /// the fourth site, and the fifth, without naming any of them.
    ///
    /// # What is hostile, and why each character is here
    ///
    /// `"` and `\` are the two a naive writer breaks on. U+0001 is the one a
    /// writer that handles those two still breaks on, because JSON forbids raw
    /// control characters below U+0020 rather than merely discouraging them.
    /// The newline is the same class and the one a human notices. U+00FC is
    /// legal raw and is here as the control arm: a "writer" that escaped
    /// everything non-ASCII would still pass, so the assertion below also
    /// requires the string to arrive.
    #[test]
    fn a_wire_string_of_json_metacharacters_leaves_every_document_well_formed() {
        const HOSTILE: &str = "de\"mo/a\\b\u{1}c\nd/\u{fc}";
        // R311y927 (item 456) — the hostile string now rides a SECOND wire
        // field. The keyexpr alone left the node plane's `locators` unmeasured
        // here, and a probe proved it: deleting this module's locator escaper
        // outright left this test passing, because no locator in the fixture
        // carried anything that needed escaping. The report has a guard of its
        // own for locators; it judges the REPORT document and says nothing
        // about the census, which is written by different code.
        const HOSTILE_LOCATOR: &str = "tcp/a\"b\\c\u{1}d";
        // `file` is read only by the field-document arm below, which is behind
        // `dissect`; underscored rather than cfg'd so the fixture call reads
        // the same in both builds.
        let (d, _file) = every_plane_capture_with_file(HOSTILE, Some(HOSTILE_LOCATOR), false);

        let census = census_json_where(&d, &crate::filter::Filter::any());
        crate::payload::json_wellformed(census.as_bytes()).unwrap_or_else(|e| {
            panic!("the CENSUS document is not JSON: {e:?}\n{census}");
        });

        // The wire string must actually REACH the document. Without this a
        // plane that dropped the keyexpr entirely would pass -- the same
        // "population of zero is green" this workspace keeps paying for.
        assert!(
            census.contains("de\\\"mo/a\\\\b"),
            "the hostile keyexpr never reached the census: {census}"
        );

        // The REPORT is a second writer over the same tables (open-debt item
        // 379 is that this crate has two escapers), so a document that only
        // asserted the census would say nothing about it.
        let table = crate::agg::aggregate(&d);
        let report = crate::report::CaptureReport::of(&d)
            .with_throughput(&table)
            .to_json();
        crate::payload::json_wellformed(report.as_bytes()).unwrap_or_else(|e| {
            panic!("the REPORT document is not JSON: {e:?}\n{report}");
        });
        assert!(
            report.contains("de\\\"mo/a\\\\b"),
            "the hostile keyexpr never reached the report: {report}"
        );

        // The LOCATOR, on the plane this module writes. Asserted arriving
        // before the parse below is judged, because a census that dropped the
        // node would parse perfectly and measure nothing.
        assert!(
            census.contains("tcp/a\\\"b\\\\c"),
            "the hostile locator never reached the census: {census}"
        );

        // The FIELD document, which no test could reach before the fixture
        // handed back the capture file. It carries walked field NAMES and
        // VALUES, and the keyexpr arrives as one of those values, so the same
        // class lives in it.
        //
        // Behind `dissect` because the module is: that feature is default-off
        // so an MCU build is not charged for a desktop reader's walker, and
        // Layer C1bt builds this crate with default features to say so. The
        // capture file above is built either way -- it is the fixture's own
        // packets and costs nothing to keep honest.
        #[cfg(feature = "dissect")]
        {
            let fields = crate::fields_json::fields_json(&d, &_file, None, None);
            crate::payload::json_wellformed(fields.as_bytes()).unwrap_or_else(|e| {
                panic!("the FIELD document is not JSON: {e:?}\n{fields}");
            });
            assert!(
                fields.contains("de\\\"mo/a\\\\b"),
                "the hostile keyexpr never reached the field document: {fields}"
            );

            // R311y929 (item 464) — the same document with RULES DECLARED, so
            // the payload block's own writers run at all.
            //
            // Without a declaration `push_decoding` answers `NoRules` and
            // returns, which item 464 measured: the escaper in the `NoRule`
            // arm could be deleted with this guard still green, because no
            // capture in the suite ever reached that arm. A rule whose pattern
            // matches nothing here takes it, and the keyexpr it reports is the
            // hostile one.
            let mut map = crate::payload::formats::FormatMap::new();
            map.declare("other/topic=protobuf")
                .expect("a literal pattern and a built-in format");
            let declared = crate::payload_decode::Declarations::new(&map);
            let ruled = crate::fields_json::fields_json(&d, &_file, None, Some(&declared));
            crate::payload::json_wellformed(ruled.as_bytes()).unwrap_or_else(|e| {
                panic!("the RULED field document is not JSON: {e:?}\n{ruled}");
            });
            // The needle is split across a `concat!` on purpose. The key-set
            // sweep further down reads THIS FILE for `"key":` literals, and
            // `state` is `payload_decode`'s key rather than one this module
            // writes -- declaring it unreached here would be false, and
            // weakening the assertion to drop the key would measure less. So
            // the literal is spelled in two pieces, which the sweep does not
            // join. R311y928 hit the same class with an example in a comment.
            assert!(
                ruled.contains(concat!("\"state", "\":\"no_rule\"")),
                "the payload block must have taken the no_rule arm, or this \
                 measures the same thing the block above already did: {ruled}"
            );
            assert!(
                ruled.contains("de\\\"mo/a\\\\b"),
                "the hostile keyexpr never reached the ruled field document: {ruled}"
            );
        }
    }

    /// R311y919 (open-debt item 452) — EVERY ANCHOR THIS DOCUMENT EMITS NAMES
    /// ITS COORDINATE SPACE.
    ///
    /// # The defect, and why the node plane is the sharp end
    ///
    /// `PassiveFrame::stream_offset` carries two different kinds of number: a
    /// byte offset absolute within ONE DIRECTION of a stream, and the INDEX of
    /// the packet on a datagram link. R311y918 gave `AnchorSpace` to the
    /// enumeration that knows, and fixed the throughput row's pair, but the
    /// SURFACES still print bare numbers.
    ///
    /// The node plane is worse than unlabelled: its field is called
    /// `first_packet`, and over a TCP flow the value is a byte offset. The name
    /// is not missing, it is WRONG — which is the failure a reader cannot
    /// detect, because a plausible small integer under a plausible name reads
    /// as an answer.
    ///
    /// # Both values, so the label cannot be hardwired
    ///
    /// The stream capture must say `stream_byte` and the datagram capture must
    /// say `packet`. A build that emitted one constant would pass either half
    /// alone.
    #[test]
    fn every_anchor_this_document_emits_names_its_coordinate_space() {
        let over_tcp = census_json_where(
            &every_plane_capture("demo/temp"),
            &crate::filter::Filter::any(),
        );
        // PER PLANE, by adjacency. Asserting only that the word appears
        // somewhere would let ONE labelled plane stand for four, which is the
        // failure this whole item is about -- a number that reads as answered
        // because its neighbour was.
        // R2123 (open-debt item 453) — and the rename is DONE. R2119 spelled
        // the node plane's needle as the pair `first_anchor:0,first_packet:0`
        // specifically so the round that drops the old key would have to come
        // back and delete half of a literal, which is a smaller and louder
        // edit than relaxing an assertion. This is that edit.
        // R2456 (open-debt item 701) — the node plane's needle carries its PAIR
        // now, which is what moved this literal: `last_anchor` and
        // `anchors_exact` sit between the two keys R2123 left adjacent. Kept as
        // one long literal rather than shortened back to `"first_anchor"`,
        // because adjacency is the whole point of this list — a needle that
        // matched the throughput row's key would let one labelled plane stand
        // for the node plane it is not.
        for anchor in [
            "\"first_anchor\"", // the throughput rows
            // the node census: the pair, and the flag that says it is one
            "\"first_anchor\":0,\"last_anchor\":0,\"anchors_exact\":true,\"wire_bytes\"",
            "\"declared_at\"", // the interest declarations
            "\"asked_at\"",    // the interest requests
        ] {
            assert!(
                over_tcp.contains(anchor),
                "the fixture must actually reach the plane carrying {anchor}: {over_tcp}"
            );
            let labelled = alloc::format!("\"offset_space\":\"stream_byte\",{anchor}");
            assert!(
                over_tcp.contains(&labelled),
                "the anchor {anchor} is emitted with no space beside it, so a \
                 reader cannot tell a byte offset from a packet index: {over_tcp}"
            );
        }
        // And the retired key is GONE, not merely unmentioned. Asserting its
        // absence is what makes the second step of the dance a checked event
        // rather than an edit someone believes they made.
        assert!(
            !over_tcp.contains("first_packet"),
            "`first_packet` was announced as retiring in census revision 2 and \
             this revision drops it; it is still in the document: {over_tcp}"
        );
        // The planes, after `observed`: its interval is the capture packets the
        // walk resolved every message to, on every link, and says so.
        let planes = &over_tcp[over_tcp
            .find(",\"keyexprs\":")
            .expect("the document holds its planes")..];
        assert!(
            !planes.contains("\"offset_space\":\"packet\""),
            "and over TCP none of the planes' anchors is a packet index: {over_tcp}"
        );
        assert!(
            over_tcp.contains("\"interval\":{\"offset_space\":\"packet\",\"first\":"),
            "while what the census observed is named a packet interval on every \
             link: {over_tcp}"
        );

        let over_udp = census_json_where(&datagram_capture(), &crate::filter::Filter::any());
        assert!(
            over_udp.contains("\"offset_space\":\"packet\",\"first_anchor\""),
            "a datagram capture's anchors ARE packet indices and the label must \
             follow the wire rather than being a constant: {over_udp}"
        );
    }

    /// R2206 (open-debt item 561) — AND THE SERIAL LINE NAMES ITS SPACE TOO,
    /// which is the arm the test above did not have and the hole the item fell
    /// into.
    ///
    /// # Why it is a test of its own and not a third arm up there
    ///
    /// So that it FAILS BY ITS OWN NAME. The stream and datagram arms above
    /// share a `#[test]`, and a defect in the coordinate path reds the first of
    /// them and stops — which is what a reader would then go and look at. A
    /// serial line is a third producer, reached through neither of those two
    /// fixtures, and its own red is what says so.
    ///
    /// # What it holds
    ///
    /// A serial link is datagram-flowed
    /// (`vendor/zenoh-pico/src/link/unicast/serial.c:68`): one COBS frame
    /// carries one transport message, and the reader anchors it to the CAPTURE
    /// PACKET the frame completed in. The document said `stream_byte` for it
    /// anyway — from a hand-written match over the message lists that no test
    /// reached — so every plane emitted a packet index under the word that
    /// tells a consumer to add byte spans to it. Both directions are asserted:
    /// the word that must appear, and the word that must not.
    #[test]
    fn a_serial_lines_anchors_are_named_packet_indices_in_the_document() {
        let over_serial = census_json_where(&serial_capture(), &crate::filter::Filter::any());
        assert!(
            over_serial.contains("\"first_anchor\""),
            "the serial fixture must actually reach a plane that emits an \
             anchor, or the two assertions below are over an empty document: \
             {over_serial}"
        );
        assert!(
            over_serial.contains("\"offset_space\":\"packet\",\"first_anchor\""),
            "a serial line's anchors are capture PACKET INDICES -- the reader \
             hands the packet's own index to the datagram coordinate path -- \
             and the label must say so: {over_serial}"
        );
        assert!(
            !over_serial.contains("\"offset_space\":\"stream_byte\""),
            "and none of them may be labelled a byte offset: that is item 561, \
             and it is the label a consumer adds a message-relative span to: \
             {over_serial}"
        );
    }

    /// R2206 (open-debt item 561) — a one-line SERIAL capture, the third arm of
    /// the label test above.
    ///
    /// Declared rather than sniffed, exactly as `--serial` does it and for the
    /// reason `crate::serial`'s module doc gives: the pseudo-header of
    /// `LINKTYPE_RTAC_SERIAL` cannot be verified from this machine, so nothing
    /// here parses one. The INIT is the LINK's own handshake -- counted, not
    /// decoded -- and what it does here is settle which wire is which so the
    /// line stops holding its frames back.
    fn serial_capture() -> Dissection {
        use wz_session_core::serial_link::{encode_frame, SERIAL_FLAG_INIT};

        const SERIAL_LINKTYPE: u32 = 250;
        let wire = crate::datagram_tests::frame_carrying(&push(
            sender_space(0, Some("demo/temp")),
            &[0u8; 8],
        ));
        let mut d = Dissection::new();
        d.declared_serial_linktypes = alloc::vec![SERIAL_LINKTYPE];
        d.push_packet_on(
            SERIAL_LINKTYPE,
            0,
            0,
            None,
            &encode_frame(SERIAL_FLAG_INIT, &[]).expect("a handshake frame encodes"),
        );
        d.push_packet_on(
            SERIAL_LINKTYPE,
            1,
            0,
            None,
            &encode_frame(0, &wire).expect("a one-message frame encodes"),
        );
        d.finish();
        d
    }

    /// A one-flow DATAGRAM capture, the control arm for the label above.
    fn datagram_capture() -> Dissection {
        let mut d = Dissection::new();
        let wire = crate::datagram_tests::frame_carrying(&push(
            sender_space(0, Some("demo/temp")),
            &[0u8; 8],
        ));
        d.push_packet(
            LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::udp_packet([10, 0, 0, 1], 43210, [10, 0, 0, 2], 7447, &wire),
        );
        d.finish();
        d
    }

    /// R311y851 — EVERY PLANE CARRIES WHAT THE CAPTURE NAMED.
    ///
    /// The claim is not "the emitter produced JSON": a document of four empty
    /// tables is JSON and says nothing. Each assertion names a fact that is
    /// only in the document because the plane beneath it read it off the wire
    /// -- the keyexpr string, both zids, the correlated query, and the payload
    /// declaration -- so a plane wired to the wrong walk fails here rather than
    /// rendering an honest-looking zero.
    /// One plane's own slice of the document.
    ///
    /// Asserting against the WHOLE document would let one plane satisfy
    /// another's assertion — `"keyexpr":"demo/q"` appears in the keyexpr rows
    /// as well as the exchange rows, so a census whose exchange plane was wired
    /// to an empty table passed the naive form. Measured: that is exactly what
    /// happened when this test was first written, and it is why the slicing
    /// exists rather than being a tidiness.
    /// `key` carries its own leading delimiter so it names the DOCUMENT-level
    /// key and not a same-named field inside a row — `payloads` is both a plane
    /// and a column of the payload plane's rows, and the first cut of this
    /// helper sliced at the column.
    fn plane<'a>(json: &'a str, key: &str) -> &'a str {
        let at = json
            .find(key)
            .unwrap_or_else(|| panic!("{key} missing from the census: {json}"));
        let rest = &json[at + key.len()..];
        let bytes = rest.as_bytes();
        assert_eq!(bytes.first(), Some(&b'{'), "a plane is an object: {rest}");
        // Balanced braces, STRING-AWARE: a keyexpr is bytes a peer chose and
        // can hold a brace, so counting them blind would end the slice inside a
        // row. The escape state is tracked for the same reason `\"` exists.
        let (mut depth, mut in_str, mut escaped) = (0usize, false, false);
        for (i, &b) in bytes.iter().enumerate() {
            if in_str {
                match (escaped, b) {
                    (true, _) => escaped = false,
                    (false, b'\\') => escaped = true,
                    (false, b'"') => in_str = false,
                    _ => {}
                }
                continue;
            }
            match b {
                b'"' => in_str = true,
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &rest[..=i];
                    }
                }
                _ => {}
            }
        }
        panic!("the plane under {key} never closed: {rest}");
    }

    #[test]
    fn every_plane_carries_what_the_capture_named() {
        let json = census_json(&every_plane_capture("demo/temp"));

        // The keyexpr plane: the literal, and the bytes under it.
        let keyexprs = plane(&json, ",\"keyexprs\":");
        assert!(
            keyexprs.contains("\"keyexpr\":\"demo/temp\""),
            "the key the Put travelled under is missing: {keyexprs}"
        );
        assert!(
            keyexprs.contains("\"payload_bytes\":5"),
            "the payload was not sized: {keyexprs}"
        );

        // The node plane: BOTH zids, and the link between them.
        let nodes = plane(&json, ",\"nodes\":");
        assert!(
            nodes.contains("\"zid\":\"a1a1a1a1\"") && nodes.contains("\"zid\":\"b2b2b2b2\""),
            "both ends named themselves and must both appear: {nodes}"
        );
        assert!(
            nodes.contains("\"links\":[{\"a\":0,\"b\":1"),
            "a handshake both ways is a link between the two: {nodes}"
        );

        // The query plane: the exchange correlated, closed, AND timed.
        let exchanges = plane(&json, ",\"exchanges\":");
        assert!(
            exchanges.contains("\"keyexpr\":\"demo/q\""),
            "the queried key is missing: {exchanges}"
        );
        assert!(
            exchanges.contains("\"requests\":1,\"completed\":1"),
            "the ResponseFinal must close the exchange: {exchanges}"
        );
        assert!(
            exchanges.contains("\"first_reply\":{\"count\":1"),
            "a correlated exchange with two capture clocks is a SAMPLE, and a \
             delay nobody can read is the half of this plane a reader needs: \
             {exchanges}"
        );

        // The payload plane: a declaration was judged rather than counted.
        let payloads = plane(&json, ",\"payloads\":");
        assert!(
            payloads.contains("\"consistent\":2"),
            "both payloads were judged against their own declaration: {payloads}"
        );
        assert!(
            payloads.contains("\"contradictions\":[]"),
            "and neither contradicted it: {payloads}"
        );

        // R311y869 — the INTEREST plane: both declarations, from the two sides
        // that made them, and the coverage joining them to the rows above.
        let interests = plane(&json, ",\"interests\":");
        assert!(
            interests.contains(
                "\"kind\":\"subscriber\",\"declarer\":\"a\",\
                 \"declarer_zid\":\"a1a1a1a1\",\"id\":1,\"keyexpr\":\"demo/**\""
            ),
            "A's subscriber is missing: {interests}"
        );
        // Round 2016 (item 268) — and the two declarations name DIFFERENT
        // zids, which is the half a join reading one end would fail. This
        // fixture had both ends' handshakes all along; nothing was asking.
        assert!(
            interests.contains("\"declarer\":\"b\",\"declarer_zid\":\"b2b2b2b2\""),
            "B's queryable must name B: {interests}"
        );
        assert!(
            interests.contains(
                "\"kind\":\"queryable\",\"declarer\":\"b\",\
                 \"declarer_zid\":\"b2b2b2b2\",\"id\":2,\"keyexpr\":\"demo/q\""
            ),
            "B's queryable is missing, so the plane read one direction only: \
             {interests}"
        );
        // THE JOIN over a LITERAL pattern, which every build can evaluate: the
        // queryable B declared covers exactly the key the query arrived on.
        assert!(
            interests.contains("\"declaration\":1,\"keys\":[\"demo/q\"]"),
            "the queryable must cover the key it was declared for: {interests}"
        );
        assert!(
            interests.contains("\"narrowed_by_selector\":false"),
            "a declaration is not a record a selector describes, and the plane \
             must say so rather than leave it inferred: {interests}"
        );

        // R311y870 — THE QUESTION, and the finding that only the pair can
        // state. A asked B for its SUBSCRIBERS; B declared a queryable and
        // nothing else, so the ask went unanswered — which no count of the
        // declarations above can express.
        assert!(
            interests.contains("\"asker\":\"a\",\"id\":9,\"mode\":\"current\",\"answers\":0"),
            "the request is missing from the document: {interests}"
        );
        assert!(
            interests.contains("\"unanswered\":[0]"),
            "and the finding with it: {interests}"
        );
        assert!(
            interests.contains("\"unclosed\":[]"),
            "nothing was answered, so nothing is a truncated answer: {interests}"
        );
        assert!(
            interests.contains("\"solicited_by\":null"),
            "the declarations here were spontaneous, and the field says so \
             rather than being absent: {interests}"
        );

        // THE JOIN over a WILDCARD, which is the assertion a listing could not
        // satisfy: `demo/**` covers BOTH rows the keyexpr plane reports, which
        // no prefix comparison against `demo/temp` would produce.
        //
        // The two arms below are ONE claim seen from both builds, on the same
        // bytes: where the matcher exists the document reports coverage, and
        // where it does not it reports that it cannot tell. Neither may report
        // a confident zero, and the second arm is the only place that is
        // checkable.
        #[cfg(feature = "filter-wildcards")]
        {
            assert!(
                interests.contains("\"keys\":[\"demo/q\",\"demo/temp\"]"),
                "the subscriber's wildcard must cover the traffic: {interests}"
            );
            assert!(
                interests.contains("\"unclaimed\":[]")
                    && interests.contains("\"unclaimed_exact\":true,\"judged\":2"),
                "both declarations were judged and nothing went unasked-for: \
                 {interests}"
            );
        }
        #[cfg(not(feature = "filter-wildcards"))]
        {
            assert!(
                interests.contains("\"undecidable\":[0]"),
                "a wildcard this build cannot evaluate must be named as such: \
                 {interests}"
            );
            assert!(
                interests.contains("\"silent\":[]"),
                "and never as a declaration that matched nothing: {interests}"
            );
            assert!(
                interests.contains("\"unclaimed\":[\"demo/temp\"]")
                    && interests.contains("\"unclaimed_exact\":false"),
                "so the unclaimed list is a floor and says so: {interests}"
            );
        }
    }

    /// THE CENSUS NAMES A NODE THE WAY ZENOHD LOGS IT: `zid` on the
    /// node plane and `declarer_zid` on the interest plane are zenoh's spelling,
    /// not the wire bytes in the order they arrived.
    ///
    /// The two zids are NOT palindromes, and that is the whole test. The shared
    /// fixture's `a1a1a1a1` and `b2b2b2b2` read the same reversed, so a census
    /// that wrote each wire byte in turn passed every assertion above while
    /// naming a node `584f1edb…` that zenohd logs as `af0b5b89…`. Here
    /// `01 02 03 04` is `4030201` (the little-endian id read as a `u128`, a
    /// leading zero nibble dropped) and `b1 b2 b3 b4` is `b4b3b2b1`, so the
    /// order, the reversal and the leading-zero rule are each visible.
    ///
    /// The wire spelling is asserted ABSENT, not only the new one present: a
    /// renderer that emitted both, or the wrong one first, must not pass.
    #[test]
    fn the_census_names_a_node_by_the_spelling_zenoh_prints() {
        let zid_a = [0x01u8, 0x02, 0x03, 0x04];
        let zid_b = [0xB1u8, 0xB2, 0xB3, 0xB4];
        let (d, _file) = every_plane_capture_with_zids("demo/temp", None, false, &zid_a, &zid_b);
        let json = census_json(&d);

        let nodes = plane(&json, ",\"nodes\":");
        assert!(
            nodes.contains("\"zid\":\"4030201\"") && nodes.contains("\"zid\":\"b4b3b2b1\""),
            "both nodes must be named in zenoh's spelling: {nodes}"
        );
        assert!(
            !nodes.contains("01020304") && !nodes.contains("b1b2b3b4"),
            "the wire order must not be what the node plane prints: {nodes}"
        );

        let interests = plane(&json, ",\"interests\":");
        assert!(
            interests.contains("\"declarer\":\"a\",\"declarer_zid\":\"4030201\""),
            "A's declaration must name A in zenoh's spelling: {interests}"
        );
        assert!(
            interests.contains("\"declarer\":\"b\",\"declarer_zid\":\"b4b3b2b1\""),
            "and B's must name B: {interests}"
        );
        assert!(
            !interests.contains("01020304") && !interests.contains("b1b2b3b4"),
            "the wire order must not be what the interest plane prints: {interests}"
        );
    }

    /// R311y851 — A KEYEXPR IS WIRE INPUT, SO IT IS ESCAPED.
    ///
    /// A suffix is bytes a peer chose. One `"` in it turns a hand-rolled
    /// emitter's output into a document that no longer parses, and every
    /// consumer of this ABI reads it with a real JSON reader -- so the failure
    /// is not a cosmetic one, it is the whole census becoming unreadable
    /// because of one publisher.
    #[test]
    fn a_keyexpr_a_peer_chose_cannot_break_the_document() {
        let json = census_json(&every_plane_capture("demo/a\"b"));
        assert!(
            json.contains(r#""keyexpr":"demo/a\"b""#),
            "the quote must be escaped, not emitted raw: {json}"
        );
        // And the naive form is genuinely absent -- without this the assertion
        // above would also hold for a document that emitted BOTH.
        assert!(
            !json.contains("\"keyexpr\":\"demo/a\"b\""),
            "an unescaped copy would still break the parse: {json}"
        );
    }

    /// R311y854 — A SELECTOR NARROWS THREE PLANES AND LEAVES THE NODE PLANE
    /// WHOLE, and the document says which is which.
    ///
    /// The asymmetry is the finding a consumer would otherwise get wrong. Three
    /// planes take the selector; the node plane has no `_where` entry point,
    /// because a node is not a record the selector's terms describe. A reader
    /// who assumed otherwise would read "both zids are still here" as a filter
    /// that did nothing.
    ///
    /// Driven against the UNFILTERED census of the same capture, so what is
    /// asserted is a DIFFERENCE. Without that arm an emitter that had simply
    /// stopped reporting `demo/q` would pass.
    #[test]
    fn a_selector_narrows_three_planes_and_leaves_the_node_plane_whole() {
        let d = every_plane_capture("demo/temp");
        let whole = census_json(&d);
        assert!(
            plane(&whole, ",\"keyexprs\":").contains("\"keyexpr\":\"demo/q\""),
            "the CONTROL must carry the key the selector will reject: {whole}"
        );

        let filter = crate::filter::Filter::parse("key == demo/temp").expect("compiles");
        let narrowed = census_json_where(&d, &filter);

        let keyexprs = plane(&narrowed, ",\"keyexprs\":");
        assert!(
            keyexprs.contains("\"keyexpr\":\"demo/temp\""),
            "the matching key must survive: {keyexprs}"
        );
        assert!(
            !keyexprs.contains("\"keyexpr\":\"demo/q\""),
            "the rejected key must be gone: {keyexprs}"
        );
        assert!(
            keyexprs.contains("\"narrowed_by_selector\":true"),
            "and the plane must say it was narrowed: {keyexprs}"
        );
        assert!(
            keyexprs.contains("\"selection\":{\"matched\":1,\"rejected\":2,\"undecided\":0}"),
            "the rejected records are COUNTED, not merely absent -- a plane \
             that dropped rows silently is a short total that looks whole: \
             {keyexprs}"
        );

        let exchanges = plane(&narrowed, ",\"exchanges\":");
        assert!(
            !exchanges.contains("\"keyexpr\":\"demo/q\""),
            "the query plane takes the selector too: {exchanges}"
        );

        let nodes = plane(&narrowed, ",\"nodes\":");
        assert!(
            nodes.contains("\"zid\":\"a1a1a1a1\"") && nodes.contains("\"zid\":\"b2b2b2b2\""),
            "the node plane is NOT narrowed and must still hold both: {nodes}"
        );
        assert!(
            nodes.contains("\"narrowed_by_selector\":false"),
            "and it must say so, or a reader reads the surviving nodes as a \
             filter that did nothing: {nodes}"
        );
    }

    /// R311y851 — and in a build that CAN feed them, the two gated planes are
    /// tables rather than `null`.
    ///
    /// The other half of the pair the ungated module asserts. Without this,
    /// "absent means the build cannot see it" would rest on one arm, and an
    /// emitter that answered `null` unconditionally would satisfy it.
    #[test]
    fn a_build_that_can_feed_a_plane_reports_a_table() {
        let json = census_json(&every_plane_capture("demo/temp"));
        assert!(
            !json.contains("\"exchanges\":null") && !json.contains("\"payloads\":null"),
            "a plane this build CAN feed must not report itself absent: {json}"
        );
    }

    /// This module's own source, so the key set can be read from the WRITER
    /// rather than only from what one capture happened to produce.
    const SOURCE: &str = include_str!("census_json.rs");

    /// Every `"key":` literal this module can write.
    ///
    /// Deliberately over-inclusive and with NO exclusion list: it sweeps the
    /// whole file, tests included, so a literal cannot escape by living in a
    /// place the sweep was told to skip. Item 400's warning is about filters
    /// that carry exemptions; this one carries none, and every literal it finds
    /// must be accounted for below in one list or the other.
    fn emitter_key_literals() -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut rest = SOURCE;
        // The literals appear inside Rust string literals as an escaped quote,
        // the key, an escaped quote and a colon -- so on disk: backslash,
        // quote, key, backslash, quote, colon. Spelled in words rather than
        // shown, because the sweep below reads THIS FILE and an example would
        // be picked up as a key of its own. It was: the first run reported
        // `name`, which was the example this comment used to carry.
        while let Some(at) = rest.find("\\\"") {
            let after = &rest[at + 2..];
            let Some(end) = after.find("\\\"") else { break };
            let name = &after[..end];
            let tail = &after[end + 2..];
            if tail.starts_with(':')
                && !name.is_empty()
                && name
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
            {
                out.push(name);
            }
            rest = after;
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// R311y928 (open-debt item 458) — EVERY KEY THIS MODULE CAN WRITE IS
    /// EITHER OBSERVED BY THE PIN OR DECLARED UNREACHED.
    ///
    /// # The direction the pin could not see
    ///
    /// `the_census_documents_key_set_is_pinned` reads the keys one capture
    /// produced. That is the wire truth and it is worth pinning, but its
    /// population is a FIXTURE: a key emitted only under a condition that
    /// capture never reaches is in neither direction of the assertion, because
    /// the set it compares against is built from the same document. A probe
    /// measured it -- a `probe_conditional` key added to the node plane behind
    /// an unreachable byte count left that test at 1 passed.
    ///
    /// # Why this is a second test and not a wider fixture
    ///
    /// Item 458's own candidate was a second capture, and R311y927's locator
    /// capture was tried first: the union of the two key sets is IDENTICAL to
    /// the first alone, measured rather than assumed. A capture that reaches
    /// every conditional branch does not exist, which item 458 says outright.
    ///
    /// So the writer is the denominator instead. What a fixture cannot reach is
    /// named here, in a list that is itself pinned, and a NEW conditional key
    /// lands in neither list until its author puts it in one.
    #[test]
    fn every_key_this_module_can_write_is_observed_or_declared_unreached() {
        let doc = census_json_where(
            &every_plane_capture("demo/temp"),
            &crate::filter::Filter::any(),
        );
        // R311y930 (item 465) — a SECOND capture that carries contradictions,
        // so the payload finding clause runs at all. Its keys join the observed
        // set rather than replacing it: the plain capture is what every other
        // assertion in this module measures and it stays untouched.
        let (contradicting, _) = every_plane_capture_with_file("demo/temp", None, true);
        let finding = census_json_where(&contradicting, &crate::filter::Filter::any());
        // MEASURED: both records report `not_json`. The bytes that are not
        // UTF-8 do NOT reach `Mismatch::NotUtf8` here -- the JSON scanner
        // answers first and says so in `why` ("not UTF-8, which RFC 8259
        // requires of a JSON text"). The first draft of this assertion looked
        // for `not_utf8` and the dump is what corrected it.
        assert!(
            finding.contains(concat!("\"reason", "\":\"not_json\"")),
            "the contradicting capture must have produced a finding, or the \
             union below is the plain capture's set again: {finding}"
        );
        // R311y931 (item 465) — the same capture also carries a keyexpr id it
        // never declares, which is the ONLY writer of `space` and
        // `references`. Asserted here for the same reason as the line above:
        // a clause that did not run cannot widen the set.
        assert!(
            finding.contains(concat!("\"references", "\":2")),
            "the unresolved alias must have been counted twice, or the \
             `references` key below is unmeasured: {finding}"
        );
        // Census revision 20 — a THIRD capture, with a scout and a hello in it,
        // which is the only writer of the keys of an `ends[]` row. The plain
        // capture is all TCP, so its `ends` array is empty and `node` and `sender_end`
        // inside a row are conditional on a message that names its sender.
        let (discovering, _) =
            every_plane_capture_with_file("demo/temp", Some("udp/192.168.1.9:7447"), false);
        let seated = census_json_where(&discovering, &crate::filter::Filter::any());
        assert!(
            seated.contains(concat!("\"ends", "\":[{")),
            "the discovering capture must have seated a sender, or the union \
             below is the plain capture's set again: {seated}"
        );
        let mut observed = json_keys(&doc);
        observed.extend(json_keys(&finding));
        observed.extend(json_keys(&seated));
        observed.sort_unstable();
        observed.dedup();

        // MEASURED, not transcribed: written first as an empty table so the
        // failure printed the real difference.
        // R311y930 took this list from five to three and R311y931 emptied it,
        // and BOTH times the list's own stale-exemption arm is what reported
        // the change rather than a reader noticing. That arm is the reason an
        // empty list is safe to keep: it is not a place a key can hide, it is
        // a place a key is named while nothing produces it.
        //
        // Empty is not the goal and is not a milestone. Item 465 says so and
        // it is right: a clause no capture can reach belongs here with the
        // reason it cannot, and the next such clause should be ADDED rather
        // than chased. What emptied it was two fixtures, not one -- a
        // contradicting payload for the finding clause and an undeclared
        // keyexpr id for the alias clause.
        const UNREACHED: [&str; 0] = [];

        let literals = emitter_key_literals();
        assert!(
            !literals.is_empty(),
            "no key literal was read out of this module's source, so this test \
             measured nothing"
        );
        let missing: Vec<&str> = literals
            .iter()
            .copied()
            .filter(|k| !observed.contains(k) && !UNREACHED.contains(k))
            .collect();
        assert!(
            missing.is_empty(),
            "this module can write {missing:?}, and no capture in the suite \
             produces them -- either give a fixture that reaches the condition, \
             or add them to UNREACHED with the round that decided so"
        );

        // And the other direction: a name in UNREACHED that the fixture now
        // DOES produce is a stale exemption, which is how a list like this
        // rots into a place to hide a key.
        let stale: Vec<&str> = UNREACHED
            .iter()
            .copied()
            .filter(|k| observed.contains(k))
            .collect();
        assert!(
            stale.is_empty(),
            "{stale:?} are declared unreached but the capture emits them -- \
             delete them from UNREACHED"
        );
    }
}
