// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `discard-site`: every site that discards captured evidence accounts for it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! discard_site_lint`. It is the port of the script of the same name, whose output it gave byte for
//! byte; that script is deleted, and the rule is this file's. It takes no option and reads no argv.
//!
//! # The rule
//!
//! Every site that discards captured evidence accounts for it. A removal from a collection inside
//! `crates/wz-capture/src/**` (`.drain(`, `.remove(`, `.pop(`, `.pop_front(`, `.swap_remove(`,
//! `.retain(`) whose statement window holds no accounting token is a finding unless it is
//! registered with its reason. `mem::take` is not a removal in this sense: it moves the whole
//! collection to a caller that still holds it.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's: the tracked files under the scanned directories and the
//!    untracked ones git does not ignore, where the Python globs the disk (an ignored `.rs` file
//!    under `crates/wz-capture/src` is read by the Python only). A directory is "readable" when
//!    the corpus holds a file under it.
//! 2. A file that is not UTF-8 is skipped here; the Python dies on it with a traceback.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

/// The scanned crates' source directories.
const SRCS: [&str; 4] = [
    "crates/wz-capture/src",
    "crates/wz-capi-dissect/src",
    "crates/wz-analyze/src",
    "crates/wz-replay/src",
];

/// Single files of crates the scan does not take whole.
const SRC_FILES: [&str; 5] = [
    "crates/wz-session-core/src/passive_messages.rs",
    "crates/wz-session-core/src/chunk_log.rs",
    "crates/wz-session-core/src/column_log.rs",
    "crates/wz-app-schema/src/proto_parse.rs",
    "crates/wz-app-schema/src/proto_schema.rs",
];

static REMOVAL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\.(drain|remove|pop|pop_front|swap_remove|retain)\s*\(",
        pyre::NONE,
    )
});

/// Anything that counts, censuses or hands the removed value to something that does.
const ACCOUNTING: [&str; 11] = [
    "self.drops.",
    "dropped_frames",
    "self.dropped[",
    "self.stats.",
    "self.discarded +=",
    ".add(&",
    "census",
    "self.base +=",
    "*lost +=",
    "ended.push(",
    "Released::of_",
];

