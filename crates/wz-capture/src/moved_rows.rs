// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! THE ROWS OF A TABLE THAT MOVED AFTER A CURSOR: what a since-door of a table
//! of few rows keeps, and the members of its document that say which rows
//! those are.
//!
//! Every row it has written has a `row_id`, given the first time the row is
//! seen and never given to another, and a `change_seq`: the number of the last
//! change to the row's text, from one counter that only moves forward. A row
//! that is no longer in the table gets a change sequence too, as a GONE row,
//! kept until a consumer's cursor passes it.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;

/// One row as it was last written.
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

/// The memory of one table's since-door. `I` is what names a row across two
/// calls.
#[derive(Debug)]
pub(crate) struct MovedRows<I> {
    rows: BTreeMap<I, HeldRow>,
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

impl<I> Default for MovedRows<I> {
    fn default() -> Self {
        Self {
            rows: BTreeMap::new(),
            gone: Vec::new(),
            horizon: 0,
            last_row_id: 0,
            last_seq: 0,
        }
    }
}

impl<I: Ord + Clone> MovedRows<I> {
    /// The cursor the last document handed back: the last change sequence given.
    pub(crate) fn through(&self) -> u64 {
        self.last_seq
    }

    /// Forget every row, for a table that begins again: every cursor handed
    /// back before now is answered with the whole of it.
    pub(crate) fn begin_again(&mut self) {
        self.rows.clear();
        self.gone.clear();
        self.horizon = self.next_seq();
    }

    /// Bring the memory up to `written`, the rows of the table now with what
    /// names each and its text, and return each row's `row_id` and
    /// `change_seq`, in order.
    fn absorb(&mut self, written: &[(I, String)]) -> Vec<(u64, u64)> {
        let mut now: BTreeMap<I, HeldRow> = BTreeMap::new();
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

    /// Write, after `"ok":true` in `out`, the members that say what of the
    /// table, `written` in its order, moved after `after_seq`: `window`, the
    /// rows under `name`, and `gone`.
    ///
    /// `window.whole` is `true` when the rows are the whole table and the
    /// consumer replaces what it holds with them: a cursor of 0, a cursor this
    /// memory never handed back (past its last change), and a cursor below a
    /// gone row it no longer keeps. Then every row is written and `gone` is
    /// empty. Otherwise only the rows whose `change_seq` is past the cursor
    /// are written, in the table's order, and every row the consumer holds and
    /// is not told of reads as it did.
    pub(crate) fn write(
        &mut self,
        name: &str,
        written: &[(I, String)],
        after_seq: u64,
        out: &mut String,
    ) {
        let stamps = self.absorb(written);
        let through_seq = self.through();
        let whole = after_seq == 0 || after_seq > through_seq || after_seq < self.horizon;
        let _ = write!(
            out,
            ",\"window\":{{\"after_seq\":{after_seq},\"through_seq\":{through_seq},\
             \"whole\":{whole}}},\"{name}\":["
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
        let gone = self.gone.iter().filter(|went| went.change_seq > after_seq);
        for (i, went) in gone.filter(|_| !whole).enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"row_id\":{},\"change_seq\":{}}}",
                went.row_id, went.change_seq
            );
        }
        out.push(']');
        self.pass(after_seq, whole);
    }
}

/// The digest a row is held by: FNV-1a over its text, as the field document's
/// since-memory holds a row.
const ROW_SEED: u64 = 0xcbf2_9ce4_8422_2325;
