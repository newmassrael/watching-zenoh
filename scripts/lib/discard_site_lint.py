#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R311y717 (§C G5) — every site that DISCARDS captured evidence must account for it.

## The defect this closes

R311y713 made the flow table's exit an obligation a TYPE enforces: `FlowTable`
has no `remove`, its only door hands back a `#[must_use] Exiting` that panics if
dropped unconsumed, and the carry counters are module-private so a caller has
nowhere to write a partial accounting. That closed the FLOW half.

It did not close the others. Four more sites discard captured evidence -- the
per-flow frame list on the stream side and on the datagram side, the scouting
list, the skipped-packet list and the scout-asker list -- and each accounts for
what it dropped by a HAND-WRITTEN `self.drops.X += n` beside the removal. Every
one of them is correct today. Nothing makes the next one correct.

That is precisely the shape this workspace has paid for repeatedly (R311y612,
y649, y650, y656 each fixed one INSTANCE of an obligation written as prose, and
R311y713 ended that particular one by making it a type). The register carried it
as §C G5: "the other multi-exit invariants have not been looked at".

## What it flags

A removal from a collection inside `crates/wz-capture/src/**` -- `.drain(`,
`.remove(`, `.pop(`, `.pop_front(`, `.swap_remove(`, `.retain(` -- whose
surrounding statement window contains no ACCOUNTING token and which is not
registered below with a reason.

`core::mem::take` / `mem::take` are not removals in this sense: they move a whole
collection to a caller that still holds it, and every such site in this tree
hands it straight to something that counts it.

## Why a window and not a type

Because the collections that need it are `pub` fields read across the crate, and
making five of them private is a bigger change than the defect warrants -- it
would move the public shape of `FlowDissection` for a bookkeeping rule. A gate
that reds on an unaccounted removal gets the same guarantee at the boundary that
matters: a new site cannot ship silently. When one of those fields next needs to
move for its own reasons, the type is the better answer and this lint retires.

## The allow-list IS the point

An entry here is a claim that the site owes nothing, with the reason written
down. Adding one is cheap and visible in review; forgetting to account is not.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# R311y717 (§C G3) — the scan's REACH, which was the other half of the register
# entry. G5 asked whether other multi-exit sites look like the flow table's; G3
# asked whether a sweep confined to one crate can answer that. It cannot: the
# planes above `wz-capture` hold their own bounded collections, and a discard in
# `wz-capi-dissect` loses exactly as much evidence as one here.
#
# `wz-tls-record` is deliberately absent: it is a record layer with no bounded
# retention of its own, and adding it would be scope by reflex rather than by a
# collection that can lose something.
SRCS = [
    ROOT / "crates" / "wz-capture" / "src",
    ROOT / "crates" / "wz-capi-dissect" / "src",
    ROOT / "crates" / "wz-analyze" / "src",
    ROOT / "crates" / "wz-replay" / "src",
]

# R311y752 (carry N12) — individual FILES, for a subject that moved out from
# under a directory.
#
# `messages.rs` held this gate's two registered sites and moved to
# `wz-session-core::passive_messages` in that round. Adding the whole crate was
# MEASURED first and adds 61 unrelated findings -- retain/remove sites across
# `bounded`, `decl_sink`, `liveliness_get` and the rest -- so widening here would
# have meant registering 61 sites in one hurried pass, which is the shape an
# allow-list stops meaning anything in. Naming the file keeps the gate's SUBJECT
# identical across the move, which is what a move must not change.
#
# The residue, stated: a NEW discard site elsewhere in wz-session-core is
# unwatched. It was unwatched before the move too, so this is not a regression --
# but widening the scan to that crate is a real gap and its own round's work.
SRC_FILES = [
    ROOT / "crates" / "wz-session-core" / "src" / "passive_messages.rs",
    # Open-debt item 924, step 3 — the chunked log the message list keeps its
    # rows in moved to a module of its own when the TCP run map came to use it
    # too; the gate follows the removal it already watched.
    ROOT / "crates" / "wz-session-core" / "src" / "chunk_log.rs",
    # Open-debt item 924, D10 — the packed log the index entries and the TCP run map
    # moved to; its release is the same removal the file above watches.
    ROOT / "crates" / "wz-session-core" / "src" / "column_log.rs",
    # The `.proto` reader moved to `wz-app-frame` with the instance keys that read payload fields
    # through it, and its parser and schema files then to `wz-app-schema`, the crate built for size;
    # they keep the four removals this gate already watched there, and naming the two files keeps
    # the subject the same across both moves.
    ROOT / "crates" / "wz-app-schema" / "src" / "proto_parse.rs",
    ROOT / "crates" / "wz-app-schema" / "src" / "proto_schema.rs",
]

REMOVAL = re.compile(r"\.(drain|remove|pop|pop_front|swap_remove|retain)\s*\(")

# Anything that counts, censuses or hands the removed value to something that
# does. A removal whose window holds one of these has stated what it lost.
ACCOUNTING = (
    # A LOSS tally: this many pieces of evidence are gone and the report says so.
    "self.drops.",
    "dropped_frames",
    "self.dropped[",
    "self.stats.",
    # The stream assembler's own discarded-bytes tally, which its caller adds
    # to `drops.stream_bytes`.
    "self.discarded +=",
    # A CENSUS of what went, which is the stronger form: not only how many but
    # what they were (R311y713 §B10).
    ".add(&",
    "census",
    # A COORDINATE advance. These bytes were CONSUMED rather than discarded --
    # the deframer handed them upward and stepped the stream position over them
    # -- and a position that keeps advancing is what proves nothing was quietly
    # skipped (R311y661). A live handle's table of where each container began
    # (`ContainerStarts` in `wz-capi-dissect/live.rs`) advances the same way:
    # its base is the number of the container at its front, and the release
    # that drops entries moves it by exactly the entries dropped.
    "self.base +=",
    # R2102 (open-debt item 524) — the LIVE drain's loss tally. Same kind as
    # `self.drops.` above and it could not wear that name: the counter is
    # reached through a destructured `&mut self`, because the walk holds
    # `self.dissection` borrowed while the bookkeeping runs. A TOKEN rather
    # than an ALLOWED entry for the sites that use it, deliberately -- an
    # allow-list entry excuses a site forever, and a round that deleted the
    # tally beside one of those removals would still pass. This way the gate
    # keeps reading it.
    "*lost +=",
    # A split message's TRANSFER handed to the verdict that reports it: the
    # segment chain's `Ended` names the transfer, its whole and what it had
    # received, and lands in the row's `ended_transfers`. A census of what went,
    # read by the gate rather than excused by an entry.
    "ended.push(",
    # A RELEASE RECEIPT: what a release of containers took from a list, counted
    # where the list lets go of it (the segments held behind a gap and their
    # bytes, the kept records, the plaintext a stream read its messages from)
    # and handed up as a `#[must_use]` `Released` (`wz-capture/released.rs`)
    # that `ContainersReleased::fold` adds to the account the retention
    # document renders. Each constructor takes the count of what went, so the
    # token is a real count; a receipt that counted something and is dropped
    # unfolded fails a debug build, so the count cannot fall out of the account.
    "Released::of_",
)