/// (crate-qualified file, the exact stripped source line, why it owes nothing).
pub const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "wz-capture/exit.rs",
        "self.stamps.remove(idx);",
        "A flow leaving the flow table takes its revision stamps with it (round 4874): the stamps say when that row was born and last changed, and the row itself leaves beside them as the `Exiting` its caller must retire. The stamps are bookkeeping of the row, not evidence read from a capture.",
    ),
    (
        "wz-capture/moved_rows.rs",
        "let held = match self.rows.remove(identity) {",
        "The since-memory of a table (the session table's and the transfers') moves each row it held into the table of the rows now written (round 4874): a row still written is inserted again under the same name, and a held row no longer written is pushed to `gone` with a change sequence, which the since document reports. Nothing held leaves without one of the two.",
    ),
    (
        "wz-capture/moved_rows.rs",
        "self.gone.retain(|went| {",
        "The since-memory of a table lets go of a gone row once a consumer at a cursor past its change sequence has been told of it, or once the whole table is written (round 4874); `horizon` advances to every sequence let go, so a cursor below it is answered with the whole table.",
    ),
    (
        "wz-capture/transfer_ledger.rs",
        "let _ = self.kept.remove(&number);",
        "The transfer ledger keeps a bounded number of transfers and lets go of the one least lately heard of: the next line counts it in `let_go`, which the transfers document states, and the messages themselves stay on their rows.",
    ),
    (
        "wz-capture/transfer_ledger.rs",
        "let _ = self.current.remove(&key);",
        "The name of the transfer in the entry above, let go with it so a later message of that id begins another; the pieces it had not joined are ended beside the removal and reported as `ended_transfers`.",
    ),
    (
        "wz-capture/transfer_ledger.rs",
        "let number = self.current.remove(&key)?;",
        "A transfer offered anew under its id gives up the name only: the transfer stays in the ledger, marked superseded, and is a row of the transfers document.",
    ),
    (
        "wz-capture/transfer_ledger.rs",
        "taken.ended.splice(0..0, told.taken.ended.drain(..));",
        "The transfers a message ended, moved into the list its verdict reports, before the ones joining it ended. Nothing is dropped.",
    ),
    (
        "wz-capture/heads_tests.rs",
        "whole.extend(members.drain(2..));",
        "A test consumer rebuilding a flow written with `head_unchanged` from the head it holds: the drained members are the flow's new rows, moved into the rebuilt flow between the held head's parts. Nothing is dropped.",
    ),
    (
        "wz-capture/session_table_tests.rs",
        "self.rows.remove(&id).is_some(),",
        "A test consumer applying a since document's `gone` list to the rows it holds, asserting each gone row was one it held: the removal is what the document told it to do, and the assertion is the check.",
    ),
    (
        "wz-capture/ros_type_hash.rs",
        "while let Some(next) = queue.pop() {",
        "The RIHS01 hash collects every type a ROS type reaches with a work list: a name leaves the list when its definition is read into the set of referenced types, or is skipped because that set already holds it. Nothing read from a capture is dropped; a name no declared definition defines is returned as the refusal.",
    ),
    (
        "wz-capture/ros_msg.rs",
        "inside.pop();",
        "The check that a ROS message definition does not contain itself walks the messages its fields name depth first, holding the path it is on; a name leaves that path when the walk returns from it. The path is the walk's own position, not evidence read from a capture, and a cycle it finds is returned as the refusal before anything is popped.",
    ),
    (
        "wz-capture/tcp_facts.rs",
        "peer.pending.pop_front();",
        "A direction's small segment leaves the queue of segments awaiting their acknowledgement when an acknowledgement covers it (round 4535): it was queued only to time that answer, and the gap is kept in `gaps` or counted in `gaps_more` beside the removal. Two answers give no gap: an acknowledgement stamped before its segment, a capture clock that stepped back, and an acknowledging packet the capture gave no time; neither is a time of the connection.",
    ),
    (
        "wz-capture/tcp_facts.rs",
        "self.resent.pop_front();",
        "A direction remembers its last RESENT_HELD retransmissions only so a D-SACK can mark the one it names; the oldest leaves when a new one comes. The retransmission itself is counted in `retransmits` and kept in `events` or counted in `more` beside the removal, so nothing read from the capture goes; a D-SACK naming a retransmission older than those marks nothing, as the module doc states.",
    ),
    (
        "wz-capture/tcp_facts.rs",
        "self.sent.pop_front();",
        "A direction remembers the first transmissions of its last SENT_HELD unacknowledged segments only to time a resend of them: a segment leaves when the peer acknowledges it, and the oldest when a new one comes. Neither is evidence read from the capture; a resend of data no longer remembered is untimed (`since_sent_ns` None), so it is neither a probe nor early, as the module doc states.",
    ),
    (
        "wz-capture/segment_chain.rs",
        "let _ = self.closed.remove(&key);",
        "The segment chain lets go of what a query's final closed, kept for the rows a ceiling has taken from the front of its list (round 4485), on the reason of the `judged` entry below: the row is no longer held, so no later document can read it again, and the transfers it ended were written as `ended_transfers` when the row was written.",
    ),
    (
        "wz-capture/tls.rs",
        "self.spans.drain(..cut);",
        "A continuing decryption pass lets go of the record coordinates of plaintext its session has already framed (round 4486): every message framed from it was mapped to its record when it was framed, and the records and the plaintext are untouched. The three lists are one mapping, cut together.",
    ),
    (
        "wz-capture/tls.rs",
        "self.ends.drain(..cut.min(self.ends.len()));",
        "The second list of the mapping in the entry above, cut with it.",
    ),
    (
        "wz-capture/tls.rs",
        "self.instants.drain(..cut.min(self.instants.len()));",
        "The third list of the mapping in the entries above, cut with them.",
    ),
    (
        "wz-capture/tls_handshake.rs",
        "self.held[layer][d].drain(..4 + len);",
        "A whole handshake message leaving the bytes held until it was whole: it was copied into the body the next line parses, so nothing leaves unread. Bytes that overflow the bound are a separate site, counted as `overflowed` for that direction.",
    ),
    (
        "wz-capture/segment_chain.rs",
        "let _ = self.judged.remove(&key);",
        "The segment chain lets go of the verdict it kept for each piece of a row a ceiling has taken from the front of its list: the row is no longer held, so no later document can write it again, and the pieces themselves were judged and reported when the row was written. Nothing a call can still ask for is lost.",
    ),
    (
        "wz-capture/field_values.rs",
        "fold.held.retain(|h| {",
        "The values door gives up the payloads of the rows a caller's cursor has passed: they were written to that caller under an earlier cursor, and the capture's own evidence (the rows, the census) is untouched. A cursor below the one last asked begins the walk again, so nothing a later call can ask for is lost.",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "Store::Held(log) => Ok(log.pop_front()?),",
        "R311y723 — THE DOOR ITSELF. This removal accounts for nothing on purpose: it hands back a `#[must_use] Discarded` whose destructor PANICS unless the caller took the frame, so the obligation is moved into the type system rather than discharged here. Registering the one site that makes every other site impossible to get wrong",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "Store::Indexed(index) => index.pop_front(first_produced, source)?,",
        "Open-debt item 924, step 4b — THE DOOR ITSELF, for a list that keeps index entries: the row is read again and handed back in the same `#[must_use] Discarded` receipt as the line above",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let _ = self.entries.pop_front();",
        "Open-debt item 924, step 4b — the STORAGE under the door: the oldest row's index entry leaves with the row, which `Index::pop_front` read again (or took whole) and hands to `discard_oldest`'s receipt",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.held.remove(&first_produced).map(Ok)",
        "Open-debt item 924, step 4b — the STORAGE under the door: the oldest row, kept whole, is the value returned to `discard_oldest`, which hands it back inside the receipt",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let sparse = self.sparse.remove(&first_produced);",
        "Open-debt item 924, step 4b — the facts kept apart for the row the door is taking. The row was read again with them before this line; what reading the rest of its unit still needs of them is kept in the cut below, and nothing else reads them",
    ),
    (
        "wz-capture/lib.rs",
        "self.bytes.drain(..cut);",
        "Open-debt item 924, D8 — a recovered QUIC stream's kept plaintext before the oldest message the list still holds: the messages that stood there were discarded through `discard_oldest` and counted in `drops.frames`, and no held message reads these bytes",
    ),
    (
        "wz-capture/e2e_plane.rs",
        ".retain(|&(at, produced, _), _| at != list || produced >= first_held);",
        "Open-debt item 924, D9 — the end-to-end judgements the payload plane's judge kept of rows a front trim has taken (`E2eJudgements::forget_before`): the rows are gone and counted where they went, and a judgement is read only for its own row, so no reader can ask for one again",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let _ = self.log.pop_front();",
        "Open-debt item 924, D9 — the chain fact of the row the door is taking (`ChainRows::release_through`): the row itself leaves in the `#[must_use] Discarded` receipt, and the fact is what the fold decided for that row and is read for no other. The same line is the ended-chain list's (`EndedChains::release_through`): an ended chain is kept until the last of its rows leaves by that door, and is read for those rows only",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let _ = self.suffixes.remove(&number);",
        "the key expression suffix an ended chain carried, let go with the chain (`EndedChains::release_through`, the entry above): it is read for that chain's rows only, and they have left by the door",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.wire_ends.remove(&row.end_key());",
        "Open-debt item 924, step 4c — the wire end of a unit a layer below framed or decrypted, let go with the unit's last row (that row leaves in the `#[must_use] Discarded` receipt with the end in its frame) or when the unit's rows are kept whole (the end is in their frames); no row still held reads it",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.spans.remove(&row.end_key());",
        "Open-debt item 924, step 5 — the stretches of the stream a unit joined out of several (a fragmented WebSocket message) is read from, let go with the unit's last row (that row leaves in the `#[must_use] Discarded` receipt after the unit was read once more for it) or when the unit's rows are kept whole (the frames were read from them before this line); no row still held reads them",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "None => self.wire_ends.remove(&key),",
        "Open-debt item 924, step 4c — a restatement that gives a unit no end on the wire: the unit's rows stay held and now state none, which is what the removal records",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.sparse.remove(&key);",
        "Open-debt item 924, step 4b — a row turned from an entry into a frame kept whole: its facts are in the frame now, read from it, and the row itself stays in the list",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let _ = self.fates.remove(key);",
        "Open-debt item 924, step 5 — the fragment fate of a row turned from an entry into a frame kept whole, which is the line above for the fate: the frame carries what the fate said, and the row itself stays in the list",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let fate = self.fates.remove(first_produced);",
        "Open-debt item 924, step 5 — the fragment fate of the row the door is taking, which is the facts' line above for the fate: the row was read again with it before this line, the rest of its unit's reading keeps it in the cut, and nothing else reads it",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "Some(match self.classes.remove(&key)? {",
        "Open-debt item 924, step 5 — `Fates::remove`, the storage under the two sites above: it returns the fate it takes out, so the caller holds what went and either keeps it (a unit still being read) or drops it with the row the `Discarded` receipt hands back",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "FateClass::Joined => FragmentFate::Joined(self.joined.remove(&key).unwrap_or_default()),",
        "Open-debt item 924, step 5 — the joined message of a completed chain, taken out with its class by `Fates::remove` and returned inside the fate it belongs to, not dropped here",
    ),
    (
        "wz-capture/digest_column.rs",
        "DECLINED => self.remove(base + i as u64),",
        "Open-debt item 924, step 5 — a row a document read as `declined` takes out the digest an earlier document left for it. That is not a correction (the row the consumer holds stays true), and a digest is a change detector, so no capture evidence is in the column",
    ),
    (
        "wz-capture/digest_column.rs",
        "self.chunks.pop_front();",
        "Open-debt item 924, step 5 — the storage under `retain`: a chunk none of whose rows is held is given back, after `retain` dropped the digests of rows the handle no longer holds (a change detector for each, counted as lost by the handle when the row was taken)",
    ),
    (
        "wz-capture/digest_column.rs",
        "column.remove(*seq);",
        "a test that drives the column and a reference map through the same removals; no capture is in either",
    ),
    (
        "wz-capture/digest_column.rs",
        "map.remove(seq);",
        "a test that drives the column and a reference map through the same removals; no capture is in either",
    ),
    (
        "wz-capture/digest_column.rs",
        "column.retain(|seq| seq > 6_000);",
        "a test that drives the column and a reference map through the same trim; no capture is in either",
    ),
    (
        "wz-capture/digest_column.rs",
        "map.retain(|seq, _| *seq > 6_000);",
        "a test that drives the column and a reference map through the same trim; no capture is in either",
    ),
    (
        "wz-capture/digest_column.rs",
        "column.retain(|seq| seq > 2 * CHUNK as u64);",
        "a test that trims the column to see its chunks given back; no capture is in it",
    ),
    (
        "wz-capture/digest_column.rs",
        "column.retain(|_| false);",
        "a test that empties the column to see it hold nothing; no capture is in it",
    ),
    (
        "wz-capture/word_column.rs",
        "map.remove(&seq);",
        "a test that drives the column and a reference map through the same removals; no capture is in either",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.frames.drain(..skip.min(self.frames.len()));",
        "Open-debt item 924, step 4b — records of a unit READ AGAIN for one reader, that it passed over: a copy this read made, never the list's rows, which stay as they are",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.frames.pop_front()",
        "Open-debt item 924, step 4b — the record a reader asked for, handed to it out of a unit read again for it: a copy, never the list's row",
    ),
    (
        "wz-session-core/chunk_log.rs",
        "let item = first.pop_front();",
        "Open-debt item 924 — the STORAGE under the doors that release: `ChunkLog` holds a message list's rows and a TCP run map in chunks, and this is where the oldest item leaves the oldest chunk, returned to the caller. Its callers account for what they take: `discard_oldest` hands the row back inside the `#[must_use] Discarded` receipt, and the run map's trim returns the bytes it cut",
    ),
    (
        "wz-session-core/chunk_log.rs",
        "self.chunks.remove(0);",
        "Open-debt item 924 — drops an EMPTY chunk: the branch is taken only when the row taken above left the first chunk with nothing in it, so no row goes with it (one pointer per held chunk moves)",
    ),
    (
        "wz-session-core/chunk_log.rs",
        "assert_eq!(log.pop_front().as_ref(), Some(expected));",
        "Open-debt item 924, step 3 — a TEST of the log itself: each released item is compared with the one it must be, so nothing is lost unseen",
    ),
    (
        "wz-capture/tcp.rs",
        "let _ = self.runs.pop_front();",
        "Open-debt item 924, step 3 — the run-map entries of bytes a trim has just discarded, which can no longer be attributed (`origin_of_offset` answers `None` before `retained_from`). The bytes are what the trim returns and every caller counts in `DissectionDrops::stream_bytes`; the entries only located them",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "out.remove(0)",
        "R311y723 — a TEST fixture taking the single decoded frame out of the observer's return value. Nothing captured is discarded: the vector is a local the call just produced",
    ),
    (
        "wz-capture/fields_json.rs",
        "self.checkpoints.pop_front();",
        "a checkpoint of the container walk given up because no message the dissection still holds names a packet in its chunk. A checkpoint is an INDEX into the capture bytes the caller holds, rebuilt by walking them again, and not a copy of anything captured; what a packet in a chunk given up would have said is read as absent, the answer for a packet nobody names",
    ),
    (
        "wz-capture/fields_json.rs",
        "loaded.remove(0);",
        "the oldest of the few chunks one call keeps read, evicted to make room for the next. A cache of packets BORROWED from the capture bytes, read again from its checkpoint when asked for; nothing in it is held nowhere else",
    ),
    (
        "wz-capture/agg.rs",
        "while let Some(node) = stack.pop() {",
        "a traversal's own work list, built and consumed inside one call; nothing captured is in it",
    ),
    (
        "wz-capture/selector_path_tests.rs",
        "while let Some(node) = stack.pop() {",
        "a test's depth-first walk of a dissected row, each node checked against the selector tree before its children are pushed. The stack is a local holding borrows of the row, and a node reached is asserted on, not dropped; the final `checked > 40` fails a walk that visited too little",
    ),
    (
        "wz-capture/selector_term/soundness.rs",
        "while let Some((node, in_record, depth)) = stack.pop() {",
        "the soundness oracle's depth-first walk of one row of a field document. The stack holds borrows of a document the oracle itself rendered, and every node popped is counted (`report.nodes`) and judged before the next; nothing captured is in it",
    ),
    (
        "wz-capture/selector_term/soundness.rs",
        "while let Some(node) = stack.pop() {",
        "the soundness oracle's depth-first walk of one record's tree. The stack holds borrows of a tree the oracle built from the held message bytes, and every node popped is counted (`report.nodes`) and judged before the next; nothing captured is in it",
    ),
    (
        "wz-capture/selector_term/soundness.rs",
        "open.remove(w);",
        "the soundness oracle's greedy cover striking a (row, word) pair the sentence it picked reaches. The set holds the pairs no picked sentence reaches yet, all of them wanted; striking one is the cover reaching it, and the picked sentence is read at that row after",
    ),
    (
        "wz-capture/selector_term_tests.rs",
        "while let Some(dir) = dirs.pop() {",
        "a test's walk of the `captures/` directory tree for seed files; the list holds directory paths still to read, and each popped is read before the next. The test's floor on documents and records fails a walk that found too little",
    ),
    (
        "wz-capture/proto_describe.rs",
        ".remove(&idx)",
        "R3306 -- the description of a schema takes each message's computed size out of a map the same call just built from the schema, once per message. The map is a local of the call and holds an arithmetic result, not captured evidence; an index the map lacks is not dropped silently, it is described as a refusal (`UnmodelledOption`)",
    ),
    (
        "wz-capture/interest.rs",
        "match correlation.open.remove(&(self.list, dir, kind, id)) {",
        "R311y869 — a declaration leaving the OPEN index because an `Undeclare` closed it. The DECLARATION is not discarded, which is that plane's central design point: it stays in `self.interests` and the removal's only effect is to stamp `withdrawn_at` on it. The arm that finds NOTHING is the one that accounts -- it counts an `orphan_withdrawal`, which is how a reader learns the declaration list is a floor",
    ),
    (
        "wz-capture/interest.rs",
        ".remove(&(self.list, dir, interest.interest_id))",
        "R311y870 — an `Interest(Final)` closing the asker's own request. The REQUEST is not discarded: it stays in `self.requests` and the removal only stamps `cancelled_at` on it, so a later answer cannot be credited to a question the asker has stopped. The arm that finds NOTHING accounts, as its twin does -- an `orphan_answer`, which is how a reader learns the request list is a floor",
    ),
    (
        "wz-capture/exchange.rs",
        "let Some(entry) = open.remove(&key) else {",
        "an exchange leaving the OPEN set because it completed; the entry is folded into the totals on the next line rather than dropped",
    ),
    (
        "wz-capi-dissect/lib.rs",
        "let n = handle.drain(buffer);",
        "R2102 (open-debt item 524) — NOT A REMOVAL. `LiveDissection::drain` is the live door's delivery call: it COPIES decoded messages into the caller's buffer and takes nothing out of the dissection. The regex matches the word, which is the right default for `Vec::drain` and is a false positive on a method that happens to share its name. What this call could NOT hand over is counted, one layer down, by the `*lost +=` tallies the ACCOUNTING list now reads",
    ),
    (
        "wz-capi-dissect/lib.rs",
        "let written = handle.drain(&mut buffer);",
        "R2102 — the same call from a TEST, and the same reason. Nothing captured leaves the dissection here",
    ),
    (
        "wz-capture/exit.rs",
        "let flow = self.rows.remove(idx);",
        "THE DOOR ITSELF (R311y713 B1). This is the one removal `FlowTable` has, and what it returns is the obligation: a `#[must_use] Exiting` that panics if it is dropped unconsumed. Accounting here would be a second opinion about the flow the caller is about to account for. Round 4487 split the line in two to keep the key index beside it",
    ),
    (
        "wz-capture/exit.rs",
        "self.positions.remove(&flow.key());",
        "The table's key index lets go of the position of the flow the door above just took out (round 4487). The index is a lookup over the rows and holds no evidence; the flow itself leaves as the `Exiting` the caller must retire",
    ),
    (
        "wz-capture/lib.rs",
        "self.askers.drain(..cut);",
        "returns the count to its caller, which adds it to `drops.scout_askers` (lib.rs:3313). The accounting is one frame up because the bound is enforced by a helper that owns no counters",
    ),
    (
        "wz-capture/filter.rs",
        "nodes.pop().expect(\"just checked length\")",
        "the expression parser's own operand stack, built and consumed inside one parse; nothing captured is in it",
    ),
    (
        "wz-capture/unresolved_chain_tests.rs",
        "bg.remove(2);",
        "the test fixture's own fragment list losing its third fragment so the chain has the gap the test is about; built and consumed inside one test, and nothing captured is in it",
    ),
    (
        "wz-app-schema/proto_parse.rs",
        "match self.ahead.pop_front() {",
        "the `.proto` parser's token lookahead: a token leaving the buffer because the parser that peeked it now consumes it; built and drained inside one parse, and nothing captured is in it",
    ),
    (
        "wz-app-schema/proto_schema.rs",
        "chain.pop();",
        "the import chain of one schema load: a file leaving the chain because it is finished, which is what lets a later import see a cycle only when it is one; a work list inside one call",
    ),
    (
        "wz-app-schema/proto_schema.rs",
        "stack.pop();",
        "the expansion's stack of messages being walked: a message leaving it because its fields are written, which is what lets a cycle be told from a message used twice; a work list inside one call",
    ),
    (
        "wz-app-schema/proto_schema.rs",
        "while let Some(msg) = pending.pop() {",
        "the reach walk's work list: a message leaving it because it is now being visited, and it is recorded in the walk's result on the next lines; a work list inside one call",
    ),
    (
        "wz-capture/frag.rs",
        "let done = self.pending.remove(&key).expect(\"present\");",
        "a chain COMPLETING. The reassembled message is returned to the caller on the next line -- the opposite of a discard",
    ),
    (
        "wz-session-core/column_log.rs",
        "self.chunks.pop_front();",
        "Open-debt item 924, D10 — drops an EMPTY chunk: the branch is taken only when the row returned above was the last the first chunk held, so no row goes with it",
    ),
    (
        "wz-session-core/column_log.rs",
        "assert_eq!(log.pop_front(), Some(rising(i)));",
        "Open-debt item 924, D10 — a TEST of the log itself: each released row is compared with the one it must be, so nothing is lost unseen",
    ),
    (
        "wz-session-core/column_log.rs",
        "while log.pop_front().is_some() {}",
        "Open-debt item 924, D10 — a TEST of the log itself: the log is emptied, and the next line holds that it reads as empty",
    ),
    (
        "wz-session-core/column_log.rs",
        "assert!(log.pop_front().is_some());",
        "Open-debt item 924, D10 — a TEST of the log itself: rows are released to move its front, and the positions read after are compared with a scan",
    ),
    (
        "wz-session-core/column_log.rs",
        "assert!(sorted.pop_front().is_some());",
        "Open-debt item 924, D10 — a TEST of the log itself: rows are released to move its front, and the positions read after are compared with a scan",
    ),
    (
        "wz-capture/tcp.rs",
        "let _ = self.log.pop_front();",
        "Open-debt item 924, D10 — `RunMap::pop_front`, the storage under the release above: the run is read first and handed back to the caller (`let run = self.get(0)?` ... `Some(run)`), so this drops the packed copy of a value the function returns",
    ),
    (
        "wz-capture/tcp.rs",
        "let _ = self.skipped.pop_front();",
        "Open-debt item 924, D10 — the overlap of the run `RunMap::pop_front` has just released, which the run it hands back already carries (`segment_offset`)",
    ),
    (
        "wz-capture/tcp.rs",
        "let _ = self.vouched.pop_front();",
        "Model 5 (`docs/flow-zenoh-verdict.md` §6.10) — `RunMap::pop_front`: an integrity boundary that no held run begins at or after any more, the entry in force at the new first run kept; it says how far bytes the map no longer holds were vouched for, and no reader can ask about those bytes (`integrity_of` answers `None` for them)",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.log.pop_front().map(UnitRow::from_columns)",
        "Open-debt item 924, D10 — `UnitRows::pop_front`, the storage under the doors that release a row: the oldest row leaves the packed log and is returned to the caller as a `UnitRow`, which the caller accounts for (`discard_oldest` hands the row back in its receipt)",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "while rows.pop_front().is_some() {",
        "Open-debt item 924, D10 — a TEST of the entry log: every row is released and counted against the number pushed, so nothing is lost unseen",
    ),
    (
        "wz-capture/tcp.rs",
        "let held = self.pending.remove(i);",
        "a held segment being DELIVERED into the stream now that the bytes before it have arrived; it leaves the pending list because it is no longer pending",
    ),
    (
        "wz-capture/ws.rs",
        "self.pending_resync.pop_front()",
        "a resync marker being handed to the reader that asked for it. The marker IS the accounting; consuming it is how it reaches a report",
    ),
    (
        "wz-capture/payload_cbor.rs",
        "self.pop(mark);",
        "R311y916 — the CBOR walk's own PATH, truncated back to the mark its `push` returned as it leaves a container. Not a collection at all: `Walk::pop` shortens a `String` that is being rebuilt on the way down, and every row the walk emitted below it already carries its own copy of the path it was at. Nothing captured is in it. Registered rather than renamed -- `pop` is the right name for the inverse of `push` on a path stack, and dodging a lint's regex by renaming a correct method is the workaround this list exists to make unnecessary. This is the red R311y914 shipped and two pushes carried, because the pre-push hook does not run Layer C0",
    ),
    (
        "wz-replay/lib.rs",
        "out.pop();",
        "one character off a rendered STRING -- the trailing newline, so a timing note can be appended to the line. Nothing captured is in it",
    ),
    (
        "wz-replay/live.rs",
        "writer_handle.drain().await;",
        "the WRITER flushing on teardown, which is the opposite of a discard: it is what makes sure everything queued reached the wire before the session closes. Named `drain` for the same reason a buffer is",
    ),
    (
        "wz-capi-dissect/lib.rs",
        "let n = handle.drain(&mut buffer);",
        "a TEST draining a live handle into a local buffer so it can assert on the records AND on `handle.lost()`: the drain's own trim is counted by `lost`, and the test asserts that count beside the removal",
    ),
    (
        "wz-capi-dissect/live.rs",
        "self.drain(&mut []);",
        "a drain into an EMPTY buffer, which settles every list's id before a document is rendered and hands out no record: `drain` writes at most `out.len()` records, so a later drain returns what it would have, and the trim it reconciles is counted by `drain` itself (`*lost +=`)",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "Some(self.open.swap_remove(i).1)",
        "a fragment chain leaving the list's OPEN-chain index because it closed; the removal returns the chain's id to the row being rendered. The fold moved here from the renderer so the list can keep it across a front trim; the index is identity bookkeeping, and nothing captured is in it",
    ),
    (
        "wz-capture/fields_json.rs",
        "memory.digests.retain(|seq| seq_in_ranges(&ranges, seq));",
        "the digests of rows the handle no longer HOLDS, given up so the memory follows the handle's size. A digest is a change detector for a row a consumer holds, and a row a ceiling took was counted as lost by the handle when it was taken; no capture evidence is in the map",
    ),
    (
        "wz-capture/lib.rs",
        "let Some(row) = self.rows.pop_front() else {",
        "`ScoutingList::discard_oldest`, THE DOOR: it reports whether it removed a message, and its one caller counts `self.drops.scouting += 1` on that answer, as the type doc says. The obligation is the caller's, and that site is inside this gate's window and carries the token",
    ),
    (
        "wz-capi-dissect/live.rs",
        "mark.runs.pop_front();",
        "a run of ROW SEQUENCE NUMBERS leaving a list's watermark because every message it numbered has been trimmed away. A run maps a produced-index to the number a row was issued under and holds nothing captured; the messages it named were counted as lost when the ceiling took them (`*lost +=` in `advance`, whose `first_held` is what this compares against), so the only thing removed here is the bookkeeping for rows that no longer exist",
    ),
    (
        "wz-capture/exchange.rs",
        "self.table.row_verdicts.retain(keep);",
        "the exchange plane's verdict of each row no list holds any more (`forget_rows`); the row was counted as lost when the ceiling took it, and an exchange still open stays whatever row its request was in",
    ),
    (
        "wz-capture/exchange.rs",
        "self.table.closings.retain(|(row, _)| keep(row));",
        "the close each row no list holds any more said (`forget_rows`, the entry above); the row was counted as lost when the ceiling took it",
    ),
    (
        "wz-capture/exchange.rs",
        "self.table.answers.retain(|(row, _)| keep(row));",
        "the answer each row no list holds any more carried (`forget_rows`, the entries above); the row was counted as lost when the ceiling took it",
    ),
    (
        "wz-capture/row_plane.rs",
        "self.rows.retain(keep);",
        "the row plane's verdicts of the rows no list holds any more (`forget_rows`); the row was counted as lost when the ceiling took it",
    ),
    (
        "wz-capture/selection_json.rs",
        ".retain(|seq| crate::fields_json::seq_in_ranges(&ranges, seq));",
        "the word the selection door said of each row the handle no longer HOLDS, given up so the memory follows the handle's size, as the digests are (`fields_json.rs`'s entry). The row was counted as lost when the ceiling took it",
    ),
    (
        "wz-capture/overlay_map.rs",
        "Arc::make_mut(&mut self.base).retain(|k, _| keep(k));",
        "the map's own `retain`, a primitive: its callers' `keep` is what decides, and they are the `forget_rows` sites registered above with their reasons",
    ),
    (
        "wz-capture/overlay_map.rs",
        "self.delta.retain(|k, _| keep(k));",
        "the map's own `retain`, a primitive (the entry above), for its second layer",
    ),
    (
        "wz-capture/verdict_column.rs",
        "self.delta.retain(|key, _| keep(key));",
        "the column's own `retain`, a primitive: its callers' `keep` is what decides, and they are the `forget_rows` sites registered above",
    ),
    (
        "wz-capture/word_column.rs",
        "self.chunks.pop_front();",
        "the storage under `retain`: a chunk none of whose rows is held is given back, after `retain` gave up the words of rows the handle no longer holds, as `digest_column.rs`'s chunks are",
    ),
    (
        "wz-capture/overlay_map.rs",
        "overlay.retain(|k| k % 3 != 0 && *k > 100);",
        "a test that drives the map and a reference map through the same trim; no capture is in either",
    ),
    (
        "wz-capture/overlay_map.rs",
        "plain.retain(|k, _| k % 3 != 0 && *k > 100);",
        "a test that drives the map and a reference map through the same trim; no capture is in either",
    ),
    (
        "wz-capture/verdict_column.rs",
        "column.retain(keep);",
        "a test that drives the column and a reference map through the same trim; no capture is in either",
    ),
    (
        "wz-capture/verdict_column.rs",
        "reference.retain(|k, _| keep(k));",
        "a test that drives the column and a reference map through the same trim; no capture is in either",
    ),
    (
        "wz-capture/selection_since_tests.rs",
        "self.numbering.drain(&self.d);",
        "not a removal: the test's row numbering reads the rows the dissection produced since its last call (a method named `drain`), and nothing captured leaves anything",
    ),
    (
        "wz-capture/selection_since_tests.rs",
        "numbering.drain(&d);",
        "not a removal: the test's row numbering reads the rows the dissection produced since its last call (a method named `drain`), and nothing captured leaves anything",
    ),
    (
        "wz-capture/key_binding_tests.rs",
        "decodes.retain(|s| s != \"no_payload\");",
        "a test leaving out of the states it collected from a field document the rows that carry no payload, which the assertion is not about; the document is the test's own rendering",
    ),
    (
        "wz-capture/lib.rs",
        "ended.drain(..),",
        "a local list of the chains the age sweep ended, handed whole to the flow's message list (`end_chains`), which records each as expired: a transfer, and the sweep's loss is absorbed into `chain_loss` beside it",
    ),
    (
        "wz-capture/lib.rs",
        "let _ = self.log.pop_front();",
        "a QUIC stream's run map from plaintext offset to the packet that carried it: bookkeeping of where bytes came from, let go of only behind the oldest message the stream still holds, so no held message loses its place; the messages a release takes are counted where the release counts them",
    ),
    (
        "wz-capture/ip_facts.rs",
        "let _ = self.runs.pop_front();",
        "a flow direction's stretches of packets read off one interface: bookkeeping of which interface each packet came in on, let go of only for the packets before the oldest one a held message or datagram came in (`release_interfaces_before`), so no held row loses the interface its first byte names; the messages and bytes the same release takes are counted where the release counts them (`Released`)",
    ),
];

