// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The TRANSFERS of a capture as a document: one row per described transfer
//! ([`crate::transfer_ledger`]), from its first message to its last.
//!
//! The field document says of each message which transfer it is of; this says
//! of each transfer what became of it. What its messages SAID is under their
//! own names (`offer`, `receivers`, `end`, `abort`), each with where it was
//! said and how often; what this library makes of them is under `judged`, and
//! what a receiver's part came to is the one word beside its number
//! ([`crate::transfer_part`]).

use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::doc_out::{DocOut, JsonOut};
use wz_session_core::passive::Direction;

use crate::e2e_plane::E2eMemory;
use crate::fields_json::{push_roles, RowCoordinates};
use crate::moved_rows::MovedRows;
use crate::payload::formats::FormatMap;
use crate::transfer_ledger::{At, GivenUp, Made, Said, Transfer, TransferLedger};
use crate::Dissection;

/// What one row is written with.
struct Reading<'r> {
    ids: Option<&'r dyn RowCoordinates>,
    list: usize,
    binding: &'r crate::payload::formats::TransferBinding,
}

impl Reading<'_> {
    fn at<W: DocOut>(&self, at: &At, out: &mut W) {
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
        if let Some(ids) = self.ids {
            out.key("seq");
            match ids.row_seq(self.list, at.produced) {
                Some(seq) => out.uint(seq),
                None => out.null(),
            }
        }
        out.close_map();
    }

    fn said<W: DocOut>(&self, key: &str, said: Option<&Said>, out: &mut W) {
        self.said_by(key, None, said, out);
    }

    fn given_up<W: DocOut>(&self, given: Option<&GivenUp>, out: &mut W) {
        self.said_by(
            "abort",
            given.map(|g| g.by.word()),
            given.map(|g| &g.said),
            out,
        );
    }

    fn said_by<W: DocOut>(&self, key: &str, by: Option<&str>, said: Option<&Said>, out: &mut W) {
        out.key(key);
        let Some(said) = said else {
            out.null();
            return;
        };
        out.open_map();
        if let Some(by) = by {
            out.key("given_up_by");
            out.text(by);
        }
        self.at(&said.at, out);
        out.key("times");
        out.uint(said.times);
        push_roles(self.binding, &said.roles, out);
        out.close_map();
    }

    fn made<W: DocOut>(&self, made: Option<&Made>, out: &mut W) {
        out.key("joined");
        let Some(made) = made else {
            out.null();
            return;
        };
        out.open_map();
        self.at(&made.at, out);
        out.key("whole_bytes");
        out.uint(made.bytes);
        out.key("target");
        match made.target {
            Some(target) => out.uint_exact(target),
            None => out.null(),
        }
        out.key("target_keyexpr");
        out.opt_text(made.key.as_deref().ok());
        out.key("target_cause");
        out.opt_text(made.key.as_ref().err().map(|why| why.word()));
        out.close_map();
    }
}

/// One row.
fn push_row<W: DocOut>(
    d: &Dissection,
    ids: Option<&dyn RowCoordinates>,
    transfer: &Transfer,
    now_ns: Option<u64>,
    out: &mut W,
) {
    let list = transfer.key.list;
    let reading = Reading {
        ids,
        list,
        binding: &transfer.binding,
    };
    out.open_map();
    out.key("flow");
    match d.message_lists_with_origin().nth(list) {
        Some((flow, _, _)) => crate::census_json::write_flow(&flow, out),
        None => out.null(),
    }
    if let Some(ids) = ids {
        out.key("list_id");
        match ids.list_id(list) {
            Some(id) => out.uint(id),
            None => out.null(),
        }
    }
    out.key("sender_end");
    out.text(crate::census_json::dir_name(if transfer.key.from_low {
        Direction::A
    } else {
        Direction::B
    }));
    out.key("protocol");
    out.text(transfer.binding.protocol.name());
    out.key("id");
    match transfer.id {
        Some(id) => out.uint_exact(id),
        None => out.null(),
    }
    out.key("state");
    out.text(transfer.state().word());
    out.key("begun");
    out.open_map();
    reading.at(&transfer.begun, out);
    out.close_map();
    out.key("last");
    out.open_map();
    reading.at(&transfer.last, out);
    out.close_map();
    reading.said("offer", transfer.offer.as_ref(), out);
    out.key("offer_seen");
    out.opt_bool(transfer.offer_seen());
    out.key("receivers");
    out.open_array();
    for receiver in &transfer.receivers {
        out.open_map();
        out.key("receiver");
        match receiver.number {
            Some(number) => out.uint_exact(number),
            None => out.null(),
        }
        out.key("offer_seen");
        out.opt_bool(transfer.offer_seen_to(receiver));
        out.key("ended_as");
        out.text(receiver.part().ended_as().word());
        out.key("reopened");
        out.uint(receiver.part().reopened());
        reading.said("answer", receiver.answer.as_ref(), out);
        reading.said("end_answer", receiver.end_answer.as_ref(), out);
        reading.given_up(receiver.abort.as_ref(), out);
        reading.said("abort_answer", receiver.abort_answer.as_ref(), out);
        out.close_map();
    }
    out.close_array();
    out.key("unlisted");
    out.uint(transfer.unlisted);
    reading.said("end", transfer.end.as_ref(), out);
    reading.given_up(transfer.abort.as_ref(), out);
    let pieces = &transfer.pieces;
    out.key("judged");
    out.open_map();
    out.key("pieces");
    out.uint(pieces.seen);
    out.key("repeated_pieces");
    out.uint(pieces.repeated);
    out.key("faulty_pieces");
    out.uint(pieces.faulty);
    out.key("received_bytes");
    out.uint(pieces.bytes);
    out.key("missing_ranges");
    out.open_array();
    for (from, to) in &pieces.missing {
        out.open_array();
        out.uint(*from);
        out.uint(*to);
        out.close_array();
    }
    out.close_array();
    reading.made(transfer.whole.as_ref(), out);
    out.key("longest_silence_ns");
    match transfer.longest_silence_ns() {
        Some(ns) => out.uint_exact(ns),
        None => out.null(),
    }
    out.key("past_lease");
    match transfer.is_past_lease(now_ns) {
        Some(past) => out.bool(past),
        None => out.null(),
    }
    out.close_map();
    out.close_map();
}