# (crate/file, the exact source line, why it owes nothing). Matched on the
# STRIPPED line so indentation drift does not silently retire an entry, and on
# the CRATE-QUALIFIED name because widening the scan to four crates put three
# `lib.rs` in the population -- a bare file name would let one crate's entry
# excuse another crate's site.
ALLOWED = [
    (
        "wz-capture/exit.rs",
        "self.stamps.remove(idx);",
        "A flow leaving the flow table takes its revision stamps with it (round 4874): the stamps "
        "say when that row was born and last changed, and the row itself leaves "
        "beside them as the `Exiting` its caller must retire. The stamps are "
        "bookkeeping of the row, not evidence read from a capture.",
    ),
    (
        "wz-capture/session_table_json.rs",
        "let held = match self.rows.remove(identity) {",
        "The session-table since-memory moves each row it held into the table of "
        "the rows now written (round 4874): a row still written is inserted again "
        "under the same name, and a held row no longer written is pushed to "
        "`gone` with a change sequence, which the since document reports. Nothing "
        "held leaves without one of the two.",
    ),
    (
        "wz-capture/session_table_json.rs",
        "self.gone.retain(|went| {",
        "The session-table since-memory lets go of a gone row once a consumer "
        "at a cursor past its change sequence has been told of it, or once the "
        "whole table is written (round 4874); `horizon` advances to every "
        "sequence let go, so a cursor below it is answered with the whole table.",
    ),
    (
        "wz-capture/heads_tests.rs",
        "whole.extend(members.drain(2..));",
        "A test consumer rebuilding a flow written with `head_unchanged` from the "
        "head it holds: the drained members are the flow's new rows, moved into "
        "the rebuilt flow between the held head's parts. Nothing is dropped.",
    ),
    (
        "wz-capture/session_table_tests.rs",
        "self.rows.remove(&id).is_some(),",
        "A test consumer applying a since document's `gone` list to the rows it "
        "holds, asserting each gone row was one it held: the removal is what "
        "the document told it to do, and the assertion is the check.",
    ),
    (
        "wz-capture/ros_type_hash.rs",
        "while let Some(next) = queue.pop() {",
        "The RIHS01 hash collects every type a ROS type reaches with a work list: "
        "a name leaves the list when its definition is read into the set of "
        "referenced types, or is skipped because that set already holds it. "
        "Nothing read from a capture is dropped; a name no declared definition "
        "defines is returned as the refusal.",
    ),
    (
        "wz-capture/ros_msg.rs",
        "inside.pop();",
        "The check that a ROS message definition does not contain itself walks "
        "the messages its fields name depth first, holding the path it is on; a "
        "name leaves that path when the walk returns from it. The path is the "
        "walk's own position, not evidence read from a capture, and a cycle it "
        "finds is returned as the refusal before anything is popped.",
    ),
    (
        "wz-capture/tcp_facts.rs",
        "peer.pending.pop_front();",
        "A direction's small segment leaves the queue of segments awaiting their "
        "acknowledgement when an acknowledgement covers it (round 4535): it was "
        "queued only to time that answer, and the gap is kept in `gaps` or "
        "counted in `gaps_more` beside the removal. Two answers give no gap: an "
        "acknowledgement stamped before its segment, a capture clock that stepped "
        "back, and an acknowledging packet the capture gave no time; neither is a "
        "time of the connection.",
    ),
    (
        "wz-capture/segment_chain.rs",
        "let _ = self.closed.remove(&key);",
        "The segment chain lets go of what a query's final closed, kept for the "
        "rows a ceiling has taken from the front of its list (round 4485), on "
        "the reason of the `judged` entry below: the row is no longer held, so "
        "no later document can read it again, and the transfers it ended were "
        "written as `ended_transfers` when the row was written.",
    ),
    (
        "wz-capture/tls.rs",
        "self.spans.drain(..cut);",
        "A continuing decryption pass lets go of the record coordinates of "
        "plaintext its session has already framed (round 4486): every message "
        "framed from it was mapped to its record when it was framed, and the "
        "records and the plaintext are untouched. The three lists are one "
        "mapping, cut together.",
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
        "A whole handshake message leaving the bytes held until it was whole: "
        "it was copied into the body the next line parses, so nothing leaves "
        "unread. Bytes that overflow the bound are a separate site, counted as "
        "`overflowed` for that direction.",
    ),
    (
        "wz-capture/segment_chain.rs",
        "let _ = self.judged.remove(&key);",
        "The segment chain lets go of the verdict it kept for each piece of a row "
        "a ceiling has taken from the front of its list: the row is no longer held, "
        "so no later document can write it again, and the pieces themselves were "
        "judged and reported when the row was written. Nothing a call can still ask "
        "for is lost.",
    ),
    (
        "wz-capture/field_values.rs",
        "fold.held.retain(|h| {",
        "The values door gives up the payloads of the rows a caller's cursor has "
        "passed: they were written to that caller under an earlier cursor, and the "
        "capture's own evidence (the rows, the census) is untouched. A cursor "
        "below the one last asked begins the walk again, so nothing a later call "
        "can ask for is lost.",
    ),
    (
        "wz-session-core/passive_messages.rs",
        # R2102 — `self.0` became `self.held` when `MessageList` grew its
        # `produced` counter and stopped being a tuple struct. The line is
        # matched EXACTLY, so the rename showed up here as a stale entry plus
        # an unaccounted site, which is the pair this list is supposed to
        # produce when a registered site moves.
        #
        # R2109 — and it produced that pair a SECOND time, unpaid until now:
        # `0d6becc6` made the trim O(1) by turning `self.held.remove(0)` into
        # `self.held.pop_front()` and lifting it out of the struct literal, so
        # Layer C0 had been red on main with BOTH halves showing (an
        # unaccounted `let frame = self.held.pop_front();` and this entry
        # excusing nothing). The door has not moved -- it is the same removal
        # handing back the same `#[must_use] Discarded` -- only its spelling
        # has, which is exactly what an exact match is for.
        #
        # Open-debt item 924, step 4b — and a third time: a list now keeps its
        # rows either whole or as index entries, so the door takes the oldest row
        # from whichever store holds it, and the one line became the two below.
        "Store::Held(log) => Ok(log.pop_front()?),",
        "R311y723 — THE DOOR ITSELF. This removal accounts for nothing on "
        "purpose: it hands back a `#[must_use] Discarded` whose destructor "
        "PANICS unless the caller took the frame, so the obligation is moved "
        "into the type system rather than discharged here. Registering the one "
        "site that makes every other site impossible to get wrong",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "Store::Indexed(index) => index.pop_front(first_produced, source)?,",
        "Open-debt item 924, step 4b — THE DOOR ITSELF, for a list that keeps "
        "index entries: the row is read again and handed back in the same "
        "`#[must_use] Discarded` receipt as the line above",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let _ = self.entries.pop_front();",
        "Open-debt item 924, step 4b — the STORAGE under the door: the oldest "
        "row's index entry leaves with the row, which `Index::pop_front` read "
        "again (or took whole) and hands to `discard_oldest`'s receipt",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.held.remove(&first_produced).map(Ok)",
        "Open-debt item 924, step 4b — the STORAGE under the door: the oldest "
        "row, kept whole, is the value returned to `discard_oldest`, which "
        "hands it back inside the receipt",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let sparse = self.sparse.remove(&first_produced);",
        "Open-debt item 924, step 4b — the facts kept apart for the row the "
        "door is taking. The row was read again with them before this line; "
        "what reading the rest of its unit still needs of them is kept in the "
        "cut below, and nothing else reads them",
    ),
    (
        "wz-capture/lib.rs",
        "self.bytes.drain(..cut);",
        "Open-debt item 924, D8 — a recovered QUIC stream's kept plaintext "
        "before the oldest message the list still holds: the messages that "
        "stood there were discarded through `discard_oldest` and counted in "
        "`drops.frames`, and no held message reads these bytes",
    ),
    (
        # The outcomes moved from the slot ledger to the payload plane's judge,
        # kept by list, row and record place; the trim is the same one.
        "wz-capture/e2e_plane.rs",
        ".retain(|&(at, produced, _), _| at != list || produced >= first_held);",
        "Open-debt item 924, D9 — the end-to-end judgements the payload "
        "plane's judge kept of rows a front trim has taken "
        "(`E2eJudgements::forget_before`): the rows are gone and counted where "
        "they went, and a judgement is read only for its own row, so no "
        "reader can ask for one again",
    ),
    (
        "wz-session-core/passive_messages.rs",
        # Round 4463 kept the chain facts as packed columns: the map's
        # `remove(&first_produced)` became a walk that lets go of every row at
        # or before the one the door takes, the same facts in a new spelling.
        "let _ = self.log.pop_front();",
        "Open-debt item 924, D9 — the chain fact of the row the door is "
        "taking (`ChainRows::release_through`): the row itself leaves in the "
        "`#[must_use] Discarded` receipt, and the fact is what the fold decided "
        "for that row and is read for no other. The same line is the ended-chain "
        "list's (`EndedChains::release_through`): an ended chain is kept until "
        "the last of its rows leaves by that door, and is read for those rows "
        "only",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let _ = self.suffixes.remove(&number);",
        "the key expression suffix an ended chain carried, let go with the chain "
        "(`EndedChains::release_through`, the entry above): it is read for that "
        "chain's rows only, and they have left by the door",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.wire_ends.remove(&row.end_key());",
        "Open-debt item 924, step 4c — the wire end of a unit a layer below "
        "framed or decrypted, let go with the unit's last row (that row leaves "
        "in the `#[must_use] Discarded` receipt with the end in its frame) or "
        "when the unit's rows are kept whole (the end is in their frames); no "
        "row still held reads it",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.spans.remove(&row.end_key());",
        "Open-debt item 924, step 5 — the stretches of the stream a unit joined out "
        "of several (a fragmented WebSocket message) is read from, let go with the "
        "unit's last row (that row leaves in the `#[must_use] Discarded` receipt "
        "after the unit was read once more for it) or when the unit's rows are "
        "kept whole (the frames were read from them before this line); no row "
        "still held reads them",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "None => self.wire_ends.remove(&key),",
        "Open-debt item 924, step 4c — a restatement that gives a unit no end "
        "on the wire: the unit's rows stay held and now state none, which is "
        "what the removal records",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.sparse.remove(&key);",
        "Open-debt item 924, step 4b — a row turned from an entry into a frame "
        "kept whole: its facts are in the frame now, read from it, and the "
        "row itself stays in the list",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let _ = self.fates.remove(key);",
        "Open-debt item 924, step 5 — the fragment fate of a row turned from an "
        "entry into a frame kept whole, which is the line above for the fate: the "
        "frame carries what the fate said, and the row itself stays in the list",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "let fate = self.fates.remove(first_produced);",
        "Open-debt item 924, step 5 — the fragment fate of the row the door is "
        "taking, which is the facts' line above for the fate: the row was read "
        "again with it before this line, the rest of its unit's reading keeps it "
        "in the cut, and nothing else reads it",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "Some(match self.classes.remove(&key)? {",
        "Open-debt item 924, step 5 — `Fates::remove`, the storage under the two "
        "sites above: it returns the fate it takes out, so the caller holds what "
        "went and either keeps it (a unit still being read) or drops it with the "
        "row the `Discarded` receipt hands back",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "FateClass::Joined => FragmentFate::Joined(self.joined.remove(&key).unwrap_or_default()),",
        "Open-debt item 924, step 5 — the joined message of a completed chain, "
        "taken out with its class by `Fates::remove` and returned inside the "
        "fate it belongs to, not dropped here",
    ),
    (
        "wz-capture/digest_column.rs",
        "DECLINED => self.remove(base + i as u64),",
        "Open-debt item 924, step 5 — a row a document read as `declined` takes "
        "out the digest an earlier document left for it. That is not a "
        "correction (the row the consumer holds stays true), and a digest is a "
        "change detector, so no capture evidence is in the column",
    ),
    (
        "wz-capture/digest_column.rs",
        "self.chunks.pop_front();",
        "Open-debt item 924, step 5 — the storage under `retain`: a chunk none "
        "of whose rows is held is given back, after `retain` dropped the digests "
        "of rows the handle no longer holds (a change detector for each, "
        "counted as lost by the handle when the row was taken)",
    ),
    (
        "wz-capture/digest_column.rs",
        "column.remove(*seq);",
        "a test that drives the column and a reference map through the same "
        "removals; no capture is in either",
    ),
    (
        "wz-capture/digest_column.rs",
        "map.remove(seq);",
        "a test that drives the column and a reference map through the same "
        "removals; no capture is in either",
    ),
    (
        "wz-capture/digest_column.rs",
        "column.retain(|seq| seq > 6_000);",
        "a test that drives the column and a reference map through the same "
        "trim; no capture is in either",
    ),
    (
        "wz-capture/digest_column.rs",
        "map.retain(|seq, _| *seq > 6_000);",
        "a test that drives the column and a reference map through the same "
        "trim; no capture is in either",
    ),
    (
        "wz-capture/digest_column.rs",
        "column.retain(|seq| seq > 2 * CHUNK as u64);",
        "a test that trims the column to see its chunks given back; no capture "
        "is in it",
    ),
    (
        "wz-capture/digest_column.rs",
        "column.retain(|_| false);",
        "a test that empties the column to see it hold nothing; no capture is "
        "in it",
    ),
    (
        "wz-capture/word_column.rs",
        "map.remove(&seq);",
        "a test that drives the column and a reference map through the same "
        "removals; no capture is in either",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.frames.drain(..skip.min(self.frames.len()));",
        "Open-debt item 924, step 4b — records of a unit READ AGAIN for one "
        "reader, that it passed over: a copy this read made, never the list's "
        "rows, which stay as they are",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.frames.pop_front()",
        "Open-debt item 924, step 4b — the record a reader asked for, handed "
        "to it out of a unit read again for it: a copy, never the list's row",
    ),
    (
        "wz-session-core/chunk_log.rs",
        "let item = first.pop_front();",
        "Open-debt item 924 — the STORAGE under the doors that release: "
        "`ChunkLog` holds a message list's rows and a TCP run map in chunks, and "
        "this is where the oldest item leaves the oldest chunk, returned to the "
        "caller. Its callers account for what they take: `discard_oldest` hands "
        "the row back inside the `#[must_use] Discarded` receipt, and the run "
        "map's trim returns the bytes it cut",
    ),
    (
        "wz-session-core/chunk_log.rs",
        "self.chunks.remove(0);",
        "Open-debt item 924 — drops an EMPTY chunk: the branch is taken only "
        "when the row taken above left the first chunk with nothing in it, so "
        "no row goes with it (one pointer per held chunk moves)",
    ),
    (
        "wz-session-core/chunk_log.rs",
        "assert_eq!(log.pop_front().as_ref(), Some(expected));",
        "Open-debt item 924, step 3 — a TEST of the log itself: each released "
        "item is compared with the one it must be, so nothing is lost unseen",
    ),
    (
        "wz-capture/tcp.rs",
        "let _ = self.runs.pop_front();",
        "Open-debt item 924, step 3 — the run-map entries of bytes a trim has "
        "just discarded, which can no longer be attributed (`origin_of_offset` "
        "answers `None` before `retained_from`). The bytes are what the trim "
        "returns and every caller counts in `DissectionDrops::stream_bytes`; "
        "the entries only located them",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "out.remove(0)",
        "R311y723 — a TEST fixture taking the single decoded frame out of the "
        "observer's return value. Nothing captured is discarded: the vector is "
        "a local the call just produced",
    ),
    (
        "wz-capture/fields_json.rs",
        "self.checkpoints.pop_front();",
        "a checkpoint of the container walk given up because no message the "
        "dissection still holds names a packet in its chunk. A checkpoint is an "
        "INDEX into the capture bytes the caller holds, rebuilt by walking them "
        "again, and not a copy of anything captured; what a packet in a chunk "
        "given up would have said is read as absent, the answer for a packet "
        "nobody names",
    ),
    (
        "wz-capture/fields_json.rs",
        "loaded.remove(0);",
        "the oldest of the few chunks one call keeps read, evicted to make room "
        "for the next. A cache of packets BORROWED from the capture bytes, read "
        "again from its checkpoint when asked for; nothing in it is held "
        "nowhere else",
    ),
    (
        "wz-capture/agg.rs",
        "while let Some(node) = stack.pop() {",
        "a traversal's own work list, built and consumed inside one call; "
        "nothing captured is in it",
    ),
    (
        "wz-capture/selector_path_tests.rs",
        "while let Some(node) = stack.pop() {",
        "a test's depth-first walk of a dissected row, each node checked "
        "against the selector tree before its children are pushed. The "
        "stack is a local holding borrows of the row, and a node reached "
        "is asserted on, not dropped; the final `checked > 40` fails a walk "
        "that visited too little",
    ),
    (
        "wz-capture/selector_term/soundness.rs",
        "while let Some((node, in_record, depth)) = stack.pop() {",
        "the soundness oracle's depth-first walk of one row of a field "
        "document. The stack holds borrows of a document the oracle itself "
        "rendered, and every node popped is counted (`report.nodes`) and "
        "judged before the next; nothing captured is in it",
    ),
    (
        "wz-capture/selector_term/soundness.rs",
        "while let Some(node) = stack.pop() {",
        "the soundness oracle's depth-first walk of one record's tree. The "
        "stack holds borrows of a tree the oracle built from the held "
        "message bytes, and every node popped is counted (`report.nodes`) "
        "and judged before the next; nothing captured is in it",
    ),
    (
        "wz-capture/selector_term/soundness.rs",
        "open.remove(w);",
        "the soundness oracle's greedy cover striking a (row, word) pair the "
        "sentence it picked reaches. The set holds the pairs no picked "
        "sentence reaches yet, all of them wanted; striking one is the cover "
        "reaching it, and the picked sentence is read at that row after",
    ),
    (
        "wz-capture/selector_term_tests.rs",
        "while let Some(dir) = dirs.pop() {",
        "a test's walk of the `captures/` directory tree for seed files; "
        "the list holds directory paths still to read, and each popped is "
        "read before the next. The test's floor on documents and records "
        "fails a walk that found too little",
    ),
    (
        "wz-capture/proto_describe.rs",
        ".remove(&idx)",
        "R3306 -- the description of a schema takes each message's computed "
        "size out of a map the same call just built from the schema, once per "
        "message. The map is a local of the call and holds an arithmetic "
        "result, not captured evidence; an index the map lacks is not dropped "
        "silently, it is described as a refusal (`UnmodelledOption`)",
    ),
    # R2516 (open-debt item 713) — the `wz-capture/agg.rs` UNDECLARE row is GONE
    # rather than re-spelled, and the difference is the point. R2513 gave each
    # keyexpr id a BINDING HISTORY, so an undeclare no longer removes anything:
    # it APPENDS `(anchor, None)`, which is what lets a reader anchored before
    # the withdrawal still see the binding that was live then. There is no
    # discard at that site any more, so a row excusing one would excuse nothing.
    #
    # Its old reason said the removal was of a BINDING and not of evidence. That
    # was true, and the history makes it true structurally: the evidence is now
    # kept, not merely argued to be elsewhere.
    (
        "wz-capture/interest.rs",
        "match correlation.open.remove(&(self.list, dir, kind, id)) {",
        "R311y869 — a declaration leaving the OPEN index because an "
        "`Undeclare` closed it. The DECLARATION is not discarded, which is "
        "that plane's central design point: it stays in `self.interests` and "
        "the removal's only effect is to stamp `withdrawn_at` on it. The arm "
        "that finds NOTHING is the one that accounts -- it counts an "
        "`orphan_withdrawal`, which is how a reader learns the declaration "
        "list is a floor",
    ),
    (
        "wz-capture/interest.rs",
        ".remove(&(self.list, dir, interest.interest_id))",
        "R311y870 — an `Interest(Final)` closing the asker's own request. The "
        "REQUEST is not discarded: it stays in `self.requests` and the removal "
        "only stamps `cancelled_at` on it, so a later answer cannot be credited "
        "to a question the asker has stopped. The arm that finds NOTHING "
        "accounts, as its twin does -- an `orphan_answer`, which is how a "
        "reader learns the request list is a floor",
    ),
    (
        "wz-capture/exchange.rs",
        "let Some(entry) = open.remove(&key) else {",
        "an exchange leaving the OPEN set because it completed; the entry is "
        "folded into the totals on the next line rather than dropped",
    ),
    (
        "wz-capi-dissect/lib.rs",
        "let n = handle.drain(buffer);",
        "R2102 (open-debt item 524) — NOT A REMOVAL. `LiveDissection::drain` is "
        "the live door's delivery call: it COPIES decoded messages into the "
        "caller's buffer and takes nothing out of the dissection. The regex "
        "matches the word, which is the right default for `Vec::drain` and is "
        "a false positive on a method that happens to share its name. What "
        "this call could NOT hand over is counted, one layer down, by the "
        "`*lost +=` tallies the ACCOUNTING list now reads",
    ),
    (
        "wz-capi-dissect/lib.rs",
        "let written = handle.drain(&mut buffer);",
        "R2102 — the same call from a TEST, and the same reason. Nothing "
        "captured leaves the dissection here",
    ),
    (
        "wz-capture/exit.rs",
        "let flow = self.rows.remove(idx);",
        "THE DOOR ITSELF (R311y713 B1). This is the one removal `FlowTable` "
        "has, and what it returns is the obligation: a `#[must_use] Exiting` "
        "that panics if it is dropped unconsumed. Accounting here would be a "
        "second opinion about the flow the caller is about to account for. "
        "Round 4487 split the line in two to keep the key index beside it",
    ),
    (
        "wz-capture/exit.rs",
        "self.positions.remove(&flow.key());",
        "The table's key index lets go of the position of the flow the door "
        "above just took out (round 4487). The index is a lookup over the rows "
        "and holds no evidence; the flow itself leaves as the `Exiting` the "
        "caller must retire",
    ),
    (
        "wz-capture/lib.rs",
        "self.askers.drain(..cut);",
        "returns the count to its caller, which adds it to "
        "`drops.scout_askers` (lib.rs:3313). The accounting is one frame up "
        "because the bound is enforced by a helper that owns no counters",
    ),
    (
        "wz-capture/filter.rs",
        'nodes.pop().expect("just checked length")',
        "the expression parser's own operand stack, built and consumed inside "
        "one parse; nothing captured is in it",
    ),
    # A test builds the packets it feeds, and this line drops one of them ON
    # PURPOSE to make the gap the test is about: the removal is the fixture, not
    # a capture's evidence being lost.
    (
        "wz-capture/unresolved_chain_tests.rs",
        "bg.remove(2);",
        "the test fixture's own fragment list losing its third fragment so the "
        "chain has the gap the test is about; built and consumed inside one "
        "test, and nothing captured is in it",
    ),
    # The `.proto` reader (`proto_schema`) reads TEXT a caller handed over and
    # holds no capture, so none of its four removals discards evidence. Each is
    # a work list that lives inside one call.
    (
        "wz-app-schema/proto_parse.rs",
        "match self.ahead.pop_front() {",
        "the `.proto` parser's token lookahead: a token leaving the buffer "
        "because the parser that peeked it now consumes it; built and drained "
        "inside one parse, and nothing captured is in it",
    ),
    (
        "wz-app-schema/proto_schema.rs",
        "chain.pop();",
        "the import chain of one schema load: a file leaving the chain because "
        "it is finished, which is what lets a later import see a cycle only "
        "when it is one; a work list inside one call",
    ),
    (
        "wz-app-schema/proto_schema.rs",
        "stack.pop();",
        "the expansion's stack of messages being walked: a message leaving it "
        "because its fields are written, which is what lets a cycle be told "
        "from a message used twice; a work list inside one call",
    ),
    (
        "wz-app-schema/proto_schema.rs",
        "while let Some(msg) = pending.pop() {",
        "the reach walk's work list: a message leaving it because it is now "
        "being visited, and it is recorded in the walk's result on the next "
        "lines; a work list inside one call",
    ),
    (
        "wz-capture/frag.rs",
        'let done = self.pending.remove(&key).expect("present");',
        "a chain COMPLETING. The reassembled message is returned to the "
        "caller on the next line -- the opposite of a discard",
    ),
    (
        "wz-session-core/column_log.rs",
        "self.chunks.pop_front();",
        "Open-debt item 924, D10 — drops an EMPTY chunk: the branch is taken "
        "only when the row returned above was the last the first chunk held, "
        "so no row goes with it",
    ),
    (
        "wz-session-core/column_log.rs",
        "assert_eq!(log.pop_front(), Some(rising(i)));",
        "Open-debt item 924, D10 — a TEST of the log itself: each released "
        "row is compared with the one it must be, so nothing is lost unseen",
    ),
    (
        "wz-session-core/column_log.rs",
        "while log.pop_front().is_some() {}",
        "Open-debt item 924, D10 — a TEST of the log itself: the log is "
        "emptied, and the next line holds that it reads as empty",
    ),
    (
        "wz-session-core/column_log.rs",
        "assert!(log.pop_front().is_some());",
        "Open-debt item 924, D10 — a TEST of the log itself: rows are released "
        "to move its front, and the positions read after are compared with a "
        "scan",
    ),
    (
        "wz-session-core/column_log.rs",
        "assert!(sorted.pop_front().is_some());",
        "Open-debt item 924, D10 — a TEST of the log itself: rows are released "
        "to move its front, and the positions read after are compared with a "
        "scan",
    ),
    (
        "wz-capture/tcp.rs",
        "let _ = self.log.pop_front();",
        "Open-debt item 924, D10 — `RunMap::pop_front`, the storage under the "
        "release above: the run is read first and handed back to the caller "
        "(`let run = self.get(0)?` ... `Some(run)`), so this drops the packed "
        "copy of a value the function returns",
    ),
    (
        "wz-capture/tcp.rs",
        "let _ = self.skipped.pop_front();",
        "Open-debt item 924, D10 — the overlap of the run `RunMap::pop_front` "
        "has just released, which the run it hands back already carries "
        "(`segment_offset`)",
    ),
    (
        "wz-capture/tcp.rs",
        "let _ = self.vouched.pop_front();",
        "Model 5 (`docs/flow-zenoh-verdict.md` §6.10) — `RunMap::pop_front`: "
        "an integrity boundary that no held run begins at or after any more, "
        "the entry in force at the new first run kept; it says how far bytes "
        "the map no longer holds were vouched for, and no reader can ask "
        "about those bytes (`integrity_of` answers `None` for them)",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "self.log.pop_front().map(UnitRow::from_columns)",
        "Open-debt item 924, D10 — `UnitRows::pop_front`, the storage under "
        "the doors that release a row: the oldest row leaves the packed log "
        "and is returned to the caller as a `UnitRow`, which the caller "
        "accounts for (`discard_oldest` hands the row back in its receipt)",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "while rows.pop_front().is_some() {",
        "Open-debt item 924, D10 — a TEST of the entry log: every row is "
        "released and counted against the number pushed, so nothing is lost "
        "unseen",
    ),
    (
        "wz-capture/tcp.rs",
        "let held = self.pending.remove(i);",
        "a held segment being DELIVERED into the stream now that the bytes "
        "before it have arrived; it leaves the pending list because it is no "
        "longer pending",
    ),
    (
        "wz-capture/ws.rs",
        "self.pending_resync.pop_front()",
        "a resync marker being handed to the reader that asked for it. The "
        "marker IS the accounting; consuming it is how it reaches a report",
    ),
    (
        "wz-capture/payload_cbor.rs",
        "self.pop(mark);",
        "R311y916 — the CBOR walk's own PATH, truncated back to the mark its "
        "`push` returned as it leaves a container. Not a collection at all: "
        "`Walk::pop` shortens a `String` that is being rebuilt on the way down, "
        "and every row the walk emitted below it already carries its own copy "
        "of the path it was at. Nothing captured is in it. Registered rather "
        "than renamed -- `pop` is the right name for the inverse of `push` on a "
        "path stack, and dodging a lint's regex by renaming a correct method is "
        "the workaround this list exists to make unnecessary. This is the red "
        "R311y914 shipped and two pushes carried, because the pre-push hook "
        "does not run Layer C0",
    ),
    (
        "wz-replay/lib.rs",
        "out.pop();",
        "one character off a rendered STRING -- the trailing newline, so a "
        "timing note can be appended to the line. Nothing captured is in it",
    ),
    (
        "wz-replay/live.rs",
        "writer_handle.drain().await;",
        "the WRITER flushing on teardown, which is the opposite of a discard: "
        "it is what makes sure everything queued reached the wire before the "
        "session closes. Named `drain` for the same reason a buffer is",
    ),
    # R2972 — the four shapes 2026-09-28's dissect and capture rounds added
    # without this gate, which pre-push defers to hosted CI, having run on them.
    # Each was read, not assumed: none discards evidence it does not account for.
    (
        "wz-capi-dissect/lib.rs",
        "let n = handle.drain(&mut buffer);",
        "a TEST draining a live handle into a local buffer so it can assert on "
        "the records AND on `handle.lost()`: the drain's own trim is counted by "
        "`lost`, and the test asserts that count beside the removal",
    ),
    (
        "wz-capi-dissect/live.rs",
        "self.drain(&mut []);",
        "a drain into an EMPTY buffer, which settles every list's id before a "
        "document is rendered and hands out no record: `drain` writes at most "
        "`out.len()` records, so a later drain returns what it would have, and "
        "the trim it reconciles is counted by `drain` itself (`*lost +=`)",
    ),
    (
        "wz-session-core/passive_messages.rs",
        "Some(self.open.swap_remove(i).1)",
        "a fragment chain leaving the list's OPEN-chain index because it closed; "
        "the removal returns the chain's id to the row being rendered. The fold "
        "moved here from the renderer so the list can keep it across a front trim; "
        "the index is identity bookkeeping, and nothing captured is in it",
    ),
    (
        "wz-capture/fields_json.rs",
        "memory.digests.retain(|seq| seq_in_ranges(&ranges, seq));",
        "the digests of rows the handle no longer HOLDS, given up so the memory "
        "follows the handle's size. A digest is a change detector for a row a "
        "consumer holds, and a row a ceiling took was counted as lost by the "
        "handle when it was taken; no capture evidence is in the map",
    ),
    (
        "wz-capture/lib.rs",
        "let Some(row) = self.rows.pop_front() else {",
        "`ScoutingList::discard_oldest`, THE DOOR: it reports whether it "
        "removed a message, and its one caller counts `self.drops.scouting += 1` "
        "on that answer, as the type doc says. The obligation is the caller's, "
        "and that site is inside this gate's window and carries the token",
    ),
    (
        "wz-capi-dissect/live.rs",
        "mark.runs.pop_front();",
        "a run of ROW SEQUENCE NUMBERS leaving a list's watermark because every "
        "message it numbered has been trimmed away. A run maps a produced-index "
        "to the number a row was issued under and holds nothing captured; the "
        "messages it named were counted as lost when the ceiling took them "
        "(`*lost +=` in `advance`, whose `first_held` is what this compares "
        "against), so the only thing removed here is the bookkeeping for rows "
        "that no longer exist",
    ),
    # The selection door goes on from its last cursor (round 4457): the planes
    # that judge a row are kept between calls, and what they kept of a row is
    # given up once no list holds that row. Each line below is one plane's
    # share of `forget_rows_not_held` in `selection_json.rs`, or the storage
    # under it. The rows themselves were counted as lost when a ceiling took
    # them (`*lost +=`), so what leaves here is a verdict about a row that no
    # document can write again.
    (
        "wz-capture/exchange.rs",
        "self.table.row_verdicts.retain(keep);",
        "the exchange plane's verdict of each row no list holds any more "
        "(`forget_rows`); the row was counted as lost when the ceiling took it, "
        "and an exchange still open stays whatever row its request was in",
    ),
    (
        "wz-capture/exchange.rs",
        "self.table.closings.retain(|(row, _)| keep(row));",
        "the close each row no list holds any more said (`forget_rows`, the "
        "entry above); the row was counted as lost when the ceiling took it",
    ),
    (
        "wz-capture/exchange.rs",
        "self.table.answers.retain(|(row, _)| keep(row));",
        "the answer each row no list holds any more carried (`forget_rows`, the "
        "entries above); the row was counted as lost when the ceiling took it",
    ),
    (
        "wz-capture/row_plane.rs",
        "self.rows.retain(keep);",
        "the row plane's verdicts of the rows no list holds any more "
        "(`forget_rows`); the row was counted as lost when the ceiling took it",
    ),
    (
        "wz-capture/selection_json.rs",
        ".retain(|seq| crate::fields_json::seq_in_ranges(&ranges, seq));",
        "the word the selection door said of each row the handle no longer "
        "HOLDS, given up so the memory follows the handle's size, as the "
        "digests are (`fields_json.rs`'s entry). The row was counted as lost "
        "when the ceiling took it",
    ),
    (
        "wz-capture/overlay_map.rs",
        "Arc::make_mut(&mut self.base).retain(|k, _| keep(k));",
        "the map's own `retain`, a primitive: its callers' `keep` is what decides, "
        "and they are the `forget_rows` sites registered above with their reasons",
    ),
    (
        "wz-capture/overlay_map.rs",
        "self.delta.retain(|k, _| keep(k));",
        "the map's own `retain`, a primitive (the entry above), for its second "
        "layer",
    ),
    (
        "wz-capture/verdict_column.rs",
        "self.delta.retain(|key, _| keep(key));",
        "the column's own `retain`, a primitive: its callers' `keep` is what "
        "decides, and they are the `forget_rows` sites registered above",
    ),
    (
        "wz-capture/word_column.rs",
        "self.chunks.pop_front();",
        "the storage under `retain`: a chunk none of whose rows is held is "
        "given back, after `retain` gave up the words of rows the handle no "
        "longer holds, as `digest_column.rs`'s chunks are",
    ),
    (
        "wz-capture/overlay_map.rs",
        "overlay.retain(|k| k % 3 != 0 && *k > 100);",
        "a test that drives the map and a reference map through the same trim; "
        "no capture is in either",
    ),
    (
        "wz-capture/overlay_map.rs",
        "plain.retain(|k, _| k % 3 != 0 && *k > 100);",
        "a test that drives the map and a reference map through the same trim; "
        "no capture is in either",
    ),
    (
        "wz-capture/verdict_column.rs",
        "column.retain(keep);",
        "a test that drives the column and a reference map through the same "
        "trim; no capture is in either",
    ),
    (
        "wz-capture/verdict_column.rs",
        "reference.retain(|k, _| keep(k));",
        "a test that drives the column and a reference map through the same "
        "trim; no capture is in either",
    ),
    (
        "wz-capture/selection_since_tests.rs",
        "self.numbering.drain(&self.d);",
        "not a removal: the test's row numbering reads the rows the dissection "
        "produced since its last call (a method named `drain`), and nothing "
        "captured leaves anything",
    ),
    (
        "wz-capture/selection_since_tests.rs",
        "numbering.drain(&d);",
        "not a removal: the test's row numbering reads the rows the dissection "
        "produced since its last call (a method named `drain`), and nothing "
        "captured leaves anything",
    ),
    (
        "wz-capture/key_binding_tests.rs",
        "decodes.retain(|s| s != \"no_payload\");",
        "a test leaving out of the states it collected from a field document "
        "the rows that carry no payload, which the assertion is not about; the "
        "document is the test's own rendering",
    ),
    # Round 4452: the sweep that ends chains by their age hands the flow's
    # message list WHICH chains it ended, so their identities can be listed.
    (
        "wz-capture/lib.rs",
        "ended.drain(..),",
        "a local list of the chains the age sweep ended, handed whole to the "
        "flow's message list (`end_chains`), which records each as expired: a "
        "transfer, and the sweep's loss is absorbed into `chain_loss` beside it",
    ),
    # A recovered QUIC stream's run map names the packet that carried each
    # stretch of its plaintext; a release lets go of the stretches behind the
    # oldest message held together with the plaintext they name, and the
    # plaintext is what the release's receipt counts.
    (
        "wz-capture/lib.rs",
        "let _ = self.log.pop_front();",
        "a QUIC stream's run map from plaintext offset to the packet that "
        "carried it: bookkeeping of where bytes came from, let go of only "
        "behind the oldest message the stream still holds, so no held message "
        "loses its place; the messages a release takes are counted where the "
        "release counts them",
    ),
]