/// The number of leading whitespace characters of `line`.
fn indent_of(line: &str) -> usize {
    line.chars().count() - py::lstrip(line).chars().count()
}

/// `<crate>/<path under its src>` of a path under `crates/`.
fn qualified_name(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    let mut name = vec![parts[0]];
    name.extend(parts.iter().skip(2));
    name.join("/")
}

/// (line number, stripped line, window) of every removal in `text`: the window is the
/// removal's own block, its comments left out.
pub fn windows(text: &str) -> Vec<(usize, String, String)> {
    let lines = py::splitlines(text);
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let stripped = py::strip(line);
        if stripped.starts_with("//") {
            continue;
        }
        if !REMOVAL.is_match(line) {
            continue;
        }
        let mut own = indent_of(line);
        let mut j = i;
        while j > 0 && py::strip(lines[j]).starts_with('.') {
            j -= 1;
        }
        own = own.min(indent_of(lines[j]));
        let mut lo = i;
        while lo > 0 && indent_of(lines[lo - 1]) >= own && !py::strip(lines[lo - 1]).is_empty() {
            lo -= 1;
        }
        let mut hi = i + 1;
        while hi < lines.len() && (py::strip(lines[hi]).is_empty() || indent_of(lines[hi]) >= own) {
            hi += 1;
        }
        let code: Vec<&str> = lines[lo..hi]
            .iter()
            .filter(|ln| !py::strip(ln).starts_with("//"))
            .map(|ln| ln.find("//").map_or(*ln, |at| &ln[..at]))
            .collect();
        out.push((i + 1, stripped.to_string(), code.join("\n")));
    }
    out
}

