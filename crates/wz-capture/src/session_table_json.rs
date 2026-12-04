// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session table as a document: one row per session, every cell a value or
//! an explicit `null` with the reason beside it.
//!
//! # What a row is
//!
//! See [`crate::session_table`] for the unit and for what is left out. The row's
//! cells are the ones a sessions editor shows, and a consumer maps them without
//! deciding anything:
//!
//! * `initiator`, `acceptor` -- the zid of the end that sent the InitSyn, and of
//!   the end that sent the InitAck;
//! * `link` -- `tcp`, `udp`, `raweth`, `vsock` or `serial`, the same word a
//!   field document's flow carries;
//! * `phase` -- the same words as a field document's `context.phase`;
//! * `encrypted` -- whether the session is in the clear;
//! * `first_seen_ts_ns`, `last_seen_ts_ns` -- the capture instants of the first
//!   and the last packet of the session, so a consumer derives an uptime from a
//!   clock the document states;
//! * `frames`, `bytes` -- the totals, which no retention bound moves;
//! * `zenoh`, `announced_version`, `zenoh_evidence` -- whether the bytes are
//!   zenoh, as the sequential test of [`crate::zenoh_evidence`] reads the row's
//!   evidence (`yes`, `no` or `undecided`), what the version-bearing messages
//!   announced, and the test's sum, thresholds and checks: the field document's
//!   three keys, from the same writer. A row's evidence is its flows' together;
//! * `unit_readings` -- how the framing units READ: `explained`, `residual` and
//!   `undecoded`, each `{"units":N,"bytes":B}`, partitioning the row's units.
//!   The same counts weigh in `zenoh_evidence` as the `unit_reading` check;
//! * `flows` -- the flows the row is made of, each with the flow object every
//!   other document carries and its own `encrypted`, `decryption`,
//!   `key_source`, `bytes`, the three zenoh keys, `unit_readings`,
//!   `direction_basis`, `stream_anomalies` and `unstated`, for a consumer
//!   that joins.
//!
//! # Direction basis
//!
//! A flow's `direction_basis` says how its halves `a` and `b` were told apart
//! ([`crate::session_table::DirectionBasis`]): `endpoints` for every flow read
//! off addresses, and for the serial line `handshake`, `interface_order` or
//! `unknown`, the last when one interface carried both wires.
//!
//! # Decryption
//!
//! A flow's `decryption` is what the decryption pass made of it
//! ([`crate::session_table::DecryptionOutcome`]) and its `key_source` where the
//! secrets that opened it came from ([`crate::tls::KeySource`]). A flow that is
//! not TLS or QUIC states neither, with the reason `not_encrypted`; a verdict
//! still pending is `not_yet_known`; a flow the pass did not open has no
//! source, `not_opened`.
//!
//! # Stream anomalies
//!
//! A flow's `stream_anomalies` is `{"low_to_high":D,"high_to_low":D}`, each `D`
//! `{"retransmits":R,"out_of_order":O,"partial_overlaps":P}`: the event counts
//! of the direction's TCP assembler, the directions those of the flow key. A
//! link that numbers no bytes states `null` with the reason `no_sequence`. A
//! row has no sum of them, because the flows of one session need not share a
//! `low` end. `evicted_stream_anomalies`, beside `dropped_by_limits`, is the
//! same three counts over every flow the table's ceiling evicted, both
//! directions together, so that the flows' counts and it add up to the
//! dissection's health counters.
//!
//! # EVERY KEY IS PRESENT, ALWAYS
//!
//! A cell that cannot be stated is `null`, and the `unstated` list of the row
//! or flow object it sits in holds one `{"cell":...,"reason":...}` for it, so a
//! cell is `null` exactly when it is named there. The words a cell can carry
//! are [`crate::session_table::Cell::reasons`].
//!
//! # A refusal is a value
//!
//! A container that does not read is `{"ok":false,"refusal":...,"message":...}`
//! with a word from the closed set [`Refusal`]. It is a successful diagnosis
//! of the bytes, for the reason the other documents that refuse give: an error
//! code means no string, and a string means the library said something.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;

use crate::session_table::{session_table, Cell, Link, SessionRow, Stated, Unstated, Why};
use crate::tcp::StreamAnomalies;
use crate::{CaptureError, Dissection};