def indent_of(line):
    return len(line) - len(line.lstrip())


def qualified_name(path):
    """`<crate>/<path under its src>`: `wz-capture/agg.rs` for a module at the
    crate's root, `wz-capture/selector_term/soundness.rs` for one nested under a
    module. The crate is named because four crates are scanned and three have a
    `lib.rs`; the whole path under `src` is named because a nested module's
    parent directory is `src` or a module name, and either alone would let a
    nested file's entry excuse another crate's (or another module's) site."""
    crate, _src, *rest = path.relative_to(ROOT / "crates").parts
    return "/".join([crate, *rest])


def windows(text):
    """Yield (line_no, stripped_line, window) for every removal in `text`.

    The window is the removal's OWN BLOCK, not a fixed number of lines either
    side. Measured, on this lint's own falsify probe: with a six-line window,
    deleting the accounting beside `flow.frames.drain(..cut)` still passed --
    a SIBLING `if` below it counts something else, and a gate that a
    neighbour's counter can satisfy is a gate that reads indentation as
    argument. So the walk stops the moment indentation falls below the
    removal's, which is the closing brace of the block it is in.
    """
    lines = text.splitlines()
    for i, line in enumerate(lines):
        stripped = line.strip()
        if stripped.startswith("//") or stripped.startswith("///"):
            continue
        if not REMOVAL.search(line):
            continue
        own = indent_of(line)
        # A method-chain CONTINUATION (`.retain(..)` on its own line) is
        # indented deeper than the statement it belongs to, so measuring the
        # block from it would cut the statement's own accounting off. Walk up
        # to the line that starts the statement and take its indentation.
        j = i
        while j > 0 and lines[j].strip().startswith("."):
            j -= 1
        own = min(own, indent_of(lines[j]))
        lo = i
        while lo > 0 and indent_of(lines[lo - 1]) >= own and lines[lo - 1].strip():
            lo -= 1
        hi = i + 1
        while hi < len(lines) and (
            not lines[hi].strip() or indent_of(lines[hi]) >= own
        ):
            hi += 1
        # COMMENTS ARE NOT ACCOUNTING, and this line is why the rule is worth
        # spelling out: with them included, deleting the census beside
        # `flow.frames.drain(..cut)` still passed, because the comment ABOVE it
        # says "censused BEFORE the drain" and the scan read the word. A gate
        # that a comment can satisfy is a gate that grades prose.
        code = [
            re.sub(r"//.*$", "", ln)
            for ln in lines[lo:hi]
            if not ln.strip().startswith(("//", "///"))
        ]
        yield i + 1, stripped, "\n".join(code)