/// The findings and stale entries over the population, and how many removals were read.
fn judge(
    corpus: &Corpus,
    paths: &[String],
    allowed: &[(&str, &str, &str)],
) -> (Vec<String>, Vec<String>, usize) {
    let mut findings = Vec::new();
    let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();
    let mut total = 0;
    for path in paths {
        let Ok(Some(bytes)) = corpus.read(path) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(bytes) else {
            continue;
        };
        let text = py::universal_newlines(text);
        let qualified = qualified_name(path);
        for (line_no, stripped, window) in windows(&text) {
            total += 1;
            if let Some((f, l, _)) = allowed
                .iter()
                .find(|(f, l, _)| *f == qualified && *l == stripped)
            {
                seen.insert((*f, *l));
                continue;
            }
            if ACCOUNTING.iter().any(|token| window.contains(token)) {
                continue;
            }
            findings.push(format!("{qualified}:{line_no}: {stripped}"));
        }
    }
    let stale = allowed
        .iter()
        .filter(|(f, l, _)| !seen.contains(&(*f, *l)))
        .map(|(f, l, _)| format!("{f}: {l}"))
        .collect();
    (findings, stale, total)
}

/// Every `.rs` file under the scanned directories and every named file, in path order.
fn population(corpus: &Corpus) -> Vec<String> {
    corpus
        .files()
        .iter()
        .map(|f| f.path())
        .filter(|p| {
            (p.ends_with(".rs") && SRCS.iter().any(|d| p.starts_with(&format!("{d}/"))))
                || SRC_FILES.contains(p)
        })
        .map(str::to_string)
        .collect()
}