/// Why a container was refused, the closed set.
///
/// Three, and they are what a caller does differently: `not_a_capture` is the
/// wrong file, `truncated` is a file cut short (a download that did not finish,
/// a capture still being written), and `damaged` is a file whose own structure
/// contradicts itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The bytes are not a pcap or a pcapng.
    NotACapture,
    /// The container ends inside a header or a record.
    Truncated,
    /// The container's own lengths or references do not hold together.
    Damaged,
}

impl Refusal {
    /// The word this refusal is written as.
    pub const fn name(self) -> &'static str {
        match self {
            Refusal::NotACapture => "not_a_capture",
            Refusal::Truncated => "truncated",
            Refusal::Damaged => "damaged",
        }
    }

    /// Every refusal, from an exhaustive match.
    pub fn all() -> [Refusal; 3] {
        let one = |r: Refusal| match r {
            Refusal::NotACapture => Refusal::NotACapture,
            Refusal::Truncated => Refusal::Truncated,
            Refusal::Damaged => Refusal::Damaged,
        };
        [
            one(Refusal::NotACapture),
            one(Refusal::Truncated),
            one(Refusal::Damaged),
        ]
    }

    /// Every word, sorted.
    pub fn names() -> alloc::vec::Vec<&'static str> {
        let mut words: alloc::vec::Vec<&'static str> =
            Self::all().iter().map(|r| r.name()).collect();
        words.sort_unstable();
        words
    }

    /// The refusal a reader's error is.
    ///
    /// Exhaustive over both formats' errors, so an error added to either reader
    /// stops this compiling until somebody says which of the three it is.
    pub fn of(error: CaptureError) -> Self {
        use crate::pcap::PcapError;
        use crate::pcapng::PcapngError;
        match error {
            CaptureError::Pcap(e) => match e {
                PcapError::TruncatedFileHeader
                | PcapError::TruncatedRecordHeader { .. }
                | PcapError::TruncatedRecord { .. } => Refusal::Truncated,
                // Two captures of two formats joined are not one capture: the
                // caller hands them over one container at a time.
                PcapError::BadMagic(_)
                | PcapError::LooksLikePcapNg
                | PcapError::PcapngAfterPcap { .. } => Refusal::NotACapture,
            },
            CaptureError::Pcapng(e) => match e {
                PcapngError::Truncated { .. } => Refusal::Truncated,
                PcapngError::NotPcapng { .. }
                | PcapngError::BadByteOrderMagic { .. }
                | PcapngError::PcapAfterPcapng { .. } => Refusal::NotACapture,
                PcapngError::BadBlockLength { .. }
                | PcapngError::LengthMismatch { .. }
                | PcapngError::UnknownInterface { .. }
                | PcapngError::BadCapturedLength { .. }
                | PcapngError::SimplePacketWithoutInterface { .. } => Refusal::Damaged,
            },
        }
    }
}

/// An instant, through the integer door.
///
/// ONE call site for both instants of a row: a nanosecond clock since 1970 is
/// about 1.7e18, past what a reader on doubles holds exactly, so the cell is a
/// number while it is exact and a string of the same digits once it is not.
/// Counts stay bare numbers, as the header's integer paragraph says.
fn push_instant(ns: u64, out: &mut String) {
    wz_session_core::json::u64_into(ns, out);
}

/// One cell: its value, or `null` and a note of why, to be listed under
/// `unstated` when the row closes.
fn push_cell<T>(
    out: &mut String,
    unstated: &mut Vec<(Cell, Unstated)>,
    cell: Cell,
    stated: &Stated<T>,
    write: impl FnOnce(&T, &mut String),
) {
    let _ = write!(out, "\"{}\":", cell.key());
    match stated {
        Ok(value) => write(value, out),
        Err(reason) => {
            debug_assert!(
                cell.reasons().contains(reason),
                "{} cannot carry {}",
                cell.key(),
                reason.name()
            );
            unstated.push((cell, *reason));
            out.push_str("null");
        }
    }
}

fn push_zid(zid: &[u8], out: &mut String) {
    out.push('"');
    out.push_str(&wz_session_core::zid_hex::zid_to_zenoh_hex(zid));
    out.push('"');
}

/// An `unstated` list: one `{"cell":...,"reason":...}` per cell written `null`.
fn push_unstated(unstated: &[(Cell, Unstated)], out: &mut String) {
    out.push_str(",\"unstated\":[");
    for (i, (cell, reason)) in unstated.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"cell\":\"{}\",\"reason\":\"{}\"}}",
            cell.key(),
            reason.name()
        );
    }
    out.push(']');
}