def main():
    missing = [str(d) for d in SRCS if not d.is_dir()]
    missing += [str(f) for f in SRC_FILES if not f.is_file()]
    if missing:
        # A scan whose subject moved must FAIL rather than report zero: an
        # empty population is the shape a gate goes quiet in. This is what
        # caught the R311y752 move -- twice, once as a stale ALLOWED entry and
        # once as a named file that had gone.
        print(f"discard-site: not readable: {missing}", file=sys.stderr)
        return 2
    findings = []
    seen_allowed = set()
    total = 0
    paths = sorted({p for d in SRCS for p in d.rglob("*.rs")} | set(SRC_FILES))
    for path in paths:
        text = path.read_text(encoding="utf-8")
        for line_no, stripped, window in windows(text):
            total += 1
            qualified = qualified_name(path)
            allowed = [
                a for a in ALLOWED if a[0] == qualified and a[1] == stripped
            ]
            if allowed:
                seen_allowed.add((allowed[0][0], allowed[0][1]))
                continue
            if any(token in window for token in ACCOUNTING):
                continue
            findings.append(f"{qualified}:{line_no}: {stripped}")

    # A registered site that no longer exists is a stale claim, and a stale
    # allow-list is how a gate quietly stops gating.
    stale = [
        f"{f}: {line}"
        for f, line, _ in ALLOWED
        if (f, line) not in seen_allowed
    ]

    if findings or stale:
        if findings:
            print(
                "discard-site FAIL: evidence removed with nothing accounting "
                "for it. Count what was dropped beside the removal, or "
                "register the site in ALLOWED with a reason:",
                file=sys.stderr,
            )
            for f in findings:
                print(f"  {f}", file=sys.stderr)
        if stale:
            print(
                "discard-site FAIL: registered sites that no longer exist -- "
                "remove them, or the list is excusing nothing:",
                file=sys.stderr,
            )
            for s in stale:
                print(f"  {s}", file=sys.stderr)
        return 1

    print(
        f"discard-site OK: {total} removal site(s) across {len(SRCS)} crate(s) "
        f"and {len(SRC_FILES)} named file(s), "
        f"{len(ALLOWED)} registered as owing nothing"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