/// The gate.
pub struct DiscardSite;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DiscardSite;

impl Gate for DiscardSite {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify discard_site_lint")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("discard-site: {e}")),
        };
        let root = cx.root();
        let mut missing: Vec<String> = SRCS
            .iter()
            .filter(|d| corpus.under(d).is_empty())
            .map(|d| root.join(d).display().to_string())
            .collect();
        missing.extend(
            SRC_FILES
                .iter()
                .filter(|f| corpus.file(f).is_none())
                .map(|f| root.join(f).display().to_string()),
        );
        if !missing.is_empty() {
            let mut report = Report::refused(format!(
                "discard-site: not readable: {}",
                py_str_list(&missing)
            ));
            report.code = 2;
            return report;
        }
        let (findings, stale, total) = judge(corpus, &population(corpus), ALLOWED);
        let mut report = Report::default();
        if !findings.is_empty() || !stale.is_empty() {
            report.code = 1;
            if !findings.is_empty() {
                report.err("discard-site FAIL: evidence removed with nothing accounting for it. Count what was dropped beside the removal, or register the site in ALLOWED with a reason:");
                for f in &findings {
                    report.err(format!("  {f}"));
                }
            }
            if !stale.is_empty() {
                report.err("discard-site FAIL: registered sites that no longer exist -- remove them, or the list is excusing nothing:");
                for s in &stale {
                    report.err(format!("  {s}"));
                }
            }
            return report;
        }
        report.out(format!(
            "discard-site OK: {total} removal site(s) across {} crate(s) and {} named file(s), {} registered as owing nothing",
            SRCS.len(),
            SRC_FILES.len(),
            ALLOWED.len()
        ));
        report
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "discard_site_lint");
    }

    #[test]
    fn discard_site_lint_window_is_the_removals_own_block() {
        let text = "fn f() {\n    if a {\n        flow.frames.drain(..cut);\n    }\n    if b {\n        self.drops.frames += 1;\n    }\n}\n";
        let found = windows(text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 3);
        assert_eq!(found[0].1, "flow.frames.drain(..cut);");
        assert!(!found[0].2.contains("self.drops."));
    }

    #[test]
    fn discard_site_lint_a_comment_is_not_accounting() {
        let text = "fn f() {\n    // censused BEFORE the drain\n    flow.frames.drain(..cut); // census\n}\n";
        let found = windows(text);
        assert_eq!(found.len(), 1);
        assert!(!found[0].2.contains("census"));
    }

    #[test]
    fn discard_site_lint_a_chain_continuation_is_measured_from_its_statement() {
        let text = "fn f() {\n    let n = list\n        .retain(|x| x.keep());\n    self.drops.n += n;\n}\n";
        let found = windows(text);
        assert_eq!(found.len(), 1);
        assert!(found[0].2.contains("self.drops."));
    }

    #[test]
    fn discard_site_lint_reports_an_unaccounted_site_and_a_stale_entry() {
        let corpus = Corpus::in_memory([(
            "crates/wz-capture/src/a/b.rs",
            "fn f() {\n    v.pop();\n    w.remove(0);\n}\n",
        )]);
        let allowed = [
            ("wz-capture/a/b.rs", "w.remove(0);", "fine"),
            ("wz-capture/a/b.rs", "gone();", "left"),
        ];
        let (findings, stale, total) = judge(&corpus, &population(&corpus), &allowed);
        assert_eq!(findings, ["wz-capture/a/b.rs:2: v.pop();"]);
        assert_eq!(stale, ["wz-capture/a/b.rs: gone();"]);
        assert_eq!(total, 2);
    }

    #[test]
    fn discard_site_lint_allowed_list_is_well_formed() {
        assert_eq!(ALLOWED.len(), 118);
        assert!(ALLOWED
            .iter()
            .all(|(f, l, r)| !f.is_empty() && !l.is_empty() && !r.is_empty()));
    }
}