/// One set of stream anomaly counters, as bare numbers: they count events this
/// library measured.
fn push_anomalies(a: &StreamAnomalies, out: &mut String) {
    let _ = write!(
        out,
        "{{\"retransmits\":{},\"out_of_order\":{},\"partial_overlaps\":{}}}",
        a.retransmits, a.out_of_order, a.partial_overlaps
    );
}

/// One flow object of a row.
fn push_link(link: &Link, out: &mut String) {
    let mut unstated: Vec<(Cell, Unstated)> = Vec::new();
    out.push_str("{\"flow\":");
    crate::census_json::push_flow(&link.flow, out);
    let _ = write!(out, ",\"encrypted\":\"{}\",", link.encryption.name());
    push_cell(
        out,
        &mut unstated,
        Cell::Decryption,
        &link.decryption,
        |outcome, o| {
            let _ = write!(o, "\"{}\"", outcome.name());
        },
    );
    out.push(',');
    push_cell(
        out,
        &mut unstated,
        Cell::KeySource,
        &link.key_source,
        |source, o| {
            let _ = write!(o, "\"{}\"", source.name());
        },
    );
    let _ = write!(out, ",\"bytes\":{}", link.bytes);
    crate::fields_json::push_zenoh(link.versions, &link.evidence, out);
    crate::fields_json::push_unit_readings(link.readings, out);
    let _ = write!(
        out,
        ",\"direction_basis\":\"{}\",",
        link.direction_basis.name()
    );
    push_cell(
        out,
        &mut unstated,
        Cell::StreamAnomalies,
        &link.stream_anomalies,
        |a, o| {
            o.push_str("{\"low_to_high\":");
            push_anomalies(&a.low_to_high, o);
            o.push_str(",\"high_to_low\":");
            push_anomalies(&a.high_to_low, o);
            o.push('}');
        },
    );
    push_unstated(&unstated, out);
    out.push('}');
}

fn push_row(row: &SessionRow, out: &mut String) {
    let mut unstated: Vec<(Cell, Unstated)> = Vec::new();
    out.push('{');
    push_cell(
        out,
        &mut unstated,
        Cell::Initiator,
        &row.initiator,
        |z, o| {
            push_zid(z, o);
        },
    );
    out.push(',');
    push_cell(out, &mut unstated, Cell::Acceptor, &row.acceptor, |z, o| {
        push_zid(z, o);
    });
    out.push(',');
    push_cell(out, &mut unstated, Cell::Link, &row.link, |k, o| {
        let _ = write!(o, "\"{}\"", k.name());
    });
    out.push(',');
    push_cell(out, &mut unstated, Cell::Phase, &row.phase, |p, o| {
        let _ = write!(o, "\"{}\"", crate::fields_json::phase_word(*p).name());
    });
    let _ = write!(out, ",\"encrypted\":\"{}\",", row.encryption.name());
    push_cell(
        out,
        &mut unstated,
        Cell::FirstSeen,
        &row.first_seen_ns,
        |ns, o| push_instant(*ns, o),
    );
    out.push(',');
    push_cell(
        out,
        &mut unstated,
        Cell::LastSeen,
        &row.last_seen_ns,
        |ns, o| push_instant(*ns, o),
    );
    out.push(',');
    push_cell(out, &mut unstated, Cell::Frames, &row.frames, |n, o| {
        let _ = write!(o, "{n}");
    });
    let _ = write!(out, ",\"bytes\":{}", row.bytes);
    crate::fields_json::push_zenoh(row.versions, &row.evidence, out);
    crate::fields_json::push_unit_readings(row.readings, out);
    push_unstated(&unstated, out);
    out.push_str(",\"flows\":[");
    for (i, link) in row.links.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_link(link, out);
    }
    out.push_str("]}");
}

/// The session table of a dissection.
///
/// `dropped_by_limits` is the SAME group every other document carries, from the
/// same emitter: a flow the table's ceiling evicted has no row, so a table made
/// short by it must say so in the one place a consumer already looks.
pub fn session_table_json(d: &Dissection) -> String {
    let table = session_table(d);
    let mut out = String::from("{");
    crate::doc_revision::envelope_into(crate::doc_revision::SESSION_TABLE, &mut out);
    out.push_str(",\"ok\":true,\"sessions\":[");
    for (i, row) in table.rows.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_row(row, &mut out);
    }
    out.push(']');
    push_table_foot(d, &table, &mut out);
    out
}

