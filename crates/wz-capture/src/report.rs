// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y615 (§1.1f) — the EXPORT plane: what the analysis planes found, in a
//! form something other than a Rust caller can read.
//!
//! Every plane below this one hands back a typed table. That is the right shape
//! for a consumer inside this workspace and no shape at all for the reader the
//! analyzer exists for: a person comparing two captures, a script watching a
//! number across a fleet, a diff against a stock-zenoh run. Both had to be
//! written by hand at every call site, and a hand-written summary is exactly
//! where a gap counter gets left out.
//!
//! ## The rule this module exists to enforce
//!
//! **A report carries its gaps or it is not a report.**
//!
#![cfg_attr(
    feature = "network-codecs",
    doc = "[`crate::agg::ThroughputGaps`] and [`crate::exchange::ExchangeGaps`] were"
)]
#![cfg_attr(
    not(feature = "network-codecs"),
    doc = "[`crate::agg::ThroughputGaps`] and `exchange::ExchangeGaps` (with \
           `network-codecs`) were"
)]
//! built because a total that is quietly short reads exactly like a total that
//! is right. Serialising the rows and dropping the gaps would undo both in one
//! line — so the gap objects are STRUCTURAL here (always emitted, never
//! conditional on being non-zero), and [`crate::report::CaptureReport::is_complete`] is a
//! single field a consumer can branch on without knowing which planes ran.
//!
//! ## Format
//!
//! JSON, hand-written, because this crate has zero third-party dependencies and
//! a serialiser is thirty lines. The escaping is the part that has to be right
//! rather than short: a keyexpr is attacker-influenced text on the wire, and a
//! writer that emitted it raw would let a publisher choose the shape of this
//! tool's output. `escape_into` handles every character RFC 8259 requires and
//! is pinned character by character in this module's tests.
//!
//! A text rendering sits beside it for the human case. It is deliberately NOT
//! the JSON reformatted: a person wants the heavy keyexprs and whether anything
//! is missing, and a machine wants every field.

use alloc::format;
use alloc::string::{String, ToString};

use wz_session_core::doc_out::{DocOut, JsonOut};

use crate::agg::{ThroughputGaps, ThroughputTable};

/// R311y708 (§1.2a) — the versions these QUIC flows settled on that NO
/// implementation in this build names, sorted and deduplicated.
///
/// One function rather than a computation inlined into each rendering, because
/// the two renderings must agree about the SET and not merely about whether it
/// is empty — a text line that says `0x6b3343cf` beside a JSON array that says
/// something else is worse than either alone. Both call this.
fn document_only_versions(q: &[crate::quic::QuicCensus]) -> alloc::vec::Vec<u32> {
    let mut v: alloc::vec::Vec<u32> = q
        .iter()
        .filter_map(|c| c.version)
        .filter(|ver| {
            crate::quic::version_source(*ver) == Some(crate::quic::VersionSource::Document)
        })
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// R311y718 (§1.2a) — application bytes a decryptor recovered that no zenoh
/// message came out of.
///
/// # Why one function for two callers
///
/// The verdict decides WHETHER to report a shortfall and the rendering says HOW
/// BIG it is, and until this round each computed it: both read
/// `stream_bytes + datagram_bytes`, which agreed only because nothing subtracted
/// anything. The moment a seam exists that reads some of those bytes, two copies
/// of the subtraction is two chances to forget a term — and a verdict that says
/// "whole" over a rendering that names 25 unread bytes is worse than either
/// alone. R311y715 measured that shape five times over in one round: the same
/// fact rendered twice, agreeing by luck.
///
/// # The two terms
///
/// `bytes_fed` is what reached a framer. Everything recovered and not fed is
/// unread because nothing offered it: an RFC 9221 DATAGRAM frame (which carries
/// a batch, not a stream, and has no seam yet), a stream the per-flow bound
/// refused, or a flow the datagram table had already evicted. `bytes_undecoded`
/// is what was fed and stalled — offered is not read, and a capture whose bytes
/// went into a framer that produced nothing is short by them just the same.
fn quic_application_unread(k: &crate::quic::QuicDecryption) -> usize {
    (k.stream_bytes + k.datagram_bytes).saturating_sub(k.framing.bytes_fed)
        + k.framing.bytes_undecoded
}

/// One capture's findings, ready to render.
///
/// Planes are OPTIONAL and named individually rather than recomputed here: a
/// caller that only ran the throughput plane must be able to say so, and a
/// report that silently re-derived a plane would report on data the caller
/// never inspected.
#[derive(Debug, Clone, Copy)]
pub struct CaptureReport<'a> {
    /// R311y714 — the node plane, when the caller built one.
    nodes: Option<&'a crate::node::NodeCensus>,
    /// R311y869 — the interest plane, and its coverage, when the caller built
    /// them.
    ///
    /// The two travel TOGETHER rather than the report re-joining them, because
    /// a coverage is only meaningful against the table it was computed from: a
    /// report that re-derived one could answer "this subscriber covers nothing"
    /// about traffic a selector had removed.
    #[cfg(feature = "network-codecs")]
    interests: Option<(
        &'a crate::interest::InterestCensus,
        &'a crate::interest::Coverage,
    )>,
    /// Round 2016 (item 268) — the node census the interest plane is JOINED
    /// against, which is a different thing from [`Self::nodes`], the node
    /// PLANE. See [`Self::with_interests`].
    #[cfg(feature = "network-codecs")]
    interest_zids: Option<&'a crate::node::NodeCensus>,
    dissection: &'a crate::Dissection,
    throughput: Option<&'a ThroughputTable>,
    #[cfg(feature = "network-codecs")]
    exchanges: Option<&'a crate::exchange::ExchangeTable>,
    #[cfg(feature = "network-codecs")]
    payloads: Option<&'a crate::payload::PayloadCensus>,
    /// R311y698 — what a decryptor did with the QUIC flows, if one ran.
    quic: Option<&'a crate::quic::QuicDecryption>,
}

/// R311y870 — what an `Interest` asked for, as the words a reader acts on.
///
/// The kinds and the keyexpr in one phrase because they are one statement:
/// "subscribers under demo/**" is the ask, and a rendering that printed the
/// flag letters and the keyexpr in separate columns would make the reader
/// reassemble it. An UNRESTRICTED interest says so rather than printing an
/// empty keyexpr, which would read as one.
#[cfg(feature = "network-codecs")]
fn interest_scope_words(r: &crate::interest::InterestRequest) -> String {
    let Some(scope) = r.scope else {
        // A Final carries no body. Saying "nothing" would be a claim about
        // what it asked for; it asked for nothing because it is a cancellation.
        return "a cancellation".to_string();
    };
    let mut kinds: alloc::vec::Vec<&str> = alloc::vec::Vec::new();
    if scope.keyexprs {
        kinds.push("keyexprs");
    }
    if scope.subscribers {
        kinds.push("subscribers");
    }
    if scope.queryables {
        kinds.push("queryables");
    }
    if scope.tokens {
        kinds.push("tokens");
    }
    if kinds.is_empty() {
        kinds.push("nothing this reader names");
    }
    let what = kinds.join("+");
    let where_ = match (&r.keyexpr, scope.restricted, r.unresolved) {
        (Some(k), _, _) => format!(" under {k}"),
        // R==1 with no resolved keyexpr is an alias this capture never saw
        // bound, which is a different statement from an unrestricted ask.
        (None, true, Some((_, id))) => format!(" under an unresolved alias {id}"),
        (None, true, None) => " under a keyexpr this reader could not read".to_string(),
        (None, false, _) => " (all key expressions)".to_string(),
    };
    let aggregate = if scope.aggregate { ", aggregated" } else { "" };
    format!("{what}{where_}{aggregate}")
}

/// R311y714 — a zid as the text a reader can match against a config file.
///
/// THROUGH THE ONE RECIPE, [`zid_to_zenoh_hex`]. This used to claim
/// "zenoh prints zids as lowercase hex with no separators and so does this",
/// which was true of the alphabet and false of the ORDER: it wrote each wire
/// byte in turn, and zenoh prints the little-endian id read as a `u128`, i.e.
/// the bytes reversed. A node census and the zenohd log then named one node two
/// ways, and no fixture noticed because the ones written used palindromes.
/// Named `zid_text` rather than `hex_zid` so the word "hex" stops suggesting a
/// per-byte dump.
///
/// [`zid_to_zenoh_hex`]: wz_session_core::zid_hex::zid_to_zenoh_hex
fn zid_text(zid: &[u8]) -> String {
    wz_session_core::zid_hex::zid_to_zenoh_hex(zid)
}

/// Round 2019 (item 270) — what a match's keys say about the WINDOW, or
/// nothing at all.
///
/// # Why it leads with FINDING for one of the three
///
/// `outside_window` is a claim the reader must act on: the declaration's
/// pattern matches that key and the traffic went past when the declaration was
/// not open, so crediting it was wrong. The other two are qualifications on a
/// number — a ceiling, and a question that could not be asked — and they are
/// reported without the word.
///
/// Empty when there is nothing to say, which is the common case: a declaration
/// open for the whole capture has no traffic outside its window.
#[cfg(feature = "network-codecs")]
fn window_text(m: &crate::interest::InterestMatch) -> String {
    let mut s = String::new();
    if !m.outside_window.is_empty() {
        s.push_str(&format!(
            "      FINDING: {} key(s) carried their traffic OUTSIDE this \
             declaration's window: {}\n",
            m.outside_window.len(),
            m.outside_window.join(", ")
        ));
    }
    if !m.partial_window.is_empty() {
        s.push_str(&format!(
            "      {} key(s) span the window's edge, so the byte and message \
             counts above are a CEILING: {}\n",
            m.partial_window.len(),
            m.partial_window.join(", ")
        ));
    }
    if !m.window_undecidable.is_empty() {
        s.push_str(&format!(
            "      {} key(s) are anchored in another coordinate space, so the \
             window could not be judged for them: {}\n",
            m.window_undecidable.len(),
            m.window_undecidable.join(", ")
        ));
    }
    s
}

/// Round 2017 (item 269) — ONE FLOW, as this document renders a flow.
///
/// # The convention this settles
///
/// Until now the text rendering named a flow in exactly one place — item 252's
/// tunnel lines — and every plane that prints PER-FLOW rows printed them flat.
/// Item 269 measured what that costs: two sessions each declaring id 1 produce
///
/// ```text
///     FINDING: subscriber robot/** matched NO traffic in this capture
///     FINDING: subscriber robot/** matched NO traffic in this capture
/// ```
///
/// — two byte-identical lines for two different deployments, which a reader
/// takes for a duplicate. The `flow` field that tells them apart was in the
/// JSON all along.
///
/// So: **a per-flow row names its flow, always.** Not "when it would otherwise
/// be ambiguous" — a format that changes shape with the data cannot be grepped,
/// cannot be diffed between two captures, and cannot be tested for absence. The
/// cost is line length on single-flow captures, which is the cheaper mistake.
///
/// A SUFFIX rather than a prefix, because the line's subject is what the plane
/// is about — the keyexpr, the declaration — and the flow is where it happened.
/// It also keeps every existing `contains(..)` assertion about a row's content
/// true, which is how a convention arrives without rewriting the tests that
/// describe the rows.
///
/// ⚠ GATED, like [`declarer_prefix`] beside it. Its only callers are in the
/// interest plane, which is behind `network-codecs`; ungated it is dead code in
/// every build without that feature, and a DEPENDENT crate compiling
/// `wz-capture` lean is where that shows. Round 2017 shipped it ungated, a
/// per-crate `--all-features` doc run said nothing (the feature is on, so the
/// function is used), and `pre-push` caught it on `wz-runtime-tokio`.
#[cfg(feature = "network-codecs")]
fn flow_text(flow: &crate::link::FlowKey) -> String {
    // Round 2447 (open-debt item 696) — spelled by the LINK the key was read
    // off, so this suffix names a raweth flow by its MACs. The line exists to
    // tell two byte-identical findings apart, which a pair of endpoints
    // rendered in the wrong family does less well than one rendered in the
    // right one.
    //
    // Each end is `Endpoint::hostport_text`, which brackets an IPv6 address: the
    // suffix used to write `addr:port` bare, so a compressed address followed by
    // its port (`fe80::1` and 7447) read as the one longer address `fe80::1:7447`.
    alloc::format!(
        "  [{} <-> {}]",
        flow.low.hostport_text(flow.link()),
        flow.high.hostport_text(flow.link()),
    )
}

/// Round 2016 (item 268) — "`<zid>` " for a declaration whose declarer the node
/// plane can name, and the empty string otherwise.
///
/// # Three states, and the third is why this is a function
///
/// The node plane may be ABSENT from the report (nobody attached it), PRESENT
/// but unable to place this flow (no handshake in the capture, so no link), or
/// able. The first two produce the same line, and they must: a reader is owed
/// the declaration either way, and a placeholder like `<unknown> subscriber
/// robot/**` would put a word where a name goes on the majority of real
/// captures. What tells the two apart is the node plane's own header, which
/// reports how many nodes and links this capture held.
///
/// R311y869 declined this join because the honest arm needs its own fixture.
/// `an_interest_names_the_zid_that_declared_it` drives all three.
#[cfg(feature = "network-codecs")]
fn declarer_prefix(
    nodes: Option<&crate::node::NodeCensus>,
    i: &crate::interest::DeclaredInterest,
) -> String {
    match nodes.and_then(|n| n.zid_on(&i.flow, i.declarer)) {
        Some(zid) => alloc::format!("{} ", zid_text(zid)),
        None => String::new(),
    }
}

/// R311y725 (N4) — the cipher suite a capture's encrypted flows negotiated, as
/// one word.
///
/// Three answers and not two, on the rule `reason` states beside its own caller:
/// a capture whose flows agree names the suite, a capture whose flows disagree
/// says `mixed` rather than naming one of them as the capture's, and a capture
/// that holds no ServerHello says `unknown`. A suite this build does not have a
/// registry name for renders as its hex value — a finding about the capture,
/// where an invented name would be a confident zero.
///
/// A flow with no suite does not make the answer `mixed`: not knowing is not
/// disagreeing, and folding the two would say "these flows negotiated different
/// suites" about a capture that simply started mid-session.
fn encrypted_suites(flows: &[crate::tls::EncryptedFlow]) -> String {
    let seen: alloc::collections::BTreeSet<u16> =
        flows.iter().filter_map(|f| f.negotiated_suite).collect();
    let mut it = seen.iter();
    match (it.next(), it.next()) {
        (None, _) => String::from("unknown"),
        (Some(&one), None) => crate::tls::suite_name(one)
            .map(String::from)
            .unwrap_or_else(|| alloc::format!("0x{one:04x}")),
        (Some(_), Some(_)) => String::from("mixed"),
    }
}

/// The handshake's 2-bit role, named.
///
/// Unknown values are printed as themselves rather than mapped to a default:
/// a role this build does not know is a finding about the capture, and
/// "peer" is what an invented default would have said.
fn role_name(w: u8) -> &'static str {
    match w {
        0 => "router",
        1 => "peer",
        2 => "client",
        _ => "unknown",
    }
}

/// R311y716 (§C G1) — one reason a capture's totals are a floor.
///
/// The SSOT for what `complete: false` means. Every leg of the verdict is a
/// variant here, so a leg cannot be added, removed or silently absorbed by a
/// neighbour without this enumeration saying so — which is exactly what
/// R311y715 measured going wrong: nine of the twenty-four guards bound nothing,
/// and a severed one left every test green.
///
/// The names are a WIRE FORMAT: they go out in the export and, through
/// `wz-replay --alert`, onto a live deployment's own bus. Renaming one is a
/// consumer-visible change, not a tidy-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum VerdictReason {
    /// Packets the reader walked past: traffic in the file and in no row.
    PacketsSkipped,
    /// A bound discarded something rather than the wire losing it.
    BoundsDiscarded,
    /// An encrypted flow this reader could not open.
    EncryptedFlowsUnopened,
    /// A QUIC flow this reader could not open.
    QuicFlowsUnopened,
    /// A QUIC walk that stopped mid-packet, so the frames behind it went
    /// unread.
    QuicWalkStopped,
    /// Application bytes a QUIC decryption pass recovered and nothing decodes.
    QuicBytesNobodyDecodes,
    /// A reassembly chain given up on at this reader's own deadline.
    ExpiredChains,
    /// A chain still open when the capture ended.
    AbandonedChains,
    /// Round 2008 (open-debt item 245) — an IP fragment chain this reader's own
    /// DEADLINE gave up on. The remedy is a wider reassembly window.
    ///
    /// One of three that used to be one. `UnfinishedFragmentChains` folded the
    /// deadline, the cap and the file's own end into a single reason, and the
    /// page named a different knob for each -- so a consumer branching on
    /// `reasons()` was told a capture was short and not which of three things
    /// to change. The zenoh chain layer had already made this split
    /// ([`Self::ExpiredChains`] / [`Self::AbandonedChains`]) and R311y656
    /// measured why eviction is not a third disjunct THERE; the IP fragment
    /// layer never followed.
    ///
    /// The rule the split follows is this file's own, from R311y864: two
    /// findings that send a reader to different work are two reasons.
    FragmentChainsExpired,
    /// Round 2008 (item 245) — an IP fragment chain the CONCURRENCY CAP threw
    /// out to make room. The remedy is a higher cap, and it is a different knob
    /// from the deadline's.
    FragmentChainsEvicted,
    /// Round 2008 (item 245) — an IP fragment chain still open when the file
    /// ended.
    ///
    /// The one of the three with NO remedy: nothing was too small, the capture
    /// simply stopped mid-datagram. Telling an operator to widen a window they
    /// never hit is the misdirection this split exists to end.
    FragmentChainsOpenAtEnd,
    /// A hole the assembler stepped over rather than waiting on forever.
    GapsForced,
    /// The zenoh framing lost and found again.
    Desyncs,
    /// The WebSocket framing lost and found again.
    WsDesyncs,
    /// Frames the SENDER numbered that this capture does not hold. The wire's
    /// own accounting, which survives a capture with no holes of its own.
    SnMissing,
    /// Bytes of a framing unit that reached no message.
    UnaccountedBatchBytes,
    /// Traffic the throughput plane could not READ.
    ThroughputGaps,
    /// Records read under a keyexpr this capture never saw declared.
    UnresolvedRecords,
    /// Records whose payload this build cannot size.
    UnsizedPayloads,
    /// Records a selector could not judge either way.
    ThroughputUndecided,
    /// Exchanges the query plane could not read.
    ExchangeGaps,
    /// Messages the query plane reached and did not read.
    ExchangeUnread,
    /// Queries this capture never saw answered.
    ExchangesUnclosed,
    /// Exchanges a selector could not judge either way.
    ExchangeUndecided,
    /// Payloads the payload plane could not read.
    PayloadGaps,
    /// Payloads a selector could not judge either way.
    PayloadUndecided,
    /// No transport checksum verified, and at least one was judged: each one
    /// either failed or was left unfinished by the sender's transmit offload
    /// (`partial`). Nothing corroborates the payloads the rows were built from.
    ///
    /// The same rule, from the same function, as the `transport` entry of
    /// `health.uncorroborated_layers`; see
    /// [`crate::DissectionHealth::uncorroborated_layers`].
    ChecksumsUncorroborated,
}

impl VerdictReason {
    /// The name this reason is rendered and exported under.
    ///
    /// Spelled out rather than derived from the variant, so a rename of the
    /// Rust identifier does not silently become a rename of the wire name a
    /// consumer matches on.
    pub fn name(self) -> &'static str {
        match self {
            Self::PacketsSkipped => "packets_skipped",
            Self::ChecksumsUncorroborated => "checksums_uncorroborated",
            Self::BoundsDiscarded => "bounds_discarded",
            Self::EncryptedFlowsUnopened => "encrypted_flows_unopened",
            Self::QuicFlowsUnopened => "quic_flows_unopened",
            Self::QuicWalkStopped => "quic_walk_stopped",
            Self::QuicBytesNobodyDecodes => "quic_bytes_nobody_decodes",
            Self::ExpiredChains => "expired_chains",
            Self::AbandonedChains => "abandoned_chains",
            Self::GapsForced => "gaps_forced",
            Self::Desyncs => "desyncs",
            Self::WsDesyncs => "ws_desyncs",
            Self::SnMissing => "sn_missing",
            Self::UnaccountedBatchBytes => "unaccounted_batch_bytes",
            Self::ThroughputGaps => "throughput_gaps",
            Self::UnresolvedRecords => "unresolved_records",
            Self::UnsizedPayloads => "unsized_payloads",
            Self::ThroughputUndecided => "throughput_undecided",
            Self::ExchangeGaps => "exchange_gaps",
            Self::ExchangeUnread => "exchange_unread",
            Self::ExchangesUnclosed => "exchanges_unclosed",
            Self::ExchangeUndecided => "exchange_undecided",
            Self::PayloadGaps => "payload_gaps",
            Self::PayloadUndecided => "payload_undecided",
            Self::FragmentChainsExpired => "fragment_chains_expired",
            Self::FragmentChainsEvicted => "fragment_chains_evicted",
            Self::FragmentChainsOpenAtEnd => "fragment_chains_open_at_end",
        }
    }
}

impl<'a> CaptureReport<'a> {
    /// A report over the dissection alone.
    pub fn of(dissection: &'a crate::Dissection) -> Self {
        Self {
            dissection,
            throughput: None,
            #[cfg(feature = "network-codecs")]
            exchanges: None,
            #[cfg(feature = "network-codecs")]
            payloads: None,
            nodes: None,
            #[cfg(feature = "network-codecs")]
            interests: None,
            #[cfg(feature = "network-codecs")]
            interest_zids: None,
            quic: None,
        }
    }

    /// R311y698 — include what a QUIC decryptor found.
    ///
    /// Without it this report says the QUIC in the capture was not opened,
    /// which is what happens when nothing opened it. With it the sentence and
    /// the verdict both follow the result — the same shape `with_throughput`
    /// has, and for the same reason: a report must not re-derive a plane the
    /// caller never ran.
    pub fn with_quic_decryption(mut self, quic: &'a crate::quic::QuicDecryption) -> Self {
        self.quic = Some(quic);
        self
    }

    /// Include a throughput table.
    pub fn with_throughput(mut self, table: &'a ThroughputTable) -> Self {
        self.throughput = Some(table);
        self
    }

    /// Include an exchange table.
    #[cfg(feature = "network-codecs")]
    pub fn with_exchanges(mut self, table: &'a crate::exchange::ExchangeTable) -> Self {
        self.exchanges = Some(table);
        self
    }

    /// R311y617 — include a payload census.
    #[cfg(feature = "network-codecs")]
    pub fn with_payloads(mut self, census: &'a crate::payload::PayloadCensus) -> Self {
        self.payloads = Some(census);
        self
    }

    /// R311y714 (§1.1f) — attach the NODE plane: the capture keyed by zid.
    pub fn with_nodes(mut self, census: &'a crate::node::NodeCensus) -> Self {
        self.nodes = Some(census);
        self
    }

    /// R311y869 (§1.1f) — attach the INTEREST plane: who declared what, joined
    /// against the traffic the caller measured.
    ///
    /// Both halves at once, on the rule the field states: the coverage must be
    /// the one computed from the table this report's other planes describe.
    /// Round 2016 (item 268) — `nodes` is the JOIN, not the plane.
    ///
    /// It is a third argument here rather than read off [`Self::with_nodes`]
    /// for the reason `interest_traffic` exists one caller up: a reader asking
    /// "who subscribes to what" needs the node census whether or not they
    /// asked for the node PLANE, and rendering the plane because the join
    /// needed it would put a section on the page nobody requested. `None` is
    /// legitimate and means the declarations are reported without a declarer,
    /// which is also what a capture with no handshake produces.
    #[cfg(feature = "network-codecs")]
    pub fn with_interests(
        mut self,
        census: &'a crate::interest::InterestCensus,
        coverage: &'a crate::interest::Coverage,
        nodes: Option<&'a crate::node::NodeCensus>,
    ) -> Self {
        self.interests = Some((census, coverage));
        self.interest_zids = nodes;
        self
    }

    /// `true` when nothing anywhere in this report is known to be missing.
    ///
    /// The conjunction of every loss counter the included planes carry, plus
    /// the dissection's own skipped packets. A consumer that treats a total as
    /// the capture's total must consult this first — which is why it is one
    /// field rather than a walk over three structs the caller would have to
    /// know about.
    pub fn is_complete(&self) -> bool {
        self.reasons().is_empty()
    }

    /// R311y716 (§C G1) — EVERY reason this capture's totals are a floor, not
    /// just whether there is one.
    ///
    /// # Why an enumeration replaced the conjunction
    ///
    /// `is_complete` was 24 `return false` guards, and R311y715 severed each in
    /// turn: NINE bound nothing. Two were payable and seven were not, for one
    /// structural reason — the legs are COUPLED. A forced gap desynchronises
    /// the framing behind it, so no fixture trips `gaps_forced` alone, and a
    /// test whose fixture trips two legs proves neither: sever one and the
    /// other still fails the assertion.
    ///
    /// Answering with the SET dissolves that. A fixture that trips two legs
    /// asserts both are named, and severing either one reds — no fixture has to
    /// be surgically isolated, which is what made seven of them unpayable.
    ///
    /// It is also the content an ALERT needs. `false` tells an operator
    /// something is wrong and not what, and a notification that says only
    /// "incomplete" sends them back to the tool they were trying not to run.
    ///
    /// Collected rather than short-circuited: the first reason is not the only
    /// one worth telling, and the cost is a walk over counters already in hand.
    pub fn reasons(&self) -> alloc::vec::Vec<VerdictReason> {
        let mut out = alloc::vec::Vec::new();
        // R311y860 — the BYTES-ABSENT class and not every skip. An Ethernet
        // segment carries ARP, so `packets_skipped > 0` was true of every
        // capture ever taken on one, and a verdict true of everything is not a
        // verdict: it took the exit code with it, since `wz-analyze` returns 1
        // for an incomplete capture. What this leg means, and what the reason's
        // name has always claimed, is that traffic the capture holds is in no
        // row. ARP is not that; a truncated packet is.
        //
        // The furniture is still COUNTED and still RENDERED by
        // `skips_text` / `skips_json` (R311y859). It is not judged.
        if self.dissection.skip_census().bytes_absent() > 0 {
            out.push(VerdictReason::PacketsSkipped);
        }
        // R311y861 — the HELD class is judged HERE and not by the census, and
        // the split is what makes either half honest. R311y860 put
        // `ip_fragment_pending` in `bytes_absent`, which made this verdict fire
        // on ordinary fragmentation: a datagram split in two and reassembled
        // perfectly leaves one held piece behind at the door, every byte of it
        // in a row, and the capture was called a floor for it. The other
        // direction was carried unverified in that round's own carry 3 — a
        // chain that expired out of the table reached no leg at all.
        //
        // One number answers both, because the question is about CHAINS and the
        // census counts PIECES: a chain that completed is not here, and a chain
        // that expired, was evicted, or was still open when the file ended is.
        //
        // Round 2008 (open-debt item 245) — THREE REASONS, because the page
        // already named three knobs and the verdict named one. Each disjunct is
        // read from its own counter rather than from the sum, so a consumer
        // branching on `reasons()` learns WHICH bound bit -- the deadline, the
        // cap, or neither.
        //
        // ⚠ Each is REACHABLE, which R311y656 made the standing question here
        // when it declined to add an eviction disjunct on the zenoh side: a
        // disjunct nothing can reach is a claim no test can hold. The deadline
        // is driven by `FragmentTable::bounded(_, Some(window))`, the cap by
        // `bounded(Some(n), _)`, and the third by a capture that simply ends
        // mid-datagram, which is the ordinary shape of a short capture.
        let fragments = self.dissection.fragment_stats();
        if fragments.expired > 0 {
            out.push(VerdictReason::FragmentChainsExpired);
        }
        if fragments.evicted > 0 {
            out.push(VerdictReason::FragmentChainsEvicted);
        }
        if self.dissection.open_fragment_chains() > 0 {
            out.push(VerdictReason::FragmentChainsOpenAtEnd);
        }
        // R311y884 (open-debt item 233) — THE CHECKSUM COUNTERS, WHICH WERE
        // RENDERED AND NEVER JUDGED.
        //
        // `valid` / `invalid` / `absent` reach both surfaces and `health` prints
        // all six, but no leg of this verdict read one, so a capture whose every
        // checksum failed reported itself complete. `DissectionHealth` even
        // carries `any_checksum_invalid()`, which nothing called.
        //
        // WHY NOT `invalid > 0`, which is what the helper answers. Checksum
        // OFFLOAD: a host capturing its own transmit path sees the field before
        // the NIC fills it, and those packets are present-and-wrong through no
        // fault of the wire. A verdict on `> 0` would fire on ordinary local
        // captures, which is exactly the defect R311y860 removed from
        // `packets_skipped` — a reason true of almost everything took the exit
        // code with it.
        //
        // The rule is therefore: NOT ONE checksum on this layer verified, and
        // at least one was judged. That is a floor claim rather than a
        // corruption claim, which is what this enumeration is for: with
        // nothing corroborating the headers, the rows built from them cannot be
        // trusted to be all the rows. `absent` is deliberately not counted on
        // either side — IPv6 has no header checksum and a zero UDP checksum is
        // the sender declining (RFC 768), and a capture of either is not
        // uncorroborated, it is unchecked.
        //
        // A `partial` segment is a JUDGED one that did not verify: the sender's
        // transmit offload left its checksum unfinished, so nothing about its
        // payload was corroborated. A layer of nothing else is therefore
        // uncorroborated exactly as it was when those segments were counted
        // `invalid`; what moved is that the failure counts no longer carry them.
        // The condition lives in `DissectionHealth::transport_uncorroborated`,
        // which the health document's `uncorroborated_layers` reads too, so the
        // two surfaces cannot read one capture differently.
        //
        // WHY THE TRANSPORT LAYER AND NOT THE IP HEADER. The IPv4 header
        // checksum covers the HEADER only, is recomputed at every hop, and does
        // not exist in IPv6 — it was removed as redundant. It says nothing about
        // the bytes the rows are built from. The TCP/UDP checksum covers the
        // payload, which is exactly the claim this leg makes, so asking the IP
        // axis would add noise on the layer with the weaker evidence.
        //
        // Reachable only because R311y884 also fixed the fixtures: the packet
        // builders wrote a ZERO checksum, so the corpus sat entirely in the
        // invalid bucket and no rule about it could be written at all.
        if self.dissection.health().transport_uncorroborated() {
            out.push(VerdictReason::ChecksumsUncorroborated);
        }
        if self.dissection.drops().any() {
            out.push(VerdictReason::BoundsDiscarded);
        }
        // R311y648 (§1.2a) — an encrypted flow this reader could not decrypt is
        // a shortfall in the ROWS, on exactly the rule `unsized_payloads`
        // reaches this verdict by: the traffic was there, it is not in the
        // totals, and a reader summing them would otherwise be told the sum is
        // the whole capture. The strongest form of the defect this closes: the
        // flow used to be silent AND the verdict used to say `complete`.
        //
        // R311y650 — asked of the CENSUS and not of the live table. A flow the
        // cap evicted is a flow this reader could not decrypt just the same, and
        // reading the verdict off `encrypted_flows()` made the answer depend on
        // whether the flow was still in the table when the caller asked.
        //
        // R311y664 (§1.2a) — and it asks whether they were OPENED. Until this
        // round any encrypted flow made the capture incomplete, which was right
        // while nothing could decrypt one: the rows were a floor because the
        // session was unreadable. A flow whose every kept record opened is not a
        // shortfall in the rows — its messages ARE the rows — and reporting the
        // capture as incomplete would tell a reader to go looking for traffic
        // that is already in front of them.
        //
        // The census stays the population (R311y650: an evicted flow is one this
        // reader could not open, and reading the verdict off the live table made
        // the answer depend on whether the flow was still in it). What is
        // subtracted is the live flows a decryption pass fully opened, which are
        // by construction still in the table -- a flow that left it took its
        // plaintext with it.
        let enc = self.dissection.encrypted_census().flows;
        let opened = self
            .dissection
            .encrypted_flows()
            .iter()
            .filter(|f| f.not_decrypted.is_none())
            .count();
        if enc > opened {
            out.push(VerdictReason::EncryptedFlowsUnopened);
        }
        // R311y669 (§1.2a) — a QUIC flow reaches the verdict on the same rule an
        // undecrypted TLS flow does: the traffic was there, its zenoh is not in
        // the totals, and this reader opens none of it.
        //
        // R311y698 — and "unless opened" is now reachable, which it was not when
        // that rule was written: the disjunct was unconditional because there was
        // no key path for QUIC at all, and the round that built one has to move
        // this or the verdict says a fully opened capture is incomplete. This is
        // R311y664's change to the TLS half, arriving here for the same reason.
        //
        // The population is the LIVE flows and that is airtight rather than
        // approximate: a QUIC flow the cap evicted took its packets with it, and
        // every eviction increments `drops.flows`, which the first line of this
        // function already reads.
        let quic_flows = self
            .dissection
            .datagram_flows()
            .iter()
            .filter(|f| f.quic.is_some())
            .count();
        if quic_flows > self.quic.map_or(0, |q| q.flows_opened) {
            out.push(VerdictReason::QuicFlowsUnopened);
        }
        // A walk that stopped mid-packet is a shortfall in the rows even where
        // every packet opened: the frames after the stop were not read, so a
        // stream cut short there is reported as one that ended.
        if self.quic.is_some_and(|q| q.walks_stopped > 0) {
            out.push(VerdictReason::QuicWalkStopped);
        }
        // R311y705 (§1.2a) — AND THE APPLICATION BYTES A DECRYPTOR RECOVERED AND
        // NOBODY READ.
        //
        // THE DEFECT THIS CLOSES, and it was asserted as correct behaviour.
        // R311y698 moved this verdict on the argument that "a flow whose every
        // packet opened IS the rows -- its messages ARE the rows". That is true
        // of the TLS half, where `PlaintextSink` hands the recovered plaintext
        // to the session and the rows exist. It is FALSE of QUIC: the pass
        // reassembles the streams, records their LENGTHS, and drops the bytes.
        // Nothing in this workspace decodes zenoh out of them. So the round
        // transplanted a rule to a half that had not earned it, and its own
        // test asserted `complete` over a capture holding 25 recovered
        // application bytes and zero decoded messages.
        //
        // `crypto_bytes` is deliberately NOT here. Those are the TLS handshake
        // inside QUIC -- they carry no zenoh, they are what the key schedule
        // was derived from, and a capture whose handshake was read is not
        // short by them.
        //
        // This is a FLOOR, and it lifts when a decoder exists rather than when
        // someone edits this line: the fix is the seam the TLS half already has
        // (`Dissection::decrypt_with` + `PlaintextSink`), never a second walk of
        // the zenoh stream framing here -- R311y678 measured what a third
        // opinion about where the messages are costs.
        //
        // R311y718 — THE SEAM ARRIVED, exactly where the paragraph above said it
        // would have to (`Dissection::feed_quic_stream`, the QUIC twin of
        // `decrypt_with`), so this now measures what is STILL unread instead of
        // assuming everything is. Two subtractions and not one: bytes nobody
        // offered a framer, plus bytes a framer took and decoded nothing out of.
        // Dropping the second would let this verdict call a capture whole
        // because its bytes reached a stall -- offering is not reading, and a
        // rule that cannot tell those apart is the one this line has already
        // been wrong under once.
        if self.quic.is_some_and(|q| quic_application_unread(q) > 0) {
            out.push(VerdictReason::QuicBytesNobodyDecodes);
        }
        // R311y624 (§1.1m) — the FRAMING witnesses reach the verdict, and until
        // now none of them did. A capture whose assembler gave up on a gap, or
        // whose direction lost the zenoh or WebSocket framing, or whose peer
        // numbered frames this reader never saw, is a capture whose totals are
        // a floor — by exactly the definition the halt counters already answer
        // to. `sn_missing` is the sharpest of the four: it is the only witness
        // that survives a capture with no holes of its own, because it is the
        // WIRE's own accounting of what the sender sent.
        //
        // `reserved_headers` is deliberately NOT here. It counts what ARRIVED
        // and should not have — a peer on a different wire-spec vintage — which
        // is a fact about the sender, not a shortfall in the rows.
        // R311y654 (§1.1f) — a chain this reader ABANDONED on its own deadline
        // is a message the capture carried and the totals do not, which is the
        // definition every witness above reaches this verdict by. The counter
        // was written in R311y594 with the words "COUNTED rather than silent"
        // and then reached no surface at all: not this verdict, not the export,
        // not one test. A capture holding an abandoned chain reported
        // `complete: true` and did not mention it.
        //
        // R311y656 — `evicted_chains` is deliberately NOT a third disjunct here,
        // and that is a measurement rather than an oversight: a chain can only
        // be counted there by an eviction, and every eviction increments
        // `drops.flows`, which the first line of this function already reads. A
        // disjunct nothing can reach is a claim no test can hold, so the number
        // reaches the reader through the export and the page instead.
        if self.dissection.expired_chains() > 0 {
            out.push(VerdictReason::ExpiredChains);
        }
        if self.dissection.abandoned_chains() > 0 {
            out.push(VerdictReason::AbandonedChains);
        }
        let framing = self.dissection.framing_health();
        //
        // R311y631 (§1.2b) — `unaccounted_batch_bytes` DOES reach the verdict,
        // on the same rule that keeps `reserved_headers` out of it: it counts
        // bytes of a framing unit this reader could not attribute to any
        // message, which is a shortfall in the rows and not a fact about the
        // sender. A capture whose batches were walked only part way is a
        // capture whose totals are a floor.
        if framing.gaps_forced > 0 {
            out.push(VerdictReason::GapsForced);
        }
        if framing.desyncs > 0 {
            out.push(VerdictReason::Desyncs);
        }
        if framing.ws_desyncs > 0 {
            out.push(VerdictReason::WsDesyncs);
        }
        if framing.sn_missing > 0 {
            out.push(VerdictReason::SnMissing);
        }
        if framing.unaccounted_batch_bytes > 0 {
            out.push(VerdictReason::UnaccountedBatchBytes);
        }
        if let Some(t) = self.throughput {
            if !t.gaps().is_clean() {
                out.push(VerdictReason::ThroughputGaps);
            }
            if t.unresolved_records() > 0 {
                out.push(VerdictReason::UnresolvedRecords);
            }
            // R311y637 (§1.1w) — a record whose payload this build cannot size
            // makes `total_payload_bytes` a floor, so it reaches the verdict on
            // the same rule as an unread batch. It is NOT a `gaps()` member:
            // the record was read and attributed, and only its byte
            // contribution is unknown. A reader who sums the table still has
            // to be told the sum is short.
            if t.unsized_payloads() > 0 {
                out.push(VerdictReason::UnsizedPayloads);
            }
            // R311y616 — a selector that could not judge part of the capture
            // makes the rows under it a floor, exactly as an unread batch does.
            // The two shortfalls have different causes and the same
            // consequence for a reader summing the table, so they reach the
            // same verdict. An unfiltered report is unaffected: the identity
            // filter leaves nothing undecided.
            if !t.selection().is_decisive() {
                out.push(VerdictReason::ThroughputUndecided);
            }
        }
        #[cfg(feature = "network-codecs")]
        if let Some(e) = self.exchanges {
            if !e.gaps().is_clean() {
                out.push(VerdictReason::ExchangeGaps);
            }
            if !e.unread().is_clean() {
                out.push(VerdictReason::ExchangeUnread);
            }
            if e.unclosed() > 0 {
                out.push(VerdictReason::ExchangesUnclosed);
            }
            // R311y618 — the same rule the throughput plane got in R311y616,
            // reached one plane later: an exchange the selector could not judge
            // is an exchange missing from the rows, and a reader summing them
            // has to be told.
            if !e.selection().is_decisive() {
                out.push(VerdictReason::ExchangeUndecided);
            }
        }
        // R311y617 — the payload plane's own unread counters. A CONTRADICTION
        // is deliberately NOT one of them: a payload that disagrees with its
        // declaration was read perfectly, and calling the capture incomplete
        // because it contains a finding would conflate "I could not see" with
        // "I saw something wrong".
        #[cfg(feature = "network-codecs")]
        if let Some(p) = self.payloads {
            if !p.gaps().is_clean() {
                out.push(VerdictReason::PayloadGaps);
            }
            if !p.selection().is_decisive() {
                out.push(VerdictReason::PayloadUndecided);
            }
        }
        out
    }

    /// Render as JSON.
    ///
    /// Every included plane emits its `gaps` object unconditionally, and the
    /// top level always carries `complete`. A consumer therefore cannot read a
    /// total out of this document without the document also telling it whether
    /// the total is whole.
    pub fn to_json(&self) -> String {
        let mut s = String::new();
        s.push('{');
        self.json_fields(&mut s);
        s.push('}');
        s
    }

    /// R311y668 (§1.2a) — the report's top-level keys, WITHOUT the braces that
    /// close the object around them.
    ///
    /// # Why this seam exists
    ///
    /// R311y667 put the analyzer's flow list INSIDE the report object, and did
    /// it by string surgery: pop the rendering's final `}`, append a key, push
    /// `}` back. That was correct for the renderer as it stands and it was not
    /// composition — a report that grew a trailing newline, or a second
    /// top-level form, would fail the `ends_with('}')` guard and take a
    /// fallback that silently produces the TWO-DOCUMENT shape R311y667 existed
    /// to remove. A consumer parsing that stream as one value reads the report
    /// and ignores the flows: this track's own failure mode, arriving through
    /// the output format.
    ///
    /// So the object's inside is nameable, and a caller with more keys to add
    /// writes `{`, this, `,`, its own, `}`. Nothing pops anything, there is no
    /// guard to be wrong about, and there is no fallback to regress into.
    ///
    /// Emits NO leading or trailing comma — the caller owns the separator,
    /// which is the only arrangement in which appending nothing is also valid.
    pub fn json_fields(&self, s: &mut String) {
        self.capture_json(s);
        if let Some(t) = self.throughput {
            s.push(',');
            throughput_json(t, s);
        }
        #[cfg(feature = "network-codecs")]
        if let Some(e) = self.exchanges {
            s.push(',');
            exchanges_json(e, s);
        }
        #[cfg(feature = "network-codecs")]
        if let Some(p) = self.payloads {
            s.push(',');
            payloads_json(p, s);
        }
        // R311y716 (§C G1) — the verdict AND its reasons, computed once and
        // rendered from the one value. `complete` alone tells a consumer that
        // something is wrong and not what, which is the question it goes on to
        // ask; and reading the bool from one call and the list from another
        // would let the two disagree about one capture.
        let reasons = self.reasons();
        s.push_str(",\"complete\":");
        s.push_str(if reasons.is_empty() { "true" } else { "false" });
        s.push_str(",\"reasons\":[");
        for (i, r) in reasons.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            s.push('"');
            s.push_str(r.name());
            s.push('"');
        }
        s.push(']');
    }

    fn capture_json(&self, s: &mut String) {
        let d = self.dissection;
        let health = d.health();
        let drops = d.drops();
        s.push_str("\"capture\":{");
        s.push_str(&format!(
            "\"stream_flows\":{},\"datagram_flows\":{},\"packets_skipped\":{}",
            d.flows().len(),
            d.datagram_flows().len(),
            health.packets_skipped
        ));
        s.push_str(&format!(
            ",\"retransmits\":{},\"out_of_order\":{},\"partial_overlaps\":{}",
            health.retransmits, health.out_of_order, health.partial_overlaps
        ));
        // R311y665 (§1.2a) — see `decoded_messages`. STRUCTURAL, so a consumer
        // never has to test for the field.
        s.push_str(&format!(",\"messages_decoded\":{}", decoded_messages(d)));
        // Item 252 — the carriers, in the SAME order [`Self::to_text`] walks
        // them (stream flows then datagram flows). STRUCTURAL: an empty array
        // on an untunnelled capture, so a consumer never has to test for the
        // key to learn that nothing was tunnelled. The text half prints
        // nothing in that case for the opposite reason — a person reads a
        // report top to bottom and a machine indexes it.
        s.push(',');
        carriers_json(d, s);
        s.push_str(&format!(
            ",\"ip_checksum_invalid\":{},\"transport_checksum_invalid\":{}\
             ,\"tunnel_checksum_invalid\":{}",
            health.ip_checksum_invalid,
            health.transport_checksum_invalid,
            // Round 2014 (item 261) — this summary carries the INVALID counts
            // only, which is the shape it has always had: absence is not news
            // and corruption is. A corrupt carrier is corruption.
            //
            // A segment the sender's transmit offload left unfinished is NOT
            // counted in `transport_checksum_invalid` above: it is `partial`,
            // which only the health document carries, because it says nothing
            // about the wire either way.
            health.tunnel_checksum_invalid
        ));
        // R311y648 (§1.2a) — STRUCTURAL, like `skips` below: present with zeroes
        // on a plaintext capture, so a consumer never has to test for the key to
        // learn whether part of this capture was unreadable by design. The
        // reason is a STRING and not a flag, because the decryption layer will
        // add reasons a reader acts on differently (wrong session, one
        // direction, mid-handshake start) and a boolean would have to be
        // widened by whoever adds them.
        //
        // R311y650 — over every flow the capture HELD. Summing the live table
        // made these four numbers walk backwards when the flow cap recycled a
        // slot, which is the one direction a census of what a reader COULD NOT
        // see must never move.
        //
        // R311y661 (§1.2a) — `decrypted` and `reason` are now FACTS. Both were
        // constants: `false` was written into the format string, and the reason
        // resolved to `no_keys_supplied` for every flow including one whose keys
        // the capture file itself carried. A decryption pass having run is the
        // only thing that moves either.
        //
        // The census is capture-wide and a reason belongs to a FLOW, so the two
        // are reconciled explicitly rather than by reading the first flow and
        // presenting its reason as the capture's — which is what this did, and
        // is wrong the moment two flows differ. `flows_decrypted` counts, and
        // `reason` is reported only where every undecrypted flow agrees on one.
        let enc = d.encrypted_census();
        let flows = d.encrypted_flows();
        let decrypted = flows.iter().filter(|e| e.not_decrypted.is_none()).count();
        let reasons: alloc::collections::BTreeSet<&'static str> = flows
            .iter()
            .filter_map(|e| e.not_decrypted.map(decryption_reason))
            .collect();
        let reason = match reasons.len() {
            0 => "none",
            1 => reasons.iter().next().copied().unwrap_or("none"),
            // Genuinely differing reasons across flows. A single string here
            // would name one flow's problem as the capture's.
            _ => "mixed",
        };
        // R311y725 (N4) — the suite the plaintext floor was measured against,
        // reconciled to one string by exactly the rule `reason` above uses: it
        // belongs to a FLOW, the census is capture-wide, and presenting the
        // first flow's suite as the capture's is wrong the moment two differ.
        // "unknown" is the honest word for a capture with no ServerHello in it,
        // and it is the state in which the floor stays at its widest.
        let suites = encrypted_suites(&flows);
        s.push_str(&format!(
            ",\"encrypted\":{{\"flows\":{},\"records\":{},\"application_records\":{},\
             \"application_bytes\":{},\"application_bytes_at_least\":{},\
             \"aead_overhead_bytes\":{},\"cipher_suite\":\"{}\",\
             \"lost_bytes\":{},\"decrypted\":{},\"flows_decrypted\":{},\
             \"records_decrypted\":{},\"reason\":\"{}\"}}",
            enc.flows,
            enc.census.records,
            enc.census.application_records,
            // R311y716 (§E 8.13 / 8.14) — the key keeps its name and its
            // meaning: it always was the ceiling. What it gains is a FLOOR
            // beside it and the gap loss that makes both of them short,
            // UNCONDITIONALLY, on the rule this document already follows for
            // `unsized_payloads` -- a consumer that has to test for a key to
            // learn whether a total is whole will not.
            enc.census.application_bytes,
            enc.census.application_bytes_at_least(),
            enc.census.aead_overhead_bytes,
            suites,
            enc.census.lost_bytes,
            // The capture-wide claim, and it is deliberately the STRONG one:
            // "this capture was decrypted" must not be true while part of it
            // was not. `flows_decrypted` beside it carries the partial state.
            decrypted > 0 && decrypted == flows.len(),
            decrypted,
            flows
                .iter()
                .map(|e| e.decrypted_records[0] + e.decrypted_records[1])
                .sum::<usize>(),
            reason
        ));
        // R311y643 (§1.1e) — the skip count above is a number; this is what it
        // MEANS. Structural like `gaps`: present with zeroes on a clean capture,
        // so a consumer's field lookup never depends on this particular file
        // having had that kind of trouble.
        s.push_str(",\"skips\":");
        skips_json(d.skip_census(), s);
        // R311y624 (§1.1m) — the FRAMING witnesses. Every figure below was
        // already computed by the dissection and none of it reached the
        // document, so a reader of the export could not see that a peer had
        // numbered frames this capture never received, that a direction had
        // lost the zenoh framing, or that a WebSocket boundary had gone. The
        // object is STRUCTURAL like `gaps`: present with zeroes on a clean
        // capture, so a consumer's field lookup never depends on whether this
        // particular file happened to have that kind of damage.
        let f = d.framing_health();
        // R2122 (open-debt item 238) — SHARED with `health_json`, so the two
        // documents cannot carry different selections of one fact.
        s.push_str(",\"framing\":");
        framing_json(&f, s);
        s.push_str(",\"sequence\":");
        sequence_json(&sequence_of(&f), s);
        // R311y624 — the pre-session namespace. Counted rather than listed: a
        // scouting message advances no session, so it belongs beside the flow
        // counts and not in any plane.
        s.push_str(&format!(
            ",\"scouting_messages\":{}",
            d.datagram_flows()
                .iter()
                .map(|fl| fl.scouting.len())
                .sum::<usize>()
        ));
        // R311y720 (§D M3) — STRUCTURAL, with a `null` when no serial link type
        // was declared: a consumer branches on the key's VALUE rather than on
        // its presence, which is the rule the `quic` block above follows.
        match d.serial_census() {
            None => s.push_str(",\"serial\":null"),
            Some(k) => s.push_str(&format!(
                ",\"serial\":{{\"interfaces\":{},\"bytes\":{},\"frames\":{},\
                 \"messages\":{},\"crc_failures\":{},\"framing_errors\":{},\
                 \"handshake_frames\":{},\"roles_witnessed\":{},\
                 \"direction_unattributed\":{},\"committed_positionally\":{}}}",
                k.interfaces,
                k.bytes,
                k.frames,
                d.serial_frames().len(),
                k.crc_failures,
                k.framing_errors,
                k.handshake_frames,
                k.roles_witnessed,
                k.direction_unattributed,
                k.committed_positionally,
            )),
        }
        // R311y669 (§1.2a) — QUIC. STRUCTURAL, present with zeroes on a capture
        // that carried none, for the reason `encrypted` is: a consumer must be
        // able to learn that part of a capture was unreadable BY DESIGN without
        // testing for a key. And the reason it is here at all is a measurement —
        // before this round a QUIC capture reported four decoded zenoh messages
        // that did not exist, so the alternative to this block is not silence,
        // it is a wrong answer.
        {
            let q: alloc::vec::Vec<crate::quic::QuicCensus> =
                d.datagram_flows().iter().filter_map(|fl| fl.quic).collect();
            s.push_str(&format!(
                ",\"quic\":{{\"flows\":{},\"packets\":{},\"bytes\":{},\"initial\":{},\
                 \"handshake\":{},\"zero_rtt\":{},\"one_rtt\":{},\"retry\":{},\
                 \"version_negotiation\":{},\"unrecognised\":{},\"declared_flows\":{},\
                 \"declarations_unsupported\":{},\"versions_document_only\":[{}],{}}}",
                q.len(),
                q.iter().map(|c| c.packets).sum::<usize>(),
                q.iter().map(|c| c.bytes).sum::<u64>(),
                q.iter().map(|c| c.initial).sum::<usize>(),
                q.iter().map(|c| c.handshake).sum::<usize>(),
                q.iter().map(|c| c.zero_rtt).sum::<usize>(),
                q.iter().map(|c| c.one_rtt).sum::<usize>(),
                q.iter().map(|c| c.retry).sum::<usize>(),
                q.iter().map(|c| c.version_negotiation).sum::<usize>(),
                q.iter().map(|c| c.unrecognised).sum::<usize>(),
                // R311y670 — how many of those flows are a PREMISE rather than
                // evidence. A consumer that treats a declared flow as a
                // recognised one is treating someone's flag as a measurement.
                q.iter().filter(|c| c.declared).count(),
                // R311y671 — declared flows that carried NOTHING this reader can
                // name as QUIC. The signal for a wrong `--quic` port, and the
                // cost of one is the worst this reader inflicts: real zenoh
                // withheld from the decoder and reported as protected bytes.
                q.iter().filter(|c| c.declaration_unsupported()).count(),
                // R311y708 — the versions among these flows that NO
                // implementation in this build names. Emitted as the SET rather
                // than a count so a consumer can see WHICH word it is: the count
                // says a caveat applies and the word says what to go check.
                document_only_versions(&q)
                    .iter()
                    .map(|v| alloc::format!("\"{v:#010x}\""))
                    .collect::<alloc::vec::Vec<_>>()
                    .join(","),
                // R311y698 — the DECRYPTION result, which was a hard-coded
                // `"decrypted":false` until a caller existed. A literal that
                // cannot change is a field a consumer cannot branch on, and it
                // became a wrong answer the moment this workspace could open a
                // QUIC packet.
                match self.quic {
                    None => alloc::string::String::from("\"decrypted\":false"),
                    Some(k) => format!(
                        "\"decrypted\":{},\"decryption\":{{\"flows_offered\":{},\
                         \"flows_opened\":{},\"packets\":{},\"packets_opened\":{},\
                         \"packets_no_keys\":{},\"packets_refused\":{},\
                         \"crypto_bytes\":{},\"stream_bytes\":{},\
                         \"datagram_bytes\":{},\"walks_stopped\":{},\
                         \"flows_identity_adopted\":{},\
                         \"framing\":{{\"bytes_fed\":{},\"messages\":{},\
                         \"bytes_undecoded\":{},\"streams_refused\":{},\
                         \"flow_absent\":{},\"handshake_offers\":{},\
                         \"appends_not_walked\":{},\
                         \"messages_straddling_offers\":{}}},\
                         \"application_unread\":{}}}",
                        k.flows_opened > 0 && k.flows_opened == k.flows_offered,
                        k.flows_offered,
                        k.flows_opened,
                        k.packets,
                        k.packets_opened,
                        k.packets_no_keys,
                        k.packets_refused,
                        k.crypto_bytes,
                        k.stream_bytes,
                        k.datagram_bytes,
                        k.walks_stopped,
                        k.flows_identity_adopted,
                        // R311y718 — what happened to the recovered bytes once a
                        // framer had them. Emitted rather than left inside the
                        // verdict, because "25 bytes recovered" and "25 bytes
                        // recovered, read, and yielding nothing" are different
                        // findings with different remedies and the byte counter
                        // above cannot tell them apart.
                        k.framing.bytes_fed,
                        k.framing.messages,
                        k.framing.bytes_undecoded,
                        k.framing.streams_refused,
                        k.framing.flow_absent,
                        k.framing.handshake_offers,
                        // R311y749 (N6) — MEASURED MISSING: six of this
                        // struct's fields were emitted and `appends_not_walked`
                        // was not, so the one counter that says a `--fields`
                        // listing is short could not be read by a consumer of
                        // this export at all. `messages_straddling_offers`
                        // lands beside it rather than behind the same silence.
                        k.framing.appends_not_walked,
                        k.framing.messages_straddling_offers,
                        // The number the verdict itself consults, emitted so a
                        // consumer branching on `complete` can see WHY without
                        // re-deriving a subtraction this file owns.
                        quic_application_unread(k),
                    ),
                },
            ));
        }
        // R311y709 (§1.2a) — bytes recovered against bytes handed to a decoder.
        // Emitted UNCONDITIONALLY, and as two numbers plus their difference
        // rather than the difference alone: a consumer given only the difference
        // cannot recover the scale it happened on, and 300 unfed bytes out of
        // 320 is a different report from 300 out of 3 000 000.
        {
            let r = d.byte_residue();
            s.push_str(&alloc::format!(
                ",\"residue\":{{\"recovered\":{},\"fed\":{},\"unfed\":{}}}",
                r.recovered,
                r.fed,
                r.unfed()
            ));
        }
        s.push_str(&format!(
            ",\"drops\":{{\"frames\":{},\"stream_bytes\":{},\"skipped\":{},\"flows\":{},\
             \"scouting\":{},\"scout_askers\":{},\"bodies\":{},\"body_bytes\":{}}}",
            drops.frames,
            drops.stream_bytes,
            drops.skipped,
            drops.flows,
            // R311y651 (§4.4) — a bound that bites and does not reach the export
            // is a bound that reports itself as the wire, which is the one thing
            // this object exists to prevent.
            drops.scouting,
            drops.scout_askers,
            drops.bodies,
            drops.body_bytes
        ));
        // R311y714 (§1.1f) — the node plane, in the export. Absent rather
        // than empty when the plane was not built: `"nodes":[]` would say the
        // capture named none, which is a different statement from not asking.
        if let Some(n) = self.nodes {
            s.push_str(",\"nodes\":[");
            for (i, node) in n.nodes().iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                let e = node.evidence;
                s.push_str(&alloc::format!(
                    "{{\"zid\":\"{}\",\"whatami\":{},\"wire_bytes\":{},\
                     \"share_bp\":{},\"init\":{},\"join\":{},\
                     \"hello\":{},\"scout\":{},\"inadmissible\":{},\"flows\":{},\
                     \"locators\":[{}]}}",
                    zid_text(&node.zid),
                    match node.whatami {
                        Some(w) => alloc::format!("\"{}\"", role_name(w)),
                        None => "null".into(),
                    },
                    node.wire_bytes,
                    match n.share_bp(i) {
                        Some(bp) => alloc::format!("{bp}"),
                        // NULL and not zero: a capture that attributed nothing
                        // has no share to state, and `0` would be a claim.
                        None => "null".into(),
                    },
                    e.init,
                    e.join,
                    e.hello,
                    e.scout,
                    e.inadmissible,
                    node.flows.len(),
                    // A locator is a string a PEER chose and this reader
                    // printed, so it goes through the escaper like every other
                    // wire-sourced field in this module. R311y891.
                    node.locators
                        .iter()
                        .map(|l| quoted(l))
                        .collect::<alloc::vec::Vec<_>>()
                        .join(",")
                ));
            }
            s.push_str(&alloc::format!(
                "],\"node_bytes\":{{\"attributed\":{},\"unattributed\":{}}},\
                 \"node_links\":[",
                n.attributed_bytes(),
                n.unattributed_bytes()
            ));
            for (i, link) in n.links().iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(&alloc::format!(
                    "{{\"a\":\"{}\",\"b\":\"{}\"}}",
                    zid_text(&n.nodes()[link.a].zid),
                    zid_text(&n.nodes()[link.b].zid)
                ));
            }
            s.push(']');
        }
        // R311y869 (§1.1f) — the interest plane, in the export. Absent rather
        // than empty when the plane was not built, on the node plane's rule
        // above: `"interests":[]` would say the capture carried no declaration.
        #[cfg(feature = "network-codecs")]
        if let Some((census, coverage)) = self.interests {
            s.push_str(",\"interests\":[");
            for (i, interest) in census.interests().iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(&alloc::format!(
                    "{{\"kind\":\"{}\",\"declarer\":\"{}\",\"declarer_zid\":{},\
                     \"id\":{},\"keyexpr\":{},\
                     \"open\":{},\"covers\":{},\"solicited_by\":{}}}",
                    interest.kind.name(),
                    match interest.declarer {
                        wz_session_core::passive::Direction::A => "a",
                        wz_session_core::passive::Direction::B => "b",
                    },
                    // Round 2016 (item 268) — the join, as a value a consumer
                    // can key on. NULL and not "" for the two cases that
                    // cannot answer (no node plane attached, or a flow whose
                    // handshake this capture missed), on this document's
                    // standing rule: an empty string is a zid.
                    match self
                        .interest_zids
                        .and_then(|n| n.zid_on(&interest.flow, interest.declarer))
                    {
                        Some(zid) => alloc::format!("\"{}\"", zid_text(zid)),
                        None => "null".into(),
                    },
                    u64_json(interest.id),
                    match &interest.keyexpr {
                        // ESCAPED: a keyexpr is the attacker-influenced text
                        // this module's own doc names, and it reached this
                        // field raw until R311y891.
                        Some(k) => quoted(k),
                        // NULL and not "": a declaration this reader could not
                        // name is a finding, and the empty string is a keyexpr.
                        None => "null".into(),
                    },
                    interest.is_open(),
                    coverage
                        .matched
                        .iter()
                        .find(|m| m.interest == i)
                        .map(|m| m.keys.len())
                        .unwrap_or(0),
                    // NULL and not 0: id 0 is a legal interest id, and an
                    // UNSOLICITED declaration is a contract state rather than
                    // an absent field.
                    match interest.solicited_by {
                        Some(id) => u64_json(id),
                        None => "null".into(),
                    },
                ));
            }
            s.push_str(&alloc::format!(
                "],\"interest_coverage\":{{\"judged\":{},\"silent\":{},\
                 \"undecidable\":{},\"unresolved\":{},\"unclaimed\":{},\
                 \"unclaimed_exact\":{},\"orphan_withdrawals\":{}}}",
                coverage.judged(),
                coverage.silent.len(),
                coverage.undecidable.len(),
                coverage.unresolved.len(),
                coverage.unclaimed.len(),
                coverage.unclaimed_exact,
                census.orphan_withdrawals(),
            ));
            // R311y870 — the QUESTION half. STRUCTURAL: present with an empty
            // array whenever the plane was built, so a consumer's field lookup
            // does not depend on whether this capture happened to carry an
            // Interest.
            s.push_str(",\"interest_requests\":[");
            for (i, r) in census.requests().iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(&alloc::format!(
                    "{{\"asker\":\"{}\",\"id\":{},\"mode\":\"{}\",\"answers\":{},\
                     \"mismatched\":{},\"unjudged_answers\":{},\
                     \"answers_in_scope\":{},\
                     \"closed\":{},\"cancelled\":{},\"keyexpr\":{},\
                     \"asks\":{{\"keyexprs\":{},\"subscribers\":{},\
                     \"queryables\":{},\"tokens\":{},\"restricted\":{},\
                     \"aggregate\":{}}}}}",
                    match r.asker {
                        wz_session_core::passive::Direction::A => "a",
                        wz_session_core::passive::Direction::B => "b",
                    },
                    u64_json(r.id),
                    r.mode.name(),
                    r.answers,
                    r.mismatched.len(),
                    r.unjudged_answers(),
                    r.answers_in_scope(),
                    r.closed_at.is_some(),
                    r.cancelled_at.is_some(),
                    match &r.keyexpr {
                        // ESCAPED, for the reason the declaration plane above
                        // states. R311y891.
                        Some(k) => quoted(k),
                        None => "null".into(),
                    },
                    r.scope.is_some_and(|s| s.keyexprs),
                    r.scope.is_some_and(|s| s.subscribers),
                    r.scope.is_some_and(|s| s.queryables),
                    r.scope.is_some_and(|s| s.tokens),
                    r.scope.is_some_and(|s| s.restricted),
                    r.scope.is_some_and(|s| s.aggregate),
                ));
            }
            s.push_str(&alloc::format!(
                "],\"interest_exchange\":{{\"unanswered\":{},\"unclosed\":{},\
                 \"mismatched\":{},\"unjudged_answers\":{},\
                 \"orphan_answers\":{}}}",
                census.unanswered().len(),
                census.unclosed().len(),
                census.mismatched().len(),
                census.unjudged_answers(),
                census.orphan_answers(),
            ));
        }
        // R311y713 (§B10) — the same census the text renders, in the export.
        // One fact rendered in two places is one fact that can drift, so the
        // test asserts BOTH in one run.
        {
            let c = d.dropped_frame_census();
            s.push_str(&alloc::format!(
                ",\"dropped_frames\":{{\"total\":{},\"init\":{},\"open\":{},\
                 \"close\":{},\"keep_alive\":{},\"frame\":{},\"fragment\":{},\
                 \"join\":{},\"network\":{},\"unknown\":{},\"undecodable\":{},\
                 \"unread\":{}}}",
                c.total(),
                c.init(),
                c.open(),
                c.close(),
                c.keep_alive(),
                c.frame(),
                c.fragment(),
                c.join(),
                c.network(),
                c.unknown(),
                c.undecodable(),
                c.unread()
            ));
        }
        // The figure the CAPTURE FILE reports about itself, which is a
        // different claim from anything this reader counted: `null` when the
        // format carried none, never 0.
        // R311y654 (§1.1f) — STRUCTURAL like `skips` and `encrypted`: present
        // with a zero on a build that reassembles nothing, so a consumer's
        // field lookup never depends on which features this binary carries.
        s.push_str(",\"reassembly\":");
        s.push_str(&reassembly_json(d));
        s.push_str(",\"capture_reported_drops\":");
        s.push_str(&opt_u64(d.capture_reported_drops()));
        s.push('}');
    }

    /// Render for a human.
    ///
    /// Leads with the completeness verdict rather than burying it: the first
    /// line a reader sees says whether the numbers under it are the whole
    /// capture.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        let d = self.dissection;
        let health = d.health();
        // R311y716 (§C G1) — the reasons ride on the same line as the verdict.
        // A reader told only "INCOMPLETE" has to walk every plane below to find
        // out which one is short, and the walk is the work this line exists to
        // save them.
        let reasons = self.reasons();
        if reasons.is_empty() {
            s.push_str("capture: complete\n");
        } else {
            s.push_str(&format!(
                "capture: INCOMPLETE -- totals below are a floor, not the whole \
                 capture ({})\n",
                reasons
                    .iter()
                    .map(|r| r.name())
                    .collect::<alloc::vec::Vec<_>>()
                    .join(", ")
            ));
        }
        s.push_str(&format!(
            "  flows: {} stream, {} datagram; packets skipped: {}\n",
            d.flows().len(),
            d.datagram_flows().len(),
            health.packets_skipped
        ));
        // R311y665 (§1.2a) — HOW MANY MESSAGES THIS READER DECODED, which no
        // line of this report said. `sequence` below counts frames that carry a
        // sequence NUMBER, and a KeepAlive does not carry one -- so a capture
        // whose whole session is KeepAlives reported zero everywhere while
        // holding three decoded messages. That is R311y648's silence in the one
        // place it had not been closed: the summary of what WAS read.
        s.push_str(&format!("  messages decoded: {}\n", decoded_messages(d)));
        // Item 252 — WHERE THE TUNNELLED FLOWS CAME FROM.
        //
        // Printed only when the capture holds one, which is the rule the rest
        // of this report follows: a line saying "tunnels: 0" on every ordinary
        // capture buys nothing and costs a line on all of them. The absence is
        // not silence — a capture with no carriers has nothing to disambiguate.
        carriers_text(d, &mut s);
        // R311y714 (§1.1f) — the capture's NODES, when the caller built the
        // plane. Printed as an inventory rather than a drawing: the shipped
        // artifact draws it, and what this reader owes is the evidence behind
        // each vertex and edge.
        if let Some(n) = self.nodes {
            s.push_str(&format!(
                "  nodes: {} (links {}); unit bytes attributed {}, \
                 unattributed {}\n",
                n.nodes().len(),
                n.links().len(),
                n.attributed_bytes(),
                n.unattributed_bytes()
            ));
            for (i, node) in n.nodes().iter().enumerate() {
                let e = node.evidence;
                s.push_str(&format!(
                    "    {} role {} -- share {}.{:02}%, init {}, join {}, \
                     hello {}, scout {}, inadmissible {}, flows {}\n",
                    zid_text(&node.zid),
                    match node.whatami {
                        Some(w) => role_name(w),
                        None => "unstated",
                    },
                    n.share_bp(i).unwrap_or(0) / 100,
                    n.share_bp(i).unwrap_or(0) % 100,
                    e.init,
                    e.join,
                    e.hello,
                    e.scout,
                    e.inadmissible,
                    node.flows.len()
                ));
                // R311y714 — where it said it can be reached, when it said so.
                // Absent rather than an empty bracket for a node that never
                // advertised: the two are different facts.
                if !node.locators.is_empty() {
                    s.push_str(&format!("      at {}\n", node.locators.join(", ")));
                }
            }
            for link in n.links() {
                s.push_str(&format!(
                    "    link {} <-> {}\n",
                    zid_text(&n.nodes()[link.a].zid),
                    zid_text(&n.nodes()[link.b].zid)
                ));
            }
        }
        // R311y869 (§1.1f) — WHO ASKED FOR THE TRAFFIC. Printed when the
        // caller built the plane, whatever it found: a capture with no
        // declaration at all is itself the answer to "is anything subscribed
        // here", and suppressing the block on an empty census would make the
        // one deployment a reader most needs told about look like the one they
        // did not ask about.
        #[cfg(feature = "network-codecs")]
        if let Some((census, coverage)) = self.interests {
            let by = census.by_kind();
            s.push_str(&format!(
                "  declared interest: {} (subscriber {}, queryable {}, \
                 liveliness {}); judged {}, silent {}\n",
                census.interests().len(),
                by[0],
                by[1],
                by[2],
                coverage.judged(),
                coverage.silent.len(),
            ));
            for m in &coverage.matched {
                let i = &census.interests()[m.interest];
                s.push_str(&format!(
                    "    {}{} {} covers {} key(s), {} message(s), {} byte(s){}{}\n",
                    // Round 2016 (item 268) — WHO declared it, when the node
                    // plane is attached and can say. Leading, because "who
                    // subscribes to what" is the sentence a reader came for
                    // and the keyexpr alone answers only half of it.
                    declarer_prefix(self.interest_zids, i),
                    i.kind.name(),
                    i.keyexpr.as_deref().unwrap_or("<unresolved>"),
                    m.keys.len(),
                    m.totals.messages(),
                    m.totals.payload_bytes,
                    if i.is_open() { "" } else { "  [withdrawn]" },
                    // Round 2017 (item 269) — WHERE. A declaration id lives in
                    // one session's entity space, so two sessions' id 1 are
                    // unrelated and this is what says so.
                    flow_text(&i.flow),
                ));
                // Round 2019 (item 270) — WHEN. The line above says what the
                // PATTERN covers; this says how much of it went past while the
                // declaration was actually open. Printed only when there is
                // something to say — on an open declaration over a whole
                // capture there is not, and a line of zeroes on every row would
                // bury the one that matters.
                s.push_str(&window_text(m));
            }
            // THE FINDING, and it leads with the word a reader acts on. A
            // declaration nobody published under is a deployment that believes
            // it is receiving something.
            for at in &coverage.silent {
                let i = &census.interests()[*at];
                s.push_str(&format!(
                    "    FINDING: {}{} {} matched NO traffic in this capture{}\n",
                    // Item 268 — and it matters MOST here. "somebody wants
                    // robot/** and nobody publishes it" is a report; "zid
                    // a1a1a1a1 wants robot/** and nobody publishes it" is
                    // something an operator can go and look at.
                    declarer_prefix(self.interest_zids, i),
                    i.kind.name(),
                    i.keyexpr.as_deref().unwrap_or("<unresolved>"),
                    // Item 269 — and this is the line the convention was
                    // measured on: two sessions with the same silent
                    // declaration rendered identically, so an operator saw one
                    // problem where there were two.
                    flow_text(&i.flow),
                ));
            }
            // The mirror finding, and it is stated as a FLOOR whenever any
            // declaration could not be judged — see `Coverage::unclaimed`.
            if !coverage.unclaimed.is_empty() {
                s.push_str(&format!(
                    "    {} keyexpr(s) carried traffic no declaration here \
                     matches{}\n",
                    coverage.unclaimed.len(),
                    if coverage.unclaimed_exact {
                        ""
                    } else {
                        " (AT MOST -- some declaration could not be judged)"
                    },
                ));
            }
            // Held apart from `silent` in the rendering as well as in the
            // type: "this build cannot tell" must never read as "nobody
            // subscribed".
            if !coverage.undecidable.is_empty() {
                s.push_str(&format!(
                    "    {} declaration(s) carry a wildcard this build's \
                     matcher cannot evaluate (feature `filter-wildcards`)\n",
                    coverage.undecidable.len()
                ));
            }
            if !coverage.unresolved.is_empty() {
                s.push_str(&format!(
                    "    {} declaration(s) name a keyexpr alias this capture \
                     never saw bound\n",
                    coverage.unresolved.len()
                ));
            }
            if census.orphan_withdrawals() > 0 {
                s.push_str(&format!(
                    "    {} undeclare(s) for a declaration this capture never \
                     saw -- the list above is a floor\n",
                    census.orphan_withdrawals()
                ));
            }
            // R311y870 — the QUESTION half. Printed under the same heading
            // because a reader asking "who wanted this" is asking one question,
            // and splitting the ask from the answer across two blocks is how a
            // reader concludes the two are unrelated.
            if !census.requests().is_empty() {
                s.push_str(&format!(
                    "  interest requests: {}\n",
                    census.requests().len()
                ));
                for r in census.requests() {
                    s.push_str(&format!(
                        "    {} interest {} for {} -- {} answer(s), {}{}\n",
                        r.mode.name(),
                        r.id,
                        interest_scope_words(r),
                        r.answers,
                        if r.closed_at.is_some() {
                            "closed"
                        } else {
                            "not closed"
                        },
                        if r.cancelled_at.is_some() {
                            ", cancelled by the asker"
                        } else {
                            ""
                        },
                    ));
                }
                for at in census.unanswered() {
                    let r = &census.requests()[at];
                    s.push_str(&format!(
                        "    FINDING: interest {} for {} got NO answer at all\n",
                        r.id,
                        interest_scope_words(r),
                    ));
                }
                for at in census.unclosed() {
                    let r = &census.requests()[at];
                    s.push_str(&format!(
                        "    FINDING: interest {}'s current dump never closed -- \
                         its {} answer(s) are a floor\n",
                        r.id, r.answers,
                    ));
                }
                // R311y871 — the answer that was not an answer. Upstream sends
                // neither an out-of-scope keyexpr nor an unasked kind, so this
                // line is about the PEER and not about this reader's limits --
                // which is why the unjudged floor below is a separate sentence
                // rather than a qualifier on this one.
                for at in census.mismatched() {
                    let r = &census.requests()[at];
                    s.push_str(&format!(
                        "    FINDING: interest {} for {} was answered with {} \
                         declaration(s) it did not ask for\n",
                        r.id,
                        interest_scope_words(r),
                        r.mismatched.len(),
                    ));
                    for d in &r.mismatched {
                        let i = &census.interests()[*d];
                        s.push_str(&format!(
                            "      {} {}\n",
                            i.kind.name(),
                            i.keyexpr.as_deref().unwrap_or("<unresolved>"),
                        ));
                    }
                }
                if census.unjudged_answers() > 0 {
                    s.push_str(&format!(
                        "    {} answer(s) could not be judged against what was \
                         asked -- the findings above are a floor\n",
                        census.unjudged_answers()
                    ));
                }
                if census.orphan_answers() > 0 {
                    s.push_str(&format!(
                        "    {} declaration(s) answer an interest this capture \
                         never saw asked -- the list above is a floor\n",
                        census.orphan_answers()
                    ));
                }
            }
        }
        // R311y713 (§B10) — and WHAT the per-flow bound discarded, when it
        // discarded anything. A count alone leaves a reader unable to tell a
        // trim of a hundred keepalives from one that took the `Close` the
        // capture is being read to explain. Printed only when the bound bit,
        // for the reason the skip line above is: a zero here is furniture.
        {
            let c = d.dropped_frame_census();
            if c.total() > 0 {
                s.push_str(&format!(
                    "  frames discarded by frames_per_flow: {} \
                     (init {}, open {}, close {}, keepalive {}, frame {}, \
                     fragment {}, join {}, network {}, unknown {}, undecodable {}, \
                     unread {})\n",
                    c.total(),
                    c.init(),
                    c.open(),
                    c.close(),
                    c.keep_alive(),
                    c.frame(),
                    c.fragment(),
                    c.join(),
                    c.network(),
                    c.unknown(),
                    c.undecodable(),
                    c.unread()
                ));
            }
        }
        // R311y643 (§1.1e) — the line that turns a skip COUNT into a
        // diagnosis, and it leads with the link types because that is the
        // reason with the loudest consequence: it means the file was never
        // read. Printed only when this build refused a link type at all.
        //
        // R311y859 CORRECTS what this comment used to assert — that "every
        // other skip is furniture in an otherwise-readable capture". Three of
        // the remaining eight are. The other five (`truncated`, both fragment
        // counters, `ip_fragment_pending`, `ipv6_extension_chain`) each mean
        // BYTES THE CAPTURE HOLDS ARE ABSENT from this dissection, and folding
        // them into an unnamed total is how a reader concludes a short capture
        // was whole. The breakdown below is printed whenever anything was
        // skipped at all, which is the same qualifier every other line here
        // uses; the belief that it was not needed is why it took this long.
        let sk = d.skip_census();
        if !sk.is_empty() {
            skips_text(sk, &mut s);
        }
        // The link types and their count are named by `skips_text` above; what
        // stays here is the CONSEQUENCE, which is a judgement about this
        // capture rather than a counter, and which the health document has no
        // place for. Printing the identity a third time would be three
        // spellings of one fact in one document.
        //
        // WHOLE or PART, because the two are different consequences. A file
        // whose every packet was on an unread link type was not dissected; a
        // multi-interface file with one such interface was, apart from that
        // interface, and the sentence used to say the first about the second.
        if !sk.unsupported_link_types.is_empty() {
            if sk.unsupported_link_type >= d.next_packet_index() {
                s.push_str(
                    "  this capture was not dissected: its link type is not \
                     decapsulated by this build\n",
                );
            } else {
                s.push_str(
                    "  part of this capture was not dissected: the packets on \
                     a link type this build does not decapsulate\n",
                );
            }
        }
        // R311y648 (§1.2a) — the line that stops an encrypted capture reading
        // as an idle one. Printed only when there IS such a flow, like every
        // other qualifier here; a plaintext capture is not told about a hazard
        // it does not have.
        //
        // R311y650 — the census, for the reason the JSON beside it uses one: a
        // person reading a capture whose encrypted flow was evicted was shown a
        // dropped-flow count and no hint that the traffic was TLS, which is the
        // idle-looking capture this line exists to prevent.
        //
        // R311y664 (§1.2a) — and it says WHICH of the two happened. R311y661
        // made the JSON's `decrypted` a fact and left this line stating
        // "NOT DECRYPTED (no keys supplied)" unconditionally, so the two
        // renderings of one report disagreed about the same capture — and this
        // is the one a person reads. Found by running the binary R311y664 added:
        // the JSON said `"decrypted":true` and the text said the session could
        // not be seen into, about the same file, in the same run.
        let enc = d.encrypted_census();
        if enc.flows > 0 {
            let live = d.encrypted_flows();
            let opened = live.iter().filter(|f| f.not_decrypted.is_none()).count();
            let records: usize = live
                .iter()
                .map(|f| f.decrypted_records[0] + f.decrypted_records[1])
                .sum();
            // R311y716 (§E 8.13) — a RANGE, not a figure. `application_bytes`
            // is ciphertext: the AEAD tag and the inner content type are inside
            // it, so stating it alone told a reader they were missing more
            // zenoh than they are. The floor is what remains once this reader
            // subtracts the per-record overhead.
            //
            // R311y725 (N4) — and the sentence now says WHAT that overhead was
            // measured against. It used to end "without knowing the suite",
            // which was true and is no longer: a capture holding a plaintext
            // ServerHello has the suite on the wire, and a reader shown a
            // tightened floor with nothing naming its basis has a number they
            // cannot check.
            s.push_str(&format!(
                "  {} flow(s) carry zenoh inside TLS: {} record(s), {}-{} byte(s) \
                 of application data (the upper figure is ciphertext; the lower \
                 subtracts {} byte(s) of AEAD overhead, suite {}).",
                enc.flows,
                enc.census.records,
                enc.census.application_bytes_at_least(),
                enc.census.application_bytes,
                enc.census.aead_overhead_bytes,
                encrypted_suites(&live),
            ));
            // R311y716 (§E 8.14) — and what a gap took, printed only when it
            // happened: a census short by a hole is a floor, and until this
            // round it said so nowhere.
            if enc.census.lost_bytes > 0 {
                s.push_str(&format!(
                    " {} byte(s) of it went with a gap and are not in those \
                     figures.",
                    enc.census.lost_bytes
                ));
            }
            if opened == 0 {
                s.push_str(
                    " NOT DECRYPTED -- the session is there and this report \
                     cannot see into it",
                );
            } else {
                s.push_str(&format!(
                    " DECRYPTED: {opened} flow(s), {records} record(s) opened; \
                     their messages are in the rows above"
                ));
                if opened < live.len() {
                    s.push_str(&format!(" ({} flow(s) were not)", live.len() - opened));
                }
            }
            if let Some(reason) = live.iter().find_map(|f| f.not_decrypted) {
                s.push_str(&format!(" [{}]", decryption_reason(reason)));
            }
            s.push('\n');
        }
        // R311y654 (§1.1f) — and the bound this reader applied to ITSELF, which
        // no other line here reports. Every other qualifier names something the
        // wire or the capture tool did; this one names a message the analyzer
        // gave up on, and a reader who is not told cannot distinguish it from a
        // message that was never sent.
        if d.evicted_chains() > 0 {
            s.push_str(&format!(
                "  {} reassembly chain(s) went with a flow the flow cap evicted; \
                 raising max_flows_per_table is what would have kept them\n",
                d.evicted_chains()
            ));
        }
        if d.abandoned_chains() > 0 {
            s.push_str(&format!(
                "  {} reassembly chain(s) still OPEN when the capture ended; the \
                 messages they carried are absent from the totals below and no \
                 deadline would have changed that\n",
                d.abandoned_chains()
            ));
        }
        if d.expired_chains() > 0 {
            s.push_str(&format!(
                "  {} reassembly chain(s) ABANDONED on this reader's own \
                 deadline; the messages they carried are absent from the totals \
                 below\n",
                d.expired_chains()
            ));
        }
        // R311y861 — the IP-FRAGMENT chains, which the three lines above are
        // NOT about: those count zenoh's own fragmentation inside a session,
        // and these count datagrams IP split on the way. The verdict fires on
        // this family, and until this round no line of this document carried
        // the number it fires on — a reader told `unfinished_fragment_chains`
        // had nowhere to go and look at it.
        //
        // ONE LINE PER END, printed only when non-zero, because the three are
        // three different things for an operator to do: widen the window, raise
        // the cap, or capture for longer. The verdict sums them; this is where
        // the sum is taken apart.
        let frag = d.fragment_stats();
        if frag.expired > 0 {
            s.push_str(&format!(
                "  {} IP datagram(s) ABANDONED on this reader's reassembly \
                 deadline; raising reassembly_window_ms is what would have \
                 kept them\n",
                frag.expired
            ));
        }
        if frag.evicted > 0 {
            s.push_str(&format!(
                "  {} IP datagram(s) dropped to stay inside \
                 max_pending_fragments; raising it is what would have kept \
                 them\n",
                frag.evicted
            ));
        }
        if d.open_fragment_chains() > 0 {
            s.push_str(&format!(
                "  {} IP datagram(s) still half-assembled when the capture \
                 ended; the rest of their pieces is not in this file and no \
                 bound of this reader's would have changed that\n",
                d.open_fragment_chains()
            ));
        }
        // R311y624 (§1.1m) — printed ONLY when non-zero, unlike the JSON object
        // beside it. The two formats answer different readers: a consumer
        // parses fields and needs them present unconditionally, a person reads
        // lines and a row of zeroes on every clean capture is noise that trains
        // the eye to skip the section.
        let f = d.framing_health();
        if f.desyncs > 0
            || f.gaps_forced > 0
            || f.reserved_headers > 0
            || f.undefined_mandatory_exts > 0
            || f.unaccounted_batch_bytes > 0
        {
            s.push_str(&format!(
                "  framing: {} desync(s), {} recovered ({} bytes stepped over); \
                 {} forced gap(s) ({} bytes); {} reserved-flag header(s); \
                 {} undefined-mandatory-extension frame(s); \
                 {} byte(s) of a batch left unaccounted for\n",
                f.desyncs,
                f.recoveries,
                f.resync_skipped_bytes,
                f.gaps_forced,
                f.gap_bytes_missing,
                f.reserved_headers,
                f.undefined_mandatory_exts,
                f.unaccounted_batch_bytes
            ));
        }
        if f.ws_desyncs > 0 {
            s.push_str(&format!(
                "  websocket framing: {} desync(s), {} recovered ({} bytes)\n",
                f.ws_desyncs, f.ws_recoveries, f.ws_resync_skipped_bytes
            ));
        }
        if f.sn_missing > 0 || f.sn_duplicates > 0 || f.sn_out_of_window > 0 {
            s.push_str(&format!(
                "  sequence: {} of {} frame(s) never seen across {} gap(s); \
                 {} duplicate(s), {} out of window, {} unjudgeable\n",
                f.sn_missing,
                f.sn_frames,
                f.sn_gaps,
                f.sn_duplicates,
                f.sn_out_of_window,
                f.sn_without_resolution
            ));
        }
        // What became of the SNs the gaps skipped, whenever there were any.
        if f.sn_missing > 0 {
            s.push_str(&format!(
                "  sequence holes: {} frame(s) arrived late into a gap, \
                 {} never filled, {} still open, {} untracked\n",
                f.sn_reordered, f.sn_unfilled, f.sn_pending, f.sn_untracked
            ));
        }
        let scouting: usize = d.datagram_flows().iter().map(|fl| fl.scouting.len()).sum();
        if scouting > 0 {
            s.push_str(&format!("  scouting: {scouting} message(s)\n"));
        }
        // R311y720 (§D M3) — the declared SERIAL line. Printed only when one
        // was declared AND something arrived on it, which is the distinction
        // `serial_census`'s `Option` carries: a capture with no serial in it
        // and a declaration nothing matched must not render alike.
        if let Some(k) = d.serial_census() {
            s.push_str(&format!(
                "  serial: {} frame(s) on {} interface(s), {} byte(s); \
                 {} message(s) decoded",
                k.frames,
                k.interfaces,
                k.bytes,
                d.serial_frames().len()
            ));
            if k.crc_failures > 0 || k.framing_errors > 0 {
                s.push_str(&format!(
                    " -- {} CRC failure(s), {} framing error(s)",
                    k.crc_failures, k.framing_errors
                ));
            }
            // THE SENTENCE A READER MUST NOT MISS. Everything above is a
            // count; this says whether the direction column beside those
            // messages is a measurement or a convention, and a reader who
            // takes a positional attribution for a measured one will read a
            // reply as a request.
            s.push_str(if k.committed_positionally {
                // FIRST, because it overrides `roles_witnessed`: a line that
                // committed before its handshake arrived ignored that
                // handshake, so a rendering that read the witness flag would
                // call a convention a measurement.
                "\n    direction POSITIONAL and COMMITTED: no handshake arrived \
                 within the frame bound, so A is the first interface seen and \
                 a later handshake was ignored to keep one capture on one \
                 mapping\n"
            } else if k.direction_unattributed {
                "\n    direction UNATTRIBUTED: one interface holds both wires of \
                 the line, and no rule over the zenoh bytes recovers which \
                 frame came off which\n"
            } else if k.roles_witnessed {
                "\n    direction measured: a handshake frame named which \
                 interface is the initiator\n"
            } else {
                "\n    direction POSITIONAL: no handshake frame was captured, \
                 so A is the first interface seen rather than the initiator\n"
            });
        }
        // R311y669 (§1.2a) — QUIC, and the sentence says what a reader must do
        // with it: the zenoh is inside and this reader does not open it. Printed
        // only when non-zero, like every other qualifier here.
        {
            let q: alloc::vec::Vec<crate::quic::QuicCensus> =
                d.datagram_flows().iter().filter_map(|fl| fl.quic).collect();
            if !q.is_empty() {
                // R311y698 — the TAIL of this sentence follows what happened.
                // "this reader recognises QUIC and opens none of it" was true of
                // this crate on its own and false of a run whose caller opened
                // it, and a person reads this line rather than the JSON.
                let mut undecoded = alloc::string::String::new();
                let verdict = match self.quic {
                    None => alloc::string::String::from(
                        "NOT DECRYPTED (this reader recognises QUIC and opens \
                         none of it; supply --keylog to open one)",
                    ),
                    Some(k) if k.packets_opened == 0 => format!(
                        "NOT DECRYPTED ({} packet(s) offered, {} had no key for \
                         their space, {} were refused)",
                        k.packets, k.packets_no_keys, k.packets_refused
                    ),
                    Some(k) => format!(
                        "{} of {} packet(s) opened, {} flow(s) whole -- {} \
                         handshake byte(s), {} stream byte(s), {} datagram byte(s)",
                        k.packets_opened,
                        k.packets,
                        k.flows_opened,
                        k.crypto_bytes,
                        k.stream_bytes,
                        k.datagram_bytes
                    ),
                };
                // R311y705 — and the sentence a reader ACTS on: bytes this
                // workspace recovered and did not decode. Printed after the
                // line above rather than folded into it, because that line is
                // about the DECRYPTION and this is about what happened next --
                // and the answer is nothing.
                if let Some(k) = self.quic {
                    let unread = quic_application_unread(k);
                    if unread > 0 {
                        // R311y718 — the sentence now names WHICH of the two
                        // ways bytes go unread, because the remedies are
                        // opposite. Bytes nothing was offered are a seam
                        // question (a DATAGRAM frame, a refused stream, an
                        // evicted flow); bytes a framer took and decoded
                        // nothing from are a CONTENT question -- the stream was
                        // not zenoh, or it is cut short. Until this round only
                        // the first existed, so the sentence could state its
                        // cause as a fact.
                        let (offered, stalled) = (k.framing.bytes_fed, k.framing.bytes_undecoded);
                        let cause = if stalled >= unread {
                            "a zenoh framer read them and decoded no message out \
                             of them -- the stream is not zenoh, or it is cut short"
                        } else if offered == 0 {
                            "nothing in this run offered them to a zenoh framer"
                        } else {
                            "part of them reached a zenoh framer and the rest \
                             reached none"
                        };
                        undecoded = alloc::format!(
                            "\n  QUIC: {unread} application byte(s) were recovered \
                             and NOT decoded -- {cause}, so the zenoh inside them \
                             is not in any total above"
                        );
                    }
                }
                s.push_str(&format!(
                    "  QUIC: {} flow(s){}, {} packet(s), {} byte(s) -- {verdict}{undecoded}\n",
                    q.len(),
                    // Named in the rendering and not only in the JSON: a person
                    // reading this must know whether the classification came from
                    // a header or from their own flag, because a wrong flag turns
                    // real zenoh into an unopened QUIC flow.
                    match q.iter().filter(|c| c.declared).count() {
                        0 => alloc::string::String::new(),
                        n => alloc::format!(" ({n} declared, not recognised)"),
                    },
                    q.iter().map(|c| c.packets).sum::<usize>(),
                    q.iter().map(|c| c.bytes).sum::<u64>(),
                ));
                // R311y671 — and the sentence for a premise its own flow
                // CONTRADICTS, which the line above cannot carry: that line says
                // this reader recognised QUIC, and for such a flow it recognised
                // nothing at all. MEASURED before this existed — a `--quic` port
                // that really carried three ordinary zenoh datagrams printed
                // exactly the sentence above, with the traffic silenced and the
                // `unrecognised: 3` evidence visible only in the JSON.
                // R311y710 (Y2) — a flow whose KEYS rest on a premise, said in
                // the summary rather than only in `--flows`. The verdict line
                // above reports packets opened, which is the CONSEQUENCE of the
                // assumption and reads exactly like the consequence of evidence.
                // `declared` below is the same shape one question earlier -- that
                // one is about whether the flow is QUIC, this one about whether
                // these are its keys -- and both are premises a wrong answer to
                // makes every number above wrong with it.
                if let Some(k) = self.quic {
                    if k.flows_identity_adopted > 0 {
                        s.push_str(&format!(
                            "  QUIC: {} flow(s) opened on an ASSUMED identity -- no \
                             ClientHello was seen and the key log held exactly one \
                             connection, taken to be theirs\n",
                            k.flows_identity_adopted
                        ));
                    }
                }
                let unsupported = q.iter().filter(|c| c.declaration_unsupported()).count();
                if unsupported > 0 {
                    s.push_str(&format!(
                        "  QUIC: {unsupported} DECLARED flow(s) carried no packet this \
                         reader can name as QUIC -- the --quic port is probably wrong, \
                         and that traffic was withheld from the zenoh decoder\n"
                    ));
                }
                // R311y708 — and the sentence for a flow this reader accepted on
                // a number NOTHING it links against knows. The recognition is
                // still the right call (the note on `VersionSource` says why
                // deleting the entry is the worse trade), but a person reading
                // "QUIC: 1 flow" is entitled to know that this particular flow
                // rests on a reading of an RFC rather than on agreement with an
                // implementation, because that is the one line above that could
                // be wrong for a reason no test here can find.
                let doc_only = document_only_versions(&q);
                if !doc_only.is_empty() {
                    let words = doc_only
                        .iter()
                        .map(|v| alloc::format!("{v:#010x}"))
                        .collect::<alloc::vec::Vec<_>>()
                        .join(", ");
                    s.push_str(&format!(
                        "  QUIC: recognised at version(s) {words}, which no \
                         implementation in this build names -- accepted from the \
                         specification alone, and nothing here can check it\n"
                    ));
                }
            }
        }

        // R311y709 (§1.2a) — the same two numbers for a person, printed only
        // when the difference is non-zero.
        //
        // The conditional is the R311y707 lesson applied before it can bite: a
        // line that appears on every capture, carrying a number that is
        // non-zero on every capture, is a line readers learn to skip — which is
        // how a real SC2043 sat inside a permanently red lane for four rounds.
        // The differences this reader EXPECTS are documented on `ByteResidue`;
        // what is worth a person's attention is that there IS one.
        {
            let r = d.byte_residue();
            if r.unfed() > 0 {
                s.push_str(&format!(
                    "residue: {} of {} recovered byte(s) reached no decoder \
                     -- this is a MEASUREMENT and moves no verdict above\n",
                    r.unfed(),
                    r.recovered
                ));
            }
        }

        if let Some(t) = self.throughput {
            let g = t.gaps();
            s.push_str(&format!(
                "throughput: {} of {} record(s) attributed, {} bytes, \
                 {} unresolved reference(s)\n",
                t.records(),
                t.walked_records(),
                t.total_payload_bytes(),
                t.unresolved_records()
            ));
            // R311y637 (§1.1w) — printed only when non-zero, like every other
            // qualifier in this rendering: a reader of an ordinary capture is
            // not told about a hazard it does not have.
            if t.unsized_payloads() > 0 {
                // R311y646 (§4.28 / §4.34) — the two reasons are named
                // separately and the ceiling is stated in BYTES, because they
                // are what a reader does something different about: bytes that
                // went through shared memory are not in this file at any
                // resolution, while unseparated ones are here and bounded.
                let u = t.unmeasured_payloads();
                s.push_str(&format!(
                    "  UNSIZED: {} record(s) carry a payload this build cannot \
                     measure ({} elsewhere, {} unresolved); application bytes \
                     are between {} and {}\n",
                    t.unsized_payloads(),
                    u.elsewhere,
                    u.unresolved,
                    t.total_payload_bytes(),
                    t.payload_bytes_ceiling()
                ));
            }
            if !g.is_clean() {
                s.push_str(&format!(
                    "  UNREAD: {} halted batch(es) ({} bytes), {} undecompressible, {} unresolvable fragment(s)\n",
                    g.halted_batches, g.unparsed_bytes, g.undecompressible_batches, g.unresolvable_fragments
                ));
            }
            // R2211 (open-debt item 565) — suppressed on QUIET rather than on
            // clean, and the difference is the point: a healthy fragmented
            // transfer sets `begun` and `completed` and is not a shortfall, so
            // this line is not an UNREAD sibling. It appears whenever the
            // capture carried chain activity at all.
            let ch = t.chains();
            if !ch.is_quiet() {
                s.push_str(&format!(
                    "  CHAINS: {} begun, {} continued, {} completed; aborted {} out-of-order, {} over capacity, {} sender-dropped, {} superseded, {} unresolvable; refused {} peer-quota, {} pool-exhausted, {} no-start-marker\n",
                    ch.begun,
                    ch.continued,
                    ch.completed,
                    ch.aborted_out_of_order,
                    ch.aborted_capacity_overflow,
                    ch.aborted_sender_dropped,
                    ch.aborted_superseded,
                    ch.aborted_unresolvable,
                    ch.refused_peer_quota,
                    ch.refused_pool_exhausted,
                    ch.refused_missing_start_marker
                ));
            }
            // Only where a selector was actually applied: an unfiltered report
            // would otherwise carry a line saying every record matched, which
            // is true and tells the reader nothing.
            let sel = t.selection();
            if sel.rejected > 0 || sel.undecided > 0 {
                s.push_str(&format!(
                    "  selection: {} matched, {} rejected, {} UNDECIDED\n",
                    sel.matched, sel.rejected, sel.undecided
                ));
            }
            if t.source_ahead_of_observer() > 0 {
                s.push_str(&format!(
                    "  {} record(s) stamped by their source AFTER this capture \
                     saw them: the two clocks are offset and no delay figure \
                     here is trustworthy\n",
                    t.source_ahead_of_observer()
                ));
            }
            // R311y645 (§4.38) — printed only when it happened, like the line
            // above: a capture read straight off the wire has nothing to say
            // here, and a permanent "0 records could not be located" would be
            // noise on every ordinary report.
            if t.unlocatable_records() > 0 {
                s.push_str(&format!(
                    "  {} record(s) were reassembled or decompressed and have \
                     no offset in this capture: they cannot be pointed at in \
                     the file\n",
                    t.unlocatable_records()
                ));
            }
            for row in t.rows() {
                let totals = row.totals();
                // R311y714 ([REDACTED-REQ]) — the share beside the count. Printed as
                // a dash where the plane has no denominator rather than as
                // 0.00%, which would say this topic carried none of a total
                // that does not exist.
                let share = match t.share_bp(&row.keyexpr) {
                    Some(bp) => alloc::format!("{:>3}.{:02}%", bp / 100, bp % 100),
                    None => "     -".into(),
                };
                s.push_str(&format!(
                    "  {:>12} B  {} {:>6} msg  {}\n",
                    totals.payload_bytes,
                    share,
                    totals.messages(),
                    row.keyexpr
                ));
            }
            // R311y642 (§1.1t) — the line the ranking above cannot produce. A
            // topic split across a key per entity is N small rows here and one
            // heavy subtree there, and only the second is a statement about
            // where the capture's traffic is. Printed only when a shared prefix
            // exists at all, so a flat key space says nothing rather than
            // repeating its own root.
            if let Some(sub) = t.subtrees().heaviest_shared() {
                s.push_str(&format!(
                    "  {:>12} B  {:>6} msg  {}/** ({} keys)\n",
                    sub.totals.payload_bytes,
                    sub.totals.messages(),
                    sub.prefix,
                    sub.rows
                ));
            }
        }

        #[cfg(feature = "network-codecs")]
        if let Some(e) = self.exchanges {
            let (first, completion) = e.totals();
            s.push_str(&format!(
                "exchanges: {} request(s), {} completed, {} unclosed\n",
                e.requests(),
                e.completed(),
                e.unclosed()
            ));
            s.push_str(&format!(
                "  latency at the tap: first reply {}, completion {}\n",
                describe(&first),
                describe(&completion)
            ));
            let g = e.gaps();
            if !g.is_clean() {
                s.push_str(&format!(
                    "  UNMEASURED: {} orphan response(s), {} unstamped, {} non-monotonic, {} unattributed\n",
                    g.orphan_responses, g.unstamped, g.non_monotonic, g.unattributed_requests
                ));
            }
            // R311y618 — exchanges, not records: the unit this plane judged is
            // named on the line so the figure is not mistaken for the
            // throughput plane's, which counts something else over the same
            // capture.
            let sel = e.selection();
            if sel.rejected > 0 || sel.undecided > 0 {
                s.push_str(&format!(
                    "  selection: {} exchange(s) matched, {} rejected, {} UNDECIDED\n",
                    sel.matched, sel.rejected, sel.undecided
                ));
            }
            for row in e.rows() {
                s.push_str(&format!(
                    "  {:>8}  {:>4} req  {}\n",
                    describe(&row.completion),
                    row.requests,
                    row.keyexpr
                ));
            }
        }

        #[cfg(feature = "network-codecs")]
        if let Some(p) = self.payloads {
            s.push_str(&format!(
                "payloads: {} judged, {} contradicted their declaration, \
                 {} unknown encoding id(s), {} not on the wire, \
                 {} let go of before they were read\n",
                p.payloads(),
                p.contradictions().len(),
                p.unknown_ids(),
                p.descriptors(),
                p.retired()
            ));
            // Beside the finding count, and deliberately: a narrowed census
            // reports findings about the payloads it kept and says nothing
            // about the rest, so "0 contradicted" under a selector is not the
            // same claim as "0 contradicted" over the capture.
            let sel = p.selection();
            if sel.rejected > 0 || sel.undecided > 0 {
                s.push_str(&format!(
                    "  selection: {} matched, {} rejected, {} UNDECIDED\n",
                    sel.matched, sel.rejected, sel.undecided
                ));
            }
            for row in p.rows() {
                s.push_str(&format!(
                    "  {:>6} msg  {:>10} B  {}{}\n",
                    row.payloads,
                    row.bytes,
                    row.declared,
                    if row.not_as_declared > 0 {
                        format!("  [{} NOT AS DECLARED]", row.not_as_declared)
                    } else {
                        String::new()
                    }
                ));
            }
            // The findings themselves, named with where they broke -- the
            // reason this plane exists, so it leads rather than being a footnote
            // under the totals.
            for c in p.contradictions() {
                s.push_str(&format!(
                    "  FINDING: {} declared {} and {}\n",
                    c.keyexpr.as_deref().unwrap_or("<unresolved keyexpr>"),
                    c.declared,
                    describe_mismatch(&c.reason)
                ));
            }
        }
        s
    }
}

/// R311y665 (§1.2a) — transport messages this reader DECODED, over every flow
/// still in the table.
///
/// The number the whole analyzer exists to produce, and the report did not carry
/// it: `sequence.frames` counts frames whose message type carries a sequence
/// number, so a session of KeepAlives -- which is what an idle zenoh link is,
/// and what a decrypted TLS flow in this workspace's own tests is -- reported
/// zero while three messages sat in the rows.
///
/// R311y666 — over every flow the capture HELD, not every flow it still holds.
/// R311y665 shipped this reading the live tables and named the consequence in
/// its own carry: on a live tap the number walked BACKWARDS every time the flow
/// cap recycled a slot. `Dissection::decoded_messages` carries the evicted
/// flows' share, which is the same repair R311y650 made to the encrypted
/// census and R311y605/y610 made to the stream and session tallies.
fn decoded_messages(d: &crate::Dissection) -> usize {
    d.decoded_messages()
}

/// R311y661 (§1.2a) — the wire name of one undecrypted-flow reason.
///
/// A total match and not a `_ =>` fallback: a variant added later must be given
/// a name here rather than silently reported as whichever string happened to be
/// the default, which is the shape of the constant this round replaced.
///
/// UNCONDITIONAL, because its caller is: the `encrypted` block of the report is
/// structural and present with zeroes on a plaintext capture, so a reason
/// function behind a feature would leave that block unbuildable in exactly the
/// configurations the dissector ships to smallest.
fn decryption_reason(reason: crate::tls::NotDecrypted) -> &'static str {
    match reason {
        crate::tls::NotDecrypted::NoKeysSupplied => "no_keys_supplied",
        crate::tls::NotDecrypted::NoSessionIdentity => "no_session_identity",
        crate::tls::NotDecrypted::NoKeyForSession => "no_key_for_session",
        crate::tls::NotDecrypted::RecordRefusedKeys { .. } => "record_refused_keys",
        crate::tls::NotDecrypted::NoKeyForDirection { .. } => "no_key_for_direction",
        crate::tls::NotDecrypted::RecordNotHeld { .. } => "record_not_held",
    }
}

/// A latency in the one phrasing that stays honest when nothing was measured.
#[cfg(feature = "network-codecs")]
fn describe(l: &crate::exchange::LatencySamples) -> String {
    match l.mean_ms() {
        // "unmeasured" and not "0 ms", for the reason `LatencySamples` keeps
        // its min as an `Option`.
        None => "unmeasured".to_string(),
        Some(mean) => format!(
            "{}ms mean over {} (min {}, max {})",
            mean,
            l.count(),
            l.min_ms().unwrap_or(mean),
            l.max_ms().unwrap_or(mean)
        ),
    }
}

/// R311y642 (§1.1t) — one subtree node and everything under it.
///
/// Recursive, and the recursion is bounded by the deepest keyexpr in the
/// capture rather than by anything this function chooses: a document that
/// truncated the tree would be a different claim about the capture than the
/// rows beside it.
fn subtree_json(node: &crate::agg::KeyexprSubtree, s: &mut String) {
    s.push_str("{\"prefix\":");
    quote_into(&node.prefix, s);
    s.push_str(&format!(
        ",\"rows\":{},\"messages\":{},\"payload_bytes\":{},\"unsized_payloads\":{},\
         \"payload_bytes_ceiling\":{}",
        node.rows,
        node.totals.messages(),
        node.totals.payload_bytes,
        node.totals.unsized_payloads,
        // R311y647 (§4.50) — the same ceiling the rows and the capture carry.
        // A node's totals are INCLUSIVE of its descendants, so this is the
        // ceiling for that whole subtree and a reader moving between the three
        // renderings never meets a number qualified in two different ways.
        node.totals.payload_bytes + node.totals.unresolved_at_most_bytes
    ));
    s.push_str(",\"children\":[");
    for (i, c) in node.children.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        subtree_json(c, s);
    }
    s.push_str("]}");
}

fn throughput_json(t: &ThroughputTable, s: &mut String) {
    let (declared, undeclared) = t.declarations();
    s.push_str("\"throughput\":{");
    s.push_str(&format!(
        "\"records\":{},\"unattributed_records\":{},\"walked_records\":{},\
         \"unresolved_records\":{},\"total_payload_bytes\":{},\
         \"unsized_payloads\":{}",
        t.records(),
        // R311y622 (§1.4h) — the denominator rides BESIDE the numerator rather
        // than being left for the consumer to add up from four fields, which is
        // the arithmetic nobody does.
        t.unattributed_records(),
        t.walked_records(),
        t.unresolved_records(),
        t.total_payload_bytes(),
        // UNCONDITIONAL in JSON, conditional in text: a machine consumer that
        // has to test for a key's presence to learn whether the total is whole
        // will not, and the field is the only thing qualifying the number
        // beside it.
        t.unsized_payloads()
    ));
    // R311y646 (§4.28 / §4.34) — the breakdown and the CEILING, unconditional
    // for the reason the count above is: a consumer reading `total_payload_bytes`
    // holds a floor, and the number that says how far from whole it might be
    // must not be something they have to test for.
    {
        let u = t.unmeasured_payloads();
        s.push_str(&format!(
            ",\"payloads_elsewhere\":{},\"payloads_unresolved\":{},\
             \"payload_bytes_ceiling\":{}",
            u.elsewhere,
            u.unresolved,
            t.payload_bytes_ceiling()
        ));
    }
    // R311y644 (§1.1p) — UNCONDITIONAL, like `unsized_payloads` above and for
    // the same reason: it is the field that qualifies every `delay` figure in
    // the capture, and a consumer that must test for a key's presence to learn
    // the axis is untrustworthy will not.
    s.push_str(&format!(
        ",\"source_ahead_of_observer\":{}",
        t.source_ahead_of_observer()
    ));
    // R311y645 (§4.38) — UNCONDITIONAL for the same reason as the two above: it
    // says how much of this report cannot be pointed at in the capture file,
    // and a consumer that has to test for the key to learn that will not.
    s.push_str(&format!(
        ",\"unlocatable_records\":{}",
        t.unlocatable_records()
    ));
    s.push_str(&format!(
        ",\"declarations\":{declared},\"undeclarations\":{undeclared}"
    ));
    s.push_str(",\"gaps\":");
    gaps_json(t.gaps(), s);
    // R2211 (open-debt item 565) — beside the losses and not inside them: a
    // fragment chain in progress is not traffic this table lost.
    s.push_str(",\"fragment_chains\":");
    chains_json(t.chains(), s);
    s.push_str(",\"selection\":");
    selection_json(t.selection(), s);
    // R311y642 (§1.1t) — the hierarchy beside the flat list, not instead of it.
    // The two answer different questions and a consumer that wants "which key"
    // must not have to walk a tree to get it back.
    s.push_str(",\"tree\":");
    subtree_json(&t.subtrees(), s);
    s.push_str(",\"rows\":[");
    for (i, row) in t.rows().iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let totals = row.totals();
        s.push_str("{\"keyexpr\":");
        quote_into(&row.keyexpr, s);
        s.push_str(&format!(
            ",\"messages\":{},\"payload_bytes\":{},\"puts\":{},\"dels\":{},\"queries\":{},\"replies\":{},\"errs\":{}",
            totals.messages(),
            totals.payload_bytes,
            totals.puts,
            totals.dels,
            totals.queries,
            totals.replies,
            totals.errs
        ));
        // R311y647 (§4.50) — the ROW's own qualifier, which it did not have.
        // The capture-wide count says SOME total is a floor and never which, so
        // a consumer reading one row got a bare number and no way to learn it
        // was short. The tree beside these rows has carried `unsized_payloads`
        // since R311y642 and was folded from exactly this data, so the document
        // was qualifying one rendering of a number and not the other.
        s.push_str(&format!(
            ",\"unsized_payloads\":{},\"payloads_elsewhere\":{},\
             \"payloads_unresolved\":{},\"payload_bytes_ceiling\":{}",
            totals.unsized_payloads,
            totals.payloads_elsewhere,
            totals.payloads_unresolved,
            totals.payload_bytes + totals.unresolved_at_most_bytes
        ));
        // R311y715 (§C G6, [REDACTED-REQ]) — the row's OCCUPANCY, which the text
        // rendering has printed since R311y714 and the export did not carry at
        // all. The consumer that has to draw the figure reads this document,
        // so a share only a person can see is a share the requirement's
        // audience never gets. `null` and not `0` where the plane has no
        // denominator, matching both the node plane's export and the dash the
        // text prints there.
        s.push_str(&match t.share_bp(&row.keyexpr) {
            Some(bp) => format!(",\"share_bp\":{bp}"),
            None => ",\"share_bp\":null".to_string(),
        });
        // R311y918 — see `census_json::push_row`: the pair is an interval in one
        // coordinate space and `anchors_exact` says whether every record in the
        // row is in it. Both surfaces carry the same three, because a reader
        // moving between them must not find the pair qualified on one and bare
        // on the other.
        s.push_str(&format!(
            ",\"offset_space\":\"{}\",\"first_anchor\":{},\"last_anchor\":{},\
             \"anchors_exact\":{}}}",
            row.anchors.name(),
            row.first_anchor,
            row.last_anchor,
            row.anchors_exact
        ));
    }
    s.push_str("],\"unresolved\":[");
    for (i, u) in t.unresolved().iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        // R2457 (open-debt item 702) — the CAUSE beside the count, spelled the
        // same way `crate::census_json` spells it: the two documents render the
        // same rows and a reader must not have to learn which one says why.
        s.push_str(&format!(
            "{{\"space\":\"{}\",\"id\":{},\"references\":{},\"cause\":\"{}\"}}",
            match u.space {
                wz_session_core::passive::Direction::A => "A",
                wz_session_core::passive::Direction::B => "B",
            },
            u64_json(u.id),
            u.references,
            u.cause.name()
        ));
    }
    s.push_str("]}");
}

/// R311y616 (§7.12) — the gap object, read by DESTRUCTURING.
///
/// The binding shape is the gate. The planes match `Carried` by name so a new
/// variant fails to compile rather than joining the silent set (R311y614), and
/// the serialiser had no equivalent: a field added to [`ThroughputGaps`] would
/// have kept compiling here and this document would have kept omitting it —
/// silently, in the one place whose whole purpose is that losses are never
/// silent. A struct field can go unread; a destructuring pattern cannot.
///
/// So: do not replace this with `g.halted_batches` field access. The
/// exhaustive pattern is load bearing.
fn gaps_json(g: ThroughputGaps, s: &mut String) {
    let ThroughputGaps {
        halted_batches,
        unparsed_bytes,
        undecompressible_batches,
        unresolvable_fragments,
    } = g;
    s.push_str(&format!(
        "{{\"halted_batches\":{halted_batches},\"unparsed_bytes\":{unparsed_bytes},\"undecompressible_batches\":{undecompressible_batches},\"unresolvable_fragments\":{unresolvable_fragments}}}"
    ));
}

/// R2211 (open-debt item 565) — what the Fragment `First` / `Drop` markers did,
/// read by DESTRUCTURING on exactly [`gaps_json`]'s argument.
///
/// The observer computes every one of these and, until this round, the
/// aggregation plane discarded the whole outcome at its `Carried::Fragment`
/// arm. The WIRE half of the same fact was never missing: `ext_name`'s
/// `FRAGMENT` rows put `first` / `drop` on the field document already. What had
/// no surface was the CONSEQUENCE — that a sender announced an abandon, that a
/// restart stranded a prefix, that a reader joined mid-chain.
fn chains_json(c: crate::agg::FragmentChains, s: &mut String) {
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
    } = c;
    s.push_str(&format!(
        "{{\"begun\":{begun},\"continued\":{continued},\"completed\":{completed},\
         \"aborted_out_of_order\":{aborted_out_of_order},\
         \"aborted_capacity_overflow\":{aborted_capacity_overflow},\
         \"aborted_sender_dropped\":{aborted_sender_dropped},\
         \"aborted_superseded\":{aborted_superseded},\
         \"aborted_unresolvable\":{aborted_unresolvable},\
         \"refused_peer_quota\":{refused_peer_quota},\
         \"refused_pool_exhausted\":{refused_pool_exhausted},\
         \"refused_missing_start_marker\":{refused_missing_start_marker}}}"
    ));
}

/// The exchange plane's gap object, on the same rule as [`gaps_json`]: an
/// exhaustive pattern, so a new [`ExchangeGaps`](crate::exchange::ExchangeGaps)
/// field cannot be added without this document learning about it.
#[cfg(feature = "network-codecs")]
fn exchange_gaps_json(g: crate::exchange::ExchangeGaps, s: &mut String) {
    let crate::exchange::ExchangeGaps {
        orphan_responses,
        unstamped,
        non_monotonic,
        unattributed_requests,
    } = g;
    s.push_str(&format!(
        "{{\"orphan_responses\":{orphan_responses},\"unstamped\":{unstamped},\"non_monotonic\":{non_monotonic},\"unattributed_requests\":{unattributed_requests}}}"
    ));
}

/// R311y616 (§1.1f) — what the selector did, as JSON.
///
/// Emitted whenever the table was built under a filter, and structurally
/// (every field, whatever its value) for the reason the gap objects are
/// structural: a consumer's field lookup must not depend on whether this
/// capture happened to have that kind of shortfall.
fn selection_json(sel: crate::filter::Selection, s: &mut String) {
    let crate::filter::Selection {
        matched,
        rejected,
        undecided,
    } = sel;
    s.push_str(&format!(
        "{{\"matched\":{matched},\"rejected\":{rejected},\"undecided\":{undecided}}}"
    ));
}

#[cfg(feature = "network-codecs")]
fn exchanges_json(e: &crate::exchange::ExchangeTable, s: &mut String) {
    let (replies, errs) = e.responses();
    let (first, completion) = e.totals();
    let g = e.gaps();
    s.push_str("\"exchanges\":{");
    s.push_str(&format!(
        "\"requests\":{},\"completed\":{},\"unclosed\":{},\"replies\":{},\"errs\":{}",
        e.requests(),
        e.completed(),
        e.unclosed(),
        replies,
        errs
    ));
    s.push_str(",\"first_reply\":");
    latency_json(&first, s);
    s.push_str(",\"completion\":");
    latency_json(&completion, s);
    s.push_str(",\"selection\":");
    selection_json(e.selection(), s);
    s.push_str(",\"gaps\":");
    exchange_gaps_json(g, s);
    s.push_str(",\"unread\":");
    gaps_json(e.unread(), s);
    s.push_str(",\"rows\":[");
    for (i, row) in e.rows().iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str("{\"keyexpr\":");
        quote_into(&row.keyexpr, s);
        s.push_str(&format!(
            ",\"requests\":{},\"completed\":{},\"unclosed\":{},\"replies\":{},\"errs\":{}",
            row.requests,
            row.completed,
            row.unclosed(),
            row.replies,
            row.errs
        ));
        s.push_str(",\"first_reply\":");
        latency_json(&row.first_reply, s);
        s.push_str(",\"completion\":");
        latency_json(&row.completion, s);
        s.push('}');
    }
    s.push_str("]}");
}

/// A latency distribution as JSON, with `null` where there is no measurement.
///
/// `null` rather than `0`, and rather than omitting the key: an absent key
/// makes a consumer guess, and a zero makes it wrong.
///
/// Written by the census document's own function, because this was a second
/// copy of it: the object has a millisecond reading and a nanosecond one of each
/// figure, and two writers of it are two places to forget the second.
#[cfg(feature = "network-codecs")]
fn latency_json(l: &crate::exchange::LatencySamples, s: &mut String) {
    crate::census_json::push_latency(l, s);
}

/// R311y617 — the payload census as JSON, gap object structural like the rest.
#[cfg(feature = "network-codecs")]
fn payloads_json(p: &crate::payload::PayloadCensus, s: &mut String) {
    s.push_str("\"payloads\":{");
    s.push_str(&format!(
        "\"judged\":{},\"not_as_declared\":{},\"unknown_ids\":{},\
         \"descriptors_not_on_the_wire\":{},\"retired\":{}",
        p.payloads(),
        p.contradictions().len(),
        p.unknown_ids(),
        // R311y622 (§1.1o) — beside the finding count, never inside it: a
        // descriptor is data this capture could never have held, not a
        // publisher's mistake.
        p.descriptors(),
        p.retired()
    ));
    s.push_str(",\"selection\":");
    selection_json(p.selection(), s);
    s.push_str(",\"gaps\":");
    gaps_json(p.gaps(), s);
    s.push_str(",\"encodings\":[");
    for (i, row) in p.rows().iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str("{\"declared\":");
        quote_into(&row.declared, s);
        s.push_str(&format!(
            ",\"payloads\":{},\"consistent\":{},\"not_as_declared\":{},\
             \"descriptors\":{},\"retired\":{},\"bytes\":{}}}",
            row.payloads,
            row.consistent,
            row.not_as_declared,
            row.descriptors,
            row.retired,
            row.bytes
        ));
    }
    s.push_str("],\"findings\":[");
    for (i, c) in p.contradictions().iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str("{\"keyexpr\":");
        match &c.keyexpr {
            Some(k) => quote_into(k, s),
            None => s.push_str("null"),
        }
        s.push_str(",\"declared\":");
        quote_into(&c.declared, s);
        s.push_str(",\"reason\":");
        quote_into(&describe_mismatch(&c.reason), s);
        s.push_str(&format!(",\"at\":{}}}", mismatch_offset(&c.reason)));
    }
    s.push_str("]}");
}

/// One mismatch in a phrase a person can read.
#[cfg(feature = "network-codecs")]
fn describe_mismatch(m: &crate::payload::Mismatch) -> String {
    use crate::payload::Mismatch;
    match m {
        Mismatch::NotUtf8 { at } => format!("is not valid UTF-8 at byte {at}"),
        Mismatch::NotJson { at, reason } => format!("is not JSON at byte {at}: {reason}"),
        Mismatch::NotCbor { at, reason } => format!("is not CBOR at byte {at}: {reason}"),
    }
}

#[cfg(feature = "network-codecs")]
fn mismatch_offset(m: &crate::payload::Mismatch) -> usize {
    use crate::payload::Mismatch;
    match m {
        Mismatch::NotUtf8 { at } | Mismatch::NotJson { at, .. } | Mismatch::NotCbor { at, .. } => {
            *at
        }
    }
}

/// `v` as the JSON value of an unsigned 64-bit integer that was read off the
/// wire: a number while every reader holds it exactly, its digits in a string
/// beyond 2^53 - 1. The allocating form of [`wz_session_core::json::u64_into`],
/// for the emitters that build a field inside a `format!`. `opt_u64` below is for
/// counters and millisecond spans, which the host bounds, and stays bare.
fn u64_json(v: u64) -> String {
    let mut out = String::new();
    wz_session_core::json::u64_into(v, &mut out);
    out
}

fn opt_u64(v: Option<u64>) -> String {
    match v {
        Some(v) => v.to_string(),
        None => "null".to_string(),
    }
}

/// `value` as a quoted, escaped JSON string.
///
/// R311y891 — the allocating form, for the emitters that build a field inside
/// a `format!` and so have no `&mut String` to write into. Its absence is why
/// three wire-sourced fields were spelled `format!("\"{k}\"")` instead: the
/// escaping path took a cursor and the surrounding code had a value, and the
/// short spelling was one character away.
fn quoted(value: &str) -> String {
    let mut out = String::new();
    quote_into(value, &mut out);
    out
}

/// Write `s` as a quoted JSON string.
///
/// R311y921 (open-debt item 379) — THE ESCAPER IS THE WORKSPACE'S, not this
/// module's. This file carried its own for long enough to drift from it in two
/// characters (`\b` and `\f` against `` and ``), and both spellings
/// are correct JSON, so nothing that judges the DOCUMENT could ever have seen
/// the difference. What is left here is the one thing that is this module's own
/// business: the fact that a value is being written as a string at all.
///
/// A keyexpr arrives from the wire and this tool prints it, so the escaping is
/// a correctness boundary rather than a formatting nicety: a publisher that
/// chooses a name containing a quote would otherwise choose where this
/// document's fields end.
fn quote_into(value: &str, out: &mut String) {
    wz_session_core::json::escape_into(value, out);
}

/// R311y859 — the skip census as JSON, written ONCE.
///
/// Two documents carry it — the capture report and [`health_json`] — and they
/// carry the same object rather than two selections of one census, which is the
/// distinction `debt-census-emit-two-renderings` is about. The alternative was
/// on the table and is what this round refused: a second `format!` in
/// `health_json` naming the fields it happened to think mattered, which is
/// exactly how the health surface came to omit all nine in the first place.
///
/// `total` is emitted rather than left to the consumer to sum. A reader adding
/// nine fields is a reader who will be short by one the next time a reason is
/// added, and [`crate::SkipCensus::total`] is the figure the dissection already
/// cross-checks against `packets_skipped`.
/// The groups both documents carry, each from ONE emitter.
///
/// R2122 (open-debt item 238) — this list exists because the gate that checks
/// the two documents agree derives its population from their INTERSECTION, and
/// an intersection is a population that can shrink silently: rename
/// `health_json`'s `framing` group and the gate stops watching it and reports
/// agreement. So presence is asserted against this list and agreement against
/// the intersection, which are different questions and fail differently.
///
/// A group belongs here when a single function writes it into both documents.
/// Adding one without adding it here is the only way to go unwatched, and that
/// edit has to be made in this file, beside the emitters it names.
///
/// `cfg(test)` because only the gate reads it and this crate denies warnings:
/// it is a declaration ABOUT the emitters rather than something they consume,
/// and pretending otherwise would mean giving it a fake runtime use.
#[cfg(test)]
const SHARED_GROUPS: &[&str] = &["framing", "sequence", "skips"];

/// R2122 (open-debt item 238) — the FRAMING witnesses as JSON, written ONCE.
///
/// `skips_json` below carries the doc for why a shared group is one emitter
/// and not two selections; this is that argument applied to the group next to
/// it, which R311y859 left behind. Measured when this was written: the two
/// renderings had already drifted, the capture report carrying
/// `undefined_mandatory_exts` and `unaccounted_batch_bytes` and the health
/// document carrying neither — so a linked C consumer, which reaches
/// [`health_json`] and not [`CaptureReport::json_fields`], could not see two
/// counters a command-line reader could.
///
/// The key ORDER here is the capture report's. It is a rendering detail and
/// the pins compare SETS, which is exactly why one emitter may impose one
/// order on both.
fn framing_json(fr: &crate::FramingHealth, s: &mut String) {
    s.push_str(&format!(
        "{{\"gaps_forced\":{},\"gap_bytes_missing\":{},\
         \"desyncs\":{},\"recoveries\":{},\"resync_skipped_bytes\":{},\
         \"ws_desyncs\":{},\"ws_recoveries\":{},\"ws_resync_skipped_bytes\":{},\
         \"reserved_headers\":{},\"undefined_mandatory_exts\":{},\
         \"unaccounted_batch_bytes\":{}}}",
        fr.gaps_forced,
        fr.gap_bytes_missing,
        fr.desyncs,
        fr.recoveries,
        fr.resync_skipped_bytes,
        fr.ws_desyncs,
        fr.ws_recoveries,
        fr.ws_resync_skipped_bytes,
        fr.reserved_headers,
        fr.undefined_mandatory_exts,
        fr.unaccounted_batch_bytes
    ));
}

/// R2122 (open-debt item 238) — the SEQUENCE witnesses as JSON, written ONCE.
///
/// This group had NOT drifted when the gate first ran, and is shared anyway.
/// The item's own history is the argument: R311y859 shared `skips` because it
/// had already gone wrong, and left its neighbours alone, which is how
/// `framing` went wrong next. Sharing the one that agrees today is what stops
/// this being the same repair a third time.
fn sequence_json(sn: &wz_session_core::passive::SnAccounting, s: &mut String) {
    s.push_str(&format!(
        "{{\"frames\":{},\"missing\":{},\"gaps\":{},\
         \"duplicates\":{},\"out_of_window\":{},\"without_resolution\":{},\
         \"reordered\":{},\"unfilled\":{},\"pending\":{},\"untracked\":{}}}",
        sn.frames,
        // The sum of the gaps the sequence numbers showed. A gap is read off the
        // wire as a distance in the session's SN window, which is as wide as
        // 2^63 at a 64-bit resolution, so nothing the host holds bounds it.
        u64_json(sn.missing),
        sn.gaps,
        sn.duplicates,
        sn.out_of_window,
        sn.without_resolution,
        // Frames, which the host held.
        sn.reordered,
        // Three parts of `missing`, each a sum of SNs as wide as it.
        u64_json(sn.unfilled),
        u64_json(sn.pending),
        u64_json(sn.untracked)
    ));
}

/// The ten counters of a [`crate::FramingHealth`]'s sequence group, in the type
/// the group is written from.
///
/// The group is written from the session's own accounting type so that the
/// all-links total and the datagram-only total, which `health_document_json`
/// carries beside it, go through the one writer above.
fn sequence_of(fr: &crate::FramingHealth) -> wz_session_core::passive::SnAccounting {
    wz_session_core::passive::SnAccounting {
        frames: fr.sn_frames,
        missing: fr.sn_missing,
        gaps: fr.sn_gaps,
        duplicates: fr.sn_duplicates,
        out_of_window: fr.sn_out_of_window,
        without_resolution: fr.sn_without_resolution,
        reordered: fr.sn_reordered,
        unfilled: fr.sn_unfilled,
        pending: fr.sn_pending,
        untracked: fr.sn_untracked,
    }
}

fn skips_json(sk: &crate::SkipCensus, s: &mut String) {
    // R2121 (open-debt item 460) — the counters that CANNOT move, named.
    //
    // A count of zero says two different things and the document could only
    // spell one of them: "nothing happened" and "nothing here ever could".
    // A reader of `"ipv4_fragment": 0` on a capture full of fragments takes
    // the first and is wrong. Membership is
    // `crate::INERT_SKIP_COUNTERS`, whose own doc says what holds it.
    //
    // A LIST rather than a flag per counter, which is what item 460 called a
    // design decision no single round should make: the decision disappears
    // once the marker is membership in a class instead of a name beside each
    // count. A class needs no name invented for it, and it costs one key
    // however many counters go inert later.
    let inert = crate::INERT_SKIP_COUNTERS
        .iter()
        .map(|c| alloc::format!("\"{c}\""))
        .collect::<alloc::vec::Vec<_>>()
        .join(",");
    s.push_str(&format!(
        "{{\"total\":{},\"bytes_absent\":{},\"not_this_protocol\":{},\"held\":{},\
         \"inert_counters\":[{inert}],\
         \"unsupported_link_type\":{},\"truncated\":{},\
         \"not_ip\":{},\"not_transport\":{},\"ipv4_fragment\":{},\
         \"ip_fragment_pending\":{},\"vsock_non_payload\":{},\
         \"ipv6_extension_chain\":{},\"ipv6_fragment\":{},\
         \"unwalked_encapsulation\":{},\"encapsulation_too_deep\":{},\
         \"encapsulation_depth_bound\":{},\
         \"gre_payload\":{},\"link_types\":[",
        sk.total(),
        sk.bytes_absent(),
        sk.not_this_protocol(),
        sk.held(),
        sk.unsupported_link_type,
        sk.truncated,
        sk.not_ip,
        sk.not_transport,
        sk.ipv4_fragment,
        sk.ip_fragment_pending,
        sk.vsock_non_payload,
        sk.ipv6_extension_chain,
        sk.ipv6_fragment,
        sk.unwalked_encapsulation,
        sk.encapsulation_too_deep,
        // Round 2013 (item 256) — THE BOUND ITSELF, beside the count of what it
        // stopped. A consumer told "3 chains were too deep" cannot act: too
        // deep for what? The remedy here is a decision about this number, so
        // the number is in the document rather than in this reader's source.
        crate::link::MAX_ENCAPSULATION_DEPTH,
        sk.gre_payload
    ));
    for (i, dlt) in sk.unsupported_link_types.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("{dlt}"));
    }
    // WHERE those link types were: one object per interface whose link type
    // this build does not read, in the container's numbering, with how many of
    // its packets were skipped. `link_types` names what to add; this names
    // which interface of a multi-interface file went unread and how much of it,
    // which `link_types` cannot. The `packets` summed are
    // `unsupported_link_type`.
    s.push_str("],\"link_type_interfaces\":[");
    for (i, (unread, packets)) in sk.unsupported_link_type_interfaces.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"interface\":{},\"link_type\":{},\"packets\":{packets}}}",
            unread.interface_id, unread.link_type
        ));
    }
    // R311y862 — the two protocol SETS beside the link-type one, on the same
    // reasoning: the actionable fact is WHICH number, and `not_transport_protos`
    // in particular is how a reader checks the furniture claim rather than
    // taking it. A tunnel absent from `is_encapsulation`'s list shows up here as
    // a number nobody expected.
    s.push_str("],\"encapsulations\":[");
    for (i, p) in sk.unwalked_encapsulations.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("{p}"));
    }
    // Round 2013 (item 256) — kept SEPARATE from `encapsulations` above, which
    // is the whole of the item: one list names tunnels to build and the other
    // names where a bound bit, and a consumer merging them would print `4` as
    // unsupported for a build that opens it.
    s.push_str("],\"too_deep_protos\":[");
    for (i, p) in sk.encapsulation_too_deep_protos.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("{p}"));
    }
    s.push_str("],\"not_transport_protos\":[");
    for (i, p) in sk.not_transport_protos.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("{p}"));
    }
    // R311y864 — the GRE payload ethertypes, on the same reasoning as the two
    // sets above and for a reader who needs to tell "no GRE support" from "GRE
    // read, and it was carrying Ethernet".
    s.push_str("],\"gre_payloads\":[");
    for (i, e) in sk.gre_payloads.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("{e}"));
    }
    s.push_str("]}");
}

/// R311y859 — the skip census for a person at a terminal, SPLIT BY WHAT IT
/// COSTS the reader rather than printed as nine equal numbers.
///
/// The split is the finding, not the formatting. Six of the nine reasons mean
/// BYTES THE CAPTURE HOLDS ARE ABSENT from this dissection — a snaplen cut the
/// packet short, a fragment other than the first was walked past by a consumer
/// that does not reassemble, a chain was still waiting for its rest, an IPv6
/// header this build may not walk past (ESP among them) ended the chain, or the
/// link type was never decapsulated at all. The other three are ordinary
/// furniture in a readable capture: ARP and its neighbours, IP that is neither
/// TCP nor UDP, and a vsock control op that carries no payload.
///
/// Until this round the text surface named ONE of the nine and a comment beside
/// it called the other eight furniture. That is true of three of them. Reading
/// it as true of `truncated` or of either fragment counter is how a reader
/// concludes a short capture was whole.
/// Item 252 — the carriers the capture's flows arrived inside.
///
/// ## The defect this closes
///
/// The walk consumed every carrier header and discarded its addresses the
/// instant the payload was in hand, so a session inside a tunnel rendered
/// byte-for-byte as a session on the wire. Two deployments tunnelled from
/// DIFFERENT sites were one page, and so were a tunnelled pair and a pair on
/// the same segment — the reader could not tell three distinct topologies
/// apart, and nothing in the report admitted that.
///
/// ## What is printed and what is not
///
/// One line per flow that arrived through at least one carrier, naming the
/// chain outermost first. Flows that arrived direct are not listed: they are
/// the ordinary case and the count above already holds them.
///
/// `also direct` is printed when the SAME flow was also seen untunnelled,
/// which is what a capture taken at a tunnel egress looks like. Without it a
/// reader would take the carrier as the flow's whole story.
fn carriers_text(d: &crate::Dissection, s: &mut String) {
    let mut lines: alloc::vec::Vec<String> = alloc::vec::Vec::new();
    for f in d.flows() {
        push_carrier_line("stream", &f.flow, f.carriers(), &mut lines);
    }
    for f in d.datagram_flows() {
        push_carrier_line("datagram", &f.flow, f.carriers(), &mut lines);
    }
    if lines.is_empty() {
        return;
    }
    s.push_str(&format!(
        "  tunnels: {} flow(s) arrived inside a carrier\n",
        lines.len()
    ));
    for line in lines {
        s.push_str(&line);
    }
}

/// Item 252 — the machine half of [`carriers_text`], same walk order.
fn carriers_json(d: &crate::Dissection, s: &mut String) {
    s.push_str("\"tunnels\":[");
    let mut first = true;
    for f in d.flows() {
        push_carrier_object("stream", &f.flow, f.carriers(), s, &mut first);
    }
    for f in d.datagram_flows() {
        push_carrier_object("datagram", &f.flow, f.carriers(), s, &mut first);
    }
    s.push(']');
}

/// One flow's carrier object, or nothing when it arrived direct.
fn push_carrier_object(
    kind: &str,
    flow: &crate::link::FlowKey,
    carriers: &crate::link::Carriers,
    s: &mut String,
    first: &mut bool,
) {
    use core::fmt::Write as _;
    if carriers.is_empty() {
        return;
    }
    if !*first {
        s.push(',');
    }
    *first = false;
    let _ = write!(s, "{{\"kind\":\"{kind}\",\"flow\":");
    crate::census_json::push_flow(flow, s);
    s.push_str(",\"chains\":[");
    for (i, t) in carriers.tunnels().iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push('[');
        for (j, hop) in t.hops().iter().enumerate() {
            if j > 0 {
                s.push(',');
            }
            let _ = write!(
                s,
                "{{\"src\":\"{}\",\"dst\":\"{}\",\"proto\":{}}}",
                hop.src.ip_text(),
                hop.dst.ip_text(),
                hop.proto
            );
        }
        s.push(']');
    }
    let _ = write!(
        s,
        "],\"also_direct\":{},\"more_than_kept\":{}}}",
        carriers.saw_untunnelled(),
        carriers.overflowed()
    );
}

/// One flow's carrier line, or nothing when it arrived direct.
fn push_carrier_line(
    kind: &str,
    flow: &crate::link::FlowKey,
    carriers: &crate::link::Carriers,
    out: &mut alloc::vec::Vec<String>,
) {
    use core::fmt::Write as _;
    if carriers.is_empty() {
        return;
    }
    let mut chains = String::new();
    for (i, t) in carriers.tunnels().iter().enumerate() {
        if i > 0 {
            chains.push_str("; ");
        }
        for (j, hop) in t.hops().iter().enumerate() {
            if j > 0 {
                chains.push_str(" > ");
            }
            let _ = write!(
                chains,
                "{}->{} proto {}",
                hop.src.ip_text(),
                hop.dst.ip_text(),
                hop.proto
            );
        }
    }
    if carriers.overflowed() {
        chains.push_str("; ... (more than this reader keeps)");
    }
    let also = if carriers.saw_untunnelled() {
        ", also direct"
    } else {
        ""
    };
    // Round 2447 (open-debt item 696) — the flow's own endpoints are spelled by
    // the LINK they were read off, so a raweth flow inside GRETAP prints its
    // MACs as MACs. The hop addresses above keep `ip_text`, which is the same
    // spelling they always had and the honest one: a carrier hop is an outer IP
    // address and has no link kind of its own.
    //
    // ⚠ The port suffix is UNCHANGED for every kind, raweth included.
    // A raweth endpoint's port is zero because pico's L2 link has none, and a
    // row that dropped the suffix for one kind would put a second shape in one
    // column — which is what a reader scanning it resolves against. The hop
    // chain above is where a port must NOT be printed, and it never was.
    //
    // Each end is `Endpoint::hostport_text`: an IPv6 flow is written
    // `[addr]:port` and every other kind is written as it always was.
    out.push(format!(
        "    {kind} {} <-> {} via {chains}{also}\n",
        flow.low.hostport_text(flow.link()),
        flow.high.hostport_text(flow.link()),
    ));
}

fn skips_text(sk: &crate::SkipCensus, s: &mut String) {
    s.push_str(&format!("  reader skipped: {} packet(s)\n", sk.total()));
    s.push_str(&format!(
        "    bytes this dissection does not hold ({}): {} truncated, \
         {} IPv4 fragment, {} IPv6 fragment, \
         {} IPv6 extension chain, {} link type not read, \
         {} tunnel not opened, {} chain deeper than walked, \
         {} GRE payload not walked\n",
        sk.bytes_absent(),
        sk.truncated,
        sk.ipv4_fragment,
        sk.ipv6_fragment,
        sk.ipv6_extension_chain,
        sk.unsupported_link_type,
        sk.unwalked_encapsulation,
        sk.encapsulation_too_deep,
        sk.gre_payload
    ));
    // Round 2013 (item 256) — its own line, and it says what to DO. The two
    // above name a thing to build; this one names a bound that held, and the
    // reader's move is to raise it or to accept it. Naming the protocol here
    // would repeat the sentence this split removed, so the protocol is given
    // as WHERE THE WALK WAS, not as what is missing.
    if !sk.encapsulation_too_deep_protos.is_empty() {
        let mut protos = String::new();
        for (i, p) in sk.encapsulation_too_deep_protos.iter().enumerate() {
            if i > 0 {
                protos.push_str(", ");
            }
            protos.push_str(&format!("{p}"));
        }
        s.push_str(&format!(
            "      chain(s) deeper than this reader walks (bound {} carrier(s)); \
             stopped entering IP protocol(s): {protos}\n",
            crate::link::MAX_ENCAPSULATION_DEPTH
        ));
    }
    if !sk.gre_payloads.is_empty() {
        let mut types = String::new();
        for (i, e) in sk.gre_payloads.iter().enumerate() {
            if i > 0 {
                types.push_str(", ");
            }
            types.push_str(&format!("0x{e:04x}"));
        }
        s.push_str(&format!(
            "      GRE payload ethertype(s) not walked: {types}\n"
        ));
    }
    if !sk.unwalked_encapsulations.is_empty() {
        let mut protos = String::new();
        for (i, p) in sk.unwalked_encapsulations.iter().enumerate() {
            if i > 0 {
                protos.push_str(", ");
            }
            protos.push_str(&format!("{p}"));
        }
        s.push_str(&format!(
            "      tunnel IP protocol(s) not opened: {protos}\n"
        ));
    }
    s.push_str(&format!(
        "    not this protocol ({}), counted and not judged: {} not IP, \
         {} terminate at the host, {} vsock control\n",
        sk.not_this_protocol(),
        sk.not_ip,
        sk.not_transport,
        sk.vsock_non_payload
    ));
    // R311y862 — the numbers behind the furniture count, so the claim "none of
    // these could have carried zenoh" is one a reader can check. An
    // encapsulation missing from `is_encapsulation`'s list appears here rather
    // than nowhere.
    if !sk.not_transport_protos.is_empty() {
        let mut protos = String::new();
        for (i, p) in sk.not_transport_protos.iter().enumerate() {
            if i > 0 {
                protos.push_str(", ");
            }
            protos.push_str(&format!("{p}"));
        }
        s.push_str(&format!(
            "      IP protocol(s) held to terminate at the host: {protos}\n"
        ));
    }
    // R311y861 — the third line, and it names WHERE its verdict comes from.
    // A reader who saw `IP fragment pending` on the bytes-absent line above
    // read a completed reassembly as a loss, which is the misreading this
    // split exists to stop. Pieces here; chains in `fragments:`.
    s.push_str(&format!(
        "    held for reassembly ({}): {} IP fragment piece(s), \
         judged as CHAINS and not as pieces\n",
        sk.held(),
        sk.ip_fragment_pending
    ));
    if !sk.unsupported_link_types.is_empty() {
        let mut dlts = String::new();
        for (i, dlt) in sk.unsupported_link_types.iter().enumerate() {
            if i > 0 {
                dlts.push_str(", ");
            }
            dlts.push_str(&format!("{dlt}"));
        }
        s.push_str(&format!(
            "    link type(s) not read by this build: {dlts}\n"
        ));
        // Per interface, so a file with several says which one went unread.
        for (unread, packets) in &sk.unsupported_link_type_interfaces {
            s.push_str(&format!(
                "      interface {} (link type {}): {packets} packet(s) skipped\n",
                unread.interface_id, unread.link_type
            ));
        }
    }
}

/// The zenoh fragment chains this dissection gave up on WITHOUT a fragment in
/// hand, one count per cause.
///
/// Lifted out of the capture report so the field document can carry
/// the same group: that document now names each fragment's chain, and a chain
/// with no closing row is one of these. One emitter for both, on the rule
/// R2122 set for `framing`.
///
/// The three are apart for the reason [`crate::Dissection::expired_chains`]
/// gives, and STRUCTURAL: zeros on a build that reassembles nothing.
pub fn reassembly_json(d: &crate::Dissection) -> String {
    let mut out = JsonOut::default();
    write_reassembly(d, &mut out);
    out.finish()
}

/// [`reassembly_json`] through any [`DocOut`].
pub fn write_reassembly<W: DocOut>(d: &crate::Dissection, out: &mut W) {
    out.open_map();
    out.key("expired_chains");
    out.uint(d.expired_chains() as u64);
    out.key("abandoned_at_end");
    out.uint(d.abandoned_chains() as u64);
    out.key("abandoned_on_eviction");
    out.uint(d.evicted_chains() as u64);
    out.close_map();
}

/// R311y885 — what THIS DISSECTION's caps cost, as one JSON object, rendered
/// in ONE place because two documents now carry it.
///
/// # Why it is extracted rather than written a second time
///
/// [`health_json`] held this group inline and was its only consumer until the
/// CENSUS document needed it. A census is a fold over a dissection that may
/// have been read under [`crate::DissectionLimits`], and planes computed over a
/// walk that lost rows have to be able to say so; copying the five-field format
/// string into `census_json` would have made the group a fact with no owner —
/// the same class the doc below names when it says a `--health` flag must be a
/// second CONSUMER of one rendering rather than a second rendering
/// (`debt-census-emit-two-renderings`).
///
/// # The zeros mean "no cap", not "no loss"
///
/// Unchanged from where this lived: every field is zero for a dissection built
/// without caps, and STRUCTURALLY so, because no cap exists to bite. The group
/// is emitted anyway so a consumer can tell "no caps" from "caps that did not
/// bite" — and behind the bounded doors the numbers are a measurement.
///
/// # R2630 (open-debt item 745) — SIX counters, and the sixth was the gap
///
/// `DissectionDrops::scouting` counts the SCOUT and HELLO datagrams a
/// `frames_per_flow` ceiling evicted, and has since R311y651. The capture
/// report's `drops` object rendered it; this group named the other five, so
/// every document embedding it — census, fields, health, the command line —
/// reported a discovery flow the bound had trimmed as one that lost nothing.
/// That is the failure R311y651's own comment names: a bound that bites and
/// does not reach the export reports itself as the wire.
pub fn dropped_by_limits_json(d: &crate::Dissection) -> String {
    let mut out = JsonOut::default();
    write_dropped_by_limits(d, &mut out);
    out.finish()
}

/// [`dropped_by_limits_json`] through any [`DocOut`].
pub fn write_dropped_by_limits<W: DocOut>(d: &crate::Dissection, out: &mut W) {
    let drops = d.health().drops;
    let l = d.limits();
    // Round 2042 (open-debt item 359) — AND THE CEILINGS THOSE LOSSES WERE
    // MEASURED AGAINST. Without them an unbounded run and a live-tap run
    // rendered the same five zeros, which is the exact distinction `--bounded`
    // was added to make: its own help says "no cap exists to bite" is not the
    // same fact as "nothing was dropped", and until this round the document
    // could not tell a reader which one they were looking at.
    //
    // `null` for an axis with no ceiling, never a number and never omitted: a
    // consumer that had to test for the key would read its absence as "no
    // ceiling", and a huge number would read as one that could bite.
    //
    // `Dissection::limits()` could answer all along and had only test callers
    // — the same shape Round 2041 found one accessor over.
    let cap = |v: Option<usize>| v.map(|n| n as u64);
    out.open_map();
    out.key("frames");
    out.uint(drops.frames as u64);
    out.key("stream_bytes");
    out.uint(drops.stream_bytes as u64);
    out.key("skipped");
    out.uint(drops.skipped as u64);
    out.key("flows");
    out.uint(drops.flows as u64);
    // R2630 (open-debt item 745) — the sixth counter, in the capture
    // report's own `drops` order. It has no ceiling of its own: the
    // scouting list is bounded by `frames_per_flow`, which `caps` already
    // names, and counted apart from `frames` so a reader can tell which of
    // the two lists that ceiling bit.
    out.key("scouting");
    out.uint(drops.scouting as u64);
    out.key("scout_askers");
    out.uint(drops.scout_askers as u64);
    // The messages whose bodies the byte ceiling (`caps.stream_bytes_total`)
    // took from rows that stay, and the bytes of them: `stream_bytes` counts
    // what no row reads any more.
    out.key("bodies");
    out.uint(drops.bodies as u64);
    out.key("body_bytes");
    out.uint(drops.body_bytes as u64);
    out.key("caps");
    out.open_map();
    out.key("frames_per_flow");
    out.opt_uint(cap(l.frames_per_flow));
    // R3356 — the ceiling over every flow, beside the per-flow one. `frames`
    // above counts what EITHER took, so without this a reader could not tell
    // which bound a loss was measured against.
    out.key("frames_total");
    out.opt_uint(cap(l.frames_total));
    out.key("stream_bytes_per_direction");
    out.opt_uint(cap(l.stream_bytes_per_direction));
    // The bytes every TCP flow keeps together, `null` where no ceiling holds
    // them.
    out.key("stream_bytes_total");
    out.opt_uint(cap(l.stream_bytes_total));
    // The bytes one fragment chain may join. Never `null`: a chain always has
    // a ceiling, the observer's own when the limits name none.
    out.key("chain_bytes");
    out.uint(l.chain_bytes_in_force() as u64);
    out.key("skipped_packets");
    out.opt_uint(cap(l.skipped_packets));
    out.key("max_flows_per_table");
    out.opt_uint(cap(l.max_flows_per_table));
    out.key("max_scout_askers");
    out.opt_uint(cap(l.max_scout_askers));
    out.close_map();
    out.close_map();
}

/// R311y885 — the same group for a person, one indented line, and the same
/// argument for extracting it: [`health_text`] owned the only copy until a
/// bounded run needed to print it on its own.
///
/// One trailing newline, so a caller appends it wherever the line belongs.
pub fn dropped_by_limits_text(d: &crate::Dissection) -> String {
    let drops = d.health().drops;
    let l = d.limits();
    // Round 2042 (item 359) — each loss beside the ceiling it was measured
    // against, so `0` is legible. See [`dropped_by_limits_json`] for why.
    // `none` rather than a number where there is no ceiling: an unbounded axis
    // is a different fact from a large one, and item 359 is about not being
    // able to tell.
    let cap = |v: Option<usize>| match v {
        Some(n) => alloc::format!("{n}"),
        None => String::from("none"),
    };
    // R3356 — the ceiling over every flow, said only where there is one: a line
    // that spelled `none` for an axis the command line cannot set would be noise
    // in every bounded run, and the JSON group (`caps.frames_total`) carries it
    // either way. `frames` counts what either ceiling took.
    let total = match l.frames_total {
        Some(n) => alloc::format!(" (at most {n} held in all)"),
        None => String::new(),
    };
    format!(
        "  dissection caps: {} frame(s) of {}{total}, {} stream byte(s) of {}, \
         {} skipped of {}, {} flow(s) of {}, {} scouting datagram(s) of {}, \
         {} scout asker(s) of {}, {} message bodies of {} byte(s) of {} in all\n",
        drops.frames,
        cap(l.frames_per_flow),
        drops.stream_bytes,
        cap(l.stream_bytes_per_direction),
        drops.skipped,
        cap(l.skipped_packets),
        drops.flows,
        cap(l.max_flows_per_table),
        drops.scouting,
        cap(l.frames_per_flow),
        drops.scout_askers,
        cap(l.max_scout_askers),
        drops.bodies,
        drops.body_bytes,
        cap(l.stream_bytes_total)
    )
}

/// R311y857 — WHAT THE DISSECTION LOST, AND WHO LOST IT, as one document.
///
/// # Why this is here rather than in the C ABI, where it was written
///
/// R311y608 built this inside `wz-capi-dissect` because that was the surface
/// asking, and the counters then had exactly one consumer. `wz-analyze` grew
/// its own smaller selection — `CaptureReport::capture_json` reports
/// `packets_skipped`, the three stream-health figures and the two INVALID
/// checksum counts, and nothing else — so the command line could not see the
/// capture tool's own admission, the caps that bit, the fragment chains, the
/// framing desyncs or the sequence gaps at all. That asymmetry is the last
/// `debt-analysis-surface-parity` row, and it is the one direction where the
/// ABI was the richer surface.
///
/// The order of operations matters and is the same one R311y856 used: the emit
/// moves here FIRST, so a `--health` flag on the command line is a second
/// consumer of one rendering rather than a second rendering
/// (`debt-census-emit-two-renderings`).
///
/// # Grouped by WHO lost the packet
///
/// Because that is the only thing a consumer can act on, and the answers are
/// genuinely different:
///
/// - `capture_reported_drops` — the CAPTURE TOOL's own admission. Its ring
///   overflowed and the file has a hole. Nothing wz does recovers it; the
///   correct response is to re-capture with a bigger buffer.
/// - `dropped_by_limits` — THIS DISSECTION's caps biting. The data was present;
///   raise [`crate::DissectionLimits`] and it comes back.
/// - `fragments` / `streams` / `framing` / `sequence` — what the WIRE did:
///   reordering, retransmission, chains that never completed, framing this
///   reader had to resynchronise, sequence numbers that never arrived.
/// - `skips` (R311y859) — THIS BUILD's own reach. A packet the decapsulator
///   walked past is a packet the capture holds and no row does, and the owner
///   of that loss is neither the tool, nor the caps, nor the wire: it is the
///   reader. Its absence here is what this round repaired — a document titled
///   "what the dissection lost" carried every loss except the one class whose
///   remedy is to fix this program.
///
/// `capture_reported_drops` is `null` and not `0` when the file made no
/// statement, and the difference IS the field's value: a classic pcap has
/// nowhere to record the figure, so "no ISB" is silence and not a clean bill of
/// health. A reader shown `0` for both cannot tell a quiet capture from a
/// format that cannot answer.
///
/// # One honest limitation, stated rather than left to be discovered
///
/// `dropped_by_limits` is all zeros for any dissection built without caps, and
/// STRUCTURALLY so — no cap exists to bite. The zeros are true and they are not
/// evidence that a bounded dissection would report none. The group is reported
/// anyway, because the alternative is a consumer unable to tell "no caps" from
/// "caps that did not bite".
pub fn health_json(d: &crate::Dissection) -> String {
    let h = d.health();
    let f = d.fragment_stats();
    let fr = d.framing_health();
    let dropped = dropped_by_limits_json(d);
    let reported = match d.capture_reported_drops() {
        Some(n) => n.to_string(),
        None => String::from("null"),
    };
    let mut out = format!(
        "{{\
         \"capture_reported_drops\":{reported},\
         \"dropped_by_limits\":{dropped},\
         \"fragments\":{{\"pieces\":{},\"completed\":{},\"expired\":{},\"evicted\":{},\
         \"open\":{},\"unfinished\":{},\"unfinished_bytes\":{},\
         \"malformed\":{},\"overlapping\":{}}},\
         \"streams\":{{\"retransmits\":{},\"out_of_order\":{},\"partial_overlaps\":{},\
         \"ip_checksum_valid\":{},\"ip_checksum_invalid\":{},\"ip_checksum_absent\":{},\
         \"transport_checksum_valid\":{},\"transport_checksum_invalid\":{},\
         \"transport_checksum_absent\":{},\"transport_checksum_partial\":{},\
         \"tunnel_checksum_valid\":{},\"tunnel_checksum_invalid\":{},\
         \"tunnel_checksum_absent\":{}}}",
        f.pieces,
        f.completed,
        f.expired,
        f.evicted,
        // R311y861 — the two figures the completeness verdict actually reads.
        // Neither appeared in either document before this round, so a consumer
        // could not reproduce `unfinished_fragment_chains` from the health
        // surface at all: `expired` and `evicted` were here, the residue was
        // nowhere, and the sum was a number only the verdict knew.
        d.open_fragment_chains(),
        d.unfinished_fragment_chains(),
        // Round 2007 (open-debt item 244) — the SIZE of what is missing, beside
        // the count of it. Three abandoned chains is a number an operator
        // cannot act on: ARP-sized and 64 KiB read identically. A FLOOR, for
        // the reason `unfinished_fragment_bytes` states -- the pieces that
        // never arrived were never measurable here.
        d.unfinished_fragment_bytes(),
        f.malformed,
        f.overlapping,
        h.retransmits,
        h.out_of_order,
        h.partial_overlaps,
        h.ip_checksum_valid,
        h.ip_checksum_invalid,
        h.ip_checksum_absent,
        h.transport_checksum_valid,
        h.transport_checksum_invalid,
        h.transport_checksum_absent,
        // The fourth state of the transport axis, beside the three it is not:
        // a segment the sender's offload left unfinished. Always rendered, so a
        // consumer never reads its absence as "no offloaded packets".
        h.transport_checksum_partial,
        // Round 2014 (item 261) — the machine half of the third triple, in the
        // order `health_text` prints it. Both renderings read the same
        // accessors in the same order; neither is free to omit one.
        h.tunnel_checksum_valid,
        h.tunnel_checksum_invalid,
        h.tunnel_checksum_absent,
    );
    // R2122 (open-debt item 238) — the three groups both documents carry come
    // from ONE emitter each. `framing` is why: it had drifted by two keys and
    // nothing measured it, so the C ABI's reader saw nine where the command
    // line saw eleven.
    out.push_str(",\"framing\":");
    framing_json(&fr, &mut out);
    out.push_str(",\"sequence\":");
    sequence_json(&sequence_of(&fr), &mut out);
    out.push_str(",\"skips\":");
    skips_json(d.skip_census(), &mut out);
    // Round 2041 (item 356) — the same finding the page carries, as a key a
    // program can branch on. ALWAYS rendered, empty array or not: R311y720's
    // standing rule, and the one this plane's own `payload_mapping` follows —
    // a consumer that had to test for the key would read its absence as "every
    // layer is corroborated", which is exactly the assumption the finding
    // exists to stop being made for free.
    out.push_str(",\"uncorroborated_layers\":[");
    for (i, layer) in d.health().uncorroborated_layers().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        out.push_str(layer);
        out.push('"');
    }
    out.push(']');
    out.push('}');
    out
}

/// The health document a live handle hands out: the summary's `health` object,
/// beside the one count that object cannot carry.
///
/// `health` is [`health_json`] unchanged, so a consumer that reads the
/// summary's health reads this one's with the same code, and the two cannot
/// drift: one emitter renders both.
///
/// # `flows_seen`
///
/// How many flows each table has held, evicted ones included
/// ([`crate::FlowsSeen`]). It is the denominator the stream counters inside
/// `health` are over: `streams.retransmits` of zero is a measurement when
/// `flows_seen.stream` is above zero and an absence when it is zero, and
/// nothing else in `health` says which. It is not `held + dropped_by_limits.flows`,
/// because that group counts evictions from both tables as one number.
///
/// # `datagram_sequence`
///
/// The `sequence` group of `health` over the datagram links alone: the same six
/// counters, written by the same emitter, so one reader reads both. `health.sequence`
/// is the sum over every link, which puts TCP frames in the denominator of any
/// loss rate taken from it; a datagram loss rate needs the datagram share and
/// the sum cannot be split afterwards. Cumulative, so it never decreases, and
/// it includes the datagram flows the flow cap has already retired. The stream
/// share is `health.sequence` minus this.
pub fn health_document_json(d: &crate::Dissection) -> String {
    let seen = d.flows_seen();
    let mut out = String::from("{");
    crate::doc_revision::envelope_into(crate::doc_revision::HEALTH, &mut out);
    out.push_str(",\"health\":");
    out.push_str(&health_json(d));
    out.push_str(&format!(
        ",\"flows_seen\":{{\"stream\":{},\"datagram\":{}}}",
        seen.stream, seen.datagram
    ));
    out.push_str(",\"datagram_sequence\":");
    sequence_json(&d.datagram_sequence(), &mut out);
    out.push('}');
    out
}

/// One pcapng comment as every document writes it:
/// `{"text":"..","utf8":true}`. `text` is the stored bytes when they are
/// UTF-8, and otherwise their decoding with each invalid sequence replaced by
/// U+FFFD, `utf8` then `false` ([`crate::pcapng::Comment`]).
pub fn write_comment<W: DocOut>(comment: &crate::pcapng::Comment, out: &mut W) {
    out.open_map();
    out.key("text");
    out.text(&comment.text);
    out.key("utf8");
    out.bool(comment.utf8);
    out.close_map();
}

/// The summary document's `comments` member (summary revision 9): what a
/// pcapng capture's comments amount to, read from the container
/// ([`crate::pcapng::comment_census`]).
///
/// ```text
/// "comments":{"commented_packets":2,"packet_comments":3,"not_utf8":0,
///             "sections":[{"section":0,"text":"lab bench","utf8":true}]}
/// ```
///
/// `commented_packets` counts the packet blocks carrying at least one
/// comment and `packet_comments` the comments over them, so a reader knows
/// the capture is commented without walking its rows; each packet's own
/// comments are its rows' `packet_comments` in the field document.
/// `not_utf8` counts the packet comments whose bytes were not UTF-8.
/// `sections` carries every Section Header Block comment, in file order, with
/// the section it heads (counted from 0): such a comment describes the whole
/// capture and no row holds it. All zeros and `[]` for a classic pcap, which
/// has no options.
pub fn capture_comments_json(capture: &[u8]) -> String {
    let mut out = JsonOut::default();
    write_capture_comments(&crate::pcapng::comment_census(capture), &mut out);
    out.finish()
}

/// [`capture_comments_json`] through any [`DocOut`], from a census already
/// taken.
pub fn write_capture_comments<W: DocOut>(census: &crate::pcapng::CommentCensus, out: &mut W) {
    out.open_map();
    out.key("commented_packets");
    out.uint(census.commented_packets);
    out.key("packet_comments");
    out.uint(census.packet_comments);
    out.key("not_utf8");
    out.uint(census.not_utf8);
    out.key("sections");
    out.open_array();
    for entry in &census.sections {
        out.open_map();
        out.key("section");
        out.uint(entry.section as u64);
        out.key("text");
        out.text(&entry.comment.text);
        out.key("utf8");
        out.bool(entry.comment.utf8);
        out.close_map();
    }
    out.close_array();
    out.close_map();
}

/// R311y857 — the same counters for a person at a terminal.
///
/// A SECOND rendering of one value and not a second selection of the counters,
/// which is the distinction this workspace's two-renderings debt is about: both
/// this and [`health_json`] read the same four accessors in the same order, and
/// neither is free to report a figure the other omits. What differs is only
/// what a terminal needs — a heading per owner, and `not reported` where the
/// document says `null`.
pub fn health_text(d: &crate::Dissection) -> String {
    let h = d.health();
    let f = d.fragment_stats();
    let fr = d.framing_health();
    let mut s = String::from("health:\n");
    s.push_str(&format!(
        "  capture tool: {}\n",
        match d.capture_drop_statement() {
            // Never "0": a capture that states no count (a classic pcap, which
            // has nowhere to put one, or a pcapng none of whose blocks carries
            // one) has not said it lost nothing, and a reader shown a zero would
            // read silence as a clean bill of health.
            crate::pcapng::DropStatement::Unstated => {
                String::from("not reported (this capture states no count)")
            }
            crate::pcapng::DropStatement::Stated(n) => {
                format!("{n} packet(s) dropped by the capture tool")
            }
            crate::pcapng::DropStatement::Overflowed =>
                String::from("reported, but the counts sum past what a number holds (no floor)",),
        }
    ));
    s.push_str(&dropped_by_limits_text(d));
    s.push_str(&format!(
        "  fragments: {} piece(s), {} completed, {} expired, {} evicted, \
         {} still open, {} unfinished holding {} byte(s), {} malformed, \
         {} overlapping\n",
        f.pieces,
        f.completed,
        f.expired,
        f.evicted,
        d.open_fragment_chains(),
        d.unfinished_fragment_chains(),
        // Round 2007 (item 244) — on the same line as the count, because the
        // two answer one question and a reader who saw only the count has been
        // told the wrong half of it.
        d.unfinished_fragment_bytes(),
        f.malformed,
        f.overlapping
    ));
    s.push_str(&format!(
        "  streams: {} retransmit(s), {} out of order, {} partial overlap(s)\n",
        h.retransmits, h.out_of_order, h.partial_overlaps
    ));
    s.push_str(&format!(
        "  checksums: ip {} valid / {} invalid / {} absent, \
         transport {} valid / {} invalid / {} absent / {} partial, \
         tunnel {} valid / {} invalid / {} absent\n",
        h.ip_checksum_valid,
        h.ip_checksum_invalid,
        h.ip_checksum_absent,
        h.transport_checksum_valid,
        h.transport_checksum_invalid,
        h.transport_checksum_absent,
        // `partial` follows the transport triple on the same line, in the order
        // `health_json` writes it: not verifiable at capture time, because the
        // sender's transmit offload had not finished the checksum.
        h.transport_checksum_partial,
        // Round 2014 (item 261) — the third triple, on the SAME line as the
        // two it joins. A separate line would have let a reader scanning for
        // "checksums" find the old answer and stop.
        h.tunnel_checksum_valid,
        h.tunnel_checksum_invalid,
        h.tunnel_checksum_absent
    ));
    // Round 2041 (item 356) — AND WHAT THOSE NUMBERS MEAN, when a layer has no
    // corroboration at all. Nine figures on one line told a reader everything
    // except which of them was a finding; `any_checksum_invalid` could have
    // answered and had no shipping caller at all.
    //
    // Printed only when it fires, unlike the counts beside it: a line saying
    // "nothing is uncorroborated" on every ordinary capture is the noise this
    // reader's verdict enumeration already refuses.
    let uncorroborated = h.uncorroborated_layers();
    if !uncorroborated.is_empty() {
        s.push_str(&format!(
            "    NOT CORROBORATED: {} -- no checksum on that layer verified; \
             each one either failed or, on the transport axis, was left \
             unfinished by the sender's transmit offload (`partial`). An `ip` \
             axis alone usually means a device on the path rewrote the \
             headers; `transport` means the payload the rows are built from is \
             unvouched for\n",
            uncorroborated.join(", ")
        ));
    }
    s.push_str(&format!(
        "  framing: {} gap(s) forced, {} byte(s) missing, {} desync(s), \
         {} recovery(ies), {} byte(s) skipped resynchronising, \
         {} reserved header(s)\n",
        fr.gaps_forced,
        fr.gap_bytes_missing,
        fr.desyncs,
        fr.recoveries,
        fr.resync_skipped_bytes,
        fr.reserved_headers
    ));
    s.push_str(&format!(
        "  websocket framing: {} desync(s), {} recovery(ies), \
         {} byte(s) skipped resynchronising\n",
        fr.ws_desyncs, fr.ws_recoveries, fr.ws_resync_skipped_bytes
    ));
    s.push_str(&format!(
        "  sequence: {} frame(s), {} missing, {} gap(s), {} duplicate(s), \
         {} out of window, {} without resolution, {} reordered, \
         {} unfilled, {} pending, {} untracked\n",
        fr.sn_frames,
        fr.sn_missing,
        fr.sn_gaps,
        fr.sn_duplicates,
        fr.sn_out_of_window,
        fr.sn_without_resolution,
        fr.sn_reordered,
        fr.sn_unfilled,
        fr.sn_pending,
        fr.sn_untracked
    ));
    skips_text(d.skip_census(), &mut s);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The capture's comment census is written with its three counts and its
    /// section comments, each beside the section it heads; a container that
    /// is not pcapng writes zeros and an empty list rather than nothing.
    #[test]
    fn the_comment_census_is_written_with_its_counts_and_its_section_comments() {
        let census = crate::pcapng::CommentCensus {
            commented_packets: 2,
            packet_comments: 3,
            not_utf8: 1,
            sections: alloc::vec![crate::pcapng::SectionComment {
                section: 1,
                comment: crate::pcapng::Comment::of(b"bench \"B\""),
            }],
        };
        let mut out = JsonOut::default();
        write_capture_comments(&census, &mut out);
        assert_eq!(
            out.finish(),
            "{\"commented_packets\":2,\"packet_comments\":3,\"not_utf8\":1,\
             \"sections\":[{\"section\":1,\"text\":\"bench \\\"B\\\"\",\"utf8\":true}]}"
        );
        assert_eq!(
            capture_comments_json(b"not a capture"),
            "{\"commented_packets\":0,\"packet_comments\":0,\"not_utf8\":0,\"sections\":[]}"
        );
    }

    /// EACH COUNTER OF THE SEQUENCE GROUP IS WRITTEN UNDER ITS OWN NAME.
    ///
    /// The group is written from the session's accounting type, and the all-links
    /// figure reaches it through a conversion from [`crate::FramingHealth`]. Ten
    /// different values, so a conversion that crossed two fields, or a writer
    /// that did, cannot pass on a capture whose counters happened to match.
    #[test]
    fn the_sequence_group_writes_each_counter_under_its_own_name() {
        let fr = crate::FramingHealth {
            sn_frames: 7,
            sn_missing: 5,
            sn_gaps: 3,
            sn_duplicates: 11,
            sn_out_of_window: 13,
            sn_without_resolution: 17,
            sn_reordered: 19,
            sn_unfilled: 23,
            sn_pending: 29,
            sn_untracked: 31,
            ..crate::FramingHealth::default()
        };
        let mut json = String::new();
        sequence_json(&sequence_of(&fr), &mut json);
        assert_eq!(
            json,
            "{\"frames\":7,\"missing\":5,\"gaps\":3,\
             \"duplicates\":11,\"out_of_window\":13,\"without_resolution\":17,\
             \"reordered\":19,\"unfilled\":23,\"pending\":29,\"untracked\":31}"
        );
    }

    /// R3011 — THE SEQUENCE GROUP'S GAP SUM FOLLOWS THE SAME INTEGER RULE.
    ///
    /// `missing` is the sum of the gaps the sequence numbers showed. Two frames
    /// 2^60 apart and a third two on skip (2^60 - 1) + 1 = 2^60 numbers, past
    /// the 2^53 a JSON number holds exactly, so it is the digits in a string; the
    /// groups' counts beside it stay bare. Asserted on the raw text, with the
    /// neighbours on both sides, so the group cannot change shape unnoticed.
    #[test]
    fn the_sequence_groups_gap_sum_is_a_string_past_the_exact_integer_line() {
        let wide = 1u64 << 60;
        let (d, _file) =
            crate::datagram_tests::wide_sn_dissection_with_file(&[1, 1 + wide, 1 + wide + 2]);
        let json = CaptureReport::of(&d).to_json();
        assert!(
            json.contains(
                "\"sequence\":{\"frames\":3,\"missing\":\"1152921504606846976\",\"gaps\":2,"
            ),
            "{json}"
        );
    }

    /// R311y921 (open-debt item 379) — THIS WORKSPACE HAS ONE JSON ESCAPER.
    ///
    /// # Why a second one is invisible to every guard that exists
    ///
    /// R311y920 made the emitted documents provably JSON, and that guard cannot
    /// see this: `\b` and `` are both correct, both parse, and both mean
    /// the same character. So the two writers this crate carried could disagree
    /// on the BYTES of the same string forever while every test stayed green —
    /// which is `debt-census-emit-two-renderings` one layer down, in the layer
    /// that turns a wire string into a document.
    ///
    /// Asserted as EQUIVALENCE rather than against a table, because a table
    /// would be a third statement of the same fact and the failure this guards
    /// is exactly two statements drifting. The RFC's own character table lives
    /// with the implementation, in `wz_session_core::json`.
    #[test]
    fn this_crate_has_one_json_escaper() {
        for s in [
            "plain",
            "with\"quote",
            "back\\slash",
            "new\nline",
            "carriage\rreturn",
            "tab\there",
            "bs\u{08}",
            "ff\u{0C}",
            "nul\u{0}",
            "esc\u{1b}",
            "unit\u{1f}",
            "공간/온도",
        ] {
            let mut mine = String::new();
            quote_into(s, &mut mine);
            let mut shared = String::new();
            wz_session_core::json::escape_into(s, &mut shared);
            assert_eq!(
                mine, shared,
                "this crate's writer and the workspace's escaper disagree on {s:?}"
            );
        }
    }

    // R311y921 (item 379) — the RFC's own character table MOVED to
    // `wz_session_core::json`, which is where the escaper now lives. A pin
    // travels with the code it pins; left here it would have been a third
    // statement of the fact `this_crate_has_one_json_escaper` above already
    // makes, and the drift it exists to catch is statements multiplying.

    /// A keyexpr that ends its own JSON string cannot. The one attacker-facing
    /// leg of this module, driven through the public renderer rather than the
    /// private helper.
    #[test]
    fn a_keyexpr_cannot_end_the_field_it_is_printed_in() {
        let mut out = String::new();
        quote_into(r#"a","injected":"x"#, &mut out);
        assert_eq!(out, r#""a\",\"injected\":\"x""#);
    }

    /// An empty dissection is COMPLETE and says so, so the incomplete leg below
    /// is a difference rather than a constant.
    #[test]
    fn an_untouched_capture_reports_itself_complete() {
        let d = crate::Dissection::new();
        let r = CaptureReport::of(&d);
        assert!(r.is_complete());
        assert!(r.to_json().contains("\"complete\":true"), "{}", r.to_json());
        assert!(r.to_text().starts_with("capture: complete"));
    }

    /// THE RULE, end to end: a capture the planes could not fully read renders
    /// as INCOMPLETE in both formats, and the gap figures are IN the document
    /// rather than left for the caller to fetch separately.
    ///
    /// The capture is a real one — a query whose close never arrived, so the
    /// exchange plane holds an unclosed request and the reader must not read
    /// `completed` as the whole story.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn an_incomplete_capture_says_so_in_both_renderings() {
        use crate::exchange::tests as fx;

        let d = fx::dissect(&[
            (
                true,
                Some(10),
                fx::request_query(1, fx::sender_space(0, Some("q/unclosed"))),
            ),
            (
                false,
                Some(30),
                fx::response_reply(1, fx::sender_space(0, Some("q/unclosed")), b"partial"),
            ),
        ]);
        let throughput = crate::agg::aggregate(&d);
        let exchanges = crate::exchange::exchanges(&d);
        assert_eq!(
            exchanges.unclosed(),
            1,
            "the fixture must actually be short"
        );

        let r = CaptureReport::of(&d)
            .with_throughput(&throughput)
            .with_exchanges(&exchanges);
        assert!(!r.is_complete());

        let json = r.to_json();
        assert!(json.contains("\"complete\":false"), "{json}");
        assert!(json.contains("\"unclosed\":1"), "{json}");
        // Structural, not conditional: both gap objects are present even where
        // their counters are zero, so a consumer's field lookup never depends
        // on whether this capture happened to have that kind of loss.
        assert!(json.contains("\"gaps\":{\"halted_batches\":0"), "{json}");
        assert!(json.contains("\"orphan_responses\":0"), "{json}");
        assert!(json.contains("\"q/unclosed\""), "{json}");

        let text = r.to_text();
        assert!(
            text.starts_with("capture: INCOMPLETE"),
            "the verdict must lead: {text}"
        );
        assert!(text.contains("1 unclosed"), "{text}");
    }

    /// R311y624 (§1.1m) — a capture whose framing broke SAYS SO in the
    /// document, and the verdict follows.
    ///
    /// The dissection has counted desyncs, recoveries and skipped bytes since
    /// R311y609 and the report rendered none of it, so an export could show a
    /// clean bill of health for a stream this reader had demonstrably lost and
    /// re-found. The rows under it are a floor whenever that happens, which is
    /// the same claim the halt counters make and had the same right to reach
    /// `complete`.
    ///
    /// Only the framing plane is on this page. No analysis plane is attached at
    /// all, so `complete: false` here can only have come from the framing
    /// witnesses — the rule R311y618 measured and R311y621 reused.
    #[test]
    fn a_capture_that_lost_its_framing_says_so_and_is_not_complete() {
        let mut d = crate::Dissection::new();
        // A byte stream of small frames with one segment missing, which is how
        // a capture loses one: the splice lands mid-frame and the observer has
        // to find the framing again.
        let stream: alloc::vec::Vec<u8> = (0..600u32)
            .map(|i| (i % 0x80) as u8)
            .flat_map(crate::datagram_tests::framed_frame)
            .collect();
        const SEG: usize = 37;
        for (i, seg) in stream.chunks(SEG).enumerate() {
            if i == 5 {
                continue;
            }
            d.push_packet(
                crate::link::LINKTYPE_ETHERNET,
                i,
                &crate::datagram_tests::tcp_packet(1000 + (i * SEG) as u32, seg),
            );
        }
        let framing = d.framing_health();
        assert!(
            framing.desyncs > 0 && framing.recoveries > 0,
            "the fixture must actually lose and regain the framing: {framing:?}"
        );

        let r = CaptureReport::of(&d);
        assert!(
            !r.is_complete(),
            "a stream this reader lost is not a complete capture"
        );

        let json = r.to_json();
        assert!(json.contains("\"complete\":false"), "{json}");
        // The OBJECT KEY is pinned beside the numbers, on the rule R311y621
        // wrote for the `UNREAD:` line: a probe that renamed the wrapper left
        // every field-name assertion passing, so the numbers alone do not say
        // where a consumer must look for them.
        assert!(
            json.contains(&alloc::format!(
                "\"framing\":{{\"gaps_forced\":{},\"gap_bytes_missing\":{},\"desyncs\":{},\"recoveries\":{},\"resync_skipped_bytes\":{}",
                framing.gaps_forced,
                framing.gap_bytes_missing,
                framing.desyncs,
                framing.recoveries,
                framing.resync_skipped_bytes
            )),
            "{json}"
        );

        let text = r.to_text();
        assert!(text.starts_with("capture: INCOMPLETE"), "{text}");
        assert!(text.contains("  framing: "), "{text}");
    }

    /// THE CONTROL, and the reason the framing object is STRUCTURAL in JSON but
    /// CONDITIONAL in text: an intact capture carries the fields with zeroes
    /// and prints no framing line at all.
    ///
    /// A consumer parsing `framing.desyncs` must never have to ask whether this
    /// particular file had damage; a person reading lines must never be shown a
    /// row of zeroes on every clean capture, which trains the eye to skip the
    /// section that matters.
    #[test]
    fn an_intact_capture_carries_the_framing_fields_and_prints_no_line() {
        let mut d = crate::Dissection::new();
        let stream: alloc::vec::Vec<u8> = (0..8u32)
            .map(|i| (i % 0x80) as u8)
            .flat_map(crate::datagram_tests::framed_frame)
            .collect();
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::tcp_packet(1000, &stream),
        );

        let r = CaptureReport::of(&d);
        assert!(r.is_complete(), "{}", r.to_text());
        let json = r.to_json();
        assert!(
            json.contains("\"framing\":{\"gaps_forced\":0,\"gap_bytes_missing\":0,\"desyncs\":0"),
            "the object is STRUCTURAL: present with zeroes on a clean capture: {json}"
        );
        assert!(
            json.contains("\"sequence\":{\"frames\":"),
            "and so is the wire's own accounting: {json}"
        );
        assert!(json.contains("\"scouting_messages\":0"), "{json}");
        assert!(
            !r.to_text().contains("  framing: "),
            "no damage, no line: {}",
            r.to_text()
        );
    }

    /// R311y621 (§1.4i) — an UNDECOMPRESSIBLE capture reaches the document, in
    /// its own slot, in both renderings.
    ///
    /// The whole `UNREAD:` line is pinned rather than the one number, because
    /// the four counters are rendered by ONE `format!` and a plane that
    /// incremented the wrong field would still put a `1` on the page. Pinning
    /// the line is what makes the SLOT part of the assertion.
    ///
    /// Ungated on purpose: the throughput plane and the compression fixture both
    /// exist without `network-codecs`, so this is one of the few end-to-end
    /// report pages a `--no-default-features` build can run.
    #[test]
    fn an_undecompressible_capture_reaches_the_document_in_its_own_slot() {
        let d = crate::datagram_tests::compressed_session_dissection();
        let throughput = crate::agg::aggregate(&d);
        let r = CaptureReport::of(&d).with_throughput(&throughput);

        assert!(
            !r.is_complete(),
            "a capture whose only frame was unreadable is not complete"
        );
        let json = r.to_json();
        assert!(json.contains("\"complete\":false"), "{json}");
        assert!(
            json.contains(
                "\"halted_batches\":0,\"unparsed_bytes\":0,\
                 \"undecompressible_batches\":1,\"unresolvable_fragments\":0"
            ),
            "{json}"
        );

        let text = r.to_text();
        assert!(text.starts_with("capture: INCOMPLETE"), "{text}");
        assert!(
            text.contains(
                "  UNREAD: 0 halted batch(es) (0 bytes), 1 undecompressible, \
                 0 unresolvable fragment(s)\n"
            ),
            "{text}"
        );
    }

    /// R311y621 (§1.4i) — the same for a capture that began mid-session, and
    /// the SECOND slot on the same line.
    ///
    /// Two pages rather than one for the reason the planes get two: a single
    /// capture exercising both counters would pass on a renderer that printed
    /// the same number twice.
    #[cfg(feature = "reassembly")]
    #[test]
    fn an_unresolvable_fragment_reaches_the_document_in_its_own_slot() {
        let d = crate::datagram_tests::midsession_fragment_dissection();
        let throughput = crate::agg::aggregate(&d);
        let r = CaptureReport::of(&d).with_throughput(&throughput);

        assert!(!r.is_complete());
        let json = r.to_json();
        assert!(
            json.contains(
                "\"halted_batches\":0,\"unparsed_bytes\":0,\
                 \"undecompressible_batches\":0,\"unresolvable_fragments\":1"
            ),
            "{json}"
        );

        let text = r.to_text();
        assert!(
            text.contains(
                "  UNREAD: 0 halted batch(es) (0 bytes), 0 undecompressible, \
                 1 unresolvable fragment(s)\n"
            ),
            "{text}"
        );
    }

    /// R311y637 (§1.1w) — a byte total that is a FLOOR says so, in both
    /// renderings and in the verdict.
    ///
    /// The failure this refuses: a reader sums `total_payload_bytes` over a
    /// capture full of queries carrying values and gets a number that is not
    /// short by a little but short by everything those queries carried, with
    /// nothing anywhere saying so.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn an_unsizable_payload_reaches_the_document_and_the_verdict() {
        use crate::exchange::tests as fx;

        // R311y640 — the record that carries an unsizable payload is now the
        // TRUNCATED query body, not merely a valued one: a query's value became
        // measurable this round, so a fixture that still used it would assert
        // an incompleteness the capture no longer has. The floor and the way the
        // document reports it are unchanged; only the record that produces one
        // moved.
        let valued = fx::dissect(&[(
            true,
            Some(10),
            crate::agg::tests::request_query_truncated(1, fx::sender_space(0, Some("demo/q"))),
        )]);
        let throughput = crate::agg::aggregate(&valued);
        assert_eq!(
            throughput.unsized_payloads(),
            1,
            "the fixture must actually hold an unsizable record"
        );

        let r = CaptureReport::of(&valued).with_throughput(&throughput);
        assert!(
            !r.is_complete(),
            "a byte total that is a floor is not a complete capture: {}",
            r.to_text()
        );
        // R311y725 (N2) — BY NAME, which `!is_complete()` cannot say.
        assert_eq!(
            r.reasons(),
            alloc::vec![VerdictReason::UnsizedPayloads],
            "the unsizable payload is the only leg here: {}",
            r.to_text()
        );
        assert!(
            r.to_json().contains("\"unsized_payloads\":1"),
            "the JSON must qualify the total beside it: {}",
            r.to_json()
        );
        assert!(
            r.to_text().contains("UNSIZED"),
            "the text must say the total is a floor: {}",
            r.to_text()
        );

        // THE CONTROL, and it is the half that makes the three assertions above
        // a decision rather than a counter that is always on: the same query
        // WITHOUT a value produces a complete report, a zero in the JSON, and
        // no UNSIZED line at all.
        let bare = fx::dissect(&[(
            true,
            Some(10),
            crate::agg::tests::request_query_valued(1, fx::sender_space(0, Some("demo/q")), None),
        )]);
        let bare_throughput = crate::agg::aggregate(&bare);
        let br = CaptureReport::of(&bare).with_throughput(&bare_throughput);
        assert_eq!(bare_throughput.unsized_payloads(), 0);
        assert!(br.is_complete(), "{}", br.to_text());
        assert!(br.to_json().contains("\"unsized_payloads\":0"));
        assert!(!br.to_text().contains("UNSIZED"));
    }

    /// R311y646 (§4.28 / §4.34) — the document says WHY a payload went
    /// unmeasured and states the answer as a RANGE.
    ///
    /// A reader of the previous document got a floor and a count of records
    /// standing between it and any ceiling at all — a count in records, which is
    /// not the unit the answer is in. Two records here, one of each reason, so
    /// the rendering has to carry both rather than one number that could be
    /// either.
    ///
    /// The control is a capture with nothing unmeasured: no text line, the JSON
    /// fields still present at zero, and a ceiling that equals the floor.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn the_two_reasons_a_payload_is_unmeasured_reach_both_renderings() {
        use crate::exchange::tests as fx;

        let d = fx::dissect(&[
            (
                true,
                Some(10),
                crate::agg::tests::request_query_truncated(1, fx::sender_space(0, Some("demo/q"))),
            ),
            (
                true,
                Some(11),
                crate::agg::tests::record_with_body_ext(
                    crate::agg::tests::Carrier::Push,
                    "demo/shm",
                    b"descriptor",
                    crate::agg::tests::BodyExt::ShmMarker,
                ),
            ),
        ]);
        let t = crate::agg::aggregate(&d);
        // ANTI-VACUITY: one record of each reason really did reach the table.
        assert_eq!(t.unsized_payloads(), 2);
        assert_eq!(t.unmeasured_payloads().elsewhere, 1);
        assert_eq!(t.unmeasured_payloads().unresolved, 1);

        let r = CaptureReport::of(&d).with_throughput(&t);
        let text = r.to_text();
        assert!(
            text.contains("1 elsewhere, 1 unresolved"),
            "the text must name both reasons: {text}"
        );
        assert!(
            text.contains("application bytes are between 0 and 3"),
            "and state the answer as a range, in bytes: {text}"
        );
        let json = r.to_json();
        assert!(
            json.contains("\"payloads_elsewhere\":1")
                && json.contains("\"payloads_unresolved\":1")
                && json.contains("\"payload_bytes_ceiling\":3"),
            "the export must carry the breakdown and the ceiling: {json}"
        );

        // THE CONTROL. A measured capture prints no line, and its ceiling is
        // its floor rather than an absent key.
        let plain = fx::dissect(&[(
            true,
            Some(10),
            crate::agg::tests::record_with_body_ext(
                crate::agg::tests::Carrier::Push,
                "demo/plain",
                b"descriptor",
                crate::agg::tests::BodyExt::None,
            ),
        )]);
        let pt = crate::agg::aggregate(&plain);
        let pr = CaptureReport::of(&plain).with_throughput(&pt);
        assert!(!pr.to_text().contains("UNSIZED"), "{}", pr.to_text());
        let pj = pr.to_json();
        assert!(
            pj.contains("\"payloads_elsewhere\":0")
                && pj.contains("\"payloads_unresolved\":0")
                && pj.contains("\"payload_bytes_ceiling\":10"),
            "the fields are structural, and the ceiling is the measured total: {pj}"
        );
    }

    /// R311y647 (§4.50) — a ROW says whether its own byte total is whole.
    ///
    /// THE DEFECT, and it is a disagreement inside one document rather than a
    /// missing field: the tree has carried `unsized_payloads` per node since
    /// R311y642, and the flat rows it is folded FROM carried a bare
    /// `payload_bytes`. So the same quantity was qualified in one rendering and
    /// presented as whole in the other, and a consumer reading rows — the
    /// obvious thing to read — got a confident number for a keyexpr whose bytes
    /// this build could not size.
    ///
    /// TWO KEYEXPRS, one of each kind, because the capture-wide count cannot
    /// tell them apart and a per-row field must. The measured row is the control
    /// and it is the half that matters: a build that stamped the capture's
    /// qualifier onto every row would satisfy every assertion about the unsized
    /// one and fail here.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn a_row_says_whether_its_own_byte_total_is_whole() {
        use crate::exchange::tests as fx;

        let d = fx::dissect(&[
            (
                true,
                Some(10),
                crate::agg::tests::record_with_body_ext(
                    crate::agg::tests::Carrier::Push,
                    "demo/measured",
                    b"abcd",
                    crate::agg::tests::BodyExt::None,
                ),
            ),
            (
                true,
                Some(11),
                crate::agg::tests::record_with_body_ext(
                    crate::agg::tests::Carrier::Push,
                    "demo/descriptor",
                    b"descriptor",
                    crate::agg::tests::BodyExt::ShmMarker,
                ),
            ),
        ]);
        let t = crate::agg::aggregate(&d);
        // ANTI-VACUITY: two rows, one of each kind.
        assert_eq!(t.rows().len(), 2, "{:?}", t.rows());
        assert_eq!(t.unsized_payloads(), 1);

        let json = CaptureReport::of(&d).with_throughput(&t).to_json();
        // The rows are emitted in `rows()` order and each carries its OWN
        // qualifier. Sliced by keyexpr so the assertion cannot be satisfied by
        // the other row's fields.
        let row_of = |key: &str| {
            let at = json
                .find(&alloc::format!("\"keyexpr\":\"{key}\""))
                .expect(key);
            let end = json[at..].find('}').expect("the row closes") + at;
            json[at..end].to_string()
        };
        let unsized_row = row_of("demo/descriptor");
        assert!(
            unsized_row.contains("\"unsized_payloads\":1")
                && unsized_row.contains("\"payloads_elsewhere\":1")
                && unsized_row.contains("\"payload_bytes\":0")
                && unsized_row.contains("\"payload_bytes_ceiling\":0"),
            "the row whose bytes are elsewhere must say so: {unsized_row}"
        );

        // THE CONTROL. The measured row is complete, and its ceiling is its
        // total rather than the capture's.
        let measured_row = row_of("demo/measured");
        assert!(
            measured_row.contains("\"unsized_payloads\":0")
                && measured_row.contains("\"payload_bytes\":4")
                && measured_row.contains("\"payload_bytes_ceiling\":4"),
            "the measured row must not inherit the capture's qualifier: {measured_row}"
        );
    }

    /// R311y884 (open-debt item 233) — a capture NOTHING corroborates is not
    /// complete, and one with checksum offload still is.
    ///
    /// The six checksum counters were rendered by `health` on both surfaces and
    /// read by no leg of the verdict, so a capture whose every checksum failed
    /// called itself complete. Both arms are here because the rule is a PAIR:
    /// the leg has to fire when nothing verified, and it must NOT fire on the
    /// ordinary local capture where the transmit path's checksums are filled by
    /// the NIC after the tap. A `> 0` rule passes the first and fails the
    /// second, which is the shape R311y860 took out of `packets_skipped`.
    #[test]
    fn a_capture_no_checksum_corroborates_is_not_complete_but_offload_is() {
        use crate::datagram_tests::{framed_keepalive, tcp_packet};
        use crate::link::LINKTYPE_ETHERNET;
        use crate::Dissection;

        // EVERY transport checksum fails: the fixture's own is correct, so one
        // flipped byte is the whole difference between the two arms.
        let mut corrupt = tcp_packet(1000, &framed_keepalive());
        corrupt[14 + 20 + 16] ^= 0xFF;
        let mut all_bad = Dissection::new();
        all_bad.push_packet(LINKTYPE_ETHERNET, 0, &corrupt);
        let h = all_bad.health();
        assert_eq!(h.transport_checksum_invalid, 1, "{h:?}");
        assert_eq!(h.transport_checksum_valid, 0, "{h:?}");
        // The WHOLE list, not a containment claim: a set that also names other
        // legs would satisfy `contains` while proving nothing about this one.
        let r = CaptureReport::of(&all_bad);
        assert_eq!(
            r.reasons(),
            alloc::vec![VerdictReason::ChecksumsUncorroborated],
            "nothing verified, so nothing corroborates the rows: {}",
            r.to_text()
        );

        // THE CONTROL, and the reason the rule is not `invalid > 0`: the same
        // corrupt packet beside a good one is a capture whose reader demonstrably
        // verifies checksums. (A transmit-offload capture is not this shape any
        // more: its unfinished segments are `partial`, not `invalid`, and the
        // tests below cover them.)
        let mut offload = Dissection::new();
        offload.push_packet(LINKTYPE_ETHERNET, 0, &corrupt);
        offload.push_packet(
            LINKTYPE_ETHERNET,
            1,
            &tcp_packet(1000 + framed_keepalive().len() as u32, &framed_keepalive()),
        );
        let h = offload.health();
        assert!(
            h.transport_checksum_invalid > 0 && h.transport_checksum_valid > 0,
            "the control must hold BOTH: {h:?}"
        );
        let control = CaptureReport::of(&offload);
        assert_eq!(
            control.reasons(),
            alloc::vec![],
            "one bad checksum among good ones is offload, not a floor: {}",
            control.to_text()
        );
    }

    /// The packet `tcp_packet` builds, with its TCP checksum field replaced by
    /// what a SENDING host leaves for its network card to finish: the folded,
    /// not complemented, pseudo-header sum. `payload_len` is the TCP payload the
    /// packet was built with, because the frame is padded to 60 bytes and the
    /// pad is outside the segment.
    fn offloaded(mut pkt: alloc::vec::Vec<u8>, payload_len: usize) -> alloc::vec::Vec<u8> {
        wz_packet_fixtures::fill_offload_checksum(
            &[10, 0, 0, 1],
            &[10, 0, 0, 2],
            6,
            &mut pkt[14 + 20..14 + 20 + 20 + payload_len],
        );
        pkt
    }

    /// A dissection fed `packets` in order, as packets 0, 1, 2 and so on.
    fn capture_of(packets: &[alloc::vec::Vec<u8>]) -> crate::Dissection {
        let mut d = crate::Dissection::new();
        for (index, packet) in packets.iter().enumerate() {
            d.push_packet(crate::link::LINKTYPE_ETHERNET, index, packet);
        }
        d.finish();
        d
    }

    /// THE DEFECT, read off the report: a capture taken on the sending host is
    /// `partial` on every surface and `invalid` on none.
    ///
    /// Four offloaded segments and nothing else. Before the state existed this
    /// capture read `transport_checksum_invalid: 4`, an `uncorroborated_layers`
    /// of `["transport"]` and a `checksums_uncorroborated` reason, all of it
    /// reached through failures that were not failures. The layer is STILL
    /// uncorroborated, because nothing on it verified; what must change is only
    /// that the failure counts no longer carry it.
    #[test]
    fn a_capture_of_offloaded_segments_reads_partial_and_never_invalid() {
        use crate::datagram_tests::{framed_keepalive, tcp_packet};
        let ka = framed_keepalive();
        let packets: alloc::vec::Vec<_> = (0..4u32)
            .map(|i| offloaded(tcp_packet(1000 + 3 * i, &ka), ka.len()))
            .collect();
        let d = capture_of(&packets);
        let h = d.health();
        assert_eq!(
            (
                h.transport_checksum_valid,
                h.transport_checksum_invalid,
                h.transport_checksum_absent,
                h.transport_checksum_partial
            ),
            (0, 0, 0, 4),
            "{h:?}"
        );
        assert!(
            !h.any_checksum_invalid(),
            "an unfinished checksum is not evidence of corruption: {h:?}"
        );

        let json = health_json(&d);
        assert!(
            json.contains(
                "\"transport_checksum_valid\":0,\"transport_checksum_invalid\":0,\
                 \"transport_checksum_absent\":0,\"transport_checksum_partial\":4,"
            ),
            "{json}"
        );
        let text = health_text(&d);
        assert!(
            text.contains("transport 0 valid / 0 invalid / 0 absent / 4 partial"),
            "the page carries the fourth state beside the three: {text}"
        );

        // Nothing verified, so the layer is named, by the one rule and on every
        // surface: the document, the page, and the verdict's reason.
        assert_eq!(h.uncorroborated_layers(), alloc::vec!["transport"], "{h:?}");
        assert!(
            json.contains("\"uncorroborated_layers\":[\"transport\"]"),
            "{json}"
        );
        assert!(text.contains("NOT CORROBORATED: transport"), "{text}");
        let report = CaptureReport::of(&d);
        assert_eq!(
            report.reasons(),
            alloc::vec![VerdictReason::ChecksumsUncorroborated],
            "{}",
            report.to_text()
        );
        // The command line's own count of failures stays at what failed.
        let report_json = report.to_json();
        assert!(
            report_json.contains("\"transport_checksum_invalid\":0"),
            "{report_json}"
        );
        // The live handle's document embeds the same object byte for byte.
        assert!(health_document_json(&d).contains(&json));
    }

    /// Each packet lands in ONE bucket, and `partial` is not one of the other
    /// three: three offloaded, one verifying, one corrupt and one UDP datagram
    /// whose zero field declined a checksum.
    ///
    /// The verified segment is what makes the capture corroborated, so the
    /// layer is not named and the verdict does not fire. The corrupt one is
    /// still counted `invalid`: a capture that held real corruption keeps
    /// saying so beside the unfinished ones.
    #[test]
    fn partial_is_one_bucket_of_four_and_a_verified_segment_corroborates_the_layer() {
        use crate::datagram_tests::{framed_keepalive, tcp_packet};
        let ka = framed_keepalive();
        let mut packets: alloc::vec::Vec<_> = (0..3u32)
            .map(|i| offloaded(tcp_packet(1000 + 3 * i, &ka), ka.len()))
            .collect();
        packets.push(tcp_packet(1009, &ka));
        let mut corrupt = tcp_packet(1012, &ka);
        corrupt[14 + 20 + 16] ^= 0xFF;
        packets.push(corrupt);
        packets.push(eth(&ipv4_packet(
            17,
            [10, 0, 0, 1],
            [10, 0, 0, 2],
            &zenoh_udp(4),
        )));
        let d = capture_of(&packets);
        let h = d.health();
        assert_eq!(
            (
                h.transport_checksum_valid,
                h.transport_checksum_invalid,
                h.transport_checksum_absent,
                h.transport_checksum_partial
            ),
            (1, 1, 1, 3),
            "{h:?}"
        );
        assert_eq!(
            h.transport_checksum_valid
                + h.transport_checksum_invalid
                + h.transport_checksum_absent
                + h.transport_checksum_partial,
            packets.len(),
            "every packet is counted once"
        );
        assert!(h.any_checksum_invalid(), "the corrupt one still shows");
        assert!(
            h.uncorroborated_layers().is_empty(),
            "one verified segment corroborates the layer: {h:?}"
        );
        assert_eq!(CaptureReport::of(&d).reasons(), alloc::vec![]);
    }

    /// A layer of real failures AND unfinished segments, with nothing verified,
    /// is named: the unfinished ones add nothing to `valid` and take nothing
    /// from `invalid`, so the failures decide exactly as they did before the
    /// state existed.
    #[test]
    fn real_failures_beside_partial_segments_are_still_judged_by_the_failures() {
        use crate::datagram_tests::{framed_keepalive, tcp_packet};
        let ka = framed_keepalive();
        let mut corrupt = tcp_packet(1003, &ka);
        corrupt[14 + 20 + 16] ^= 0xFF;
        let d = capture_of(&[offloaded(tcp_packet(1000, &ka), ka.len()), corrupt]);
        let h = d.health();
        assert_eq!(
            (
                h.transport_checksum_valid,
                h.transport_checksum_invalid,
                h.transport_checksum_partial
            ),
            (0, 1, 1),
            "{h:?}"
        );
        assert_eq!(h.uncorroborated_layers(), alloc::vec!["transport"], "{h:?}");
        assert_eq!(
            CaptureReport::of(&d).reasons(),
            alloc::vec![VerdictReason::ChecksumsUncorroborated]
        );
    }

    /// A SINGLE unfinished segment, with nothing else judged, is already enough:
    /// the rule's threshold on `partial` is one, as it is for `invalid`.
    ///
    /// The four-segment capture above and the `(0, 1, 1)` one beside it both
    /// satisfy a rule that wanted TWO partials, the first because four is more
    /// than two and the second because its failure carries the layer on its own.
    /// Only a capture holding exactly one partial and no failure tells the two
    /// rules apart, and it is the shape of a short capture taken on the sending
    /// host. Without it the threshold behind `ChecksumsUncorroborated` moved a
    /// step and no test noticed (Layer C0mut, `partial > 1`).
    #[test]
    fn one_offloaded_segment_alone_leaves_the_layer_uncorroborated() {
        use crate::datagram_tests::{framed_keepalive, tcp_packet};
        let ka = framed_keepalive();
        let d = capture_of(&[offloaded(tcp_packet(1000, &ka), ka.len())]);
        let h = d.health();
        assert_eq!(
            (
                h.transport_checksum_valid,
                h.transport_checksum_invalid,
                h.transport_checksum_absent,
                h.transport_checksum_partial
            ),
            (0, 0, 0, 1),
            "{h:?}"
        );
        assert_eq!(h.uncorroborated_layers(), alloc::vec!["transport"], "{h:?}");
        let report = CaptureReport::of(&d);
        assert_eq!(
            report.reasons(),
            alloc::vec![VerdictReason::ChecksumsUncorroborated],
            "{}",
            report.to_text()
        );
    }

    /// An offloaded UDP datagram that arrives as IP FRAGMENTS is judged where
    /// the whole datagram first exists, by the same rule, and lands in the same
    /// bucket as the unfragmented one.
    #[test]
    fn a_reassembled_offloaded_datagram_is_counted_partial() {
        let mut udp = zenoh_udp(40);
        wz_packet_fixtures::fill_offload_checksum(&[10, 0, 0, 1], &[10, 0, 0, 2], 17, &mut udp);
        let mut d = crate::Dissection::new();
        push_fragmented_carrier(&mut d, 17, 0x4321, 0, &udp);
        d.finish();
        let h = d.health();
        assert_eq!(
            (
                h.transport_checksum_valid,
                h.transport_checksum_invalid,
                h.transport_checksum_partial
            ),
            (0, 0, 1),
            "{h:?}"
        );
    }

    /// THE CONTROL: a capture that held no offloaded segment reads exactly as it
    /// did before the state existed, with a zero under the new key.
    ///
    /// The two `streams` objects below were printed by this module's own
    /// builders on the tree BEFORE the state was added, and the new key is the
    /// only difference from them. They are pinned as text because the claim is
    /// about bytes: a counter that moved, a key that changed position or a value
    /// that gained a digit would pass a containment check.
    #[test]
    fn a_capture_without_an_offloaded_segment_reads_as_it_did_with_a_zero_added() {
        use crate::datagram_tests::{framed_keepalive, tcp_packet};
        let ka = framed_keepalive();
        let clean = capture_of(&[
            tcp_packet(1000, &ka),
            tcp_packet(1000 + ka.len() as u32, &ka),
        ]);
        assert_eq!(
            streams_object(&health_json(&clean)),
            "\"streams\":{\"retransmits\":0,\"out_of_order\":0,\"partial_overlaps\":0,\
             \"ip_checksum_valid\":2,\"ip_checksum_invalid\":0,\"ip_checksum_absent\":0,\
             \"transport_checksum_valid\":2,\"transport_checksum_invalid\":0,\
             \"transport_checksum_absent\":0,\"transport_checksum_partial\":0,\
             \"tunnel_checksum_valid\":0,\"tunnel_checksum_invalid\":0,\
             \"tunnel_checksum_absent\":2}"
        );
        assert!(health_json(&clean).ends_with("\"uncorroborated_layers\":[]}"));

        let mut corrupt = tcp_packet(1000, &ka);
        corrupt[14 + 20 + 16] ^= 0xFF;
        let bad = capture_of(&[corrupt]);
        assert_eq!(
            streams_object(&health_json(&bad)),
            "\"streams\":{\"retransmits\":0,\"out_of_order\":0,\"partial_overlaps\":0,\
             \"ip_checksum_valid\":1,\"ip_checksum_invalid\":0,\"ip_checksum_absent\":0,\
             \"transport_checksum_valid\":0,\"transport_checksum_invalid\":1,\
             \"transport_checksum_absent\":0,\"transport_checksum_partial\":0,\
             \"tunnel_checksum_valid\":0,\"tunnel_checksum_invalid\":0,\
             \"tunnel_checksum_absent\":1}"
        );
        assert!(health_json(&bad).ends_with("\"uncorroborated_layers\":[\"transport\"]}"));
    }

    /// The `"streams":{...}` member of a health document, braces included.
    fn streams_object(doc: &str) -> &str {
        let start = doc
            .find("\"streams\":{")
            .expect("a health document has streams");
        let end = start + doc[start..].find('}').expect("the object closes") + 1;
        &doc[start..end]
    }

    /// R311y715 (§C G1) — a WIRE-ACCOUNTED loss reaches the verdict.
    ///
    /// `is_complete` is a conjunction of 24 terms and R311y618 measured what
    /// that costs: one leg was severed and 229 tests stayed green, because
    /// every fixture that reached the verdict reached it through some OTHER
    /// leg. This round severed all 24 one at a time and NINE bound nothing.
    /// These tests are the payment, and each carries the same two parts: a
    /// fixture that trips exactly one term, and an ISOLATION block asserting
    /// that no other term is tripped — without which the test would pass for a
    /// reason that has nothing to do with the leg it names.
    ///
    /// A record whose keyexpr this capture never saw declared is traffic read
    /// and not attributed: it is in no row, so a reader summing the rows is
    /// summing less than the capture holds.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn a_reference_to_an_undeclared_keyexpr_makes_the_capture_a_floor() {
        use crate::datagram_tests::{push, sender_space};
        use crate::exchange::tests as fx;

        // id 9 was never declared by anyone, so the record is seen and lands in
        // no row.
        let d = fx::dissect(&[(true, Some(10), push(sender_space(9, None), &[0u8; 50]))]);
        let t = crate::agg::aggregate(&d);
        assert_eq!(t.unresolved_records(), 1, "the fixture must fail to bind");
        // ISOLATION on this plane's OWN legs as well as the dissection's: an
        // unresolved record must be the only thing wrong here.
        assert!(t.gaps().is_clean(), "gaps: {:?}", t.gaps());
        assert_eq!(t.unsized_payloads(), 0);
        assert!(t.selection().is_decisive());
        assert_verdict_rests_on(&d, VerdictLeg::None);

        let r = CaptureReport::of(&d).with_throughput(&t);
        assert!(
            !r.is_complete(),
            "a record in no row is a row total that is short"
        );
        // R311y725 (N2) — and WHICH leg. The isolation above already proves no
        // other counter moved; this makes the test say so.
        assert_eq!(
            r.reasons(),
            alloc::vec![VerdictReason::UnresolvedRecords],
            "{}",
            r.to_text()
        );
    }

    /// R311y716 (§C G1) — the reasons reach BOTH renderings, from one
    /// computation.
    ///
    /// The rule this workspace measured at R311y664: a fact rendered in two
    /// places must be asserted in both IN ONE RUN, or the two drift. Here the
    /// hazard is sharper than drift -- `complete` and `reasons` are the same
    /// judgement, and a page saying INCOMPLETE beside an empty reason list
    /// would send a reader looking for a fault the document declines to name.
    #[test]
    fn the_verdicts_reasons_reach_the_page_and_the_export_together() {
        // R311y860 — the fixture MOVED from an ARP frame to a truncated one.
        // What this test is about is that one judgement reaches two renderings,
        // and it needs a fixture that trips the leg; ARP stopped tripping it
        // when the verdict learned that furniture is not a shortfall. The
        // fixture follows the leg rather than the leg being widened back to
        // keep the fixture.
        let mut d = crate::Dissection::new();
        let mut short = alloc::vec![0u8; 12];
        short.extend_from_slice(&[0x08, 0x00]);
        short.extend_from_slice(&[0x45, 0, 0, 40, 0]);
        d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &short);
        d.finish();

        let report = CaptureReport::of(&d);
        let reasons = report.reasons();
        assert_eq!(
            reasons,
            alloc::vec![VerdictReason::PacketsSkipped],
            "the fixture must state exactly one reason, or neither assertion \
             below distinguishes the list from a substring of it"
        );
        let text = report.to_text();
        let json = report.to_json();
        assert!(
            text.contains("(packets_skipped)"),
            "the page names what is short: {text}"
        );
        assert!(
            json.contains("\"complete\":false,\"reasons\":[\"packets_skipped\"]"),
            "and the export carries the same name beside the same verdict: \
             {json}"
        );

        // THE CLEAN CASE, in the same run: an empty list and `true` must agree
        // too, and an export whose key vanished when there was nothing to say
        // would make a consumer test for presence to learn absence.
        let clean = crate::Dissection::new();
        let clean = CaptureReport::of(&clean);
        assert!(clean.reasons().is_empty() && clean.is_complete());
        assert!(clean.to_json().contains("\"complete\":true,\"reasons\":[]"));
        assert!(clean.to_text().contains("capture: complete"));
    }

    /// R311y716 (§C G1) — the three PLANE legs that bound nothing, and the
    /// point at which isolation stopped being required.
    ///
    /// R311y715 could not pay these: a capture whose batch will not decompress
    /// is short on the exchange plane AND the payload plane AND the throughput
    /// plane at once, so no fixture trips one alone. The verdict answering with
    /// a SET is what makes them individually bindable -- each leg is asserted
    /// by NAME, and severing any one of them reds this test on that name while
    /// the others still hold.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn a_batch_that_will_not_decompress_names_every_plane_it_shortens() {
        let d = crate::datagram_tests::compressed_session_dissection();
        let exchanges = crate::exchange::exchanges(&d);
        let payloads = crate::payload::payloads(&d);
        let throughput = crate::agg::aggregate(&d);
        let reasons = CaptureReport::of(&d)
            .with_exchanges(&exchanges)
            .with_payloads(&payloads)
            .with_throughput(&throughput)
            .reasons();

        for leg in [
            VerdictReason::ExchangeUnread,
            VerdictReason::PayloadGaps,
            VerdictReason::ThroughputGaps,
        ] {
            assert!(
                reasons.contains(&leg),
                "{} must be named: {reasons:?}",
                leg.name()
            );
        }
        // R311y727 (N19) — AND THE WHOLE LIST, which the containment claims
        // above cannot say. They hold while every other leg fires too, so a
        // guard that widened would pass under them; this is the sentence that
        // says what is NOT in the verdict.
        //
        // AND THE UNIT'S OWN BYTES, which is the change the
        // corrected fixture makes rather than a widened guard. The batch is now
        // lz4 behind a header, as upstream sends it, so no message inside it
        // can even be located: the one record stands for the whole unit and
        // its bytes are unaccounted for, by the same rule an undecodable
        // datagram's are. It used to be a `Frame` whose payload alone was
        // unreadable, which left the unit accounted for.
        assert_eq!(
            reasons,
            alloc::vec![
                VerdictReason::UnaccountedBatchBytes,
                VerdictReason::ThroughputGaps,
                VerdictReason::ExchangeUnread,
                VerdictReason::PayloadGaps,
            ],
            "the undecompressible batch shortens these planes and nothing else"
        );
    }

    /// R311y730 (N22) — A HALTED BATCH, AT EXACTLY ONE, ON EVERY PLANE THAT
    /// COUNTS ONE.
    ///
    /// `halted_batches` and `unparsed_bytes` move TOGETHER -- all three
    /// producers raise them in one `if` -- so relaxing either alone leaves the
    /// other holding the plane unclean, and the sweep asks about the PAIR. This
    /// is the capture that answers it: one FRAME carrying a one-byte record
    /// under a network MID this build cannot decode, which halts the walk with
    /// exactly one byte behind it.
    ///
    /// Measured, and it is why the earlier fixtures could not serve: the
    /// undecompressible-batch capture raises neither counter at all, and a
    /// two-byte unknown record gives `unparsed_bytes` 2.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn a_halted_batch_reaches_every_plane_at_exactly_one() {
        let wire = crate::datagram_tests::frame_carrying(&[0x1F]);
        let mut d = crate::Dissection::new();
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::udp_packet([10, 0, 0, 1], 43210, [10, 0, 0, 2], 7447, &wire),
        );
        let t = crate::agg::aggregate(&d);
        let e = crate::exchange::exchanges(&d);
        let pl = crate::payload::payloads(&d);
        assert_eq!(
            (
                t.gaps().halted_batches,
                t.gaps().unparsed_bytes,
                e.unread().halted_batches,
                e.unread().unparsed_bytes,
                pl.gaps().halted_batches,
                pl.gaps().unparsed_bytes,
            ),
            (1, 1, 1, 1, 1, 1),
            "one halt and one unparsed byte, on all three planes that count them"
        );
        assert_eq!(
            CaptureReport::of(&d)
                .with_throughput(&t)
                .with_exchanges(&e)
                .with_payloads(&pl)
                .reasons(),
            alloc::vec![
                VerdictReason::ThroughputGaps,
                VerdictReason::ExchangeUnread,
                VerdictReason::PayloadGaps,
            ],
            "the halt shortens exactly these three planes"
        );
    }

    /// R311y729 (N20) — EVERY EXCHANGE GAP COUNTER, AT EXACTLY ONE.
    ///
    /// The mutation sweep's predicate layer relaxes `ExchangeGaps::is_clean` by
    /// one per field and requires a test to redden. Three fields survived it:
    /// every fixture in this tree trips them TWO or more at a time -- the
    /// orphan test below feeds a reply AND its close, so `orphan_responses` is
    /// never 1 anywhere -- and a reader that stopped counting the FIRST of each
    /// would have passed the whole suite.
    ///
    /// Each arm is its own dissection, because the counter has to be one and
    /// not one-of-several for the boundary to be pinned.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn each_exchange_gap_counter_is_witnessed_at_exactly_one() {
        use crate::exchange::tests as fx;

        // ORPHAN, alone: the reply without its close. The pair is what makes
        // every other fixture here count two.
        let d = fx::dissect(&[(
            false,
            Some(10),
            fx::response_reply(9, fx::sender_space(0, Some("mid/session")), b"x"),
        )]);
        let ex = crate::exchange::exchanges(&d);
        assert_eq!(
            ex.gaps().orphan_responses,
            1,
            "exactly one, or this arm measures nothing the existing test does not"
        );
        assert_eq!(
            CaptureReport::of(&d).with_exchanges(&ex).reasons(),
            alloc::vec![VerdictReason::ExchangeGaps],
            "and it is the whole of the verdict"
        );

        // UNSTAMPED, alone: one exchange that completes, carrying no clock.
        let d = fx::dissect(&[
            (true, None, fx::request_query(1, fx::sender_space(0, None))),
            (
                false,
                None,
                fx::response_reply(1, fx::sender_space(0, None), b"x"),
            ),
            (false, None, fx::response_final(1)),
        ]);
        let ex = crate::exchange::exchanges(&d);
        assert_eq!(ex.gaps().unstamped, 1, "one exchange, and it has no clock");
        assert_eq!(ex.gaps().orphan_responses, 0, "and nothing is orphaned");
        assert_eq!(
            CaptureReport::of(&d).with_exchanges(&ex).reasons(),
            alloc::vec![VerdictReason::ExchangeGaps],
            "an unstamped exchange is the whole of this verdict"
        );

        // NON-MONOTONIC, alone: one exchange whose reply precedes its request.
        let d = fx::dissect(&[
            (
                true,
                Some(20),
                fx::request_query(1, fx::sender_space(0, None)),
            ),
            (
                false,
                Some(10),
                fx::response_reply(1, fx::sender_space(0, None), b"x"),
            ),
            (false, Some(30), fx::response_final(1)),
        ]);
        let ex = crate::exchange::exchanges(&d);
        assert_eq!(ex.gaps().non_monotonic, 1, "one exchange, and it runs back");
        assert_eq!(ex.gaps().unstamped, 0, "and it is stamped throughout");
        assert_eq!(
            CaptureReport::of(&d).with_exchanges(&ex).reasons(),
            alloc::vec![VerdictReason::ExchangeGaps],
            "a backwards exchange is the whole of this verdict"
        );
    }

    /// R311y716 (§C G1) — a reply whose request this capture never saw.
    ///
    /// The exchange plane's own GAPS leg, distinct from its `unread` above: the
    /// message was read perfectly and there is nothing to attribute it to.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn an_orphan_reply_names_the_exchange_planes_gap() {
        use crate::exchange::tests as fx;

        let d = fx::dissect(&[
            (
                false,
                Some(10),
                fx::response_reply(9, fx::sender_space(0, Some("mid/session")), b"x"),
            ),
            (false, Some(20), fx::response_final(9)),
        ]);
        let exchanges = crate::exchange::exchanges(&d);
        assert_eq!(
            exchanges.gaps().orphan_responses,
            2,
            "the fixture must orphan the reply AND its close"
        );
        let reasons = CaptureReport::of(&d).with_exchanges(&exchanges).reasons();
        assert!(
            reasons.contains(&VerdictReason::ExchangeGaps),
            "a reply attributable to nothing is a row this page does not hold: \
             {reasons:?}"
        );
        // R311y727 (N19) — and it is the ONLY leg here, which is what makes
        // the claim above load-bearing against a widened guard as well as a
        // severed one.
        assert_eq!(
            reasons,
            alloc::vec![VerdictReason::ExchangeGaps],
            "the orphan is the whole of this verdict"
        );
    }

    /// R311y715 (§C G1) — a packet this reader SKIPPED reaches the verdict.
    ///
    /// The first line of `is_complete` and one of the nine that bound nothing.
    /// A skipped packet is traffic the capture holds and the rows do not, which
    /// is the definition every other leg answers to.
    ///
    /// R311y860 NARROWED which skip that is, and the fixture moved with it. The
    /// original was an ARP frame, and ARP is on every Ethernet segment — so the
    /// leg it bound was true of every capture ever taken, which is a leg that
    /// distinguishes nothing. It now holds a TRUNCATED packet: bytes that were
    /// on the wire, were captured short, and are in no row. The property this
    /// test defends is unchanged and is now falsifiable.
    #[test]
    fn a_skipped_packet_makes_the_capture_a_floor() {
        let mut d = crate::Dissection::new();
        // An ethertype that promises IPv4 and five bytes of it: the header this
        // frame declares is longer than the frame, so it is skipped rather than
        // misread, and the bytes it declared are absent.
        let mut short = alloc::vec![0u8; 12];
        short.extend_from_slice(&[0x08, 0x00]);
        short.extend_from_slice(&[0x45, 0, 0, 40, 0]);
        d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &short);
        d.finish();

        assert_eq!(
            d.health().packets_skipped,
            1,
            "the fixture must skip exactly one packet"
        );
        assert_eq!(
            d.skip_census().bytes_absent(),
            1,
            "and it must be the class the verdict reads"
        );
        assert_verdict_rests_on(&d, VerdictLeg::PacketsSkipped);
        assert!(
            !CaptureReport::of(&d).is_complete(),
            "a packet the reader walked past is not in any row"
        );
    }

    /// Which leg of the verdict a §C G1 fixture is allowed to trip.
    #[derive(PartialEq, Eq, Debug)]
    enum VerdictLeg {
        /// The fixture trips no dissection-level leg at all — its shortfall is
        /// on a PLANE, and the plane's own legs are asserted by the caller.
        ///
        /// Gated to match its only constructor: the plane-level fixtures need
        /// the network codecs, and a variant nothing builds is what `-D
        /// dead-code` refuses in the arm a default build never compiles.
        #[cfg(feature = "network-codecs")]
        None,
        PacketsSkipped,
    }

    /// The ISOLATION half of a §C G1 witness: every dissection-level leg of
    /// `is_complete` EXCEPT the named one must be quiet.
    ///
    /// Without this a fixture that trips two legs proves neither — severing the
    /// one under test leaves the other to fail the assertion, and the test
    /// reports a pass that belongs to its neighbour. This is the shape that let
    /// nine legs go unbound in the first place.
    fn assert_verdict_rests_on(d: &crate::Dissection, leg: VerdictLeg) {
        let fh = d.framing_health();
        if leg != VerdictLeg::PacketsSkipped {
            assert_eq!(d.health().packets_skipped, 0, "packets_skipped: {fh:?}");
        }
        assert_eq!(fh.sn_missing, 0, "sn_missing: {fh:?}");
        assert!(!d.drops().any(), "drops: {:?}", d.drops());
        assert_eq!(fh.gaps_forced, 0, "gaps_forced: {fh:?}");
        assert_eq!(fh.desyncs, 0, "desyncs: {fh:?}");
        assert_eq!(fh.ws_desyncs, 0, "ws_desyncs: {fh:?}");
        assert_eq!(
            fh.unaccounted_batch_bytes, 0,
            "unaccounted_batch_bytes: {fh:?}"
        );
        assert_eq!(d.expired_chains(), 0);
        assert_eq!(d.abandoned_chains(), 0);
        assert_eq!(
            d.encrypted_census().flows,
            0,
            "an encrypted flow reaches the verdict on its own leg"
        );
    }

    /// R311y715 (§C G6, [REDACTED-REQ]) — the TOPIC occupancy, in both renderings at
    /// once, and the export half is new here.
    ///
    /// Two defects met at this line. The percentage the text prints was bound
    /// by nothing — `bp / 1000` in place of `bp / 100` left 393 crate tests and
    /// 62 CLI tests green, a figure ten times wrong on the page. And the JSON
    /// row did not carry the share AT ALL, so the reader who has to draw the
    /// occupancy this requirement asks for could not read it: the figure
    /// existed only in the rendering a person looks at.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn a_topics_occupancy_reaches_both_renderings_as_one_figure() {
        use crate::exchange::tests as fx;

        let d = fx::dissect(&[
            (
                true,
                Some(10),
                crate::agg::tests::record_with_body_ext(
                    crate::agg::tests::Carrier::Push,
                    "demo/heavy",
                    &[0u8; 30],
                    crate::agg::tests::BodyExt::None,
                ),
            ),
            (
                true,
                Some(11),
                crate::agg::tests::record_with_body_ext(
                    crate::agg::tests::Carrier::Push,
                    "demo/light",
                    &[0u8; 10],
                    crate::agg::tests::BodyExt::None,
                ),
            ),
        ]);
        let t = crate::agg::aggregate(&d);
        // ANTI-VACUITY: a share of zero is zero under any divisor.
        assert_eq!(t.total_payload_bytes(), 40, "the denominator");
        assert_eq!(t.share_bp("demo/heavy"), Some(7_500));

        let report = CaptureReport::of(&d).with_throughput(&t);
        let text = report.to_text();
        let json = report.to_json();

        assert!(
            text.contains("75.00%") && text.contains("25.00%"),
            "the page states the occupancy as a percentage: {text}"
        );
        let row_of = |key: &str| {
            let at = json
                .find(&alloc::format!("\"keyexpr\":\"{key}\""))
                .expect(key);
            let end = json[at..].find('}').expect("the row closes") + at;
            json[at..end].to_string()
        };
        // Sliced per row, so neither assertion can be satisfied by the other's
        // figure.
        assert!(
            row_of("demo/heavy").contains("\"share_bp\":7500"),
            "and the export states the SAME figure in basis points: {json}"
        );
        assert!(
            row_of("demo/light").contains("\"share_bp\":2500"),
            "for every row and not just the heaviest: {json}"
        );
    }

    /// R311y616 — a filtered report carries what the selector could NOT judge,
    /// and that shortfall reaches the completeness verdict.
    ///
    /// The failure this refuses: a reader narrows a capture to `demo/**`, gets
    /// a total, and never learns that three records carried a keyexpr the
    /// capture never bound. The rows would be right and the total would be a
    /// floor, which is the difference `complete` exists to carry.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn a_filtered_report_says_what_the_selector_could_not_judge() {
        use crate::exchange::tests as fx;

        // Two records: one under a resolvable literal keyexpr, one referencing
        // an alias whose declaration this capture never saw.
        let d = fx::dissect(&[
            (
                true,
                Some(10),
                fx::request_query(1, fx::sender_space(0, Some("demo/known"))),
            ),
            (
                true,
                Some(20),
                fx::request_query(2, fx::sender_space(9, None)),
            ),
        ]);

        let filter = crate::filter::Filter::parse("key == demo/known").expect("compiles");
        let throughput = crate::agg::aggregate_where(&d, &filter);
        assert_eq!(throughput.selection().matched, 1);
        assert_eq!(
            throughput.selection().undecided,
            1,
            "the fixture must actually hold an unjudgeable record"
        );

        let r = CaptureReport::of(&d).with_throughput(&throughput);
        let json = r.to_json();
        assert!(
            json.contains("\"selection\":{\"matched\":1,\"rejected\":0,\"undecided\":1}"),
            "{json}"
        );
        assert!(
            json.contains("\"complete\":false"),
            "an undecided record makes the total a floor: {json}"
        );
        let text = r.to_text();
        assert!(text.starts_with("capture: INCOMPLETE"), "{text}");
        assert!(text.contains("1 UNDECIDED"), "{text}");

        // The control: the same capture unfiltered decides everything, so the
        // selection line is absent from the text and the JSON says so.
        let all = crate::agg::aggregate(&d);
        assert!(all.selection().is_decisive());
        let unfiltered = CaptureReport::of(&d).with_throughput(&all).to_text();
        assert!(
            !unfiltered.contains("selection:"),
            "an unfiltered report must not carry a line that says nothing: {unfiltered}"
        );
    }

    /// R311y644 (§1.1p) — an offset source clock reaches BOTH renderings, and
    /// the field that qualifies the delay axis is present even when it is zero.
    ///
    /// The control is a capture whose stamps precede their arrivals: the text
    /// must say nothing and the JSON must still carry the zero, so a consumer
    /// never has to test for a key's presence to learn the axis is sound.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn an_offset_source_clock_is_named_in_both_renderings() {
        use crate::datagram_tests::{push_stamped, sender_space};
        let seen = 1_700_000_005_000u64;

        let ahead = crate::exchange::tests::dissect(&[(
            true,
            Some(seen),
            push_stamped(sender_space(0, Some("demo/p")), b"x", seen + 500),
        )]);
        let at = crate::agg::aggregate(&ahead);
        let r = CaptureReport::of(&ahead).with_throughput(&at);
        assert!(
            r.to_text().contains("the two clocks are offset"),
            "the text must say the axis cannot be trusted: {}",
            r.to_text()
        );
        assert!(
            r.to_json().contains("\"source_ahead_of_observer\":1"),
            "and the export must carry the count: {}",
            r.to_json()
        );

        let sound = crate::exchange::tests::dissect(&[(
            true,
            Some(seen),
            push_stamped(sender_space(0, Some("demo/p")), b"x", seen - 250),
        )]);
        let st = crate::agg::aggregate(&sound);
        let sr = CaptureReport::of(&sound).with_throughput(&st);
        assert!(
            !sr.to_text().contains("clocks are offset"),
            "a sound capture must not print the warning: {}",
            sr.to_text()
        );
        assert!(
            sr.to_json().contains("\"source_ahead_of_observer\":0"),
            "but must still carry the field: {}",
            sr.to_json()
        );
    }

    /// R311y645 (§4.38) — a record with no offset into the capture is NAMED as
    /// such in both renderings.
    ///
    /// The failure this ends is quieter than a wrong number: the record is in
    /// the rows, its keyexpr resolved and its bytes counted, so every total in
    /// the report is right — and a reader who then goes looking for it in the
    /// file has nowhere to look, because its bytes arrived in pieces at two
    /// unrelated places. Until R311y645 the report said the record was at
    /// offset zero of its unit, which is a place in a packet that never carried
    /// it.
    ///
    /// The control is the SAME record read straight off the wire: the text must
    /// print no such line and the JSON must still carry the zero, so a consumer
    /// never has to test for a key's presence to learn its rows are locatable.
    #[cfg(all(feature = "network-codecs", feature = "reassembly"))]
    #[test]
    fn a_record_with_no_offset_in_the_capture_is_named_in_both_renderings() {
        use crate::datagram_tests::{push, sender_space};
        let record = push(sender_space(0, Some("demo/split")), &[0u8; 8]);

        let joined = crate::datagram_tests::reassembled_record_dissection(&record);
        let jt = crate::agg::aggregate(&joined);
        // ANTI-VACUITY: the chain completed, so the report is describing a
        // record it really did read.
        assert_eq!(jt.records(), 1);
        let r = CaptureReport::of(&joined).with_throughput(&jt);
        assert!(
            r.to_text().contains("cannot be pointed at in the file"),
            "the text must say the rows cannot be located: {}",
            r.to_text()
        );
        assert!(
            r.to_json().contains("\"unlocatable_records\":1"),
            "and the export must carry the count: {}",
            r.to_json()
        );

        let plain = crate::exchange::tests::dissect(&[(true, Some(1), record)]);
        let pt = crate::agg::aggregate(&plain);
        assert_eq!(pt.records(), 1, "the control read the same record");
        let pr = CaptureReport::of(&plain).with_throughput(&pt);
        assert!(
            !pr.to_text().contains("cannot be pointed at"),
            "a capture read off the wire must not print the warning: {}",
            pr.to_text()
        );
        assert!(
            pr.to_json().contains("\"unlocatable_records\":0"),
            "but must still carry the field: {}",
            pr.to_json()
        );
    }

    /// R311y643 (§1.1e) — a capture this build cannot decapsulate SAYS SO, in
    /// both renderings, and names the link type.
    ///
    /// The document is the whole point of the census: a reader holding a serial
    /// or unix-socket capture previously got "0 flows, N packets skipped" and no
    /// way to tell that from a deployment with no traffic in it.
    ///
    /// The control is a clean Ethernet capture, which must print no such line
    /// and carry an empty link-type list — so the line is a decision about this
    /// file and not a banner.
    #[test]
    fn a_capture_under_an_unreadable_link_type_says_so_in_both_renderings() {
        let mut d = crate::Dissection::new();
        for i in 0..3 {
            d.push_packet(250, i, &[0xAA; 20]);
        }
        let r = CaptureReport::of(&d);
        let text = r.to_text();
        // R311y859 — the identity moved into the skip breakdown, which is where
        // every other reason is named and where the health surface reads it
        // from. The PIN follows it rather than being dropped: what it defends is
        // that the text says WHICH link type, and that is as true after the move.
        assert!(
            text.contains("link type(s) not read by this build: 250"),
            "the text must name what it refused: {text}"
        );
        // R311y859 — and the CONSEQUENCE is a second fact, pinned separately.
        // A capture whose link type this build cannot read is not a quiet
        // deployment, and that judgement is the one thing the counters cannot
        // carry.
        assert!(
            text.contains("this capture was not dissected"),
            "the text must say what the refusal cost: {text}"
        );
        let json = r.to_json();
        assert!(
            json.contains("\"unsupported_link_type\":3"),
            "the export must carry the count: {json}"
        );
        assert!(
            json.contains("\"link_types\":[250]"),
            "and the SET behind it: {json}"
        );

        let clean = crate::Dissection::new();
        let cr = CaptureReport::of(&clean);
        assert!(
            !cr.to_text().contains("link type not read"),
            "a capture with no refusal must not print one: {}",
            cr.to_text()
        );
        assert!(
            cr.to_json().contains("\"link_types\":[]"),
            "the field is structural, present and empty: {}",
            cr.to_json()
        );
    }

    /// R311y642 (§1.1t) — the hierarchy reaches BOTH renderings, and it says
    /// something the flat list beside it does not.
    ///
    /// The text leg is the sharper one: the ranking there names `logs`, the
    /// heaviest single key, and the rollup line names `robot/**`, which is
    /// heavier and appears nowhere else in the document. A reader of the text
    /// alone was previously being pointed at the wrong topic.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn the_keyexpr_hierarchy_reaches_both_renderings() {
        use crate::datagram_tests::{push, sender_space};

        let mut records = alloc::vec::Vec::new();
        for key in ["robot/1/pose", "robot/2/pose", "robot/3/pose"] {
            records.push((
                true,
                Some(1u64),
                push(sender_space(0, Some(key)), &[0u8; 10]),
            ));
        }
        records.push((
            true,
            Some(1u64),
            push(sender_space(0, Some("logs")), &[0u8; 25]),
        ));
        let d = crate::exchange::tests::dissect(&records);
        let t = crate::agg::aggregate(&d);
        let r = CaptureReport::of(&d).with_throughput(&t);

        let text = r.to_text();
        assert!(
            text.contains("robot/** (3 keys)"),
            "the rollup line must name the subtree and how many keys it stands for: {text}"
        );
        assert!(
            text.contains("logs"),
            "and the flat ranking must still be there: {text}"
        );

        let json = r.to_json();
        assert!(
            json.contains("\"tree\":"),
            "the hierarchy must reach the export: {json}"
        );
        assert!(
            json.contains("\"prefix\":\"robot\",\"rows\":3,\"messages\":3,\"payload_bytes\":30"),
            "with inclusive totals for the node the text names: {json}"
        );

        // THE CONTROL: a flat key space emits a tree with no shared node, and
        // NO rollup line — so the line above is a decision about this capture
        // and not a banner the renderer always prints.
        let flat = crate::exchange::tests::dissect(&[
            (
                true,
                Some(1u64),
                push(sender_space(0, Some("alpha")), &[0u8; 4]),
            ),
            (
                true,
                Some(1u64),
                push(sender_space(0, Some("beta")), &[0u8; 4]),
            ),
        ]);
        let ft = crate::agg::aggregate(&flat);
        let ftext = CaptureReport::of(&flat).with_throughput(&ft).to_text();
        assert!(
            !ftext.contains("/**"),
            "a flat key space has no subtree to report: {ftext}"
        );
    }

    /// R311y617 — the payload plane reaches the document, and a FINDING leads
    /// with its keyexpr and its offset in both renderings.
    ///
    /// Also pins the distinction the verdict rests on: a contradiction does
    /// NOT make the capture incomplete. The bytes were read perfectly; what is
    /// wrong is the publisher's claim about them.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn a_payload_contradiction_is_a_finding_and_not_an_incompleteness() {
        use crate::payload::tests_support as fx;

        let d = fx::dissect_pushes(&[
            ("app/good", 5, b"{\"ok\":1}".to_vec()),
            ("app/bad", 5, b"nope".to_vec()),
        ]);
        let census = crate::payload::payloads(&d);
        assert_eq!(
            census.contradictions().len(),
            1,
            "the fixture must be short"
        );

        let r = CaptureReport::of(&d).with_payloads(&census);
        assert!(r.is_complete(), "a finding is not a hole: {}", r.to_json());

        let json = r.to_json();
        assert!(json.contains("\"not_as_declared\":1"), "{json}");
        assert!(json.contains("\"app/bad\""), "{json}");
        assert!(
            json.contains("\"gaps\":{\"halted_batches\":0"),
            "structural: {json}"
        );

        let text = r.to_text();
        assert!(
            text.contains("FINDING: app/bad declared application/json"),
            "{text}"
        );
        assert!(text.contains("is not JSON at byte 0"), "{text}");
    }

    /// R311y618 (§1.1q) — ONE selector, THREE planes, and each plane's document
    /// says what that selector could not judge about IT.
    ///
    /// The failure this refuses is the one R311y616 shipped with: a reader
    /// narrowed a report to a topic, the throughput table honestly reported its
    /// undecided count, and the exchange and payload tables beside it silently
    /// answered about the WHOLE capture. Two of the three numbers on the page
    /// were about a different question than the one asked.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn one_selector_narrows_every_plane_of_the_report() {
        use crate::exchange::tests as fx;

        // A capture with an exchange and a payload on each of two topics, plus
        // one record whose alias this capture never bound.
        let d = fx::dissect(&[
            (
                true,
                Some(10),
                fx::request_query(1, fx::sender_space(0, Some("demo/keep"))),
            ),
            (
                false,
                Some(20),
                fx::response_reply(1, fx::sender_space(0, Some("demo/keep")), b"kept"),
            ),
            (false, Some(40), fx::response_final(1)),
            (
                true,
                Some(50),
                fx::request_query(2, fx::sender_space(0, Some("other/drop"))),
            ),
            (
                false,
                Some(55),
                fx::response_reply(2, fx::sender_space(0, Some("other/drop")), b"dropped!"),
            ),
            (false, Some(60), fx::response_final(2)),
            (
                true,
                Some(90),
                fx::request_query(3, fx::sender_space(42, None)),
            ),
        ]);

        let filter = crate::filter::Filter::parse("key == demo/keep").expect("compiles");
        let throughput = crate::agg::aggregate_where(&d, &filter);
        let exchanges = crate::exchange::exchanges_where(&d, &filter);
        let payloads = crate::payload::payloads_where(&d, &filter);

        // The control FIRST: unfiltered, every plane answers about everything.
        let all_throughput = crate::agg::aggregate(&d);
        let all_exchanges = crate::exchange::exchanges(&d);
        let all_payloads = crate::payload::payloads(&d);
        let all = CaptureReport::of(&d)
            .with_throughput(&all_throughput)
            .with_exchanges(&all_exchanges)
            .with_payloads(&all_payloads);
        assert_eq!(all_exchanges.requests(), 3, "the fixture must be wide");
        assert_eq!(all_exchanges.unclosed(), 1);
        // R311y725 (N2) — the unanswered query is a leg of the verdict, and it
        // is named here because nothing else named it. The exchange plane is
        // attached ALONE so the reason cannot be another plane's.
        let exchanges_alone = CaptureReport::of(&d)
            .with_exchanges(&all_exchanges)
            .reasons();
        assert!(
            exchanges_alone.contains(&VerdictReason::ExchangesUnclosed),
            "{exchanges_alone:?}"
        );
        // R311y727 (N19) — the whole list, so this witness also holds the
        // other exchange legs QUIET rather than only naming its own.
        assert_eq!(
            exchanges_alone,
            alloc::vec![
                VerdictReason::ExchangeGaps,
                VerdictReason::ExchangesUnclosed,
            ],
            "MEASURED, not assumed: this fixture also orphans a response, so \
             the plane is short two ways and the pin has to name both"
        );
        assert_eq!(all_payloads.payloads(), 2);
        assert!(all.to_text().contains("other/drop"));

        assert_eq!(exchanges.requests(), 1, "one exchange survived");
        assert_eq!(payloads.payloads(), 1, "one payload survived");
        assert_eq!(
            exchanges.selection().undecided,
            1,
            "the unbound alias is undecidable for the exchange plane too"
        );
        assert_eq!(
            exchanges.unclosed(),
            0,
            "the unclosed exchange was the undecided one, and a suppressed \
             exchange is not reported as a loss of this table"
        );

        let r = CaptureReport::of(&d)
            .with_throughput(&throughput)
            .with_exchanges(&exchanges)
            .with_payloads(&payloads);

        let json = r.to_json();
        // Three selection objects, structurally, one per plane.
        assert_eq!(
            json.matches("\"selection\":").count(),
            3,
            "every plane carries its own selection: {json}"
        );
        assert!(
            json.contains("\"complete\":false"),
            "an undecided exchange makes the page a floor: {json}"
        );
        assert!(
            !json.contains("\"other/drop\""),
            "a rejected topic must not appear in any plane's rows: {json}"
        );

        let text = r.to_text();
        assert!(text.contains("1 exchange(s) matched"), "{text}");
        assert!(text.contains("payloads: 1 judged"), "{text}");
        assert!(
            text.contains("selection: 1 matched, 1 rejected, 0 UNDECIDED"),
            "the payload plane's own line, in records: {text}"
        );
    }

    /// R311y618 — each plane's undecided count reaches the verdict ON ITS OWN.
    ///
    /// The test above cannot see this and a falsification proved it: its
    /// throughput plane is undecided too, so deleting the exchange leg from
    /// [`crate::report::CaptureReport::is_complete`] changed nothing and the suite stayed
    /// green. Here each plane is the ONLY one on the page, so the leg under
    /// test is the only thing that can produce the verdict — the shape §7.14
    /// names, reached by putting one plane on a page rather than by trusting a
    /// page that has three.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn one_undecided_plane_makes_the_page_a_floor_when_it_is_the_only_plane() {
        use crate::exchange::tests as fx;

        // Every record travels under an alias this capture never bound, so a
        // `key` term is undecidable for all of them — and NOTHING else about
        // the capture is short.
        let d = fx::dissect(&[
            (
                true,
                Some(10),
                fx::request_query(1, fx::sender_space(42, None)),
            ),
            (
                false,
                Some(20),
                fx::response_reply(1, fx::sender_space(42, None), b"x"),
            ),
            (false, Some(30), fx::response_final(1)),
        ]);
        let filter = crate::filter::Filter::parse("key == demo/keep").expect("compiles");

        let exchanges = crate::exchange::exchanges_where(&d, &filter);
        assert_eq!(exchanges.selection().undecided, 1);
        assert!(
            exchanges.gaps().is_clean() && exchanges.unread().is_clean(),
            "the selection must be the ONLY shortfall: {:?}",
            exchanges.gaps()
        );
        assert_eq!(exchanges.unclosed(), 0);
        let r = CaptureReport::of(&d).with_exchanges(&exchanges);
        assert!(
            !r.is_complete(),
            "an exchange the selector could not judge is missing from the rows"
        );
        // R311y725 (N2) — named. The assertions above establish that the
        // selection is the plane's ONLY shortfall, so the list is exactly one.
        assert_eq!(
            r.reasons(),
            alloc::vec![VerdictReason::ExchangeUndecided],
            "{}",
            r.to_text()
        );

        let payloads = crate::payload::payloads_where(&d, &filter);
        assert_eq!(payloads.selection().undecided, 1);
        assert!(payloads.gaps().is_clean());
        let r = CaptureReport::of(&d).with_payloads(&payloads);
        assert!(
            !r.is_complete(),
            "a payload the selector could not judge is missing from the census"
        );
        assert_eq!(
            r.reasons(),
            alloc::vec![VerdictReason::PayloadUndecided],
            "{}",
            r.to_text()
        );

        // The control: unfiltered, NOTHING is undecided on either plane — the
        // identity filter has no question it cannot answer. The page is still
        // not complete, and deliberately so: unfiltered, the unbound alias
        // becomes an `unattributed_requests` gap instead. Asserting
        // completeness here would have been asserting the wrong fact, which is
        // what a falsification run surfaced.
        let all_exchanges = crate::exchange::exchanges(&d);
        let all_payloads = crate::payload::payloads(&d);
        assert!(all_exchanges.selection().is_decisive());
        assert!(all_payloads.selection().is_decisive());
        assert_eq!(
            all_exchanges.gaps().unattributed_requests,
            1,
            "unfiltered, the same shortfall is reported as a GAP rather than as \
             an undecided selection"
        );
    }

    /// A latency nobody could measure prints as `unmeasured` and serialises as
    /// `null` — never as `0`, in either rendering. The export half of the
    /// anti-fabrication rule `LatencySamples` exists for.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn an_unmeasured_latency_is_null_in_json_and_named_in_text() {
        use crate::exchange::tests as fx;

        let d = fx::dissect(&[
            (
                true,
                None,
                fx::request_query(2, fx::sender_space(0, Some("q/untimed"))),
            ),
            (false, None, fx::response_final(2)),
        ]);
        let exchanges = crate::exchange::exchanges(&d);
        assert_eq!(exchanges.completed(), 1, "it correlated");

        let r = CaptureReport::of(&d).with_exchanges(&exchanges);
        let json = r.to_json();
        assert!(
            json.contains("\"completion\":{\"count\":0,\"min_ms\":null,\"max_ms\":null,\"mean_ms\":null,\"total_ms\":0,\"min_ns\":null,\"max_ns\":null,\"mean_ns\":null,\"total_ns\":0}"),
            "{json}"
        );
        assert!(
            !json.contains("\"mean_ms\":0"),
            "no fabricated zero: {json}"
        );
        assert!(r.to_text().contains("unmeasured"), "{}", r.to_text());
    }

    /// R311y715 (§C G6) — and its MEASURED counterpart, which is where the
    /// denominator lives.
    ///
    /// A mean is a ratio, and the test above pins only the case where there is
    /// none. The population it was taken over is printed beside it ("over N")
    /// for exactly the reason this workspace states denominators at all — and
    /// nothing bound that N: rendering `l.count() + 1` left all 394 tests
    /// green, so the page could tell a reader a two-sample mean was taken over
    /// three while the JSON beside it said two.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn a_measured_latency_states_the_population_it_was_taken_over() {
        use crate::exchange::tests as fx;

        // Two exchanges, 20ms and 40ms: a mean of 30 over a count of 2, and
        // every figure distinct from every other so no assertion can be
        // satisfied by the wrong one.
        let d = fx::dissect(&[
            (
                true,
                Some(1_000),
                fx::request_query(1, fx::sender_space(0, Some("q/one"))),
            ),
            (false, Some(1_020), fx::response_final(1)),
            (
                true,
                Some(2_000),
                fx::request_query(2, fx::sender_space(0, Some("q/two"))),
            ),
            (false, Some(2_040), fx::response_final(2)),
        ]);
        let exchanges = crate::exchange::exchanges(&d);
        assert_eq!(exchanges.completed(), 2, "both correlated");

        let r = CaptureReport::of(&d).with_exchanges(&exchanges);
        let text = r.to_text();
        let json = r.to_json();
        assert!(
            text.contains("30ms mean over 2 (min 20, max 40)"),
            "the page states the mean WITH the population it is of: {text}"
        );
        assert!(
            json.contains("\"completion\":{\"count\":2,\"min_ms\":20,\"max_ms\":40,\"mean_ms\":30,\"total_ms\":60,\"min_ns\":20000000,\"max_ns\":40000000,\"mean_ns\":30000000,\"total_ns\":60000000}"),
            "and the export states the same figures, each in milliseconds and in nanoseconds: {json}"
        );
    }

    /// R311y668 (§1.2a) — THE COMPOSITION SEAM. `to_json` is exactly its own
    /// body inside one pair of braces, and the body carries neither of them.
    ///
    /// This is what a caller with more keys to add depends on. R311y667's
    /// analyzer added its flow list by popping the rendering's final `}` and
    /// pushing one back, guarded by `ends_with('}')` — correct for this renderer
    /// and not composition: a report that grew a trailing newline would fail the
    /// guard, take the fallback, and silently emit the TWO-DOCUMENT shape that
    /// round existed to remove. The pin makes the seam a contract rather than an
    /// observation, so a `to_json` that later wrapped its body differently fails
    /// HERE instead of downstream in a consumer's parser.
    #[test]
    fn the_json_body_is_exactly_the_document_without_its_braces() {
        let d = crate::Dissection::new();
        let r = CaptureReport::of(&d);

        let mut body = String::new();
        r.json_fields(&mut body);
        assert_eq!(
            r.to_json(),
            alloc::format!("{{{body}}}"),
            "the document must be the body braced once and nothing else"
        );
        // Neither end, and neither a separator: a body that opened or closed an
        // object, or that carried a leading / trailing comma, would compose into
        // malformed JSON at every caller rather than at one.
        assert!(
            !body.starts_with('{') && !body.ends_with('}'),
            "the body must not brace itself: {body}"
        );
        assert!(
            !body.starts_with(',') && !body.ends_with(','),
            "and the caller owns the separator, which is the only arrangement \
             in which appending nothing is also valid: {body}"
        );
    }

    /// R311y869 (§1.1f) — THE INTEREST PLANE, ON A PAGE BY ITSELF.
    ///
    /// `solo_plane_page_lint` demanded this and was right to: a page carrying a
    /// second plane would let the other one produce every line asserted here,
    /// and this plane's whole output could be severed with the suite still
    /// green. So `with_interests` is the ONLY attachment.
    ///
    /// What it pins is the pair of FINDINGS, which is the part of this plane a
    /// listing could not deliver: a declaration nothing was published under,
    /// and traffic no declaration matched. Both renderings, because one fact
    /// rendered in two places is one fact that can drift.
    ///
    /// Gated on the wildcard feature for the reason `interest`'s own tests are:
    /// without a matcher this fixture's `demo/**` is UNDECIDABLE, which is a
    /// different page and is asserted there.
    #[cfg(all(feature = "network-codecs", feature = "filter-wildcards"))]
    #[test]
    fn an_interest_plane_alone_names_both_findings_in_both_renderings() {
        let declare = |ke: &str| {
            let d = wz_session_core::lent_control::LentDeclaration::Subscriber {
                id: 1,
                mapping_id: 0,
                suffix: Some(ke),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .to_vec()
            .expect("the one writer's declaration");
            let mut w = alloc::vec![wz_session_core::wire_const::T_MID_FRAME, 0x00];
            w.extend_from_slice(&d);
            w
        };
        let mut d = crate::Dissection::new();
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::udp_packet(
                [10, 0, 0, 1],
                50000,
                [10, 0, 0, 2],
                7447,
                &declare("nothing/**"),
            ),
        );
        let mut unit = alloc::vec![wz_session_core::wire_const::T_MID_FRAME, 0x00];
        unit.extend_from_slice(&crate::datagram_tests::push(
            crate::datagram_tests::sender_space(0, Some("demo/temp")),
            b"hello",
        ));
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::udp_packet([10, 0, 0, 2], 7447, [10, 0, 0, 1], 50000, &unit),
        );
        // R311y870 — the QUESTION, on the same page: A asks B for its
        // QUERYABLES and B says nothing at all.
        let mut unit = alloc::vec![wz_session_core::wire_const::T_MID_FRAME, 0x00];
        unit.extend_from_slice(
            &wz_session_core::interest_build::build_interest_queryables(
                4,
                true,
                false,
                0,
                Some("svc/**"),
            )
            .expect("the production interest builder")
            .try_as_borrowed()
            .expect("re-borrow")
            .encode_to_vec(),
        );
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            2,
            &crate::datagram_tests::udp_packet([10, 0, 0, 1], 50000, [10, 0, 0, 2], 7447, &unit),
        );

        // THE POPULATION, before anything is asked of it: one declaration read,
        // one request read and one row measured. A capture that carried none of
        // them would satisfy every "the finding is printed" claim below by
        // printing a zero.
        let census = crate::interest::interests(&d);
        let table = crate::agg::aggregate(&d);
        assert_eq!(census.interests().len(), 1, "one declaration was read");
        assert_eq!(census.requests().len(), 1, "and one request");
        assert_eq!(table.rows().len(), 1, "and one keyexpr carried traffic");
        let coverage = census.coverage(&table);

        // Item 268 — `None`: this leg is about the plane's own findings, and
        // attaching a node census would put a zid in every expected line.
        let page = CaptureReport::of(&d).with_interests(&census, &coverage, None);

        let text = page.to_text();
        assert!(
            text.contains("declared interest: 1 (subscriber 1, queryable 0, liveliness 0)"),
            "the plane's own header is missing: {text}"
        );
        assert!(
            text.contains("FINDING: subscriber nothing/** matched NO traffic in this capture"),
            "a declaration nobody published under is THE finding: {text}"
        );
        assert!(
            text.contains("1 keyexpr(s) carried traffic no declaration here matches"),
            "and the mirror finding is the other half: {text}"
        );
        assert!(
            !text.contains("AT MOST"),
            "every declaration here was judged, so neither count is a floor: \
             {text}"
        );

        let json = page.to_json();
        assert!(
            json.contains("\"keyexpr\":\"nothing/**\",\"open\":true,\"covers\":0"),
            "the export carries the same declaration: {json}"
        );
        assert!(
            json.contains("\"silent\":1") && json.contains("\"unclaimed\":1"),
            "and the same two findings: {json}"
        );
        assert!(
            json.contains("\"unclaimed_exact\":true"),
            "stated as exact rather than as a floor: {json}"
        );

        // R311y870 — the QUESTION half in both renderings, and the phrase a
        // reader acts on rather than the flag letters: "queryables under
        // svc/**" is the ask, and a rendering that printed `Q=1 R=1` beside a
        // keyexpr column would make them reassemble it.
        // `keyexprs+queryables` and not `queryables`: every builder in
        // `interest_build` composes `KE | <kinds> | R | N | M`, so a wz-emitted
        // interest ALWAYS carries the K bit. Asserted as it is rather than as
        // it reads more nicely, because the alternative is a test that pins
        // this reader's idea of the message instead of the sender's.
        assert!(
            text.contains(
                "current interest 4 for keyexprs+queryables under svc/** -- \
                 0 answer(s), not closed"
            ),
            "the request line is missing: {text}"
        );
        assert!(
            text.contains(
                "FINDING: interest 4 for keyexprs+queryables under svc/** got \
                 NO answer at all"
            ),
            "and the finding with it: {text}"
        );
        assert!(
            json.contains(
                "\"asker\":\"a\",\"id\":4,\"mode\":\"current\",\"answers\":0,\
                 \"mismatched\":0,\"unjudged_answers\":0,\"answers_in_scope\":0,\
                 \"closed\":false,\"cancelled\":false,\"keyexpr\":\"svc/**\""
            ),
            "the export carries the same request: {json}"
        );
        assert!(
            json.contains(
                "\"unanswered\":1,\"unclosed\":0,\"mismatched\":0,\
                 \"unjudged_answers\":0,\"orphan_answers\":0"
            ),
            "and the same verdict: {json}"
        );
        assert!(
            json.contains("\"solicited_by\":null"),
            "the declaration here was spontaneous, and null says so rather than \
             the field being absent: {json}"
        );
    }

    /// R311y871 (§1.1f) — THE ANSWER THAT WAS NOT AN ANSWER, ON A PAGE BY
    /// ITSELF.
    ///
    /// A peer answers interest 4 -- restricted to `svc/**` -- with a
    /// subscriber for `other/thing`, then closes the dump. Every count on the
    /// page agrees the exchange completed: one answer, dump closed, nothing
    /// unanswered. The finding is that the answer was to a different question,
    /// and before this round no rendering said so.
    ///
    /// BOTH renderings, on this file's own rule, and the same page pins the
    /// CONTROL: `answers` stays 1 while `answers_in_scope` is 0, so a change
    /// that "fixed" this by not counting the reply would fail here rather than
    /// quietly turning a divergence into a silence.
    ///
    /// `with_interests` is the only attachment, per `solo_plane_page_lint`.
    #[cfg(all(feature = "network-codecs", feature = "filter-wildcards"))]
    #[test]
    fn an_answer_to_a_different_question_is_named_in_both_renderings() {
        let framed = |body: alloc::vec::Vec<u8>| {
            let mut w = alloc::vec![wz_session_core::wire_const::T_MID_FRAME, 0x00];
            w.extend_from_slice(&body);
            w
        };
        let mut d = crate::Dissection::new();
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::udp_packet(
                [10, 0, 0, 1],
                50000,
                [10, 0, 0, 2],
                7447,
                &framed(
                    wz_session_core::interest_build::build_interest_subscribers(
                        4,
                        true,
                        false,
                        0,
                        Some("svc/**"),
                    )
                    .expect("the production interest builder")
                    .try_as_borrowed()
                    .expect("re-borrow")
                    .encode_to_vec(),
                ),
            ),
        );
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::udp_packet(
                [10, 0, 0, 2],
                7447,
                [10, 0, 0, 1],
                50000,
                &framed(
                    wz_session_core::lent_control::LentDeclaration::SubscriberReply {
                        interest_id: 4,
                        subscriber_id: 0,
                        keyexpr: "other/thing",
                    }
                    .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                    .to_vec()
                    .expect("the one writer's reply declaration"),
                ),
            ),
        );
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            2,
            &crate::datagram_tests::udp_packet(
                [10, 0, 0, 2],
                7447,
                [10, 0, 0, 1],
                50000,
                &framed(
                    wz_session_core::lent_control::LentDeclaration::FinalReply { interest_id: 4 }
                        .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                        .to_vec()
                        .expect("a final is written"),
                ),
            ),
        );

        // THE POPULATION FIRST: one question, one answer, and the answer read.
        // Without this the assertions below could all be satisfied by a page
        // built over a capture that carried nothing.
        let census = crate::interest::interests(&d);
        assert_eq!(census.requests().len(), 1);
        assert_eq!(census.interests().len(), 1);
        assert_eq!(census.requests()[0].answers, 1);
        let table = crate::agg::aggregate(&d);
        let coverage = census.coverage(&table);

        let page = CaptureReport::of(&d).with_interests(&census, &coverage, None);
        let text = page.to_text();
        assert!(
            text.contains(
                "FINDING: interest 4 for keyexprs+subscribers under svc/** was \
                 answered with 1 declaration(s) it did not ask for"
            ),
            "the finding is missing: {text}"
        );
        assert!(
            text.contains("      subscriber other/thing"),
            "and WHICH declaration it was: {text}"
        );
        // THE CONTROL, on the same page: the exchange otherwise looks served,
        // which is precisely why the finding had to be its own line.
        assert!(
            !text.contains("got NO answer at all"),
            "this peer answered; it answered the wrong question: {text}"
        );
        assert!(
            !text.contains("never closed"),
            "and the dump WAS terminated: {text}"
        );
        assert!(
            !text.contains("could not be judged"),
            "the pattern was decidable, so nothing here is a floor: {text}"
        );

        let json = page.to_json();
        assert!(
            json.contains(
                "\"answers\":1,\"mismatched\":1,\"unjudged_answers\":0,\"answers_in_scope\":0"
            ),
            "the export carries the split rather than the raw count alone: {json}"
        );
        assert!(
            json.contains(
                "\"unanswered\":0,\"unclosed\":0,\"mismatched\":1,\
                 \"unjudged_answers\":0,\"orphan_answers\":0"
            ),
            "and the verdict names the finding beside the two it is not: {json}"
        );
    }

    /// R311y701 (§1.1f) — THE QUIC DECRYPTION PLANE, ON A PAGE BY ITSELF.
    ///
    /// R311y698 attached this plane and gave it two legs of the completeness
    /// verdict, and put neither on a page of its own. `solo_plane_page_lint`
    /// said so on hosted CI and nowhere else, which is exactly the gate's
    /// purpose: a page carrying a second plane produces the verdict from the
    /// other one, and either leg could be severed with every test still green.
    ///
    /// So the ONLY plane here is `with_quic_decryption`, and each leg is moved
    /// on its own: a flow nobody opened, the same flow opened, and a walk that
    /// stopped inside a flow that DID open — the last being the one a
    /// `flows_opened`-only verdict would call whole.
    #[test]
    fn a_quic_decryption_plane_alone_moves_the_verdict_and_both_renderings() {
        // A v1 Initial: a long header is EVIDENCE, so this flow needs no
        // `--quic` declaration and the population below is a measurement.
        let mut initial = alloc::vec![0xC0u8];
        initial.extend_from_slice(&1u32.to_be_bytes());
        initial.push(8);
        initial.extend_from_slice(&[0, 1, 2, 3, 4, 5, 6, 7]);
        initial.push(4);
        initial.extend_from_slice(&[8, 9, 10, 11]);
        initial.extend_from_slice(&[0x00, 0x29, 0x01]);
        initial.extend_from_slice(&[0xAA; 40]);

        let mut d = crate::Dissection::new();
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::udp_packet([10, 0, 0, 1], 50000, [10, 0, 0, 2], 7447, &initial),
        );

        // THE POPULATION, asserted before anything is asked of it. A capture
        // holding no QUIC flow would satisfy every `is_complete` claim below
        // vacuously — the "population of zero is green" shape this workspace
        // has measured more than once.
        assert_eq!(
            d.datagram_flows()
                .iter()
                .filter(|f| f.quic.is_some())
                .count(),
            1,
            "the long header must have established exactly one QUIC flow"
        );
        assert!(
            d.health().packets_skipped == 0 && !d.drops().any(),
            "and NOTHING else about this capture may be short, or the verdict \
             below would be produced by a cause this page is not about"
        );

        // No decryptor ran: the flow's zenoh is not in the totals.
        let bare = CaptureReport::of(&d);
        assert!(!bare.is_complete());
        assert!(
            bare.to_json().contains("\"decrypted\":false"),
            "{}",
            bare.to_json()
        );
        assert!(
            bare.to_text().contains("NOT DECRYPTED"),
            "{}",
            bare.to_text()
        );

        // A decryptor ran and opened nothing — same verdict, different sentence.
        let shut = crate::quic::QuicDecryption {
            flows_offered: 1,
            flows_opened: 0,
            packets: 1,
            packets_opened: 0,
            packets_no_keys: 1,
            packets_refused: 0,
            crypto_bytes: 0,
            stream_bytes: 0,
            datagram_bytes: 0,
            walks_stopped: 0,
            flows_identity_adopted: 0,
            framing: crate::quic::QuicStreamFeed::default(),
        };
        let r = CaptureReport::of(&d).with_quic_decryption(&shut);
        assert!(!r.is_complete(), "a flow offered and not opened is a floor");
        // R311y725 (N2) — BY NAME. `!is_complete()` is satisfied by any leg, so
        // a witness that only asserts it cannot tell its own reason from a
        // neighbour's, which is the state `verdict_reason_lint` measured this
        // enum into: thirteen of twenty-three legs were exercised and none of
        // them named.
        assert_eq!(
            r.reasons(),
            alloc::vec![VerdictReason::QuicFlowsUnopened],
            "the flow's own leg, and no other: {}",
            r.to_text()
        );
        assert!(
            r.to_text().contains("1 had no key for their space"),
            "and the reason a person acts on is the key log, not the capture: {}",
            r.to_text()
        );

        // Opened. THE LEG R311y698 ADDED: before it, this said incomplete.
        let open = crate::quic::QuicDecryption {
            flows_opened: 1,
            packets_opened: 1,
            packets_no_keys: 0,
            crypto_bytes: 41,
            ..shut
        };
        let r = CaptureReport::of(&d).with_quic_decryption(&open);
        assert!(
            r.is_complete(),
            "a flow whose every packet opened IS the rows: {}",
            r.to_text()
        );
        assert!(
            r.to_json().contains("\"decrypted\":true")
                && r.to_json().contains("\"flows_opened\":1"),
            "{}",
            r.to_json()
        );
        assert!(
            r.to_text().contains("1 of 1 packet(s) opened"),
            "{}",
            r.to_text()
        );

        // R311y705 — THE THIRD LEG, and the one this page existed to make
        // gateable: the flow opened, the walk finished, and the application
        // bytes it recovered were never decoded. `open` above carries only
        // `crypto_bytes` -- the TLS handshake inside QUIC, which carries no
        // zenoh -- which is exactly why it is still whole; add ONE application
        // byte and it is not.
        let unread = crate::quic::QuicDecryption {
            stream_bytes: 25,
            ..open
        };
        let r = CaptureReport::of(&d).with_quic_decryption(&unread);
        assert!(
            !r.is_complete(),
            "bytes a decryptor recovered and nothing read are a floor: {}",
            r.to_text()
        );
        assert!(
            r.to_text()
                .contains("25 application byte(s) were recovered and NOT decoded"),
            "and the reader is told in the rendering: {}",
            r.to_text()
        );
        // R311y728 (N18) — AND LITERALLY ONE BYTE, which the paragraph above
        // CLAIMS ("add ONE application byte and it is not") and no arm here
        // did: every one of them recovers 25 or 7. A guard reading `> 1` where
        // `> 0` was meant fires on all of them identically, so the boundary
        // sweep found this leg with nothing holding its threshold -- a reader
        // that quietly stopped reporting the single-byte shortfall would have
        // passed the whole suite.
        let single = crate::quic::QuicDecryption {
            stream_bytes: 1,
            ..open
        };
        let r = CaptureReport::of(&d).with_quic_decryption(&single);
        assert_eq!(
            r.reasons(),
            alloc::vec![VerdictReason::QuicBytesNobodyDecodes],
            "one recovered byte nobody read is a floor, and it is the whole of \
             this verdict: {}",
            r.to_text()
        );

        // The RFC 9221 half reaches the same verdict by the same rule -- zenoh's
        // quic-datagram link puts application bytes there and no reader takes
        // them out either.
        let unread = crate::quic::QuicDecryption {
            datagram_bytes: 7,
            ..open
        };
        assert!(!CaptureReport::of(&d)
            .with_quic_decryption(&unread)
            .is_complete());

        // And the SECOND leg, which `flows_opened` alone cannot carry: the flow
        // opened, and the walk stopped at a frame type this reader does not
        // know, so the stream is short by an unknown amount.
        let stopped = crate::quic::QuicDecryption {
            walks_stopped: 1,
            ..open
        };
        let r = CaptureReport::of(&d).with_quic_decryption(&stopped);
        assert!(
            !r.is_complete(),
            "a walk that stopped mid-packet is a shortfall in the rows even \
             where every flow opened: {}",
            r.to_text()
        );
        assert!(
            r.to_json().contains("\"walks_stopped\":1"),
            "{}",
            r.to_json()
        );
        // R311y725 (N2) — named, and ALONE: `open` opened every flow and
        // decoded every byte it recovered, so the walk is the only shortfall.
        assert_eq!(
            r.reasons(),
            alloc::vec![VerdictReason::QuicWalkStopped],
            "a stopped walk is its own leg: {}",
            r.to_text()
        );
    }

    /// R311y709 (§1.2a) — RECOVERED AGAINST FED, ON THE TWO SHAPES THAT ANSWER
    /// THE REGISTER'S QUESTION.
    ///
    /// The open question was "R311y705 established the value is non-zero for
    /// QUIC by construction; what nobody has measured is whether it is non-zero
    /// anywhere else". So both arms are here and the second is not decoration:
    /// a capture where every recovered byte IS fed is what makes the QUIC number
    /// a difference rather than a property of the counter.
    ///
    /// The QUIC arm pins EXACT numbers because they are this reader's own
    /// arithmetic — the payload length it recovered, and the zero it fed — and
    /// an inequality there would pass on an instrument that counted nothing.
    #[test]
    fn a_quic_flow_feeds_nothing_and_a_zenoh_one_feeds_everything() {
        // A v1 Initial: recognised, counted, and handed to no decoder.
        let mut initial = alloc::vec![0xC0u8];
        initial.extend_from_slice(&1u32.to_be_bytes());
        initial.push(8);
        initial.extend_from_slice(&[0, 1, 2, 3, 4, 5, 6, 7]);
        initial.push(4);
        initial.extend_from_slice(&[8, 9, 10, 11]);
        initial.extend_from_slice(&[0xAA; 40]);

        let mut quic = crate::Dissection::new();
        quic.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::udp_packet([10, 0, 0, 1], 50000, [10, 0, 0, 2], 7447, &initial),
        );
        assert_eq!(
            quic.datagram_flows()
                .iter()
                .filter(|f| f.quic.is_some())
                .count(),
            1,
            "the population: without a QUIC flow the numbers below are about nothing"
        );
        let r = quic.byte_residue();
        assert_eq!(
            r.recovered,
            initial.len() as u64,
            "every byte of the datagram was recovered"
        );
        assert_eq!(
            r.fed, 0,
            "and none of them reached a decoder -- R311y705's finding as a number"
        );
        assert_eq!(r.unfed(), initial.len() as u64);
        assert!(
            CaptureReport::of(&quic)
                .to_text()
                .contains("reached no decoder"),
            "and a person is told: {}",
            CaptureReport::of(&quic).to_text()
        );

        // THE OTHER AXIS. A zenoh datagram on a flow nothing has classified as
        // QUIC goes to the observer whole.
        let mut zenoh = crate::Dissection::new();
        let payload = [0x01u8, 0x05, 0x00, 0x01, 0x02];
        zenoh.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::udp_packet([10, 0, 0, 1], 50000, [10, 0, 0, 2], 7447, &payload),
        );
        assert_eq!(
            zenoh.datagram_flows().len(),
            1,
            "the population on this arm too"
        );
        assert!(
            zenoh.datagram_flows()[0].quic.is_none(),
            "this flow must NOT be QUIC or the two arms are the same test"
        );
        let r = zenoh.byte_residue();
        assert_eq!(r.recovered, payload.len() as u64);
        assert_eq!(
            r.fed,
            payload.len() as u64,
            "a decoder saw all of it, so the difference is zero"
        );
        assert_eq!(r.unfed(), 0);
        assert!(
            !CaptureReport::of(&zenoh)
                .to_text()
                .contains("reached no decoder"),
            "and no sentence is printed: {}",
            CaptureReport::of(&zenoh).to_text()
        );
        assert!(
            CaptureReport::of(&zenoh)
                .to_json()
                .contains("\"residue\":{\"recovered\":5,\"fed\":5,\"unfed\":0}"),
            "the JSON carries the key even at zero -- absent cannot say 'none': {}",
            CaptureReport::of(&zenoh).to_json()
        );
    }

    /// R311y708 (§1.2a) — A VERSION NOTHING HERE CAN CHECK, SAID OUT LOUD IN
    /// BOTH RENDERINGS.
    ///
    /// The two captures differ in FOUR BYTES — the version word — and in nothing
    /// else, which is what makes this a difference rather than a description.
    /// Both axes are asserted because either alone is satisfiable by a wrong
    /// implementation: a reader that printed the caveat unconditionally passes
    /// the v2 arm, and one that never printed it passes the v1 arm.
    ///
    /// The population assertion in the middle is the point of the round. The
    /// alternative this design rejected was DELETING `0x6b33_43cf`, and its cost
    /// is exactly the line that asserts the v2 capture still holds a QUIC flow:
    /// without the entry that count is zero, the datagram goes to the zenoh
    /// decoder, and the caveat is moot because there is nothing left to caveat.
    #[test]
    fn a_version_only_a_document_names_is_said_in_both_renderings() {
        fn capture_at(version: u32) -> crate::Dissection {
            let mut initial = alloc::vec![0xC0u8];
            initial.extend_from_slice(&version.to_be_bytes());
            initial.push(8);
            initial.extend_from_slice(&[0, 1, 2, 3, 4, 5, 6, 7]);
            initial.push(4);
            initial.extend_from_slice(&[8, 9, 10, 11]);
            initial.extend_from_slice(&[0xAA; 40]);

            let mut d = crate::Dissection::new();
            d.push_packet(
                crate::link::LINKTYPE_ETHERNET,
                0,
                &crate::datagram_tests::udp_packet(
                    [10, 0, 0, 1],
                    50000,
                    [10, 0, 0, 2],
                    7447,
                    &initial,
                ),
            );
            d
        }

        let checked = capture_at(0x0000_0001);
        let unchecked = capture_at(0x6b33_43cf);

        // THE POPULATION, on both arms. A capture holding no QUIC flow renders
        // no QUIC line at all, and every `!contains` below would then pass for
        // the wrong reason.
        for (name, d) in [("v1", &checked), ("v2", &unchecked)] {
            let flows: alloc::vec::Vec<_> =
                d.datagram_flows().iter().filter_map(|f| f.quic).collect();
            assert_eq!(
                flows.len(),
                1,
                "{name}: the long header must have established exactly one QUIC flow"
            );
            assert!(
                flows[0].version.is_some(),
                "{name}: and that flow must have settled on a version"
            );
        }

        let (t_unchecked, j_unchecked) = (
            CaptureReport::of(&unchecked).to_text(),
            CaptureReport::of(&unchecked).to_json(),
        );
        assert!(
            t_unchecked.contains(
                "recognised at version(s) 0x6b3343cf, which no implementation in \
                 this build names"
            ),
            "the person-facing rendering must carry the caveat and the word: \
             {t_unchecked}"
        );
        assert!(
            j_unchecked.contains("\"versions_document_only\":[\"0x6b3343cf\"]"),
            "and the machine-facing one must carry the SET, not a flag: {j_unchecked}"
        );

        let (t_checked, j_checked) = (
            CaptureReport::of(&checked).to_text(),
            CaptureReport::of(&checked).to_json(),
        );
        assert!(
            t_checked.contains("QUIC: 1 flow(s)"),
            "the v1 arm must still report its flow: {t_checked}"
        );
        assert!(
            !t_checked.contains("no implementation in this build names"),
            "and must NOT caveat a version quinn-proto names: {t_checked}"
        );
        assert!(
            j_checked.contains("\"versions_document_only\":[]"),
            "the JSON says empty rather than omitting the key -- a consumer must \
             be able to tell 'checked' from 'this build has no such field': \
             {j_checked}"
        );
    }

    /// R311y749 (debt-carry-N6) — EVERY `QuicStreamFeed` FIELD REACHES THE
    /// EXPORT, and a new one cannot be added without deciding.
    ///
    /// MEASURED: six of the seven were emitted and `appends_not_walked` was
    /// not, so the single counter that says a `--fields` listing is SHORT could
    /// not be read by a consumer of this export at all. That is the failure the
    /// emit's own comment argues against one line above it — "25 bytes
    /// recovered" and "25 bytes recovered, read, and yielding nothing" are
    /// different findings — applied to the field it forgot.
    ///
    /// Two mechanisms, because either alone is weak. The exhaustive
    /// destructuring makes a NEW field a COMPILE error rather than a silent
    /// omission (the shape `every_quic_stream_field_is_classified` already uses
    /// one module over). The DISTINCT VALUES make the assertion about the
    /// pairing rather than about presence: a render that emitted the right keys
    /// with each other's values would satisfy a key-only check.
    #[test]
    fn every_quic_stream_feed_field_reaches_the_export() {
        let feed = crate::quic::QuicStreamFeed {
            bytes_fed: 11,
            messages: 22,
            flow_absent: 33,
            streams_refused: 44,
            handshake_offers: 55,
            bytes_undecoded: 66,
            appends_not_walked: 77,
            messages_straddling_offers: 88,
        };
        // The compile-time half: a field added to `QuicStreamFeed` and not
        // named here does not compile, so the author adding it is the one who
        // decides whether the export carries it.
        let crate::quic::QuicStreamFeed {
            bytes_fed,
            messages,
            flow_absent,
            streams_refused,
            handshake_offers,
            bytes_undecoded,
            appends_not_walked,
            messages_straddling_offers,
        } = feed;

        let d = crate::Dissection::default();
        let quic = crate::quic::QuicDecryption {
            framing: feed,
            ..crate::quic::QuicDecryption::default()
        };
        let json = CaptureReport::of(&d).with_quic_decryption(&quic).to_json();

        for (key, value) in [
            ("bytes_fed", bytes_fed),
            ("messages", messages),
            ("flow_absent", flow_absent),
            ("streams_refused", streams_refused),
            ("handshake_offers", handshake_offers),
            ("bytes_undecoded", bytes_undecoded),
            ("appends_not_walked", appends_not_walked),
            ("messages_straddling_offers", messages_straddling_offers),
        ] {
            assert!(
                json.contains(&alloc::format!("\"{key}\":{value}")),
                "the export must carry {key} with ITS OWN value {value}: {json}"
            );
        }
    }

    /// Ethernet + IPv4 carrying an arbitrary protocol number.
    /// Round 2042 (item 359) — A LOSS IS PRINTED BESIDE THE CEILING IT WAS
    /// MEASURED AGAINST, so `0` says which of two things it means.
    ///
    /// # The harm, measured before anything changed
    ///
    /// A probe rendered one capture twice — unbounded, and under the live-tap
    /// preset — and asserted the two documents were IDENTICAL. They were, on
    /// both surfaces. `--bounded`'s own help says the whole point of the flag
    /// is that "no cap exists to bite" is not the same fact as "nothing was
    /// dropped", and the rendering could not tell them apart either.
    ///
    /// `Dissection::limits()` could answer all along and had only test callers
    /// — the same shape Round 2041 found in `any_checksum_invalid` one
    /// accessor over, two rounds running.
    ///
    /// # What item 359 asked for, and what it gets
    ///
    /// It asked to see which cap bites first, and reasoned that needed a
    /// tighter preset. Re-measured: the Rust tests already build
    /// `DissectionLimits` directly, so that half was about the COMMAND LINE
    /// alone. And the question is answerable without inventing numbers nobody
    /// chose — a reader who can see every ceiling beside every loss can tell
    /// which one is closest, and can tell an unbounded run from a bounded one
    /// at a glance.
    #[test]
    fn every_loss_is_printed_beside_the_cap_it_was_measured_against() {
        let read = |limits: crate::DissectionLimits| {
            let mut d = crate::Dissection::with_limits(limits);
            let ip = ipv4_packet(17, [10, 0, 0, 1], [10, 0, 0, 2], &zenoh_udp(4));
            d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &eth(&ip));
            d.finish();
            (dropped_by_limits_text(&d), dropped_by_limits_json(&d))
        };
        let unbounded = read(crate::DissectionLimits::default());
        let bounded = read(crate::DissectionLimits::for_live_tap());
        // ANTI-VACUITY: neither capture lost anything, which is the ordinary
        // case and the one `--bounded` exists to make legible.
        assert!(unbounded.0.contains("0 frame(s)"), "{}", unbounded.0);
        assert!(bounded.0.contains("0 frame(s)"), "{}", bounded.0);
        // AND NOW THE TWO DOCUMENTS DIFFER, which is the probe's finding
        // inverted: the losses are the same and the ceilings are not.
        assert_ne!(
            unbounded.0, bounded.0,
            "an unbounded run and a live-tap run must not read alike"
        );
        assert_ne!(unbounded.1, bounded.1, "nor in the machine rendering");
        // AN UNBOUNDED AXIS IS `none`, NOT A LARGE NUMBER. The two are
        // different facts and telling them apart is what item 359 is about.
        assert!(
            unbounded.0.contains("0 frame(s) of none") && unbounded.0.contains("0 flow(s) of none"),
            "{}",
            unbounded.0
        );
        assert!(
            unbounded.1.contains("\"frames_per_flow\":null"),
            "and `null` rather than an omitted key, so its absence can never \
             be read as `no ceiling`: {}",
            unbounded.1
        );
        // AND THE BOUNDED RUN NAMES THE PRESET'S OWN NUMBERS, so a reader can
        // see which ceiling is nearest without one having to bite.
        assert!(
            bounded.0.contains("0 frame(s) of 10000") && bounded.0.contains("0 flow(s) of 1024"),
            "{}",
            bounded.0
        );
        assert!(
            bounded.1.contains("\"frames_per_flow\":10000")
                && bounded.1.contains("\"max_flows_per_table\":1024"),
            "{}",
            bounded.1
        );
    }

    /// R2630 (open-debt item 745) — THE SCOUTING LOSS REACHES THE SHARED GROUP.
    ///
    /// # The defect
    ///
    /// `DissectionDrops::scouting` has counted the SCOUT and HELLO datagrams a
    /// `frames_per_flow` ceiling evicted since R311y651, and the capture report's
    /// `drops` object renders it. This group — the ONE rendering the census, the
    /// field document, the health object and the command line all embed — named
    /// five counters and not that one, so each of those surfaces reported a
    /// discovery flow the bound had trimmed as a flow that lost nothing.
    ///
    /// # Why the frame count is asserted beside it
    ///
    /// The two lists share one ceiling and keep separate counts on purpose. A
    /// group that folded the scouting loss into `frames` would satisfy a test
    /// that only looked for the number 27.
    #[test]
    fn a_scouting_loss_reaches_the_shared_drop_group() {
        use crate::datagram_tests::{scout_message, udp_packet, SCOUT_GROUP};

        let mut d = crate::Dissection::with_limits(crate::DissectionLimits {
            frames_per_flow: Some(3),
            ..crate::DissectionLimits::default()
        });
        for i in 0..30 {
            let pkt = udp_packet([10, 0, 0, 1], 43210, SCOUT_GROUP, 7446, &scout_message());
            d.push_packet(crate::link::LINKTYPE_ETHERNET, i, &pkt);
        }
        d.finish();

        // The population: the bound bit the scouting list and nothing else.
        assert_eq!(
            (d.drops().scouting, d.drops().frames),
            (27, 0),
            "the fixture must evict scouting datagrams and no transport frame: {:?}",
            d.drops()
        );

        let json = dropped_by_limits_json(&d);
        assert!(
            json.contains("\"frames\":0,") && json.contains("\"scouting\":27,"),
            "a bound that bit the scouting list must say so in the group every \
             document embeds, apart from the frame count: {json}"
        );
        let text = dropped_by_limits_text(&d);
        assert!(
            text.contains("27 scouting datagram(s) of 3"),
            "and in the line a person reads, beside the ceiling it shares: {text}"
        );
    }

    /// Round 2041 (item 356) — AN AXIS WITH NO CORROBORATION IS SAID, on both
    /// surfaces, without touching the completeness verdict.
    ///
    /// # The harm, measured before anything changed
    ///
    /// A probe built this capture and asserted what the two documents said
    /// about it: the nine checksum figures, and not one word naming the shape.
    /// `DissectionHealth::any_checksum_invalid` could have answered and had no
    /// shipping caller at all — R311y884 wrote that down and it was still true.
    ///
    /// # And the shape is this file's own default
    ///
    /// `ipv4_packet` and `eth_ipv4_proto` both write a ZERO header checksum,
    /// which for IPv4 is not "absent" — the field is mandatory and has no
    /// declining form, so zero is simply wrong. Every IPv4 fixture in this file
    /// therefore sits with its whole IP axis in the invalid bucket. Item 356
    /// asked how common the shape is; here it is universal, and until this
    /// round nothing anywhere said so.
    ///
    /// # What is deliberately NOT done
    ///
    /// The verdict enumeration is untouched. `reasons()` judges the transport
    /// axis alone because that is the layer the rows are built from, and an IP
    /// leg there would flip `complete` on every capture through a NAT. This is
    /// a finding printed beside the numbers; the exit code does not move.
    #[test]
    fn an_uncorroborated_layer_is_named_on_both_surfaces() {
        let read = |sum: bool| {
            let mut ip = ipv4_packet(17, [10, 0, 0, 1], [10, 0, 0, 2], &zenoh_udp(4));
            if sum {
                wz_packet_fixtures::fill_ipv4_checksum(&mut ip[..20]);
            }
            let mut d = crate::Dissection::new();
            d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &eth(&ip));
            d.finish();
            d
        };
        let d = read(false);
        let h = d.health();
        assert!(
            h.ip_checksum_invalid > 0 && h.ip_checksum_valid == 0,
            "the fixture must put the IP axis entirely in the invalid bucket: {h:?}"
        );
        assert_eq!(
            h.uncorroborated_layers(),
            alloc::vec!["ip"],
            "the IP axis and only the IP axis: {h:?}"
        );
        let text = health_text(&d);
        let json = health_json(&d);
        assert!(text.contains("ip 0 valid / 1 invalid"), "{text}");
        assert!(
            text.contains("NOT CORROBORATED: ip") && text.contains("rewrote the headers"),
            "the page must name the layer AND where it sends a reader: {text}"
        );
        assert!(
            json.contains("\"uncorroborated_layers\":[\"ip\"]"),
            "and the machine rendering carries the same finding: {json}"
        );
        // THE VERDICT DOES NOT MOVE. This is the half of the round that is a
        // decision rather than a repair: a capture through a rewriting device
        // is not INCOMPLETE, and R311y884's reasoning for judging the transport
        // axis alone stands.
        // THE WHOLE LIST, not a containment claim. `reasons()` is a SET, so
        // "does not contain" stays true while any other leg fires — and the
        // defect this leg is about is a guard that got WIDER, which is exactly
        // what containment cannot see. The pin is empty here: a capture whose
        // only oddity is a rewritten IP header is COMPLETE.
        let report = CaptureReport::of(&d);
        assert_eq!(
            report.reasons(),
            alloc::vec![],
            "an IP-only axis must not take the exit code, and nothing else in \
             this fixture may either"
        );

        // CONTROL: the same frame with a CORRECT header checksum, so the
        // fixture is measuring the axis and not the builder.
        let sound = read(true);
        let sh = sound.health();
        assert!(
            sh.ip_checksum_valid > 0 && sh.ip_checksum_invalid == 0,
            "the control must corroborate its IP axis: {sh:?}"
        );
        assert!(
            sh.uncorroborated_layers().is_empty(),
            "and then nothing is uncorroborated: {sh:?}"
        );
        assert!(
            !health_text(&sound).contains("NOT CORROBORATED"),
            "the line is printed only when it fires -- a reassurance on every \
             ordinary capture is the noise this reader refuses: {}",
            health_text(&sound)
        );
        assert!(
            health_json(&sound).contains("\"uncorroborated_layers\":[]"),
            "but the KEY is always there, so its absence can never be read as \
             `all corroborated`: {}",
            health_json(&sound)
        );

        // ⚠ CHECKSUM OFFLOAD -- the leg the `valid == 0` guard exists for, and
        // the one this test did not have until a surviving mutation said so.
        // A host capturing its own transmit path sees the field before the NIC
        // fills it, so SOME packets are present-and-wrong through no fault of
        // the wire. A rule on `invalid > 0` would call that capture
        // uncorroborated, which is the "true of almost everything" shape this
        // reader's verdict enumeration already refuses.
        let mut mixed = crate::Dissection::new();
        for sum in [false, true] {
            let mut ip = ipv4_packet(17, [10, 0, 0, 1], [10, 0, 0, 2], &zenoh_udp(4));
            if sum {
                wz_packet_fixtures::fill_ipv4_checksum(&mut ip[..20]);
            }
            mixed.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &eth(&ip));
        }
        mixed.finish();
        let mh = mixed.health();
        assert!(
            mh.ip_checksum_invalid > 0 && mh.ip_checksum_valid > 0,
            "the offload fixture must hold BOTH answers: {mh:?}"
        );
        assert!(
            mh.uncorroborated_layers().is_empty(),
            "one verified checksum is corroboration -- this layer is not \
             uncorroborated, it has some wrong packets: {mh:?}"
        );
    }

    fn eth_ipv4_proto(proto: u8, body: &[u8]) -> alloc::vec::Vec<u8> {
        let mut ip = alloc::vec::Vec::new();
        ip.push(0x45);
        ip.push(0);
        ip.extend_from_slice(&((20 + body.len()) as u16).to_be_bytes());
        ip.extend_from_slice(&0u16.to_be_bytes());
        ip.extend_from_slice(&0u16.to_be_bytes());
        ip.push(64);
        ip.push(proto);
        ip.extend_from_slice(&0u16.to_be_bytes());
        ip.extend_from_slice(&[10, 0, 0, 1]);
        ip.extend_from_slice(&[10, 0, 0, 2]);
        ip.extend_from_slice(body);

        let mut eth = alloc::vec![0u8; 12];
        eth.extend_from_slice(&0x0800u16.to_be_bytes());
        eth.extend_from_slice(&ip);
        while eth.len() < 60 {
            eth.push(0);
        }
        eth
    }

    /// Ethernet + IPv6 whose next header is the one asked for.
    fn eth_ipv6_next(next_header: u8) -> alloc::vec::Vec<u8> {
        let mut ip = alloc::vec::Vec::new();
        ip.extend_from_slice(&0x6000_0000u32.to_be_bytes());
        ip.extend_from_slice(&8u16.to_be_bytes());
        ip.push(next_header);
        ip.push(64);
        ip.extend_from_slice(&[0u8; 16]);
        ip.extend_from_slice(&[0u8; 16]);
        ip.extend_from_slice(&[0u8; 8]);

        let mut eth = alloc::vec![0x02u8; 12];
        eth.extend_from_slice(&0x86ddu16.to_be_bytes());
        eth.extend_from_slice(&ip);
        eth
    }

    /// PROBE — every skip this reader COUNTS must reach the surface that claims
    /// to hold every loss counter.
    #[test]
    fn every_skip_reason_the_reader_counts_reaches_the_health_surface() {
        let mut d = crate::Dissection::new();
        let mut arp = alloc::vec![0u8; 12];
        arp.extend_from_slice(&[0x08, 0x06]);
        arp.extend_from_slice(&[0u8; 46]);
        d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &arp);
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            1,
            &eth_ipv4_proto(1, &[0u8; 8]),
        );
        let mut short = alloc::vec![0u8; 12];
        short.extend_from_slice(&[0x08, 0x00]);
        short.extend_from_slice(&[0x45, 0, 0, 40, 0]);
        d.push_packet(crate::link::LINKTYPE_ETHERNET, 2, &short);
        d.push_packet(crate::link::LINKTYPE_ETHERNET, 3, &eth_ipv6_next(50));
        // R311y862 — the fixture grows with the census it is measuring. A
        // rendering leg that only ever sees the reasons that existed when it
        // was written is the shape this test exists to refuse.
        //
        // R311y864 MOVED this leg rather than dropping it, which is the point
        // of a pin: 47 used to be a tunnel with no parser and is now walked, so
        // the packet that stands for "no parser" had to become one that still
        // is — 50, ESP, whose remainder is encrypted. GRE gets its own packet
        // below, under the counter it now reaches.
        //
        // Item 260 MOVED the second leg for the same reason one carrier down.
        // Its ethertype was `0x6558`, which stood for "GRE opened, payload
        // unwalked" and is now WALKED — so the fixture had gone on asserting
        // the shape of the day it was written. `0x8847` (MPLS unicast) is what
        // still stands for it.
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            4,
            &eth_ipv4_proto(50, &[0u8; 8]),
        );
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            5,
            &eth_ipv4_proto(47, &gre(0x0000, 0x8847, &[], &[0u8; 8])),
        );
        d.finish();

        let sk = d.skip_census();
        assert_eq!(
            (
                sk.not_ip,
                sk.not_transport,
                sk.truncated,
                sk.ipv6_extension_chain,
                sk.unwalked_encapsulation,
                sk.gre_payload
            ),
            (1, 1, 1, 1, 1, 1),
            "the fixture must reach six DIFFERENT reasons: {sk:?}"
        );

        // CONTROL: the counters exist and the capture document already carries
        // them, so what the legs below measure is a RENDERING that omits what
        // the reader already knows.
        let json = CaptureReport::of(&d).to_json();
        for key in [
            "not_ip",
            "not_transport",
            "truncated",
            "ipv6_extension_chain",
            "unwalked_encapsulation",
            "gre_payload",
        ] {
            assert!(
                json.contains(&alloc::format!("\"{key}\":1")),
                "the capture document already carries {key}: {json}"
            );
        }

        // The COUNT is asserted beside the NAME. A rendering that printed the
        // nine labels with a total under them would satisfy a name-only leg
        // while telling a reader nothing about which reason fired.
        let health = health_text(&d);
        for label in [
            "1 not IP",
            "1 terminate at the host",
            "1 truncated",
            "1 IPv6 extension chain",
            "1 tunnel not opened",
            "tunnel IP protocol(s) not opened: 50",
            "1 GRE payload not walked",
            "GRE payload ethertype(s) not walked: 0x8847",
            "terminate at the host: 1",
            "reader skipped: 6 packet(s)",
        ] {
            assert!(
                health.contains(label),
                "health text must name `{label}` rather than fold it into one total: {health}"
            );
        }

        let hjson = health_json(&d);
        for key in [
            "\"total\":6",
            "\"not_ip\":1",
            "\"not_transport\":1",
            "\"truncated\":1",
            "\"ipv6_extension_chain\":1",
            "\"unwalked_encapsulation\":1",
            "\"gre_payload\":1",
            "\"encapsulations\":[50]",
            "\"not_transport_protos\":[1]",
            // 0x8847, MPLS unicast. Item 260 moved it off 0x6558 (25944) with
            // the fixture above, because that ethertype is now walked.
            "\"gre_payloads\":[34887]",
        ] {
            assert!(
                hjson.contains(key),
                "the health document must carry {key}: {hjson}"
            );
        }

        // The capture SUMMARY names them too -- the surface an operator reads
        // without asking for `--health`, and the one that used to print a bare
        // total plus a line about link types.
        let text = CaptureReport::of(&d).to_text();
        assert!(
            text.contains("1 truncated")
                && text.contains("1 terminate at the host")
                && text.contains("1 tunnel not opened"),
            "the capture summary must name the reasons it skipped for: {text}"
        );
    }

    /// PROBE — the two classes must reach the VERDICT differently, because they
    /// answer different questions about the same capture.
    ///
    /// An Ethernet segment carries ARP. Every capture taken on one therefore
    /// skips packets, and a verdict that fires on `packets_skipped > 0` calls
    /// every real capture a floor — which is the same as having no verdict, and
    /// it takes the exit code with it. A capture whose packets were TRUNCATED
    /// is the case the verdict exists for: the bytes were on the wire, the
    /// snaplen cut them, and no row holds them.
    #[test]
    fn furniture_and_missing_bytes_are_not_the_same_verdict() {
        let mut arp_only = crate::Dissection::new();
        let mut arp = alloc::vec![0u8; 12];
        arp.extend_from_slice(&[0x08, 0x06]);
        arp.extend_from_slice(&[0u8; 46]);
        arp_only.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &arp);
        arp_only.finish();
        assert_eq!(
            arp_only.skip_census().not_this_protocol(),
            1,
            "the fixture must skip for a furniture reason"
        );
        assert_eq!(arp_only.skip_census().bytes_absent(), 0, "and for no other");
        assert!(
            CaptureReport::of(&arp_only).is_complete(),
            "ARP on a segment is not a shortfall in the rows: {:?}",
            CaptureReport::of(&arp_only).reasons()
        );

        let mut cut = crate::Dissection::new();
        let mut short = alloc::vec![0u8; 12];
        short.extend_from_slice(&[0x08, 0x00]);
        short.extend_from_slice(&[0x45, 0, 0, 40, 0]);
        cut.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &short);
        cut.finish();
        assert_eq!(
            cut.skip_census().bytes_absent(),
            1,
            "the fixture must skip for a bytes-absent reason"
        );
        assert!(
            !CaptureReport::of(&cut).is_complete(),
            "bytes the capture holds and no row does ARE a floor"
        );
        // The WHOLE list, not a containment claim. A `contains` leg holds while
        // every other guard fires too, so it cannot see one that became too
        // wide -- which is the direction this round moved in and therefore the
        // direction the assertion has to watch.
        assert_eq!(
            CaptureReport::of(&cut).reasons(),
            alloc::vec![VerdictReason::PacketsSkipped],
            "the fixture must state exactly this reason: {}",
            CaptureReport::of(&cut).to_text()
        );
    }

    /// Ethernet + IPv4 carrying ONE PIECE of a fragmented UDP datagram.
    fn eth_ipv4_piece(
        ident: u16,
        offset_bytes: u16,
        more: bool,
        body: &[u8],
    ) -> alloc::vec::Vec<u8> {
        let mut ip = alloc::vec::Vec::new();
        ip.push(0x45);
        ip.push(0);
        ip.extend_from_slice(&((20 + body.len()) as u16).to_be_bytes());
        ip.extend_from_slice(&ident.to_be_bytes());
        let flags_and_offset = (offset_bytes / 8) | if more { 0x2000 } else { 0 };
        ip.extend_from_slice(&flags_and_offset.to_be_bytes());
        ip.push(64);
        ip.push(17);
        ip.extend_from_slice(&0u16.to_be_bytes());
        ip.extend_from_slice(&[10, 0, 0, 1]);
        ip.extend_from_slice(&[10, 0, 0, 2]);
        ip.extend_from_slice(body);

        let mut eth = alloc::vec![0u8; 12];
        eth.extend_from_slice(&0x0800u16.to_be_bytes());
        eth.extend_from_slice(&ip);
        eth
    }

    /// R311y860 — a fragment chain that NEVER COMPLETES is a shortfall, and
    /// the verdict says so.
    ///
    /// The counter had no fixture anywhere in this tree, which the mutation
    /// gate found by forgiving it and watching every test pass. It is the
    /// sharpest member of its class: the piece is not furniture and it is not
    /// noise, it is the front of a datagram whose rest this capture does not
    /// hold, and a reader summing the rows would otherwise be told the sum is
    /// the whole capture.
    ///
    /// R311y861 — THE PIN MOVED WITH ITS SUBJECT rather than being deleted.
    /// What this fixture demonstrates is unchanged and is still true; where the
    /// tree answers it moved, from the door's census to the reassembly table,
    /// because the census cannot tell this chain from one that completed a
    /// packet later. The assertion follows it: `held` at the door,
    /// `unfinished_fragment_chains` at the verdict, and `bytes_absent` now
    /// explicitly ZERO — which is the leg that used to carry this case and must
    /// not still be carrying it, or the sibling witness below proves nothing.
    #[test]
    fn a_fragment_chain_that_never_completes_is_a_shortfall() {
        let mut d = crate::Dissection::new();
        let mut udp = alloc::vec::Vec::new();
        udp.extend_from_slice(&7447u16.to_be_bytes());
        udp.extend_from_slice(&7446u16.to_be_bytes());
        udp.extend_from_slice(&64u16.to_be_bytes());
        udp.extend_from_slice(&0u16.to_be_bytes());
        udp.extend_from_slice(&[0u8; 16]);
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &eth_ipv4_piece(0x4242, 0, true, &udp),
        );
        d.finish();

        let sk = d.skip_census();
        assert_eq!(
            sk.ip_fragment_pending, 1,
            "the fixture must leave exactly one piece held: {sk:?}"
        );
        assert_eq!(sk.held(), 1, "a held piece is held, at the door: {sk:?}");
        assert_eq!(
            sk.bytes_absent(),
            0,
            "and the door does not get to call it absent -- it cannot yet know: {sk:?}"
        );
        assert_eq!(sk.not_this_protocol(), 0, "nor is it furniture: {sk:?}");
        assert_eq!(
            d.open_fragment_chains(),
            1,
            "the chain is still half-assembled when the file ends"
        );
        assert_eq!(
            d.unfinished_fragment_chains(),
            1,
            "which is one datagram this capture carried pieces of and no row holds"
        );
        assert_eq!(
            CaptureReport::of(&d).reasons(),
            // Round 2008 (item 245) — the ending with NO remedy. This fixture
            // and the two below used to assert the SAME reason, which is the
            // defect that item names: three fixtures, three endings, one
            // indistinguishable verdict.
            alloc::vec![VerdictReason::FragmentChainsOpenAtEnd],
            "a datagram whose rest never arrived makes the totals a floor, \
             and says which floor: {}",
            CaptureReport::of(&d).to_text()
        );
        // R311y861 — and the DOCUMENT carries the number the verdict fired on.
        // A reader told `unfinished_fragment_chains` and shown no such figure
        // anywhere is the y859 shape: a verdict naming a fact the page omits.
        let text = CaptureReport::of(&d).to_text();
        assert!(
            text.contains("1 IP datagram(s) still half-assembled"),
            "the page must name the chain, not only the verdict: {text}"
        );
    }

    /// R311y861 — THE SIBLING, and the one that was wrong before this round: a
    /// chain that DID complete is not a shortfall.
    ///
    /// The discriminator is a pair, not a single capture. R311y860 placed
    /// `ip_fragment_pending` in `bytes_absent`, and a piece is counted there the
    /// moment it is held — before anything can know whether the rest arrives.
    /// So a datagram split in two and reassembled perfectly left one held piece
    /// at the door, every byte of it decoded into a row, and the verdict called
    /// the capture a floor for it. Measured, not argued: this test failed with
    /// `reasons=[PacketsSkipped]` against the previous build.
    ///
    /// It is the same shape as the ARP finding that round fixed — a leg firing
    /// on traffic that is not missing — in the one place that round introduced
    /// it, which is why the two witnesses sit together.
    #[test]
    fn a_reassembled_datagram_is_not_a_shortfall() {
        // Whole zenoh messages and no padding: a padded datagram leaves bytes
        // no message claims, which is `unaccounted_batch_bytes` -- a real and
        // different shortfall, and one that would make this fixture prove the
        // wrong thing. Measured on the first draft, which used padding.
        let msg = alloc::vec![wz_session_core::wire_const::T_MID_KEEP_ALIVE; 48];
        let mut udp = alloc::vec::Vec::new();
        udp.extend_from_slice(&7447u16.to_be_bytes());
        udp.extend_from_slice(&7446u16.to_be_bytes());
        udp.extend_from_slice(&((8 + msg.len()) as u16).to_be_bytes());
        udp.extend_from_slice(&0u16.to_be_bytes());
        udp.extend_from_slice(&msg);

        // A multiple of 8, as IP requires, and past the UDP header so the first
        // piece cannot be read as a whole datagram on its own.
        let cut = 24usize;
        let mut d = crate::Dissection::new();
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &eth_ipv4_piece(0x4242, 0, true, &udp[..cut]),
        );
        // THE HALF-WAY STATE IS ASSERTED, so the fixture cannot silently stop
        // fragmenting: with one piece in, the capture IS a floor.
        assert_eq!(d.skip_census().held(), 1, "the first piece must be held");
        assert!(
            !CaptureReport::of(&d).is_complete(),
            "and a capture holding it is short until the rest arrives"
        );

        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            1,
            &eth_ipv4_piece(0x4242, cut as u16, false, &udp[cut..]),
        );
        d.finish();

        assert_eq!(d.fragment_stats().completed, 1, "the chain must close");
        assert_eq!(
            d.skip_census().held(),
            1,
            "the piece stays counted at the door -- the census is a tally of \
             what happened, not a running state"
        );
        assert_eq!(
            d.datagram_flows()[0].frames.len(),
            msg.len(),
            "and every byte must reach a row"
        );
        assert_eq!(
            d.unfinished_fragment_chains(),
            0,
            "no chain is unfinished once the rest arrives"
        );
        let r = CaptureReport::of(&d);
        assert!(
            r.is_complete(),
            "a datagram that was reassembled is in the rows: reasons={:?} {}",
            r.reasons(),
            r.to_text()
        );
    }

    /// A datagram of whole zenoh messages, split at `cut`, as two pieces.
    ///
    /// Whole messages and no padding, for the reason
    /// `a_reassembled_datagram_is_not_a_shortfall` states at its own fixture.
    fn two_piece_datagram(ident: u16) -> (alloc::vec::Vec<u8>, alloc::vec::Vec<u8>) {
        let msg = alloc::vec![wz_session_core::wire_const::T_MID_KEEP_ALIVE; 48];
        let mut udp = alloc::vec::Vec::new();
        udp.extend_from_slice(&7447u16.to_be_bytes());
        udp.extend_from_slice(&7446u16.to_be_bytes());
        udp.extend_from_slice(&((8 + msg.len()) as u16).to_be_bytes());
        udp.extend_from_slice(&0u16.to_be_bytes());
        udp.extend_from_slice(&msg);
        let cut = 24usize;
        (
            eth_ipv4_piece(ident, 0, true, &udp[..cut]),
            eth_ipv4_piece(ident, cut as u16, false, &udp[cut..]),
        )
    }

    /// R311y861 — a chain the DEADLINE took reaches the verdict.
    ///
    /// This is R311y860's carry 3, and it was carried as unverified rather than
    /// as absent. It is the sharpest of the three ends because the pieces leave
    /// no trace where a reader would look: the chain is gone from the table, so
    /// `open` is zero, and the census counts it under `held` beside pieces that
    /// completed perfectly. `expired` is the only witness there is, and until
    /// this round nothing read it.
    #[test]
    fn a_chain_the_deadline_took_reaches_the_verdict() {
        let mut d = crate::Dissection::with_limits(crate::DissectionLimits {
            reassembly_window_ms: Some(1_000),
            ..crate::DissectionLimits::default()
        });
        let (lost_head, _lost_tail) = two_piece_datagram(0x4242);
        let (head, tail) = two_piece_datagram(0x5151);

        d.push_packet_at(crate::link::LINKTYPE_ETHERNET, 0, Some(0), &lost_head);
        // The sweep runs on the next PUSH into the table, so the second chain
        // is what advances the clock past the first one's deadline. A packet
        // that is not a fragment would not reach it at all.
        d.push_packet_at(crate::link::LINKTYPE_ETHERNET, 1, Some(5_000), &head);
        d.push_packet_at(crate::link::LINKTYPE_ETHERNET, 2, Some(5_000), &tail);
        d.finish();

        let f = d.fragment_stats();
        assert_eq!(
            f.expired, 1,
            "the first chain must miss its deadline: {f:?}"
        );
        assert_eq!(f.completed, 1, "and the second must complete: {f:?}");
        assert_eq!(
            d.open_fragment_chains(),
            0,
            "nothing is left half-assembled, which is what makes this the \
             end no other counter can see"
        );
        assert_eq!(
            d.unfinished_fragment_chains(),
            1,
            "one datagram was carried and is in no row: {f:?}"
        );
        assert_eq!(
            CaptureReport::of(&d).reasons(),
            // Round 2008 (item 245) — the DEADLINE's ending, whose remedy is a
            // wider window. Distinct from the leg above, which has none.
            alloc::vec![VerdictReason::FragmentChainsExpired],
            "and the verdict says exactly that: {}",
            CaptureReport::of(&d).to_text()
        );
        // The page names the END, which is the actionable half: this one is
        // fixed by widening the window and the eviction below is not.
        let text = CaptureReport::of(&d).to_text();
        assert!(
            text.contains("reassembly_window_ms"),
            "the page must name the knob that would have kept it: {text}"
        );
    }

    /// R311y861 — a chain the CAP dropped reaches the verdict.
    ///
    /// The third end, and the one an operator acts on differently: the deadline
    /// says widen the window, this says raise `max_pending_fragments`. It is
    /// one number at the verdict and three at [`crate::Dissection::fragment_stats`]
    /// for exactly that reason.
    #[test]
    fn a_chain_the_cap_dropped_reaches_the_verdict() {
        let mut d = crate::Dissection::with_limits(crate::DissectionLimits {
            max_pending_fragments: Some(1),
            ..crate::DissectionLimits::default()
        });
        let (evicted_head, _evicted_tail) = two_piece_datagram(0x4242);
        let (head, tail) = two_piece_datagram(0x5151);

        d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &evicted_head);
        d.push_packet(crate::link::LINKTYPE_ETHERNET, 1, &head);
        d.push_packet(crate::link::LINKTYPE_ETHERNET, 2, &tail);
        d.finish();

        let f = d.fragment_stats();
        assert_eq!(f.evicted, 1, "the cap must bite exactly once: {f:?}");
        assert_eq!(f.completed, 1, "and the survivor must complete: {f:?}");
        assert_eq!(d.open_fragment_chains(), 0, "with nothing left open");
        assert_eq!(
            d.unfinished_fragment_chains(),
            1,
            "the evicted chain is a datagram in no row: {f:?}"
        );
        assert_eq!(
            CaptureReport::of(&d).reasons(),
            // Round 2008 (item 245) — the CAP's ending, whose remedy is a
            // higher cap. A different knob from the deadline's, which is why
            // one reason for both was a verdict an operator could not act on.
            alloc::vec![VerdictReason::FragmentChainsEvicted],
            "and the verdict says exactly that -- the WHOLE list, because a \
             containment claim holds while every other leg fires too: {}",
            CaptureReport::of(&d).to_text()
        );
        let text = CaptureReport::of(&d).to_text();
        assert!(
            text.contains("max_pending_fragments"),
            "and the page names THIS knob rather than the deadline's: {text}"
        );
        assert!(
            !text.contains("reassembly_window_ms"),
            "an eviction is not a deadline, and a page that names both sends \
             the operator to the wrong one: {text}"
        );
    }

    /// A bare IPv4 packet (no link header) carrying `body` under `proto`.
    /// R2122 (open-debt item 238) — A GROUP THAT BOTH DOCUMENTS CARRY MUST
    /// CARRY THE SAME KEYS IN BOTH.
    ///
    /// # What item 238 recorded, and what was actually there
    ///
    /// The item says `--health` prints counters the capture report already
    /// prints, and calls that a DECIDED TRADE rather than a mistake — the
    /// alternatives were a flag emitting an odd subset, or a second rendering
    /// of the same facts in `wz-analyze`. Round 2003 re-confirmed it by
    /// READING that sentence, and recorded that the item had no code claim to
    /// probe.
    ///
    /// It had one. Duplication is the trade; the two bundles AGREEING is not
    /// part of it, and nothing measured that. Measured here for the first
    /// time, the `framing` groups had already drifted: the capture report
    /// carried eleven keys and the health document nine, missing
    /// `undefined_mandatory_exts` and `unaccounted_batch_bytes`. Neither name
    /// appears in any pinned key set, so the two counters were visible from
    /// the command line and invisible through the C ABI, which reaches
    /// [`health_json`] and not [`CaptureReport::json_fields`].
    ///
    /// That is the SAME failure `skips_json`'s doc records above — "how the
    /// health surface came to omit all nine in the first place" — recurring in
    /// the group next to it, because R311y859 fixed the instance and not the
    /// class.
    ///
    /// # Why the population is derived
    ///
    /// The groups are not listed here. They are the object-valued keys the two
    /// documents have IN COMMON, computed from the documents themselves, so a
    /// group added to both later arrives already checked and a group that
    /// stops being shared drops out without an edit. A hand list is the thing
    /// that was wrong on the day it was written in R2119's measurement, and a
    /// population of zero fails below rather than reading as agreement.
    #[test]
    fn a_group_both_documents_carry_agrees_in_both() {
        let d = {
            let mut d = crate::Dissection::new();
            let ip = ipv4_packet(17, [10, 0, 0, 1], [10, 0, 0, 2], &zenoh_udp(4));
            d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &eth(&ip));
            d.finish();
            d
        };
        let report = CaptureReport::of(&d).to_json();
        let health = health_json(&d);

        // PRESENCE first, against the declared list. The intersection below is
        // a population that can shrink silently -- rename one document's group
        // and it simply stops being checked -- so what must be shared is
        // asserted separately from what agrees.
        let missing: alloc::vec::Vec<&str> = SHARED_GROUPS
            .iter()
            .copied()
            .filter(|g| object_body(&report, g).is_none() || object_body(&health, g).is_none())
            .collect();
        assert!(
            missing.is_empty(),
            "{missing:?} come from one emitter and must appear in BOTH documents. \
             A group that quietly stops being shared is a group this gate stops \
             watching, which reads as agreement.\nreport: {report}\nhealth: {health}"
        );

        let shared: alloc::vec::Vec<&str> = object_keys(&report)
            .into_iter()
            .filter(|g| object_body(&health, g).is_some())
            .collect();
        assert!(
            !shared.is_empty(),
            "the two documents share no object-valued group at all. That is a \
             dead probe, not agreement: one of the renderings changed shape and \
             this test stopped looking at anything.\nreport: {report}\nhealth: {health}"
        );

        let mut drift: alloc::vec::Vec<alloc::string::String> = alloc::vec::Vec::new();
        for group in &shared {
            let a = crate::doc_revision::key_set(object_body(&report, group).expect("shared"));
            let b = crate::doc_revision::key_set(object_body(&health, group).expect("shared"));
            if a != b {
                let only_report: alloc::vec::Vec<_> = a.iter().filter(|k| !b.contains(k)).collect();
                let only_health: alloc::vec::Vec<_> = b.iter().filter(|k| !a.contains(k)).collect();
                drift.push(alloc::format!(
                    "`{group}` differs: only in the capture report {only_report:?}, \
                     only in the health document {only_health:?}"
                ));
            }
        }
        assert!(
            drift.is_empty(),
            "{} shared group(s) checked and these disagree. Two renderings of one \
             fact must come from ONE emitter, the way `skips_json` and \
             `dropped_by_limits_json` already do — a second `format!` naming the \
             fields it happened to think mattered is how the health surface came \
             to omit nine of them.\n{drift:#?}",
            shared.len()
        );
    }

    /// The immediate keys of `doc` whose value is an OBJECT.
    ///
    /// Top level only, and that is the point: a group is something a reader
    /// addresses by name at the document's own level, not any nested brace.
    fn object_keys(doc: &str) -> alloc::vec::Vec<&str> {
        let mut out = alloc::vec::Vec::new();
        for key in crate::doc_revision::json_keys(doc) {
            if object_body(doc, key).is_some() {
                out.push(key);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The body of the object at top-level key `key`, braces included.
    ///
    /// Brace counting that IGNORES braces inside strings — a keyexpr arrives
    /// from the wire and may contain one, which is the same hazard
    /// `json_keys`' escape handling exists for.
    fn object_body<'a>(doc: &'a str, key: &str) -> Option<&'a str> {
        let needle = alloc::format!("\"{key}\":{{");
        let start = doc.find(&needle)? + needle.len() - 1;
        let b = doc.as_bytes();
        let (mut depth, mut i, mut in_string) = (0usize, start, false);
        while i < b.len() {
            match b[i] {
                b'\\' if in_string => i += 1,
                b'"' => in_string = !in_string,
                b'{' if !in_string => depth += 1,
                b'}' if !in_string => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(&doc[start..=i]);
                    }
                }
                _ => {}
            }
            i += 1;
        }
        None
    }

    fn ipv4_packet(proto: u8, src: [u8; 4], dst: [u8; 4], body: &[u8]) -> alloc::vec::Vec<u8> {
        let mut ip = alloc::vec::Vec::new();
        ip.push(0x45);
        ip.push(0);
        ip.extend_from_slice(&((20 + body.len()) as u16).to_be_bytes());
        ip.extend_from_slice(&0u16.to_be_bytes());
        ip.extend_from_slice(&0u16.to_be_bytes());
        ip.push(64);
        ip.push(proto);
        ip.extend_from_slice(&0u16.to_be_bytes());
        ip.extend_from_slice(&src);
        ip.extend_from_slice(&dst);
        ip.extend_from_slice(body);
        ip
    }

    /// A UDP datagram of whole zenoh KeepAlives, `n` of them.
    fn zenoh_udp(n: usize) -> alloc::vec::Vec<u8> {
        let msg = alloc::vec![wz_session_core::wire_const::T_MID_KEEP_ALIVE; n];
        let mut udp = alloc::vec::Vec::new();
        udp.extend_from_slice(&7447u16.to_be_bytes());
        udp.extend_from_slice(&7446u16.to_be_bytes());
        udp.extend_from_slice(&((8 + msg.len()) as u16).to_be_bytes());
        udp.extend_from_slice(&0u16.to_be_bytes());
        udp.extend_from_slice(&msg);
        udp
    }

    /// A bare IPv4 packet that is ONE PIECE of a fragmented datagram.
    fn ipv4_frag_packet(
        proto: u8,
        src: [u8; 4],
        dst: [u8; 4],
        ident: u16,
        offset_bytes: usize,
        more: bool,
        body: &[u8],
    ) -> alloc::vec::Vec<u8> {
        assert_eq!(
            offset_bytes % 8,
            0,
            "an IP fragment offset is in 8-byte units"
        );
        let mut ip = alloc::vec::Vec::new();
        ip.push(0x45);
        ip.push(0);
        ip.extend_from_slice(&((20 + body.len()) as u16).to_be_bytes());
        ip.extend_from_slice(&ident.to_be_bytes());
        let flags_off = (offset_bytes as u16 / 8) | if more { 0x2000 } else { 0 };
        ip.extend_from_slice(&flags_off.to_be_bytes());
        ip.push(64);
        ip.push(proto);
        ip.extend_from_slice(&0u16.to_be_bytes());
        ip.extend_from_slice(&src);
        ip.extend_from_slice(&dst);
        ip.extend_from_slice(body);
        ip
    }

    /// Ethernet framing around one already-built IP packet.
    fn eth(ip: &[u8]) -> alloc::vec::Vec<u8> {
        let mut frame = alloc::vec![0u8; 12];
        frame.extend_from_slice(&0x0800u16.to_be_bytes());
        frame.extend_from_slice(ip);
        while frame.len() < 60 {
            frame.push(0);
        }
        frame
    }

    /// Feed `packet` to a fresh dissection as TWO fragments of one carrier.
    ///
    /// The carrier's endpoints are `10.0.0.x`, distinct from every inner
    /// address these tests use, so a flow keyed by the wrong header is visible
    /// as a wrong address rather than only as a wrong count.
    fn push_fragmented_carrier(
        d: &mut crate::Dissection,
        proto: u8,
        ident: u16,
        first_index: usize,
        packet: &[u8],
    ) {
        let cut = (packet.len() / 2) / 8 * 8;
        assert!(
            cut > 0 && cut < packet.len(),
            "the split must produce two pieces"
        );
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            first_index,
            &eth(&ipv4_frag_packet(
                proto,
                [10, 0, 0, 1],
                [10, 0, 0, 2],
                ident,
                0,
                true,
                &packet[..cut],
            )),
        );
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            first_index + 1,
            &eth(&ipv4_frag_packet(
                proto,
                [10, 0, 0, 1],
                [10, 0, 0, 2],
                ident,
                cut,
                false,
                &packet[cut..],
            )),
        );
    }

    /// A GRE header with the flags asked for, wrapping `body`.
    fn gre(flags: u16, protocol_type: u16, optional: &[u8], body: &[u8]) -> alloc::vec::Vec<u8> {
        let mut out = alloc::vec::Vec::new();
        out.extend_from_slice(&flags.to_be_bytes());
        out.extend_from_slice(&protocol_type.to_be_bytes());
        out.extend_from_slice(optional);
        out.extend_from_slice(body);
        out
    }

    /// A chain of `carriers` IPIP headers around a zenoh session.
    ///
    /// Each carrier gets its OWN address pair so a walk that stops early is
    /// visible as which carrier it stopped at, not only as a count.
    fn ipip_chain(carriers: u8) -> alloc::vec::Vec<u8> {
        let mut body = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(4));
        for i in 0..carriers {
            body = ipv4_packet(4, [10, 0, i, 1], [10, 0, i, 2], &body);
        }
        eth(&body)
    }

    /// ITEM 256 — A CHAIN DEEPER THAN THE WALK IS NOT AN UNSUPPORTED TUNNEL.
    ///
    /// # The defect
    ///
    /// `MAX_ENCAPSULATION_DEPTH` raised `SkipReason::Encapsulation(4)`, so the
    /// page read `tunnel IP protocol(s) not opened: 4` — MEASURED before this
    /// round, not inferred. Protocol 4 is opened by this build; R311y862 is the
    /// round that opened it. The line told a reader to write a parser that
    /// already exists, which is the exact false sentence R311y863 measured and
    /// item 251 removed, arriving by a second route. Two facts shared one
    /// variant and one number.
    ///
    /// # What the test pins
    ///
    /// Not "the wording changed" — that a fix could satisfy by editing a
    /// string. The two causes must be TOLD APART in the counters, so a
    /// too-deep chain must leave `unwalked_encapsulation` at ZERO while a
    /// genuinely unsupported tunnel still moves it. Both are driven, because a
    /// split that moved everything into the new counter would pass a test that
    /// only checked the new one.
    #[test]
    fn a_chain_deeper_than_the_walk_is_not_reported_as_an_unopened_tunnel() {
        let mut d = crate::Dissection::new();
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &ipip_chain(crate::link::MAX_ENCAPSULATION_DEPTH as u8 + 1),
        );
        d.finish();
        let sk = d.skip_census();
        let text = CaptureReport::of(&d).to_text();
        let json = CaptureReport::of(&d).to_json();

        assert_eq!(
            sk.encapsulation_too_deep, 1,
            "the bound is what stopped this chain: {sk:?}"
        );
        assert_eq!(
            sk.unwalked_encapsulation, 0,
            "and it is NOT a tunnel this build cannot open -- item 256: {sk:?}"
        );
        assert!(
            sk.unwalked_encapsulations.is_empty(),
            "so protocol 4 must not be in the build-a-parser list: {sk:?}"
        );
        assert!(
            !text.contains("tunnel IP protocol(s) not opened"),
            "THE FALSE SENTENCE, back by a second route:\n{text}"
        );
        assert!(
            text.contains("chain(s) deeper than this reader walks (bound 4 carrier(s))"),
            "and the page must say what actually happened:\n{text}"
        );
        // The bytes are still ABSENT -- the split is about attribution, not
        // about pretending a short capture is whole.
        assert_eq!(sk.bytes_absent(), 1, "{sk:?}");
        assert!(text.starts_with("capture: INCOMPLETE"), "{text}");
        assert!(
            json.contains("\"encapsulation_too_deep\":1")
                && json.contains("\"encapsulation_depth_bound\":4")
                && json.contains("\"too_deep_protos\":[4]")
                && json.contains("\"encapsulations\":[]"),
            "the document splits them too, and carries the BOUND -- a consumer \
             told `1 too deep` cannot act without it:\n{json}"
        );

        // CONTROL 1: one carrier fewer is READ, so the bound is what the leg
        // above is about and not some other refusal.
        let mut ok = crate::Dissection::new();
        ok.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &ipip_chain(crate::link::MAX_ENCAPSULATION_DEPTH as u8),
        );
        ok.finish();
        assert_eq!(
            ok.datagram_flows().len(),
            1,
            "a chain AT the bound is read: {:?}",
            ok.skip_census()
        );
        assert_eq!(ok.datagram_flows()[0].frames.len(), 4);

        // CONTROL 2: a tunnel this build genuinely has no parser for STILL
        // reports as one. Without this, moving every encapsulation into the new
        // counter would pass everything above.
        let mut esp = crate::Dissection::new();
        esp.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &eth_ipv4_proto(50, &[0u8; 16]),
        );
        esp.finish();
        let e = esp.skip_census();
        assert_eq!(
            (e.unwalked_encapsulation, e.encapsulation_too_deep),
            (1, 0),
            "ESP has no parser here and must still say so: {e:?}"
        );
        assert!(CaptureReport::of(&esp)
            .to_text()
            .contains("tunnel IP protocol(s) not opened: 50"));
    }

    /// Make `body` arrive as the REASSEMBLED PAYLOAD of a datagram nested
    /// `level` carriers deep, every one of them separately fragmented.
    ///
    /// Item 257 — this is the shape nothing in this tree could build. The
    /// split at each level is delivered by two independent reassemblies one
    /// level out, so the capture holds `2^(level+1)` packets and the table
    /// completes one datagram per level, each of which turns out to be a
    /// fragment of the next. A running identifier keeps the two datagrams at
    /// the same level from sharing a fragment key.
    fn emit_nested_fragmented(
        d: &mut crate::Dissection,
        level: usize,
        body: &[u8],
        index: &mut usize,
        ident: &mut u16,
    ) {
        let cut = (body.len() / 2) / 8 * 8;
        assert!(
            cut > 0 && cut < body.len(),
            "level {level}: {} byte(s) will not split",
            body.len()
        );
        *ident += 1;
        let id = *ident;
        for (offset, more, piece) in [(0usize, true, &body[..cut]), (cut, false, &body[cut..])] {
            let f = ipv4_frag_packet(
                4,
                [172, 20, level as u8, 1],
                [172, 20, level as u8, 2],
                id,
                offset,
                more,
                piece,
            );
            if level == 0 {
                d.push_packet(crate::link::LINKTYPE_ETHERNET, *index, &eth(&f));
                *index += 1;
            } else {
                emit_nested_fragmented(d, level - 1, &f, index, ident);
            }
        }
    }

    /// ITEM 257 — THE SECOND CARRIER BOUND, WHICH HAD NO WITNESS.
    ///
    /// # Two bounds, not one
    ///
    /// `walk_ip_chain` bounds the carriers inside ONE datagram; `push_fragment`
    /// separately bounds how many times a completed datagram turns out to be
    /// another fragment. R311y863 pinned the first and said of the second only
    /// that it "is not the same number". Nothing reached it.
    ///
    /// # How this round found out, rather than deduced it
    ///
    /// Round 2013 changed BOTH bounds to say `EncapsulationTooDeep`, and
    /// falsified each door separately as item 252's round established. The
    /// mutation at `walk_ip_chain` killed three tests. The mutation at
    /// `push_fragment` — putting `Encapsulation` back — SURVIVED THE WHOLE
    /// SUITE. A surviving mutant is a leg nothing asks about, and this is that
    /// leg: reaching it needs five separately-fragmented nested carriers, which
    /// is thirty-two packets and no helper in this file could build.
    ///
    /// The count is asserted at the low end too. Without the `>= 5` leg a
    /// construction that tripped the bound early — one that never actually
    /// nested — would pass, and the whole point is that this bound is reached
    /// by a path the other one cannot reach.
    #[test]
    fn the_reassembly_doors_own_carrier_bound_is_reached_and_reported() {
        // A level-5 fragment: what the fifth reassembly hands back, and one
        // carrier past what `push_fragment` will follow.
        let deepest = ipv4_frag_packet(
            17,
            [192, 168, 0, 1],
            [192, 168, 0, 2],
            0xBEEF,
            0,
            true,
            &zenoh_udp(8),
        );

        let mut d = crate::Dissection::new();
        let (mut index, mut ident) = (0usize, 0u16);
        emit_nested_fragmented(&mut d, 4, &deepest, &mut index, &mut ident);
        d.finish();

        assert!(
            index >= 32,
            "the shape needs every level delivered by two reassemblies: {index}"
        );
        let sk = d.skip_census();
        assert_eq!(
            sk.encapsulation_too_deep, 1,
            "the reassembly door's OWN bound must bite, and say which bound \
             it was: {sk:?}"
        );
        assert_eq!(
            sk.unwalked_encapsulation, 0,
            "item 256 reaches this door too -- protocol 4 is opened here: {sk:?}"
        );
        assert!(
            CaptureReport::of(&d)
                .to_text()
                .contains("chain(s) deeper than this reader walks"),
            "{}",
            CaptureReport::of(&d).to_text()
        );
    }

    /// A GRE carrier with the `C` bit set and a checksum that is either
    /// CORRECT or deliberately wrong.
    ///
    /// The correct one is computed the way the sender would: zero the field,
    /// sum the header and payload, complement. Building it from the same
    /// primitive the reader verifies with would prove nothing, so it is built
    /// from the RFC's definition and the reader is asked whether it agrees.
    fn gre_with_checksum(inner: &[u8], correct: bool) -> alloc::vec::Vec<u8> {
        let zeroed = gre(0x8000, 0x0800, &[0u8; 4], inner);
        let mut sum: u32 = 0;
        let mut i = 0;
        while i + 1 < zeroed.len() {
            sum += u32::from(u16::from_be_bytes([zeroed[i], zeroed[i + 1]]));
            i += 2;
        }
        if i < zeroed.len() {
            sum += u32::from(u16::from_be_bytes([zeroed[i], 0]));
        }
        while (sum >> 16) != 0 {
            sum = (sum & 0xFFFF) + (sum >> 16);
        }
        let field = if correct { !(sum as u16) } else { 0xDEAD };
        let mut opt = alloc::vec::Vec::new();
        opt.extend_from_slice(&field.to_be_bytes());
        opt.extend_from_slice(&0u16.to_be_bytes());
        gre(0x8000, 0x0800, &opt, inner)
    }

    /// ITEM 261 — THE CARRIER'S OWN CHECKSUM IS JUDGED, AND SAID.
    ///
    /// # The defect
    ///
    /// `strip_gre` read the `C` bit only to SIZE the header and stepped over
    /// the two bytes it announced. Every other integrity verdict this crate
    /// reaches is reported — that is what `Checksums` is for — so the
    /// carrier's was the only judgement neither made nor reported as absent.
    ///
    /// MEASURED before changing anything, with a throwaway probe: a GRE header
    /// carrying checksum `0xDEAD` and one carrying `0x0000` produced
    /// `identical page: true` and identical health. Corruption present, page
    /// silent.
    ///
    /// # Why all three states are driven
    ///
    /// `Some(false)` alone would pass for a reader that answered "invalid" to
    /// everything, and this crate's own rule is that an absent verdict and a
    /// failed one are different answers. So: a correct checksum verifies, a
    /// corrupt one does not, and a carrier with the `C` bit CLEAR reports
    /// absent rather than either.
    #[test]
    fn a_gre_carriers_checksum_is_verified_and_reported() {
        let inner = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(4));
        let read = |body: &[u8]| {
            let mut d = crate::Dissection::new();
            d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &eth_ipv4_proto(47, body));
            d.finish();
            let h = d.health();
            (
                (
                    h.tunnel_checksum_valid,
                    h.tunnel_checksum_invalid,
                    h.tunnel_checksum_absent,
                ),
                // `health_text`, not `CaptureReport::to_text` — the checksum
                // triples live on the health document, which is where the
                // other two already are. Asserting on the capture page instead
                // was this test's first draft and it failed for the right
                // reason: that page carries no checksum line at all, so a fix
                // that reported the verdict THERE would have put the carrier's
                // answer somewhere its two siblings are not.
                health_text(&d),
                health_json(&d),
            )
        };

        let good = read(&gre_with_checksum(&inner, true));
        let bad = read(&gre_with_checksum(&inner, false));
        let none = read(&gre(0, 0x0800, &[], &inner));

        assert_eq!(good.0, (1, 0, 0), "a correct carrier checksum verifies");
        assert_eq!(bad.0, (0, 1, 0), "and a corrupt one does NOT -- item 261");
        assert_eq!(
            none.0,
            (0, 0, 1),
            "and a carrier that declared none is ABSENT, which is a third \
             answer and not a failure"
        );

        // The documents must DIFFER, which is the probe's finding inverted.
        assert_ne!(
            good.1, bad.1,
            "a corrupt tunnel and a sound one read alike -- this IS item 261"
        );
        assert_ne!(good.2, bad.2, "and the same in the machine rendering");
        assert!(
            bad.1.contains("tunnel 0 valid / 1 invalid / 0 absent"),
            "and the page says which of the three layers was corrupt:\n{}",
            bad.1
        );
        assert!(good.1.contains("tunnel 1 valid / 0 invalid / 0 absent"));
        assert!(bad.2.contains("\"tunnel_checksum_invalid\":1"), "{}", bad.2);

        // The one-line answer moves too. A verdict on the page that leaves
        // `any_checksum_invalid` false would let a summary contradict the
        // detail below it -- and the summary is what most readers read.
        let mut corrupt = crate::Dissection::new();
        corrupt.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &eth_ipv4_proto(47, &gre_with_checksum(&inner, false)),
        );
        corrupt.finish();
        assert!(corrupt.health().any_checksum_invalid());

        // CONTROL: the corrupt carrier is still WALKED. Reported, never acted
        // on -- a dissector that refused what it can read would leave the
        // reader with less than one that reads it and says so.
        assert_eq!(
            corrupt.datagram_flows().len(),
            1,
            "a bad checksum is not a skip: {:?}",
            corrupt.skip_census()
        );
        assert_eq!(corrupt.datagram_flows()[0].frames.len(), 4);
    }

    /// ITEM 261, THE SECOND DOOR — a FRAGMENTED carrier's checksum is judged
    /// too.
    ///
    /// # Why this exists, stated as what happened rather than as a principle
    ///
    /// Round 2013 established that a fix touching two sites must mutate each
    /// alone, and that a survivor is a finding. Removing the fold at
    /// `transport_from_ip`'s GRE arm SURVIVED the whole suite: the leg above
    /// drives a carrier that arrived whole, and a carrier that arrived in
    /// pieces reaches `step_gre` from the other door entirely.
    ///
    /// That door is not an exotic path. A GRE carrier adds header bytes to a
    /// packet already at the MTU, so a fragmented tunnel is the ORDINARY
    /// shape — which makes an unjudged checksum there the commoner half of
    /// item 261, not the rarer one.
    #[test]
    fn a_fragmented_gre_carriers_checksum_is_judged_at_the_other_door() {
        let inner = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(4));
        let read = |correct: bool| {
            let mut d = crate::Dissection::new();
            push_fragmented_carrier(&mut d, 47, 0x6161, 0, &gre_with_checksum(&inner, correct));
            d.finish();
            let h = d.health();
            (
                h.tunnel_checksum_valid,
                h.tunnel_checksum_invalid,
                d.datagram_flows().len(),
            )
        };

        // The reassembled datagram is the packet the verdict is reported
        // against, so exactly one carrier verdict lands even though two
        // captured packets went in.
        assert_eq!(
            read(true),
            (1, 0, 1),
            "a fragmented carrier with a correct checksum verifies, and still \
             yields its session"
        );
        assert_eq!(
            read(false),
            (0, 1, 1),
            "and a corrupt one is REPORTED rather than silently walked -- the \
             door a whole-packet leg cannot reach"
        );
    }

    /// Ethernet framing with NO padding to 60 bytes.
    ///
    /// Item 262 measures header COST, and the padded [`eth`] would add up to
    /// 46 bytes of zeroes to every inner frame — noise that swamps the very
    /// difference being measured.
    fn eth_exact(ip: &[u8]) -> alloc::vec::Vec<u8> {
        let mut frame = alloc::vec![0u8; 12];
        frame.extend_from_slice(&0x0800u16.to_be_bytes());
        frame.extend_from_slice(ip);
        frame
    }

    /// A chain of `n` carriers of one KIND around `payload`, plus the bytes of
    /// header that chain cost.
    ///
    /// Item 262 — the cost is returned rather than asserted here so the test
    /// below can compare kinds. It is derived (whole packet minus the payload
    /// it wraps), not counted by hand, because a hand-counted header size is
    /// the transcription this workspace keeps paying for.
    fn carrier_chain(kind: &str, n: usize, payload: &[u8]) -> (alloc::vec::Vec<u8>, usize) {
        let mut body = payload.to_vec();
        for i in 0..n {
            let (a, b) = ([10, 0, i as u8, 1], [10, 0, i as u8, 2]);
            body = match kind {
                "ipip" => ipv4_packet(4, a, b, &body),
                // GRE whose payload is an IP packet: four bytes of GRE on top
                // of the IPv4 header carrying it.
                "gre" => ipv4_packet(47, a, b, &gre(0, 0x0800, &[], &body)),
                // GRETAP: the same, plus a whole Ethernet header, because the
                // payload is a FRAME. One carrier by the bound's unit; two
                // headers by any other measure -- which is item 262.
                "gretap" => ipv4_packet(47, a, b, &gre(0, 0x6558, &[], &eth_exact(&body))),
                other => panic!("unknown carrier kind {other}"),
            };
        }
        let cost = body.len() - payload.len();
        (eth_exact(&body), cost)
    }

    /// ITEM 262 — THE BOUND'S UNIT IS A CARRIER, AND THAT IS NOW WRITTEN DOWN.
    ///
    /// # The item
    ///
    /// `MAX_ENCAPSULATION_DEPTH` counts CARRIERS. R311y864 made a GRE carrier
    /// cost one of the four, and R311y864's own carry said so was a choice
    /// nobody had recorded: the bound was written when every carrier was an IP
    /// header, and a GRE carrier's header is not the same size — a GRETAP one
    /// is not even the same SHAPE, since it adds a whole Ethernet header the
    /// bound never sees.
    ///
    /// # What closing it means
    ///
    /// Not changing the unit. A carrier is the right unit for what the bound
    /// protects — the walk's RECURSION, which is per carrier whatever the
    /// header costs — and byte-counting would bound a different thing while
    /// making the limit depend on optional GRE fields a sender controls.
    ///
    /// What was missing is the RECORD, and a record nobody can check is the
    /// same class of nothing. So the asymmetry is measured here: the same four
    /// carriers cost materially different numbers of header bytes, all three
    /// are admitted, and one more of any of them is refused. A round that
    /// changes the unit will fail this test and have to say what it did.
    #[test]
    fn the_depth_bound_counts_carriers_whatever_a_carrier_costs() {
        let inner = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(4));
        let bound = crate::link::MAX_ENCAPSULATION_DEPTH;

        // What ONE carrier of each kind costs, derived from the protocols
        // rather than transcribed from a run: an IPv4 header is 20 bytes
        // (RFC 791, no options); a GRE carrier is that plus GRE's four fixed
        // bytes (RFC 2784 §2.1, no optional fields); a GRETAP carrier is that
        // plus a whole Ethernet header, because its payload is a FRAME.
        const IPV4: usize = 20;
        const GRE_FIXED: usize = 4;
        const ETHERNET: usize = 14;
        let per_carrier = |kind: &str| match kind {
            "ipip" => IPV4,
            "gre" => IPV4 + GRE_FIXED,
            "gretap" => IPV4 + GRE_FIXED + ETHERNET,
            other => panic!("unknown carrier kind {other}"),
        };

        let mut costs: alloc::vec::Vec<(&str, usize)> = alloc::vec::Vec::new();
        for kind in ["ipip", "gre", "gretap"] {
            let (at_bound, cost) = carrier_chain(kind, bound, &inner);
            let mut d = crate::Dissection::new();
            d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &at_bound);
            d.finish();
            assert_eq!(
                d.datagram_flows().len(),
                1,
                "{kind}: {bound} carriers is AT the bound and must read: {:?}",
                d.skip_census()
            );
            assert_eq!(d.datagram_flows()[0].frames.len(), 4, "{kind}");
            assert_eq!(
                d.datagram_flows()[0].carriers().tunnels()[0].hops().len(),
                bound,
                "{kind}: and all {bound} are recorded as carriers"
            );

            let (past, _) = carrier_chain(kind, bound + 1, &inner);
            let mut over = crate::Dissection::new();
            over.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &past);
            over.finish();
            assert_eq!(
                over.skip_census().encapsulation_too_deep,
                1,
                "{kind}: one more is past it, and the unit does not change \
                 with the kind"
            );
            costs.push((kind, cost));
        }

        // THE ASYMMETRY, as numbers rather than as a sentence. Equal counts,
        // unequal costs -- precisely the choice item 262 says nobody wrote
        // down. Each expectation is `bound × what that carrier's headers are`,
        // so this reads as an arithmetic a reader can check against the RFCs
        // rather than as three figures somebody once observed.
        let expected: alloc::vec::Vec<(&str, usize)> = ["ipip", "gre", "gretap"]
            .into_iter()
            .map(|k| (k, bound * per_carrier(k)))
            .collect();
        assert_eq!(
            costs, expected,
            "the same {bound} carriers cost different header bytes by kind, \
             and the bound spends one of its four on each regardless"
        );
        // Stated as an ordering too, because the equality above would still
        // hold if every kind were changed to the same shape -- and the whole
        // record is that they are NOT the same shape.
        assert!(
            costs[0].1 < costs[1].1 && costs[1].1 < costs[2].1,
            "{costs:?}"
        );
    }

    /// ITEM 268 — A DECLARATION NAMES THE ZID THAT MADE IT.
    ///
    /// # The item
    ///
    /// A declaration knows the flow it went past on and the DIRECTION that
    /// made it; the node plane knows which zid owns each direction of a flow
    /// it has a link for. "zid a1a1a1a1 subscribes to `robot/**`" was one
    /// lookup away and R311y869 did not make it — on the stated ground that
    /// the attribution is sound only where a link exists, and the honest arm
    /// for everything else needs a fixture of its own.
    ///
    /// # All three arms, because the third is the one that was owed a fixture
    ///
    /// A flow WITH a handshake names its declarer. A flow WITHOUT one does not
    /// — a tap started mid-session has no Init to read — and the declaration
    /// must still be reported, unprefixed, rather than dropped or labelled
    /// with a placeholder. And a report with no node plane attached behaves
    /// like the second, because the two are the same to a reader: what tells
    /// them apart is the node plane's own header.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn an_interest_names_the_zid_that_declared_it() {
        use crate::datagram_tests::{tcp_packet, tcp_packet_reverse};
        use crate::node::tests::framed_init;

        let declare = {
            let wire =
                // ⚠ A LITERAL keyexpr, not `robot/**`. Round 2016 used a
                // wildcard, and without `filter-wildcards` the matcher cannot
                // evaluate one: the declaration lands in `undecidable`, which
                // the page renders as a COUNT and not as a row, so no line
                // names any declarer and this test failed on hosted Layer C1bt
                // while every default-feature build passed. The item is about
                // naming the declarer; the wildcard was carrying a feature
                // dependency that had nothing to do with it.
                wz_session_core::lent_control::LentDeclaration::Subscriber { id: 7, mapping_id: 0, suffix: Some("robot/arm") }.written_as(wz_session_core::policy::DeclareQosExt::Stamped).to_vec().expect("the one writer's declaration")
                    ;
            // One length-prefixed transport frame carrying it, which is what a
            // declaration looks like on a stream link.
            let mut unit = alloc::vec![
                wz_session_core::wire_const::T_MID_FRAME
                    | wz_session_core::wire_const::FLAG_T_FRAME_R,
                0x00,
            ];
            unit.extend_from_slice(&wire);
            let mut out = (unit.len() as u16).to_le_bytes().to_vec();
            out.extend_from_slice(&unit);
            out
        };

        // ARM 1 -- the handshake is in the capture, so A has a name.
        let mut named = crate::Dissection::new();
        let mut seq = 1000u32;
        named.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &tcp_packet(seq, &framed_init(&[0xA1; 4])),
        );
        seq += framed_init(&[0xA1; 4]).len() as u32;
        named.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            1,
            &tcp_packet_reverse(2000, &framed_init(&[0xB2; 4])),
        );
        named.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            2,
            &tcp_packet(seq, &declare),
        );
        named.finish();

        // ARM 2 -- the same declaration on a flow whose handshake went past
        // before the tap started.
        let mut anonymous = crate::Dissection::new();
        anonymous.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &tcp_packet(1000, &declare),
        );
        anonymous.finish();

        let page = |d: &crate::Dissection, with_nodes: bool| {
            let census = crate::interest::interests(d);
            let table = crate::agg::aggregate(d);
            let coverage = census.coverage(&table);
            let nodes = crate::node::nodes(d);
            assert_eq!(
                census.interests().len(),
                1,
                "the declaration must be READ before anything is asked about \
                 naming it: {:?}",
                d.skip_census()
            );
            let r = CaptureReport::of(d).with_interests(
                &census,
                &coverage,
                with_nodes.then_some(&nodes),
            );
            (r.to_text(), r.to_json())
        };

        let (text, json) = page(&named, true);
        assert!(
            text.contains("a1a1a1a1 subscriber robot/arm"),
            "the declarer must be NAMED on the page -- this IS item 268:\n{text}"
        );
        assert!(
            json.contains("\"declarer_zid\":\"a1a1a1a1\""),
            "and in the machine rendering:\n{json}"
        );
        // The OTHER end's zid must not be the answer. `declarer` is a
        // direction, and reading the wrong one is the failure that would look
        // like a working join on a fixture with one node.
        assert!(!text.contains("b2b2b2b2 subscriber"), "{text}");

        // ARM 2 -- reported, unprefixed, and NOT dropped.
        let (anon_text, anon_json) = page(&anonymous, true);
        assert!(
            anon_text.contains("subscriber robot/arm"),
            "a declaration whose declarer cannot be named is still a \
             declaration:\n{anon_text}"
        );
        assert!(
            anon_json.contains("\"declarer_zid\":null"),
            "NULL, not an empty string -- an empty string is a zid:\n{anon_json}"
        );

        // ARM 3 -- no node plane attached reads like arm 2.
        let (bare_text, bare_json) = page(&named, false);
        assert!(bare_text.contains("subscriber robot/arm"), "{bare_text}");
        assert!(!bare_text.contains("a1a1a1a1 subscriber"), "{bare_text}");
        assert!(bare_json.contains("\"declarer_zid\":null"), "{bare_json}");
    }

    /// THE REPORT NAMES A NODE THE WAY ZENOHD LOGS IT, in the node
    /// plane, the link list and the declarer prefix, in text and in JSON.
    ///
    /// `hex_zid` (now `zid_text`) wrote each wire byte in turn; zenoh prints the
    /// little-endian id read as a `u128`. The fixtures above use `a1a1a1a1` and
    /// `b2b2b2b2`, which read the same reversed, so nothing could tell. The two
    /// zids here are `01 02 03 04` (zenoh: `4030201`, the leading zero nibble
    /// dropped) and `b1 b2 b3 b4` (zenoh: `b4b3b2b1`), so the order and the
    /// leading-zero rule are each visible in every rendering asked.
    ///
    /// Every rendering is judged for the wire spelling being ABSENT as well as
    /// the new one present, because six call sites shared one renderer and a
    /// fix to only some of them would leave the rest naming a node the old way.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn a_report_names_a_node_by_the_spelling_zenoh_prints() {
        use crate::datagram_tests::{tcp_packet, tcp_packet_reverse};
        use crate::node::tests::framed_init;

        let declare = {
            let wire = wz_session_core::lent_control::LentDeclaration::Subscriber {
                id: 7,
                mapping_id: 0,
                suffix: Some("robot/arm"),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .to_vec()
            .expect("the one writer's declaration");
            let mut unit = alloc::vec![
                wz_session_core::wire_const::T_MID_FRAME
                    | wz_session_core::wire_const::FLAG_T_FRAME_R,
                0x00,
            ];
            unit.extend_from_slice(&wire);
            let mut out = (unit.len() as u16).to_le_bytes().to_vec();
            out.extend_from_slice(&unit);
            out
        };
        let (zid_a, zid_b) = ([0x01u8, 0x02, 0x03, 0x04], [0xB1u8, 0xB2, 0xB3, 0xB4]);
        let mut d = crate::Dissection::new();
        let mut seq = 1000u32;
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &tcp_packet(seq, &framed_init(&zid_a)),
        );
        seq += framed_init(&zid_a).len() as u32;
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            1,
            &tcp_packet_reverse(2000, &framed_init(&zid_b)),
        );
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            2,
            &tcp_packet(seq, &declare),
        );
        d.finish();

        let census = crate::interest::interests(&d);
        let table = crate::agg::aggregate(&d);
        let coverage = census.coverage(&table);
        let nodes = crate::node::nodes(&d);
        assert_eq!(nodes.nodes().len(), 2, "both ends named themselves");
        assert_eq!(
            nodes.links().len(),
            1,
            "and the handshake both ways is a link"
        );

        let report = CaptureReport::of(&d).with_nodes(&nodes).with_interests(
            &census,
            &coverage,
            Some(&nodes),
        );
        let (text, json) = (report.to_text(), report.to_json());

        for (what, rendering) in [("text", &text), ("json", &json)] {
            assert!(
                rendering.contains("4030201") && rendering.contains("b4b3b2b1"),
                "the {what} report must name both nodes in zenoh's spelling:\n{rendering}"
            );
            assert!(
                !rendering.contains("01020304") && !rendering.contains("b1b2b3b4"),
                "the {what} report must not print the wire order anywhere:\n{rendering}"
            );
        }
        assert!(
            text.contains("4030201 subscriber robot/arm"),
            "the declarer prefix is a third caller of the renderer:\n{text}"
        );
        assert!(
            text.contains("link 4030201 <-> b4b3b2b1"),
            "and so is the link line:\n{text}"
        );
        assert!(
            json.contains("\"a\":\"4030201\",\"b\":\"b4b3b2b1\""),
            "and the JSON link pair:\n{json}"
        );
        assert!(
            json.contains("\"declarer_zid\":\"4030201\""),
            "and the JSON declarer:\n{json}"
        );
    }

    /// One `T_MID_FRAME` carrying a subscriber declaration, for a datagram
    /// link.
    #[cfg(feature = "network-codecs")]
    fn framed_declare(id: u64, key: &str) -> alloc::vec::Vec<u8> {
        let wire = wz_session_core::lent_control::LentDeclaration::Subscriber {
            id,
            mapping_id: 0,
            suffix: Some(key),
        }
        .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
        .to_vec()
        .expect("the one writer's declaration");
        let mut unit = alloc::vec![wz_session_core::wire_const::T_MID_FRAME, 0x00];
        unit.extend_from_slice(&wire);
        unit
    }

    /// ITEM 269 — TWO SESSIONS' ROWS ARE NOT ONE ROW.
    ///
    /// # The defect, measured
    ///
    /// A declaration id lives in ONE session's entity space, so two sessions'
    /// id 1 are unrelated. The text rendering printed neither the id nor the
    /// flow, so a capture holding two deployments with the same silent
    /// subscriber rendered:
    ///
    /// ```text
    ///     FINDING: subscriber robot/** matched NO traffic in this capture
    ///     FINDING: subscriber robot/** matched NO traffic in this capture
    /// ```
    ///
    /// An operator reading that sees one problem printed twice. There are two,
    /// at different sites, and the `flow` field that says so was in the JSON.
    ///
    /// # Why this is a GATE and not an assertion about one line
    ///
    /// R311y871 measured this and declined it, because the text rendering
    /// named a flow NOWHERE and fixing one line would settle a document-wide
    /// convention by accident. So the assertion is over the WHOLE page: in a
    /// capture whose two flows carry identical per-flow content, no rendered
    /// line may repeat. A future plane that prints per-flow rows flat fails
    /// here, which is what makes this a convention rather than a patch.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn no_line_of_the_page_stands_for_two_different_flows() {
        let mut d = crate::Dissection::new();
        // TWO deployments, identical in everything a flat rendering prints:
        // same declaration id, same keyexpr, same silence.
        for (i, (src, sport, dst)) in [
            ([10, 0, 0, 1], 50000u16, [10, 0, 0, 2]),
            ([10, 0, 0, 3], 50001, [10, 0, 0, 4]),
        ]
        .into_iter()
        .enumerate()
        {
            d.push_packet(
                crate::link::LINKTYPE_ETHERNET,
                i,
                &crate::datagram_tests::udp_packet(
                    src,
                    sport,
                    dst,
                    7447,
                    // ⚠ LITERAL, for the reason item 268's leg above states:
                    // a wildcard is `undecidable` without `filter-wildcards`,
                    // the page then renders a COUNT instead of rows, and this
                    // gate would pass with nothing to repeat — a
                    // population-of-zero green wearing its own words.
                    &framed_declare(1, "robot/arm"),
                ),
            );
        }
        d.finish();

        // THE POPULATION, before anything is asked of the page: two flows and
        // two declarations. A capture that produced one of either would satisfy
        // "no line repeats" by having nothing to repeat.
        let census = crate::interest::interests(&d);
        assert_eq!(d.datagram_flows().len(), 2, "two flows");
        assert_eq!(census.interests().len(), 2, "and two declarations");

        let table = crate::agg::aggregate(&d);
        let coverage = census.coverage(&table);
        let text = CaptureReport::of(&d)
            .with_interests(&census, &coverage, None)
            .to_text();

        let mut seen: alloc::vec::Vec<&str> = alloc::vec::Vec::new();
        let mut repeated: alloc::vec::Vec<&str> = alloc::vec::Vec::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            if seen.contains(&line) {
                repeated.push(line);
            }
            seen.push(line);
        }
        assert!(
            repeated.is_empty(),
            "these line(s) stand for two different flows and cannot be told \
             apart -- item 269: {repeated:?}\n---- page ----\n{text}"
        );

        // NAMED, not merely different. A fix that appended a counter would
        // satisfy the sweep above and tell a reader nothing.
        assert!(
            text.contains("[10.0.0.1:50000 <-> 10.0.0.2:7447]")
                && text.contains("[10.0.0.3:50001 <-> 10.0.0.4:7447]"),
            "each row must name the flow it belongs to:\n{text}"
        );
    }

    /// The text report names an IPv6 flow's endpoints in RFC 5952
    /// text.
    ///
    /// `flow_text` reaches the address through `Endpoint::addr_text`, so the
    /// page moved when `ip_text` did and nothing in this file changed. A witness
    /// in only the crate's link module would be a claim about a helper rather
    /// than about the page, which is the argument the analyzer's twin of this
    /// test makes one crate over.
    ///
    /// The SURROUNDING form is graded too, because it is what keeps the
    /// spelling readable. RFC 5952 section 6 recommends brackets around an IPv6
    /// address that is followed by a port: a compressed address and its port
    /// written bare (`fe80::1:7447`) is a valid address of its own, one group
    /// longer, so a reader cannot split it. This page used to write `addr:port`
    /// bare and named that a residual of the spelling; each end is now
    /// `Endpoint::hostport_text`, so the whole line is asserted, brackets
    /// included, and the bare form is asserted absent.
    ///
    /// The IPv4 flow beside it is the negative arm, and its whole line is
    /// asserted: the dotted quad is the arm a repair that spelled every address
    /// through `Ipv6Addr` would break, and the arm that would pick up brackets
    /// if they were written for every kind instead of for IPv6.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn the_text_report_names_an_ipv6_flow_in_rfc_5952_text() {
        let mut d = crate::Dissection::new();
        // `2001:db8:0:0:1:0:0:1` is a TIE between two runs of two, so the FIRST
        // compresses; `fe80::1` has a single run. The declaration is a LITERAL
        // keyexpr for the reason item 268's leg gives.
        let v6_a = [
            0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0x01, 0, 0, 0, 0, 0, 0x01,
        ];
        let v6_b = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01];
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::udp_packet_v6(
                v6_a,
                50000,
                v6_b,
                7447,
                &framed_declare(1, "robot/arm"),
            ),
        );
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::udp_packet(
                [10, 0, 0, 3],
                50001,
                [10, 0, 0, 4],
                7447,
                &framed_declare(1, "robot/arm"),
            ),
        );
        d.finish();

        // THE POPULATION, before anything is asked of the page: an IPv6 flow
        // and an IPv4 one, and a declaration on each. A capture that produced
        // one of either would leave a `contains` below reading a page that
        // never had the row.
        let census = crate::interest::interests(&d);
        assert_eq!(d.datagram_flows().len(), 2, "two flows");
        assert_eq!(census.interests().len(), 2, "and two declarations");

        let table = crate::agg::aggregate(&d);
        let coverage = census.coverage(&table);
        let text = CaptureReport::of(&d)
            .with_interests(&census, &coverage, None)
            .to_text();

        for addr in ["2001:db8::1:0:0:1", "fe80::1"] {
            assert!(
                text.contains(addr),
                "the IPv6 flow is named in RFC 5952 text ({addr}):\n{text}"
            );
        }
        for old in ["2001:db8:0:0:1:0:0:1", "fe80:0:0:0:0:0:0:1"] {
            assert!(
                !text.contains(old),
                "and the eight-group reading ({old}) is GONE, not merely joined \
                 by a second one:\n{text}"
            );
        }
        assert!(
            text.contains("[[2001:db8::1:0:0:1]:50000 <-> [fe80::1]:7447]"),
            "the IPv6 flow is written with each address in brackets before its \
             port, so the line can be split back:\n{text}"
        );
        assert!(
            !text.contains("fe80::1:7447"),
            "and the bare form, which reads as one longer address, is gone:\n{text}"
        );
        assert!(
            text.contains("[10.0.0.3:50001 <-> 10.0.0.4:7447]"),
            "while the IPv4 flow keeps its dotted quads:\n{text}"
        );
    }

    /// R311y864 — zenoh inside a GRE tunnel is READ, at every optional-field
    /// combination.
    ///
    /// THE DEFECT THIS REPLACES: `capture: INCOMPLETE`, `messages decoded: 0`,
    /// `tunnel IP protocol(s) not opened: 47`. Honest, and useless to the person
    /// holding a capture off a VPN concentrator — which is where GRE comes from,
    /// and why R311y863's carry called this the largest unread class left.
    ///
    /// THE TABLE IS THE TEST. GRE's header has no fixed length: RFC 2784 gives
    /// four bytes and makes everything after them optional and keyed by a flag
    /// bit. A reader that summed the flags wrongly would find the inner IP
    /// header at the wrong offset, and the failure is not a refusal — it is a
    /// plausible-looking parse of the wrong bytes. Driving all three deployed
    /// combinations is what makes a wrong length visible rather than lucky.
    #[test]
    fn zenoh_inside_a_gre_tunnel_is_read() {
        let inner = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(48));
        for (name, flags, optional) in [
            ("no optional fields", 0x0000u16, &[][..]),
            ("key + sequence (RFC 2890)", 0x3000u16, &[0u8; 8][..]),
            ("checksum + reserved1", 0x8000u16, &[0u8; 4][..]),
        ] {
            let mut d = crate::Dissection::new();
            d.push_packet(
                crate::link::LINKTYPE_ETHERNET,
                0,
                &eth_ipv4_proto(47, &gre(flags, 0x0800, optional, &inner)),
            );
            d.finish();

            let sk = d.skip_census();
            assert_eq!(
                d.datagram_flows().len(),
                1,
                "GRE with {name}: the session must reach a row: {sk:?}"
            );
            assert_eq!(
                d.datagram_flows()[0].frames.len(),
                48,
                "GRE with {name}: and every message must decode"
            );
            let flow = &d.datagram_flows()[0].flow;
            assert_eq!(
                (flow.low.addr(), flow.high.addr()),
                (&[192, 168, 0, 1][..], &[192, 168, 0, 2][..]),
                "GRE with {name}: keyed by the inner header, not the carrier's"
            );
            assert!(sk.is_empty(), "GRE with {name}: nothing skipped: {sk:?}");
        }
    }

    /// ITEM 252 — TWO SESSIONS TUNNELLED FROM DIFFERENT SITES ARE NOT ONE PAGE.
    ///
    /// # The defect
    ///
    /// The walk consumed each carrier header and discarded its addresses at
    /// `cursor = d.payload`, which is the only instant they exist. Everything
    /// downstream is keyed by the INNER header — correctly, or one tunnel's
    /// every session would collapse into one flow — so the carrier reached no
    /// row, no counter and no line. Three topologies rendered identically:
    /// a session tunnelled from site A, the same session tunnelled from site
    /// B, and the same session on the wire.
    ///
    /// # Why this is asserted on the RENDERING and not on the walk
    ///
    /// A `Tunnel` on a `Datagram` that no renderer reads is the shape this
    /// workspace has paid for repeatedly: the capability is compiled in and
    /// the consumer cannot reach it. The item's own words are "indistinguishable
    /// ON THE PAGE", so the page is what is measured — both pages, because a
    /// fact reaching one rendering and not the other is the two-surface defect
    /// `analysis_surface_parity` exists for.
    ///
    /// # The three legs
    ///
    /// `!=` between the two sites is the item. `!=` between a site and the
    /// direct capture is the half that a naive fix passes accidentally — print
    /// the word "tunnel" and the first assertion holds while the second still
    /// fails, because both sites say the same word. And the CONTENT assertion
    /// is what stops a fix that distinguishes them by something incidental:
    /// the addresses have to be on the page, spelled.
    #[test]
    fn two_sessions_tunnelled_from_different_sites_are_told_apart() {
        // Byte-identical in every leg. Whatever differs between the pages
        // below cannot have come from the session.
        let inner = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(4));
        let page = |packet: &[u8]| {
            let mut d = crate::Dissection::new();
            d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, packet);
            d.finish();
            let r = CaptureReport::of(&d);
            (r.to_text(), r.to_json(), d.datagram_flows()[0].flow)
        };

        let site_a = page(&eth(&ipv4_packet(
            47,
            [203, 0, 113, 7],
            [198, 51, 100, 4],
            &gre(0, 0x0800, &[], &inner),
        )));
        let site_b = page(&eth(&ipv4_packet(
            47,
            [203, 0, 113, 9],
            [198, 51, 100, 4],
            &gre(0, 0x0800, &[], &inner),
        )));
        let direct = page(&eth(&inner));

        assert_ne!(
            site_a.0, site_b.0,
            "two sites, one page -- this IS item 252:\n{}",
            site_a.0
        );
        assert_ne!(site_a.1, site_b.1, "and the same in the machine rendering");
        assert_ne!(
            site_a.0, direct.0,
            "a tunnelled session and a direct one must not read alike either"
        );
        assert_ne!(site_a.1, direct.1);

        // NAMED, not merely different. A fix that distinguished the two by a
        // hash or a count would pass everything above.
        assert!(
            site_a.0.contains("203.0.113.7->198.51.100.4 proto 47"),
            "the carrier must be SPELLED on the page:\n{}",
            site_a.0
        );
        assert!(
            site_b.0.contains("203.0.113.9->198.51.100.4 proto 47"),
            "{}",
            site_b.0
        );
        assert!(
            site_a
                .1
                .contains("\"src\":\"203.0.113.7\",\"dst\":\"198.51.100.4\",\"proto\":47"),
            "{}",
            site_a.1
        );

        // The direct capture says NOTHING about tunnels in the text and an
        // EMPTY array in the document -- the two renderings' stated split, and
        // an assertion because "prints nothing" is otherwise indistinguishable
        // from "the walk lost it again".
        assert!(!direct.0.contains("tunnels:"), "{}", direct.0);
        assert!(direct.1.contains("\"tunnels\":[]"), "{}", direct.1);

        // THE CONTROL, and the thing the fix must not have broken: all three
        // are still keyed by the INNER header. A carrier that reached the flow
        // key would split one session into two and be a worse defect than the
        // one being closed.
        assert_eq!(site_a.2, site_b.2, "the flow key is the inner header's");
        assert_eq!(site_a.2, direct.2);
        assert_eq!(
            (site_a.2.low.addr(), site_a.2.high.addr()),
            (&[192, 168, 0, 1][..], &[192, 168, 0, 2][..])
        );
    }

    /// Item 252 — a fragmented tunnel keeps its carrier.
    ///
    /// The path this is on is the one a naive fix leaves behind: the walk that
    /// records the carrier runs at `decapsulate`, and a fragmented carrier
    /// never reaches it whole. The outer header is consumed by the reassembler
    /// before `transport_from_ip` is called, so a chain rebuilt inside that
    /// function starts one hop short and the tunnel disappears -- on precisely
    /// the shape that is COMMONEST, since a carrier adds bytes to a packet
    /// already at the path MTU.
    ///
    /// R311y863 measured the same door being missed one field earlier; this is
    /// its lesson applied before the fact rather than after.
    #[test]
    fn a_fragmented_tunnel_still_names_its_carrier() {
        let inner = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(4));
        let carrier_body = gre(0, 0x0800, &[], &inner);
        let cut = 16;
        assert_eq!(cut % 8, 0, "an IP fragment offset is in 8-byte units");

        let mut d = crate::Dissection::new();
        for (i, (offset, more)) in [(0, true), (cut, false)].into_iter().enumerate() {
            let piece = if more {
                &carrier_body[..cut]
            } else {
                &carrier_body[cut..]
            };
            d.push_packet(
                crate::link::LINKTYPE_ETHERNET,
                i,
                &eth(&ipv4_frag_packet(
                    47,
                    [203, 0, 113, 7],
                    [198, 51, 100, 4],
                    77,
                    offset,
                    more,
                    piece,
                )),
            );
        }
        d.finish();

        let text = CaptureReport::of(&d).to_text();
        assert_eq!(
            d.datagram_flows().len(),
            1,
            "the reassembled tunnel must still be read: {:?}",
            d.skip_census()
        );
        assert!(
            text.contains("203.0.113.7->198.51.100.4 proto 47"),
            "a fragmented carrier is still a carrier:\n{text}"
        );
    }

    /// Item 252 — TWO CARRIERS DO NOT FEED ONE DATAGRAM, tested rather than
    /// argued.
    ///
    /// This round's first draft wrote on [`crate::frag::Reassembled::tunnel`]
    /// that recording only the first piece's carrier left a residue: a later
    /// piece arriving through a different carrier would be folded into the
    /// same entry and go unreported. That was reasoning, and it was WRONG. A
    /// fragmented carrier is fragmented at the CARRIER's own header, so the
    /// carrier's addresses are exactly what the fragment key holds — two
    /// carriers are two keys, and neither datagram completes.
    ///
    /// Kept as a test because the correction is only as durable as something
    /// that fails when it stops being true. The pieces below are a valid
    /// split of one datagram in every respect except the carrier's source.
    #[test]
    fn a_second_carrier_does_not_complete_another_carriers_datagram() {
        let inner = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(4));
        let carrier_body = gre(0, 0x0800, &[], &inner);
        let cut = 16;

        let mut d = crate::Dissection::new();
        for (i, (src, offset, more)) in [
            ([203, 0, 113, 7], 0, true),
            // Same identifier, same destination, same protocol, and the piece
            // that would complete the datagram -- differing only in where the
            // tunnel starts.
            ([203, 0, 113, 9], cut, false),
        ]
        .into_iter()
        .enumerate()
        {
            let piece = if more {
                &carrier_body[..cut]
            } else {
                &carrier_body[cut..]
            };
            d.push_packet(
                crate::link::LINKTYPE_ETHERNET,
                i,
                &eth(&ipv4_frag_packet(
                    47,
                    src,
                    [198, 51, 100, 4],
                    77,
                    offset,
                    more,
                    piece,
                )),
            );
        }
        d.finish();

        assert_eq!(
            d.datagram_flows().len(),
            0,
            "two carriers must not assemble into one session"
        );
        assert_eq!(
            d.open_fragment_chains(),
            2,
            "and they are TWO chains, not one -- which is why the first \
             piece's carrier is the chain's carrier, with nothing left over"
        );
    }

    /// R311y864 — a GRE payload this reader does not walk is named BY ITS
    /// ETHERTYPE, not as protocol 47.
    ///
    /// The distinction is the whole reason `GrePayload` is its own variant.
    /// `tunnel IP protocol(s) not opened: 47` would tell a reader to add GRE
    /// support that is now present — the misdirection R311y863 measured on
    /// protocol 4, one carrier later. What is actually missing for the
    /// ethertype below is an MPLS label walk, and the number on the page is
    /// what says so.
    ///
    /// Item 260 MOVED this leg. It used `0x6558`, which was this class's one
    /// known member and is now WALKED — so the leg had stopped witnessing the
    /// class and started asserting a build that no longer exists. The class
    /// survives its only member being paid off, and this is what says so.
    #[test]
    fn a_gre_payload_this_reader_does_not_walk_is_named_by_its_ethertype() {
        let mut d = crate::Dissection::new();
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &eth_ipv4_proto(47, &gre(0x0000, 0x8847, &[], &[0u8; 32])),
        );
        d.finish();

        let sk = d.skip_census();
        assert_eq!(sk.gre_payload, 1, "counted under its own reason: {sk:?}");
        assert!(
            sk.gre_payloads.contains(&0x8847),
            "and by the ethertype, which is what names the next thing to \
             build: {sk:?}"
        );
        assert_eq!(
            sk.unwalked_encapsulation, 0,
            "NOT as a tunnel this build cannot open — it opened it: {sk:?}"
        );
        assert_eq!(sk.not_transport, 0, "and not as furniture: {sk:?}");
        assert_eq!(sk.bytes_absent(), 1, "which is bytes absent: {sk:?}");
        let text = CaptureReport::of(&d).to_text();
        assert!(
            text.contains("GRE payload ethertype(s) not walked: 0x8847"),
            "the page names the ethertype: {text}"
        );
        assert!(
            !text.contains("tunnel IP protocol(s) not opened"),
            "and does not also blame protocol 47: {text}"
        );
    }

    /// R311y864 — CONTROL. A GRE header this reader cannot SIZE is still a
    /// tunnel not opened.
    ///
    /// The other side of the same split, and the leg that keeps `GrePayload`
    /// from swallowing everything: version 1 is PPTP's Enhanced GRE, whose word
    /// at the Protocol Type offset is not a protocol type at all. The payload
    /// cannot be named, so "protocol 47, not opened" is the whole of what is
    /// known — and reporting an ethertype read out of that header would be
    /// inventing one.
    #[test]
    fn a_gre_header_this_reader_cannot_size_is_a_tunnel_not_opened() {
        for (name, flags) in [
            ("version 1 (PPTP Enhanced GRE)", 0x3001u16),
            ("routing present, whose field is variable-length", 0x4000u16),
            (
                "a non-zero Reserved0, which RFC 2784 says to discard",
                0x0008u16,
            ),
        ] {
            let mut d = crate::Dissection::new();
            d.push_packet(
                crate::link::LINKTYPE_ETHERNET,
                0,
                &eth_ipv4_proto(47, &gre(flags, 0x0800, &[0u8; 8], &[0u8; 32])),
            );
            d.finish();

            let sk = d.skip_census();
            assert_eq!(
                sk.unwalked_encapsulation, 1,
                "GRE with {name}: a tunnel not opened: {sk:?}"
            );
            assert!(
                sk.unwalked_encapsulations.contains(&47),
                "GRE with {name}: and 47 is the honest number here, because \
                 the payload type could not be read: {sk:?}"
            );
            assert_eq!(
                sk.gre_payload, 0,
                "GRE with {name}: no ethertype is invented: {sk:?}"
            );
        }
    }

    /// R311y864 — a FRAGMENTED GRE carrier is read, which is R311y863's door
    /// asked about the carrier this round added.
    ///
    /// The two rounds compose or they do not, and "or they do not" is the
    /// default: R311y863 fixed the reassembly door for protocols 4 and 41 by
    /// naming them, so a new carrier reaches it only if it is added there too.
    /// This is the leg that would have caught leaving it out — and the capture
    /// it stands for is ordinary, because a GRE header is what pushes a
    /// full-MTU packet over the path MTU in the first place.
    #[test]
    fn a_fragmented_gre_carrier_is_read() {
        let inner = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(48));
        let carrier = gre(0x0000, 0x0800, &[], &inner);

        let mut d = crate::Dissection::new();
        push_fragmented_carrier(&mut d, 47, 0x7777, 0, &carrier);
        d.finish();

        let sk = d.skip_census();
        assert_eq!(
            d.datagram_flows().len(),
            1,
            "the session inside the fragmented GRE carrier must read: {sk:?}"
        );
        assert_eq!(d.datagram_flows()[0].frames.len(), 48);
        assert_eq!(
            sk.unwalked_encapsulation, 0,
            "and 47 is not reported as unopened: {sk:?}"
        );
        assert_eq!(sk.bytes_absent(), 0, "no bytes absent: {sk:?}");
        assert_eq!(
            CaptureReport::of(&d).reasons(),
            alloc::vec![],
            "so the capture is complete: {}",
            CaptureReport::of(&d).to_text()
        );
    }

    /// Item 260 — GRETAP reaches BOTH doors, which is the question R311y863
    /// asked of protocol 4 and R311y864 asked of GRE, asked once more of the
    /// carrier this round adds.
    ///
    /// A GRETAP carrier is the one MOST likely to be fragmented of the three:
    /// it adds an IP header, a GRE header AND a whole Ethernet header to a
    /// packet that was already at the path MTU. If the reassembly door opened
    /// only the two IP-bodied ethertypes, the ordinary capture would be the one
    /// that failed and the exception would be the one that worked.
    ///
    /// Asserted against the UNFRAGMENTED reading of the same session, not
    /// against a transcribed expectation: the whole finding of R311y863 was two
    /// doors that disagreed, and only a comparison can fail on that.
    #[test]
    fn a_fragmented_gretap_carrier_reads_as_the_unfragmented_one_does() {
        let inner = eth(&ipv4_packet(
            17,
            [192, 168, 0, 1],
            [192, 168, 0, 2],
            &zenoh_udp(48),
        ));
        let carrier = gre(0x0000, 0x6558, &[], &inner);

        let mut whole = crate::Dissection::new();
        whole.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &eth_ipv4_proto(47, &carrier),
        );
        whole.finish();

        let mut split = crate::Dissection::new();
        push_fragmented_carrier(&mut split, 47, 0x6558, 0, &carrier);
        split.finish();

        let sk = split.skip_census();
        assert_eq!(
            split.datagram_flows().len(),
            whole.datagram_flows().len(),
            "the fragmented GRETAP carrier must read as the whole one does: \
             {sk:?}"
        );
        assert_eq!(
            split.datagram_flows()[0].frames.len(),
            whole.datagram_flows()[0].frames.len(),
            "and carry the same messages: {sk:?}"
        );
        assert_eq!(split.datagram_flows()[0].frames.len(), 48);
        assert_eq!(
            (sk.gre_payload, sk.unwalked_encapsulation, sk.not_ip),
            (0, 0, 0),
            "and reach none of the three ways this could be refused: {sk:?}"
        );
        assert_eq!(sk.bytes_absent(), 0, "no bytes absent: {sk:?}");
    }

    /// R311y863 — a carrier the sender FRAGMENTED is walked like one that
    /// arrived whole.
    ///
    /// THE DEFECT THIS REPLACES, measured on R311y862's build as a pair whose
    /// only variable is the number of packets: one IPIP packet carrying
    /// `IPv4 / UDP:7447 / 48 KeepAlives` read `datagram_flows=1, 48 messages`;
    /// the SAME session split across two fragments of the same carrier read
    /// `datagram_flows=0, messages decoded: 0`, with the census naming
    /// `unwalked_encapsulation: {4}` — protocol 4 reported as a tunnel this
    /// build cannot open, one packet after it opened one.
    ///
    /// The reassembly was never the problem: the chain completed and the whole
    /// inner packet was in hand. R311y862 put the tunnel walk inside
    /// `decapsulate`, and a reassembled datagram does not come through that
    /// door — it comes through `transport_from_ip`, which refused what the
    /// other door walks. A tunnel adds header bytes to packets that are already
    /// at the path MTU, so the fragmented carrier is the ORDINARY case and the
    /// unfragmented one is the small-packet exception.
    #[test]
    fn a_fragmented_carrier_is_walked_like_an_unfragmented_one() {
        let inner = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(48));

        let mut d = crate::Dissection::new();
        push_fragmented_carrier(&mut d, 4, 0x1234, 0, &inner);
        d.finish();

        assert_eq!(
            d.datagram_flows().len(),
            1,
            "the session inside the fragmented carrier must reach a row: {:?}",
            d.skip_census()
        );
        assert_eq!(
            d.datagram_flows()[0].frames.len(),
            48,
            "and every message in it must decode"
        );
        let flow = &d.datagram_flows()[0].flow;
        assert_eq!(
            (flow.low.addr(), flow.high.addr()),
            (&[192, 168, 0, 1][..], &[192, 168, 0, 2][..]),
            "keyed by the innermost header, not by the carrier's 10.0.0.x ends"
        );
        let sk = d.skip_census();
        assert_eq!(
            sk.unwalked_encapsulation, 0,
            "and protocol 4 is NOT reported as a tunnel this build cannot \
             open, because it opened it: {sk:?}"
        );
        assert!(
            sk.unwalked_encapsulations.is_empty(),
            "so no protocol number is named on that line: {sk:?}"
        );
        assert_eq!(sk.bytes_absent(), 0, "no bytes are absent: {sk:?}");
        let r = CaptureReport::of(&d);
        assert_eq!(
            r.reasons(),
            alloc::vec![],
            "and the capture is complete because it was READ: {}",
            r.to_text()
        );

        // THE OTHER HALF OF THE PAIR, and the reason this is a discriminator
        // rather than an assertion: the same bytes through ONE packet already
        // read, so the fragmentation is the only variable in the comparison.
        let mut whole = crate::Dissection::new();
        whole.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &eth_ipv4_proto(4, &inner),
        );
        whole.finish();
        assert_eq!(
            whole.datagram_flows()[0].frames.len(),
            d.datagram_flows()[0].frames.len(),
            "one carrier packet and two must yield the same session"
        );
    }

    /// R311y863 — a fragment found INSIDE a reassembled carrier goes back to
    /// the table, not to the furniture class.
    ///
    /// The arm this replaces called `Ok(Transport::IpFragment(_))` from the
    /// reassembly door impossible and booked it as `NotTransport(4)` — the
    /// exact mislabelling R311y862 fixed, regenerated one layer down by the
    /// fix for it. A tunnel ingress that fragments a packet which was already a
    /// fragment produces this shape, and there is no other path on which those
    /// bytes reach a row.
    #[test]
    fn a_fragment_inside_a_reassembled_carrier_is_reassembled_too() {
        let udp = zenoh_udp(48);
        let inner_a = ipv4_frag_packet(
            17,
            [192, 168, 0, 1],
            [192, 168, 0, 2],
            0x5678,
            0,
            true,
            &udp[..24],
        );
        let inner_b = ipv4_frag_packet(
            17,
            [192, 168, 0, 1],
            [192, 168, 0, 2],
            0x5678,
            24,
            false,
            &udp[24..],
        );

        let mut d = crate::Dissection::new();
        push_fragmented_carrier(&mut d, 4, 0xA000, 0, &inner_a);
        push_fragmented_carrier(&mut d, 4, 0xB000, 2, &inner_b);
        d.finish();

        let sk = d.skip_census();
        assert_eq!(
            d.datagram_flows().len(),
            1,
            "a fragmented session inside a fragmented carrier still reads: {sk:?}"
        );
        assert_eq!(d.datagram_flows()[0].frames.len(), 48);
        assert_eq!(
            sk.not_transport, 0,
            "and no piece of it is filed as a protocol that terminates at the \
             host: {sk:?}"
        );
        assert_eq!(
            sk.unwalked_encapsulation, 0,
            "nor as an unopened tunnel: {sk:?}"
        );
        assert_eq!(sk.bytes_absent(), 0, "no bytes absent: {sk:?}");
        assert_eq!(
            d.unfinished_fragment_chains(),
            0,
            "and both chains closed: {:?}",
            d.fragment_stats()
        );
    }

    /// R311y863 — CONTROL. Walking a reassembled IPIP carrier does not make
    /// every reassembled carrier walkable.
    ///
    /// Without this leg the round reads as "make the verdict fire less often",
    /// which is the regression in the other direction: a capture whose tunnel
    /// this build cannot open must still say so, whether the tunnel arrived in
    /// one packet or in two.
    ///
    /// R311y864 moved the fixture from 47 to 50 for the same reason its
    /// unfragmented twin moved: GRE stopped being an instance of the thing this
    /// leg is about. `a_fragmented_gre_carrier_is_read` is where 47 went.
    #[test]
    fn a_reassembled_carrier_this_build_cannot_open_is_still_a_shortfall() {
        let mut d = crate::Dissection::new();
        // 50 = ESP. The body is never walked, so its contents do not matter.
        push_fragmented_carrier(&mut d, 50, 0x2222, 0, &[0u8; 64]);
        d.finish();

        let sk = d.skip_census();
        assert_eq!(sk.unwalked_encapsulation, 1, "counted as a tunnel: {sk:?}");
        assert!(
            sk.unwalked_encapsulations.contains(&50),
            "and by its number: {sk:?}"
        );
        assert_eq!(sk.not_transport, 0, "not as furniture: {sk:?}");
        assert_eq!(sk.gre_payload, 0, "and not under GRE's counter: {sk:?}");
        assert_eq!(
            CaptureReport::of(&d).reasons(),
            alloc::vec![VerdictReason::PacketsSkipped],
            "so the capture is a floor and says so: {}",
            CaptureReport::of(&d).to_text()
        );
    }

    /// R311y863 — CONTROL. A reassembled protocol that TERMINATES at the host
    /// is still furniture.
    ///
    /// The other half of the same guard: R311y860 paid for widening the
    /// bytes-absent class until ARP made every capture incomplete, and the
    /// split R311y862 drew has to survive the reassembly door too.
    #[test]
    fn a_reassembled_protocol_that_terminates_at_the_host_is_still_furniture() {
        let mut d = crate::Dissection::new();
        // 1 = ICMP: it carries no session, whether fragmented or not.
        push_fragmented_carrier(&mut d, 1, 0x3333, 0, &[0u8; 64]);
        d.finish();

        let sk = d.skip_census();
        assert_eq!(sk.not_transport, 1, "furniture: {sk:?}");
        assert!(
            sk.not_transport_protos.contains(&1),
            "and the number is printed so a reader can check the claim: {sk:?}"
        );
        assert_eq!(sk.unwalked_encapsulation, 0, "not a tunnel: {sk:?}");
        assert_eq!(sk.bytes_absent(), 0, "and no bytes are absent: {sk:?}");
        assert_eq!(
            CaptureReport::of(&d).reasons(),
            alloc::vec![],
            "so the capture stays complete: {}",
            CaptureReport::of(&d).to_text()
        );
    }

    /// R311y863 — the reassembled carrier COUNTS toward the chain's bound.
    ///
    /// This is what pins `start_depth = 1` at the reassembly door. The header
    /// that declared the reassembled body was itself a carrier and the
    /// reassembler already consumed it, so a door that started counting at zero
    /// would walk five headers on the fragmented path and four on the
    /// unfragmented one — the same chain, two limits, decided by whether the
    /// sender happened to fragment.
    ///
    /// The claim is about ONE datagram's chain. A capture in which several
    /// carriers are each separately fragmented re-enters the walk once per
    /// reassembly and is bounded by `push_fragment`'s own counter instead; that
    /// second bound is not this test's subject and is not the same number.
    #[test]
    fn a_reassembled_carrier_counts_toward_the_chain_bound() {
        fn nest(carriers: usize) -> alloc::vec::Vec<u8> {
            let mut packet = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(4));
            for i in 0..carriers {
                packet = ipv4_packet(4, [172, 16, i as u8, 1], [172, 16, i as u8, 2], &packet);
            }
            packet
        }

        // Three more carriers inside the reassembled one is four in the chain,
        // which is the bound, so it WALKS — the leg that makes this a bound
        // rather than a refusal.
        let mut ok = crate::Dissection::new();
        push_fragmented_carrier(&mut ok, 4, 0x4444, 0, &nest(3));
        ok.finish();
        assert_eq!(
            ok.datagram_flows().len(),
            1,
            "four carriers deep still reads: {:?}",
            ok.skip_census()
        );

        // One more is five, and it is reported rather than walked.
        let mut over = crate::Dissection::new();
        push_fragmented_carrier(&mut over, 4, 0x5555, 0, &nest(4));
        over.finish();
        let sk = over.skip_census();
        assert_eq!(
            over.datagram_flows().len(),
            0,
            "five is past the bound: {sk:?}"
        );
        // Round 2013 (item 256) — read off `encapsulation_too_deep`, which is
        // what this leg always meant. It said `unwalked_encapsulation` because
        // until this round the bound and the missing-parser case shared one
        // counter; the sentence in the assertion ("a chain this reader did not
        // walk") was already describing the OTHER one.
        assert_eq!(
            sk.encapsulation_too_deep, 1,
            "and is reported as a chain this reader did not walk: {sk:?}"
        );
        assert_eq!(
            sk.unwalked_encapsulation, 0,
            "protocol 4 is opened here; the BOUND is what stopped it: {sk:?}"
        );
        assert_eq!(sk.bytes_absent(), 1, "which is bytes absent: {sk:?}");
    }

    /// R311y862 — zenoh inside an IPIP tunnel is READ, not called furniture.
    ///
    /// THE DEFECT THIS REPLACES, measured on the previous build: one packet,
    /// `IPv4(proto 4) / IPv4 / UDP:7447 / 48 KeepAlives`, produced
    /// `complete=true reasons=[] datagram_flows=0` with `not_transport: 1`. A
    /// capture holding a whole zenoh session reported itself WHOLE having read
    /// none of it — the worst shape available to a tool whose job is to say
    /// what a capture contains, and it came from the furniture class being
    /// argued from what wz SENDS rather than from what a capture may CONTAIN.
    #[test]
    fn zenoh_inside_a_tunnel_is_read_rather_than_filed_as_furniture() {
        let inner = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(48));
        let mut d = crate::Dissection::new();
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &eth_ipv4_proto(4, &inner),
        );
        d.finish();

        assert_eq!(
            d.datagram_flows().len(),
            1,
            "the inner datagram must reach the datagram path: {:?}",
            d.skip_census()
        );
        assert_eq!(
            d.datagram_flows()[0].frames.len(),
            48,
            "and every message inside the tunnel must decode"
        );
        // THE ADDRESSES ARE THE INNER ONES, which is not a detail: a flow keyed
        // by the tunnel endpoints would merge every session riding that tunnel
        // into a single flow, and the report would name the carrier's addresses
        // for traffic that never used them.
        let flow = &d.datagram_flows()[0].flow;
        assert_eq!(
            (flow.low.addr(), flow.high.addr()),
            (&[192, 168, 0, 1][..], &[192, 168, 0, 2][..]),
            "the flow is keyed by the inner header, not by the carrier's \
             10.0.0.x endpoints"
        );
        let sk = d.skip_census();
        assert!(sk.is_empty(), "nothing was skipped at all: {sk:?}");
        let r = CaptureReport::of(&d);
        assert_eq!(
            r.reasons(),
            alloc::vec![],
            "and the capture is complete because it was READ: {}",
            r.to_text()
        );
    }

    /// R311y862 — a tunnel this build cannot open is a SHORTFALL, not furniture.
    ///
    /// The other half of the pair, and the half that has to be got right for
    /// the first one to mean anything: walking IPIP does not make GRE readable,
    /// and the honest report for a tunnel with no parser is that bytes the
    /// capture holds are in no row. Filing it beside ARP is what let the case
    /// above go unnoticed.
    #[test]
    fn a_tunnel_this_build_cannot_open_is_a_shortfall() {
        let mut d = crate::Dissection::new();
        // R311y864 MOVED this fixture from 47 to 50, and moving it is the
        // correct response rather than deleting the leg: GRE is walked now, so
        // it is no longer an instance of "a tunnel with no parser", and the
        // claim this test makes still needs one. 50 = ESP, whose remainder is
        // encrypted — the case that cannot become walkable by writing a parser.
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &eth_ipv4_proto(50, &[0u8; 32]),
        );
        d.finish();

        let sk = d.skip_census();
        assert_eq!(sk.unwalked_encapsulation, 1, "counted as a tunnel: {sk:?}");
        assert_eq!(
            sk.not_transport, 0,
            "and NOT as a protocol that terminates at the host: {sk:?}"
        );
        assert_eq!(
            sk.gre_payload, 0,
            "nor under the counter for a GRE that WAS opened: {sk:?}"
        );
        assert!(
            sk.unwalked_encapsulations.contains(&50),
            "the number is kept, because 'a tunnel' is not actionable and \
             'ESP' is: {sk:?}"
        );
        assert_eq!(sk.bytes_absent(), 1, "which is bytes absent: {sk:?}");
        assert_eq!(sk.not_this_protocol(), 0, "and is not furniture: {sk:?}");
        assert_eq!(
            CaptureReport::of(&d).reasons(),
            alloc::vec![VerdictReason::PacketsSkipped],
            "so the capture is a floor and says so: {}",
            CaptureReport::of(&d).to_text()
        );
        assert!(
            CaptureReport::of(&d)
                .to_text()
                .contains("tunnel not opened"),
            "and the page names the class: {}",
            CaptureReport::of(&d).to_text()
        );
    }

    /// R311y862 — a protocol that TERMINATES at the host is still furniture.
    ///
    /// The control arm of the pair above. Splitting the encapsulations out
    /// would be worthless if it had also dragged ICMP with them: a capture is
    /// not a floor because the segment it was taken on had pings on it, and
    /// that is exactly the regression R311y860 paid for with ARP.
    #[test]
    fn a_protocol_that_terminates_at_the_host_is_still_furniture() {
        let mut d = crate::Dissection::new();
        // 1 = ICMP, 132 = SCTP. Neither carries a zenoh session: zenoh has no
        // SCTP link, and ICMP terminates.
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &eth_ipv4_proto(1, &[0u8; 8]),
        );
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            1,
            &eth_ipv4_proto(132, &[0u8; 8]),
        );
        d.finish();

        let sk = d.skip_census();
        assert_eq!(sk.not_transport, 2, "both are furniture: {sk:?}");
        assert_eq!(sk.unwalked_encapsulation, 0, "and neither is a tunnel");
        assert_eq!(sk.bytes_absent(), 0, "so nothing is absent: {sk:?}");
        assert!(
            CaptureReport::of(&d).is_complete(),
            "a segment with pings on it is not a floor: {:?}",
            CaptureReport::of(&d).reasons()
        );
        // The NUMBERS are on the page, which is what makes the furniture claim
        // checkable instead of asserted -- a tunnel missing from the list would
        // show up here as a number a reader did not expect.
        let text = CaptureReport::of(&d).to_text();
        assert!(
            text.contains("terminate at the host: 1, 132"),
            "the page must name which protocols it held to terminate: {text}"
        );
    }

    /// R311y862 — the nesting bound is a bound, and beyond it the chain is
    /// REPORTED rather than walked.
    ///
    /// The depth comes out of the packet, so without this a crafted chain
    /// decides how much work the walk does. Reported rather than dropped: the
    /// bytes are as absent as any other unopened tunnel's.
    ///
    /// ⚠ ROUND 2013 (ITEM 256) CORRECTED THE COUNTER THIS READS, and the
    /// correction is the item. The doc said "beyond it the answer is the same
    /// one GRE gets" and the leg asserted `unwalked_encapsulation == 1` — a
    /// green assertion that a chain the walk gave up on is a tunnel this build
    /// cannot open. It is neither the same answer nor the same remedy: GRE's
    /// number tells a reader to write a parser, and protocol 4's parser was
    /// written by the round that wrote this test. What the leg was RIGHT about
    /// is that the bound holds and the bytes are absent, and both survive
    /// below, read off the counter that means it.
    #[test]
    fn a_tunnel_chain_past_the_bound_is_reported_not_walked() {
        // Six nested IPv4 headers around the datagram; the bound is four.
        let mut pkt = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(4));
        for _ in 0..6 {
            pkt = ipv4_packet(4, [10, 0, 0, 1], [10, 0, 0, 2], &pkt);
        }
        let mut eth = alloc::vec![0u8; 12];
        eth.extend_from_slice(&0x0800u16.to_be_bytes());
        eth.extend_from_slice(&pkt);

        let mut d = crate::Dissection::new();
        d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &eth);
        d.finish();

        let sk = d.skip_census();
        assert_eq!(
            sk.encapsulation_too_deep, 1,
            "a chain past the bound is a chain past the bound: {sk:?}"
        );
        assert_eq!(
            sk.unwalked_encapsulation, 0,
            "and NOT an unopened tunnel -- item 256: {sk:?}"
        );
        assert_eq!(sk.bytes_absent(), 1, "and is bytes absent: {sk:?}");
        assert_eq!(
            d.datagram_flows().len(),
            0,
            "the walk must stop rather than recurse"
        );
        // AND THE BOUND IS NOT ZERO: four levels are walked, so this is a bound
        // rather than a refusal to walk at all.
        let mut ok = ipv4_packet(17, [192, 168, 0, 1], [192, 168, 0, 2], &zenoh_udp(4));
        for _ in 0..4 {
            ok = ipv4_packet(4, [10, 0, 0, 1], [10, 0, 0, 2], &ok);
        }
        let mut eth_ok = alloc::vec![0u8; 12];
        eth_ok.extend_from_slice(&0x0800u16.to_be_bytes());
        eth_ok.extend_from_slice(&ok);
        let mut d2 = crate::Dissection::new();
        d2.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &eth_ok);
        d2.finish();
        assert_eq!(
            d2.datagram_flows().len(),
            1,
            "four levels are inside the bound: {:?}",
            d2.skip_census()
        );
    }

    /// PROBE — the classification is EXHAUSTIVE, so a tenth reason cannot be
    /// added to neither class.
    ///
    /// `total` is the sum of the two classes, and a separate test already pins
    /// `total` against `DissectionHealth::packets_skipped`. Together those are
    /// the gate: a field added at the door and placed in no class makes the two
    /// figures disagree, which is a red rather than a silently unjudged reason.
    #[test]
    fn every_skip_reason_belongs_to_exactly_one_class() {
        let mut d = crate::Dissection::new();
        let mut arp = alloc::vec![0u8; 12];
        arp.extend_from_slice(&[0x08, 0x06]);
        arp.extend_from_slice(&[0u8; 46]);
        d.push_packet(crate::link::LINKTYPE_ETHERNET, 0, &arp);
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            1,
            &eth_ipv4_proto(1, &[0u8; 8]),
        );
        let mut short = alloc::vec![0u8; 12];
        short.extend_from_slice(&[0x08, 0x00]);
        short.extend_from_slice(&[0x45, 0, 0, 40, 0]);
        d.push_packet(crate::link::LINKTYPE_ETHERNET, 2, &short);
        d.push_packet(crate::link::LINKTYPE_ETHERNET, 3, &eth_ipv6_next(50));
        // R311y861 — a HELD packet too, so the third class is non-zero in the
        // fixture. A partition assertion whose third term is 0 holds just as
        // well with that term dropped from `total`, which is the mistake this
        // test exists to catch.
        let mut udp = alloc::vec::Vec::new();
        udp.extend_from_slice(&7447u16.to_be_bytes());
        udp.extend_from_slice(&7446u16.to_be_bytes());
        udp.extend_from_slice(&64u16.to_be_bytes());
        udp.extend_from_slice(&0u16.to_be_bytes());
        udp.extend_from_slice(&[0u8; 16]);
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            4,
            &eth_ipv4_piece(0x5151, 0, true, &udp),
        );
        d.finish();

        let sk = d.skip_census();
        assert!(
            sk.bytes_absent() > 0 && sk.not_this_protocol() > 0 && sk.held() > 0,
            "every class must be non-zero or the partition proves nothing: {sk:?}"
        );
        assert_eq!(
            sk.bytes_absent() + sk.not_this_protocol() + sk.held(),
            sk.total(),
            "the three classes must partition the census: {sk:?}"
        );
        assert_eq!(
            sk.total(),
            d.health().packets_skipped,
            "and the census must still agree with the counter it shadows"
        );
    }

    /// The other half of the leg above: a capture that skipped NOTHING must not
    /// grow a block about skipping, and the health document must carry the
    /// group anyway.
    ///
    /// Without this, a rendering that printed the breakdown unconditionally
    /// would pass every assertion above while making every clean capture report
    /// look like it had trouble -- and a structural group that vanished on a
    /// clean capture would make a consumer's field lookup depend on the file.
    #[test]
    fn a_capture_that_skipped_nothing_says_so_only_where_the_document_is_structural() {
        let d = crate::Dissection::new();
        assert!(d.skip_census().is_empty(), "the control must skip nothing");

        let text = CaptureReport::of(&d).to_text();
        assert!(
            !text.contains("reader skipped"),
            "a clean capture is not told about a hazard it does not have: {text}"
        );

        let health = health_text(&d);
        assert!(
            health.contains("reader skipped: 0 packet(s)"),
            "the health document is structural, so the group is present with zeroes: {health}"
        );
        assert!(
            health_json(&d).contains("\"skips\":{\"total\":0"),
            "and so is its JSON: {}",
            health_json(&d)
        );
    }

    // ── R311y891: the wire chooses the text, not the document's shape ─────
    //
    // `debt-census-emit-two-renderings` says the CLI report and
    // `census_json` render the same tables twice and nothing measures the
    // difference. Measuring it found one that is not a matter of taste:
    // `census_json` puts every wire-sourced string through
    // `wz_session_core::json::escape_into` and the report put THREE of them
    // through `format!("\"{x}\"")` -- the node plane's locators and the
    // interest plane's two keyexprs.
    //
    // Both tests below judge the WHOLE document with this crate's own JSON
    // scanner rather than looking for an escaped substring. A substring check
    // is a claim about a spelling; a publisher choosing where this document's
    // fields end is a claim about the document, and only one of them is what
    // this module's doc says the escaping is for.

    /// A keyexpr that closes the string and opens a field of its own does not
    /// get one.
    ///
    /// The keyexpr is the exact byte string `escape_into`'s own unit test uses
    /// (`a","injected":"x`), so the two agree about what a hostile name is. The
    /// control character is the second half and it is not decoration: RFC 8259
    /// forbids a raw byte below 0x20 INSIDE a string even though it is legal
    /// whitespace outside one, so a writer that escaped the quote and passed
    /// the tab through would still emit a document this scanner refuses.
    #[cfg(feature = "network-codecs")]
    #[test]
    fn a_keyexpr_that_closes_its_own_string_does_not_reshape_the_report() {
        let hostile = "a\",\"injected\":\"x\u{9}y";
        let declare = wz_session_core::lent_control::LentDeclaration::Subscriber {
            id: 1,
            mapping_id: 0,
            suffix: Some(hostile),
        }
        .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
        .to_vec()
        .expect("the one writer's declaration");
        let mut w = alloc::vec![wz_session_core::wire_const::T_MID_FRAME, 0x00];
        w.extend_from_slice(&declare);

        let mut d = crate::Dissection::new();
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::udp_packet([10, 0, 0, 1], 50000, [10, 0, 0, 2], 7447, &w),
        );
        let census = crate::interest::interests(&d);
        // THE POPULATION. Without this the assertions below are satisfied by a
        // report that carries no interest plane at all.
        assert_eq!(
            census.interests().len(),
            1,
            "the hostile declaration must have been READ, or nothing renders it",
        );
        assert_eq!(
            census.interests()[0].keyexpr.as_deref(),
            Some(hostile),
            "and read whole -- a truncated keyexpr would defuse the fixture",
        );
        let table = crate::agg::aggregate(&d);
        let coverage = census.coverage(&table);

        let json = CaptureReport::of(&d)
            .with_interests(&census, &coverage, None)
            .to_json();
        crate::payload::json_wellformed(json.as_bytes()).unwrap_or_else(|(at, why)| {
            panic!("the report is not JSON at byte {at}: {why}\n{json}")
        });
        assert!(
            !json.contains("\"injected\":"),
            "the keyexpr opened a field of its own: {json}",
        );
    }

    /// The same rule one plane over: a LOCATOR is a string a peer chose too.
    ///
    /// Held apart from the test above rather than folded into it, because the
    /// two fields are rendered by different code and the escaping was missing
    /// from both independently. A single test covering one of them would have
    /// left the other exactly as it was.
    #[test]
    fn a_locator_that_closes_its_own_string_does_not_reshape_the_report() {
        use wz_session_core::codec_owned::{owned_bytes, owned_string};
        let hostile = "tcp/a\",\"injected\":\"x";
        let zid = [0x55u8, 0x66, 0x77, 0x88];
        let owned: wz_codecs::hello::HelloOwned<wz_codecs::Heap> = wz_codecs::hello::HelloOwned {
            version: 0x09,
            cbyte: (((zid.len() as u8) - 1) << 4) | 0x01,
            zid: owned_bytes(&zid).expect("zid"),
            num_locators: Some(1).into(),
            locators: Some(wz_session_core::held_list::one_entry(
                wz_codecs::locator::LocatorOwned {
                    locator_len: hostile.len() as u64,
                    locator: owned_string(hostile).expect("locator"),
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

        let mut d = crate::Dissection::new();
        // The SCOUT first: a HELLO is read as an ANSWER, so a capture that
        // carries only the answer names no node at all. `node`'s own fixture
        // states the same ordering.
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            0,
            &crate::datagram_tests::udp_packet(
                [192, 168, 1, 5],
                43210,
                crate::datagram_tests::SCOUT_GROUP,
                7446,
                &crate::datagram_tests::scout_message(),
            ),
        );
        d.push_packet(
            crate::link::LINKTYPE_ETHERNET,
            1,
            &crate::datagram_tests::udp_packet(
                [192, 168, 1, 9],
                7447,
                [192, 168, 1, 5],
                43210,
                &wire,
            ),
        );
        d.finish();
        let census = crate::node::nodes(&d);
        assert_eq!(
            census
                .nodes()
                .iter()
                .filter(|n| n.locators.iter().any(|l| l == hostile))
                .count(),
            1,
            "the hostile locator must have been READ: {:?}",
            census.nodes(),
        );

        let json = CaptureReport::of(&d).with_nodes(&census).to_json();
        crate::payload::json_wellformed(json.as_bytes()).unwrap_or_else(|(at, why)| {
            panic!("the report is not JSON at byte {at}: {why}\n{json}")
        });
        assert!(
            !json.contains("\"injected\":"),
            "the locator opened a field of its own: {json}",
        );
    }
}