/// What follows the rows, and closes the document.
fn push_foot(d: &Dissection, let_go: u64, out: &mut String) {
    JsonOut::members_onto(out, |out| {
        out.key("let_go");
        out.uint(let_go);
    });
    out.push_str(",\"dropped_by_limits\":");
    out.push_str(&crate::report::dropped_by_limits_json(d));
    out.push('}');
}

fn head() -> String {
    let mut out = String::from("{");
    crate::doc_revision::envelope_into(crate::doc_revision::TRANSFERS, &mut out);
    out.push_str(",\"ok\":true");
    out
}

/// The transfers of `dissection` that `map` describes, in the order they
/// began.
pub fn transfers_json(dissection: &Dissection, map: &FormatMap<'_>) -> String {
    let mut out = head();
    out.push_str(",\"transfers\":[");
    let mut let_go = 0;
    if map.has_transfer_rules() {
        let grouping = crate::node::session_grouping(dissection);
        let mut fold = crate::payload::PayloadFold::judging_everything(dissection, &grouping, map);
        crate::ordered_fold::fold_whole_capture(&mut fold, dissection, &grouping);
        if let Some(ledger) = fold.transfers() {
            let_go = ledger.let_go();
            for (i, transfer) in ledger.transfers().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                JsonOut::value_onto(&mut out, |w| {
                    push_row(dissection, None, transfer, ledger.now_ns(), w);
                });
            }
        }
    }
    out.push(']');
    push_foot(dissection, let_go, &mut out);
    out
}

/// What names a row across two calls: the flow it travelled, which transfer of
/// it, and the message it began with.
type RowName = (crate::link::FlowKey, (bool, usize, u64), At);

/// The memory of [`transfers_since_json`].
#[derive(Debug, Default)]
pub struct TransfersMemory {
    /// The declaration text the rows are for.
    text: Option<String>,
    moved: MovedRows<RowName>,
}

impl TransfersMemory {
    /// A memory that has written nothing.
    pub fn new() -> Self {
        Self::default()
    }
}

/// The transfers the declarations `text` describes that moved after
/// `after_seq`, each written whole as [`transfers_json`] writes it, with the
/// row numbers of `ids`, behind its `row_id` and `change_seq`; and the
/// `window` and the `gone` of every since-door of a table.
///
/// `judge` is the handle's judge under `text`, brought up to the capture.
/// Another text is another table, written whole.
pub fn transfers_since_json(
    dissection: &Dissection,
    ids: &dyn RowCoordinates,
    judge: &E2eMemory,
    text: &str,
    after_seq: u64,
    memory: &mut TransfersMemory,
) -> String {
    if memory.text.as_deref() != Some(text) {
        if memory.text.is_some() {
            memory.moved.begin_again();
        }
        memory.text = Some(String::from(text));
    }
    let ledger = judge.transfers();
    let flows: Vec<_> = dissection
        .message_lists_with_origin()
        .map(|(flow, _, _)| flow)
        .collect();
    let written: Vec<(RowName, String)> = ledger
        .into_iter()
        .flat_map(TransferLedger::transfers)
        .filter_map(|transfer| {
            let key = transfer.key;
            let name = (
                *flows.get(key.list)?,
                (key.from_low, key.protocol, key.id),
                transfer.begun,
            );
            let now_ns = ledger.and_then(TransferLedger::now_ns);
            let mut row = String::new();
            JsonOut::value_onto(&mut row, |w| {
                push_row(dissection, Some(ids), transfer, now_ns, w);
            });
            Some((name, row))
        })
        .collect();
    let mut out = head();
    memory
        .moved
        .write("transfers", &written, after_seq, &mut out);
    push_foot(
        dissection,
        ledger.map_or(0, TransferLedger::let_go),
        &mut out,
    );
    out
}