/// What follows the rows in every session table document, and closes it.
fn push_table_foot(d: &Dissection, table: &crate::session_table::SessionTable, out: &mut String) {
    out.push_str(",\"excluded\":[");
    for (i, why) in Why::all().into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"why\":\"{}\",\"count\":{}}}",
            why.name(),
            table.excluded.count(why)
        );
    }
    out.push_str("],\"dropped_by_limits\":");
    out.push_str(&crate::report::dropped_by_limits_json(d));
    // The flows the ceiling evicted have no row, so their counters are stated
    // once for the document: with every TCP flow's two directions they add up
    // to the dissection's health counters, read here at the same instant.
    out.push_str(",\"evicted_stream_anomalies\":");
    push_anomalies(&d.evicted_stream_anomalies(), out);
    out.push('}');
}

/// What names a row across two calls of [`session_table_since_json`]: the
/// session's zid pair, or, for a row of one flow whose session is not known,
/// the flow and the instance of it the dissection holds
/// ([`Dissection::flow_birth`]), so a flow dropped and opened again under the
/// same key is another row.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum RowIdentity {
    Pair(crate::session_table::PairKey),
    Flow(crate::link::FlowKey, Option<u64>),
    /// A row of no flow, which [`session_table`] never makes: named so that
    /// the memory needs no panic.
    Unlinked,
}

impl RowIdentity {
    fn of(d: &Dissection, row: &SessionRow) -> Self {
        match row.links.first() {
            Some(link) => match &link.pair {
                Some(pair) => RowIdentity::Pair(pair.clone()),
                None => RowIdentity::Flow(link.flow, d.flow_birth(&link.flow)),
            },
            None => RowIdentity::Unlinked,
        }
    }
}

/// One row as [`SessionTableMemory`] last wrote it.
#[derive(Debug, Clone, Copy)]
struct HeldRow {
    row_id: u64,
    change_seq: u64,
    digest: u64,
}

/// A row that went: its id and the change sequence it went at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GoneRow {
    row_id: u64,
    change_seq: u64,
}

/// THE SESSION TABLE'S SINCE-MEMORY: what [`session_table_since_json`] needs
/// to write only the rows that moved after a consumer's cursor.
///
/// Every row it has written has a `row_id`, given the first time the row is
/// seen and never given to another, and a `change_seq`: the number of the
/// last change to the row's text, from one counter that only moves forward.
/// A row that is no longer in the table (a ceiling dropped its flows, the
/// containers holding them were released, or its one flow now stands in the
/// row of a session) gets a change sequence too, as a GONE row, kept until a
/// consumer's cursor passes it.
#[derive(Debug, Default)]
pub struct SessionTableMemory {
    rows: alloc::collections::BTreeMap<RowIdentity, HeldRow>,
    /// The rows that went and that a cursor has not passed yet, in the order
    /// they went.
    gone: Vec<GoneRow>,
    /// The highest change sequence of a gone row no longer kept: a consumer
    /// whose cursor is below it may hold a row that went without being told.
    horizon: u64,
    /// The last `row_id` given.
    last_row_id: u64,
    /// The last change sequence given: the cursor a document hands back.
    last_seq: u64,
}

impl SessionTableMemory {
    /// A memory that has written nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// The cursor the last document handed back: the last change sequence given.
    pub fn through(&self) -> u64 {
        self.last_seq
    }

    /// Bring the memory up to `written`, the rows of the table now with what
    /// names each and its text, and return each row's `row_id` and
    /// `change_seq`, in order.
    fn absorb(&mut self, written: &[(RowIdentity, String)]) -> Vec<(u64, u64)> {
        let mut now: alloc::collections::BTreeMap<RowIdentity, HeldRow> =
            alloc::collections::BTreeMap::new();
        let mut out = Vec::with_capacity(written.len());
        for (identity, text) in written {
            let digest = crate::fields_json::fnv1a(ROW_SEED, text.as_bytes());
            let held = match self.rows.remove(identity) {
                Some(held) if held.digest == digest => held,
                Some(held) => HeldRow {
                    row_id: held.row_id,
                    change_seq: self.next_seq(),
                    digest,
                },
                None => {
                    self.last_row_id += 1;
                    HeldRow {
                        row_id: self.last_row_id,
                        change_seq: self.next_seq(),
                        digest,
                    }
                }
            };
            debug_assert!(!now.contains_key(identity), "two rows of one name");
            out.push((held.row_id, held.change_seq));
            now.insert(identity.clone(), held);
        }
        for (_, went) in core::mem::replace(&mut self.rows, now) {
            let change_seq = self.next_seq();
            self.gone.push(GoneRow {
                row_id: went.row_id,
                change_seq,
            });
        }
        out
    }

    fn next_seq(&mut self) -> u64 {
        self.last_seq += 1;
        self.last_seq
    }

    /// Let go of the gone rows a consumer at `after_seq` has been told of, or
    /// of every one when the document it is given is the whole table.
    fn pass(&mut self, after_seq: u64, whole: bool) {
        let horizon = &mut self.horizon;
        self.gone.retain(|went| {
            let keep = !whole && went.change_seq > after_seq;
            if !keep {
                *horizon = (*horizon).max(went.change_seq);
            }
            keep
        });
    }
}

/// The digest a row is held by: FNV-1a over its text, as the field document's
/// since-memory holds a row.
const ROW_SEED: u64 = 0xcbf2_9ce4_8422_2325;

/// THE ROWS OF THE SESSION TABLE THAT MOVED AFTER `after_seq`, by the same
/// writer as [`session_table_json`]: each row written in full, as that
/// document writes it, behind its `row_id` and `change_seq`.
///
/// `window` says which changes the document holds: `after_seq`, the cursor
/// asked from, `through_seq`, the cursor to ask from next ([`SessionTableMemory::through`]),
/// and `whole`. `gone` lists the rows that went after the cursor, each as its
/// `row_id` and `change_seq`.
///
/// `whole` is `true` when the document is the whole table and the consumer
/// replaces what it holds with it: a cursor of 0, a cursor this memory never
/// handed back (past its last change), and a cursor below a gone row it no
/// longer keeps. Then every row is written and `gone` is empty, and at a
/// cursor of 0 the rows are the full door's, in its order. Otherwise only the
/// rows whose `change_seq` is past the cursor are written, in the table's
/// order, and every row the consumer holds and is not told of reads as it did.
/// `excluded`, `dropped_by_limits` and `evicted_stream_anomalies` are the
/// full door's, always.
pub fn session_table_since_json(
    d: &Dissection,
    memory: &mut SessionTableMemory,
    after_seq: u64,
) -> String {
    let table = session_table(d);
    let written: Vec<(RowIdentity, String)> = table
        .rows
        .iter()
        .map(|row| {
            let mut text = String::new();
            push_row(row, &mut text);
            (RowIdentity::of(d, row), text)
        })
        .collect();
    let stamps = memory.absorb(&written);
    let through_seq = memory.through();
    let whole = after_seq == 0 || after_seq > through_seq || after_seq < memory.horizon;
    let mut out = String::from("{");
    crate::doc_revision::envelope_into(crate::doc_revision::SESSION_TABLE, &mut out);
    let _ = write!(
        out,
        ",\"ok\":true,\"window\":{{\"after_seq\":{after_seq},\"through_seq\":{through_seq},\
         \"whole\":{whole}}},\"sessions\":["
    );
    let mut first = true;
    for ((_, text), (row_id, change_seq)) in written.iter().zip(&stamps) {
        if !whole && *change_seq <= after_seq {
            continue;
        }
        if !first {
            out.push(',');
        }
        first = false;
        // The full door's row, behind the two members that name it.
        let _ = write!(out, "{{\"row_id\":{row_id},\"change_seq\":{change_seq},");
        out.push_str(&text[1..]);
    }
    out.push_str("],\"gone\":[");
    if !whole {
        for (i, went) in memory
            .gone
            .iter()
            .filter(|went| went.change_seq > after_seq)
            .enumerate()
        {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"row_id\":{},\"change_seq\":{}}}",
                went.row_id, went.change_seq
            );
        }
    }
    out.push(']');
    memory.pass(after_seq, whole);
    push_table_foot(d, &table, &mut out);
    out
}

/// The document a container that did not read comes to.
///
/// Beside [`session_table_json`] and not folded into a function that takes bytes,
/// so that a door reading a container under a ceiling constructs its own
/// dissection where the bound is chosen, as every other bounded door does: the
/// parity gate that holds every bounded door to saying what its ceiling cost
/// finds a door by that constructor.
pub fn refusal_json(error: CaptureError) -> String {
    let mut out = String::from("{");
    crate::doc_revision::envelope_into(crate::doc_revision::SESSION_TABLE, &mut out);
    let _ = write!(
        out,
        ",\"ok\":false,\"refusal\":\"{}\",\"message\":",
        Refusal::of(error).name()
    );
    wz_session_core::json::escape_into(&alloc::format!("{error:?}"), &mut out);
    out.push('}');
    out
}
