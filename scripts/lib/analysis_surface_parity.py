#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R311y854 (debt-analysis-surface-parity) — pin which SURFACE reaches each of
wz's analysis capabilities.

## The failure this ends

wz exports its dissection through two consumption surfaces:

  * `wz-analyze`, the command line -- a person at a terminal;
  * `wz-capi-dissect`, the C ABI -- what a framework LINKS.

They carried different halves of it for months, and the half a product links
was the thinner one: the keyexpr, node, query and payload planes were compiled
into every build of the cdylib (`wz-capture` is its own dependency) and had no
symbol until R311y851. Nothing measured that. The delta was discovered by
reading two files side by side, and it had been widening for as long as either
surface had been growing.

This is the same class as an atom compiled into a preset with no flag to reach
it -- the capability ships and the consumer cannot call it. That class HAS a
gate (`apfull_membership.py`), which is why it gets found in one round instead
of in six. This is that gate for the analysis surfaces, and it is deliberately
the same shape: a table nobody can leave un-updated, failing in BOTH
directions.

## What it checks

1. Every capability's declared CLI flag is still in `wz-analyze`'s `USAGE`.
2. Every capability's declared C symbol is still exported by
   `wz-capi-dissect`'s source.
3. Every flag in `USAGE` is named by some capability.
4. Every `wz_dissect_*` symbol is named by some capability.
5. R311y912 (unregistered item 409) — every ALL-CAPS SELF-REPORT SECTION in
   `USAGE` is named in `SELF_REPORT`, and every declared section is still
   there.
6. R2113 (open-debt item 531) — DELIVERY SCOPE against surface. Every row
   carries the requirement NUMBERS the capability feeds, and every number of
   the gated delivery tranche must be reached by at least one row whose handle
   is still live, or be declared unreached with its reason.

(3), (4) and (5) are the half that matters. A new capability added to ONE
surface now has to be written down here, and writing it down is where somebody
has to answer "and the other surface?" -- in prose, at the row, where the next
reader finds it.

(6) is the axis that is not about capabilities at all. The five above ask
`capability x surface` and none of them can answer "how far has the delivered
SCOPE come", which was therefore answered in prose -- and the prose rotted
unwatched, in two places at once, which is the item that put this here. A
requirement number appears on the row of the capability that feeds it, so the
question is asked where the next reader already is, and the answer is derived:
a row credits its number only while its flag is still in `USAGE` and its symbol
still in the ABI's source. A first-tranche number that no live row names and no
declaration excuses is a FAILURE, so silence cannot be green.

(5) exists because a capability the command line delivers as a SECTION rather
than as a flag was in NEITHER of the two populations above. `LINK TYPES READ`
and `EXT BODIES READ` each answer a question a linking consumer asks, and
widening either moved none of this banner's numbers. That is a different miss
from an asymmetric row: a row the gate can see has been DECIDED, and a section
it cannot see has not been asked about. Both sections carry an `OPEN DEBT` tag
today, so the banner reports two where it used to report none -- which is the
whole of what the axis was added for.

## What it deliberately does NOT check

That both surfaces reach everything. They should not: a keylog is a file path a
person types and a bounded read is a memory statement a C caller makes, and
forcing symmetry would be a worse contract than the asymmetric one. `ONLY_CLI`
and `ONLY_CAPI` carry a REASON each, and the reason is the deliverable -- an
entry whose reason is "not done yet" is a debt this file makes visible rather
than one it hides.

The C surface is read from SOURCE and not from the cdylib, unlike
`capi_abi_pin.py`, which reads `nm` over the artifact. The two answer different
questions: that gate asks what a consumer can LINK, this one asks what the
project has DECIDED. Reading source here means this runs in Layer C0 with no
build, which is what makes it cheap enough to be run every time.
"""

from __future__ import annotations

import fnmatch
import pathlib
import re
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import rust_comments  # noqa: E402  -- after the path insert that finds it
import config_reader_source  # noqa: E402  (the one path of the configuration reader)

ROOT = pathlib.Path(__file__).resolve().parents[2]
CLI = ROOT / "crates" / "wz-analyze" / "src" / "lib.rs"
CAPI = ROOT / "crates" / "wz-capi-dissect" / "src" / "lib.rs"

# capability -> (cli flag or None, capi symbol or None)
#
# BOTH surfaces reach these.
BOTH = {
    # ABI 61 — the serial declaration, which the command line took first. The
    # ABI takes it as a field of the options a handle is opened under, so a file
    # read through that handle and a link pushed to it read the same line.
    "declaring a link type to be raw serial": (
        "--serial",
        "wz_dissect_live_open_with",
        (),
    ),
    "keyexpr plane": ("--throughput", "wz_dissect_pcap_census", (8, 16, 17)),
    "query plane": ("--exchanges", "wz_dissect_pcap_census", (19,)),
    "node plane": ("--nodes", "wz_dissect_pcap_census", (12,)),
    # R311y869 — the INTEREST plane, on BOTH surfaces from the round it landed,
    # which is the point of this table existing before the capability did. It is
    # a census plane, so the ABI reaches it through the same door the other four
    # use; the CLI needs its own flag because `--census` is the RECORD planes and
    # this one folds the control plane (the same split `--nodes` carries).
    "interest plane": ("--interests", "wz_dissect_pcap_census", ()),
    "payload plane": ("--payloads", "wz_dissect_pcap_census", (15,)),
    # R2113 — the UNION row carries no requirement number ON PURPOSE. `--census`
    # reaches every plane above, so restating their numbers here would credit a
    # requirement twice and leave the scope axis green after the plane's own
    # flag was deleted. A member's number lives at the member.
    "all planes at once": ("--census", "wz_dissect_pcap_census", ()),
    "selector over the planes": ("--select", "wz_dissect_pcap_census_where", (11,)),
    # (ABI 35) -- a `node` term of that selector names a node by the caller's own
    # word, and a record carries only a zid. Both surfaces take the caller's
    # table and resolve the name to the zid it stands for BEFORE the selector is
    # compiled: the command line reads the table from a file, the ABI from text.
    # Neither surface judges an unresolved name; both refuse it at its term.
    "node names in a selector": ("--node-names", "wz_dissect_selector_bind", ()),
    "flow listing": ("--flows", "wz_dissect_pcap_summary", ()),
    "a machine-readable document": ("--json", "wz_dissect_pcap_census", ()),
    # R311y855 — moved here from ONLY_CLI. The ABI now walks the messages
    # itself, which is the only shape that could work: a stream message's bytes
    # live in the reassembled per-direction stream, so no caller holding the
    # capture file can slice one out.
    "field spans over a capture": ("--fields", "wz_dissect_pcap_fields", (5, 8, 10)),
    "message listing": ("--messages", "wz_dissect_pcap_fields", (9,)),
    "bound on messages listed": ("--max-messages", "wz_dissect_pcap_fields", ()),
    # R311y856 — moved here from ONLY_CLI, where the reason was an OPEN DEBT.
    # The built-in decoders and the declaration dialect lived in `wz-analyze`,
    # which the cdylib must not depend on (it carries `wz-tls-record`, and
    # through it `ring`), so the seam this table named as public had nothing on
    # the ABI side able to build one. Both moved beside the map.
    "payload format decoding": (
        "--payload-format",
        "wz_dissect_pcap_fields_with_payloads",
        (15,),
    ),
    "naming a decoded payload field": (
        "--payload-name",
        "wz_dissect_pcap_fields_with_payloads",
        (15,),
    ),
    # R2114 (open-debt item 237) — DESCRIBING a format this build does not
    # ship, which is a capability and not a spelling of the row above. That one
    # picks a decoder; this one supplies the decoder, as DATA, through the door
    # that already takes declaration text. It is on both surfaces with no new
    # symbol and no new flag, which is what let the ABI gain it without
    # breaking the memory rule that forbids a callback.
    "describing a payload format": (
        "--payload-format",
        "wz_dissect_pcap_fields_with_payloads",
        (15,),
    ),
    # R311y857 — moved here from ONLY_CAPI, where it was the last OPEN DEBT.
    #
    # The reason there was OVERSTATED and this is where the correction lives:
    # it said the command line "has no flag for these (capture drops,
    # retransmits, sequence gaps, checksums, framing desyncs)", and measured by
    # running it, the report's `capture` object had carried all of those
    # unconditionally. What this surface genuinely could not reach was exactly
    # two things -- the fragment CHAIN statistics, and the checksums that
    # VERIFIED or were ABSENT (a failure count with no denominator). `--health`
    # reaches both and renders `wz-capture`'s own grouping, byte for byte the
    # document the ABI embeds.
    # R2113 — this row is the named reach path for FOUR requirement numbers, and
    # two of them are first-tranche. `--health` is the only door that renders the
    # fragment CHAIN group, and the sequence group beside it carries
    # `sn_without_resolution` (`crates/wz-capture/src/lib.rs:2954`), which is how
    # a consumer learns that no handshake was observed and therefore that the
    # negotiated values were never injected into this dissection.
    "loss and health counters": ("--health", "wz_dissect_pcap_summary", (6, 7, 18, 20)),
    # R311y884 (open-debt item 234) — reading a capture under the LIVE-TAP
    # ceilings. The ABI had this from R311y748 and the command line did not, so
    # `dropped_by_limits` -- the group that says what the ceilings cost -- was
    # zero on BOTH surfaces for a structural reason: neither built a bounded
    # dissection, so no cap existed to bite, and a structural zero reads exactly
    # like a measured one.
    #
    # R311y885 — THE RESIDUE THIS ROW USED TO CARRY WAS FALSE, and the
    # correction lives here because the row is where the next reader looks.
    #
    # It said: "the ABI's bounded door emits the SUMMARY document, and the drop
    # counters live in the HEALTH group, which only `wz_dissect_pcap_summary`
    # (unbounded) renders ... a linking consumer can bound the read and still
    # cannot see what the bound cost." Both doors call one `summary_json`, which
    # embeds the health group, so the bounded door had been reporting its own
    # drops since the round it landed. Measured, not re-read:
    # `the_bounded_door_reports_a_bound_that_bit` now pins the WHOLE group off
    # that door and reads `"flows":1`.
    #
    # The gap the false residue was pointing at is real and is one document
    # over: the CENSUS was unbounded and silent. That is the row below.
    "reading under the live-tap bounds": (
        "--bounded",
        "wz_dissect_pcap_summary_bounded",
        (),
    ),
    # R311y885 — the ANALYSIS planes under those same ceilings, which is a
    # SECOND capability and not the row above restated. The row above is the
    # TRANSPORT document; this is the one a live tap actually reads, and until
    # this round it was the half that could not be capped: `wz_dissect_pcap_census`
    # reads with every limit `None`, on a link that does not end.
    #
    # The flag is the same `--bounded` on purpose. The command line bounds the
    # DISSECTION once and every document folds over it, so one flag reaches both
    # rows; the ABI takes bytes per call and therefore needs a door per document.
    # That asymmetry is a property of the two surfaces rather than a gap in
    # either, and it is written here so the next reader does not read the
    # repeated flag as a copy-paste.
    "bounded read of the analysis planes": (
        "--bounded",
        "wz_dissect_pcap_census_bounded",
        (),
    ),
    # R311y887 — a NARROWED census under a ceiling. On the command line it is
    # `--select` and `--bounded` in the same argv, which needed nothing new;
    # on the ABI it needed a door, and the door takes the preset as an ARGUMENT
    # rather than being a fourth twin. `--select` is the flag named here because
    # it is the half that was missing from the ABI's bounded reach, and the
    # `--bounded` rows above already carry the other half.
    "a narrowed census under a ceiling": (
        "--select",
        "wz_dissect_pcap_census_where_limited",
        (11,),
    ),
    # R311y917 (unregistered item 366) — the FIELD LAYER under a ceiling, which
    # is the plane that walks every message in the capture and was the last one
    # the ABI could only read unbounded. On the command line it is `--fields`
    # and `--bounded` in the same argv and always was, by the one-dissection
    # asymmetry the note above states; on the ABI it needed a door, and that
    # door takes the preset as an ARGUMENT rather than becoming a third and
    # fourth field twin. `--fields` is the flag named here for the reason the
    # census row names `--select`: it is the half that was missing from the
    # ABI's bounded reach.
    "the field layer under a ceiling": (
        "--fields",
        "wz_dissect_pcap_fields_limited",
        (5,),
    ),
    # R2102 (open-debt item 524) — READING A LINK INCREMENTALLY, which is a
    # capability and not a transport detail: a dissection that survives between
    # packets is the difference between watching a system and re-reading a
    # buffer that keeps growing.
    #
    # It was in ONLY_CLI until this round and the reason there was OVERSTATED,
    # in exactly the shape R311y857's row records for `--health`. It said every
    # ABI entry point "takes capture BYTES the CALLER holds, which is what makes
    # a C consumer able to feed a tap it opened itself". Measured: a consumer
    # feeding a tap through those doors had two choices, and neither is a tap.
    # Re-hand the whole growing buffer and pay a full re-dissection per call, or
    # cut the stream into windows and lose every message that straddles a cut.
    # What was true is the half about SOCKETS -- see the row that kept, in
    # ONLY_CLI, with that half of the reason and nothing else.
    "incremental read of a link": ("--interface", "wz_dissect_live_push", ()),
    # R2373 (open-debt item 661) filed this row in ONLY_CAPI with the command
    # line's half as an OPEN DEBT (item 664): handed a capture a helper was
    # still appending to, `wz-analyze` failed, because
    # `Dissection::from_capture` reports a block cut in half as `Truncated`.
    # Both surfaces now read a growing container with the one walk,
    # `wz_capture::CaptureCursor`: the ABI feeds an open handle with it, and
    # `--growing` reports on the complete blocks it reaches and prints
    # `CaptureCursor::consumed` against the file's length. It is ASKED for and
    # never taken silently: without the flag a cut file is still refused,
    # because reading a partial file as if it were whole is the shortfall this
    # project refuses everywhere else. The record half stays the ABI's for the
    # reason the replay row gives -- no flag hands a person 56-byte structs.
    "a GROWING capture container fed into an open handle": (
        "--growing",
        "wz_dissect_live_follow",
        (),
    ),
    # (ABI 57) — moved here from ONLY_CLI. The row stood there because the
    # cdylib linked no cipher, so no door could run the decryption pass; the
    # pass now lives in `wz-tls-record`'s `pass` module, the cdylib is a
    # composition root that links it, and both surfaces call the one
    # implementation. The command line reads the key log from a path and the
    # ABI takes its bytes, which is the only difference between the two.
    "TLS decryption from a key log": (
        "--keylog",
        "wz_dissect_pcap_session_table_keyed",
        (),
    ),
    "the transport summary of a decrypted capture": (
        "--keylog",
        "wz_dissect_pcap_summary_keyed",
        (),
    ),
}

# Reachable ONLY from the command line, each with the reason it is not on the
# ABI. A reason that reads as "not done yet" is an open debt, and saying so is
# this table's job.
ONLY_CLI = {
    "declaring a UDP port to be QUIC": (
        "--quic",
        "DELIBERATE for now: a declaration is a human judgement about a capture "
        "that begins mid-connection, and the report says which flows were declared "
        "rather than recognised. Since ABI 61 a declaration crosses as a field of "
        "the sized options a live handle is opened under, and a port list would be "
        "one more field there; no linking consumer has read a capture that needs "
        "it, so the command line is the one surface that takes it.",
        (),
    ),
    "the short-header connection id length": (
        "--quic-cid-len",
        "Rides the row above; it is meaningless without a QUIC declaration.",
        (),
    ),
    "OPENING a live tap": (
        "--interface",
        "DELIBERATE, and this is the half of the old reason that survived R2102. "
        "Opening an interface is a PRIVILEGE -- a raw socket, a capability, a "
        "device the operator chose -- and moving it across an FFI boundary buys "
        "a caller nothing it cannot do itself with the API its own platform "
        "gives it. What the ABI owes such a caller is somewhere to put the "
        "packets, and since R2102 it has one: see `incremental read of a link` "
        "in BOTH. The reason this row used to carry claimed that door already "
        "existed, and it did not. Round 1999 (item 470), corrected by item 524.",
        (),
    ),
    "a census plane as CSV rows": (
        "--csv",
        "DELIBERATE, and the reason is what CSV IS. Every wz_dissect_* entry "
        "point hands back a JSON document a caller parses; CSV is a rendering "
        "for a tool that reads tables, and a C consumer holding the census "
        "document already has the rows -- it would be asking this library to "
        "format for it. The EMIT is shared, not the flag: "
        "`wz_capture::census_csv` reads the same typed tables `census_json` "
        "does, so an ABI symbol is one call away if a consumer ever wants the "
        "bytes rather than the fields. Round 2001 (item 473).",
        (22,),
    ),
    "bounding a live read": (
        "--for",
        "Rides the row above; a bound is meaningless without a tap to bound, "
        "and the parser refuses it alone for that reason. A C consumer driving "
        "its own tap owns its own stop rule.",
        (),
    ),
}

# Reachable ONLY from the C ABI.
ONLY_CAPI = {
    # R2766 (open debt 788) — NOT DELIBERATE, and it is written as a debt
    # rather than dressed as a decision, which is what this table says an
    # entry whose reason is "not done yet" is for.
    #
    # The command line HAS both halves already: `--fields` renders the
    # document and `--select` compiles a selector. What it does not have is
    # the combination — `--select` narrows the CENSUS planes, and asking for
    # it beside `--fields` alone is REFUSED today by `SelectWithoutPlane`,
    # because no census plane was asked for. That refusal is correct for the
    # surface as it stood; it stops being correct the moment a fields door
    # takes a selector, which is this round.
    #
    # Wiring the flag is its own round: the refusal has a test that asserts
    # it, the fields path would have to take the verdict walk the C door now
    # takes, and a partial job would leave the two surfaces disagreeing about
    # what `--select` means. Named here so the disagreement is visible until
    # then.
    "rows a selector picked": (
        "wz_dissect_pcap_fields_where_limited",
        "DEBT, not a decision. Asking the command line for a field document "
        "and a selector together is refused today, because a selector narrowed "
        "only the census planes; that premise is what this door changed. "
        "Wiring the flag is a round of its own, and this row is the standing "
        "note that the two surfaces disagree until it happens.",
        (),
    ),
    "a bounded read": (
        "wz_dissect_pcap_summary_bounded",
        "DELIBERATE. A cap is a statement about the CALLER's memory, and the "
        "command line reads a file, which ends. `DissectionLimits::for_live_tap` "
        "exists for a tap, not for a terminal.",
        (),
    ),
    "one message's field tree": (
        "wz_dissect_transport_message",
        "The CLI walks messages it found itself (`--fields`); this takes bytes the "
        "CALLER holds. Two different questions rather than one missing flag.",
        (5,),
    ),
    # Filed in the round that added the symbol, which is where this table's
    # own header says the answering belongs.
    "one message's field tree, read in the light of its session": (
        "wz_dissect_transport_message_in",
        "DELIBERATE, on the row above's reasoning with one thing more. The "
        "command line reads a capture whole and renders every row in the light "
        "of the session it folded, so it never holds a message apart from its "
        "session. A linking consumer does: it keeps a row's bytes and the "
        "flow's `context` object and wants the tree again without re-reading "
        "the capture. Without the context a lowlatency session's data reads as "
        "`Unknown`, which is why the context crosses with the bytes; only the "
        "ABI has a caller holding both.",
        (),
    ),
    "diagnosing a selector without a capture": (
        "wz_dissect_selector_diagnose",
        "DELIBERATE. It answers 'is this expression valid, and if not where' while "
        "it is being TYPED. A command line finds that out by running.",
        (11,),
    ),
    # (ABI 44) -- filed in the round that added the symbol.
    "the list of every field a selector can name": (
        "wz_dissect_selector_fields",
        "DELIBERATE, on the row above's argument. The list exists for a UI that "
        "COMPLETES a selector while it is typed and checks it before it is sent, "
        "so it must not keep its own copy of a vocabulary the dissection widens. "
        "A person at the command line types a selector and is told, at the word, "
        "the names nearest the one that was refused; the same refusal and the "
        "same nearest names reach `--select` through the one parser.",
        (11,),
    ),
    # (ABI 52) -- filed in the round that added the symbol.
    "the selector a field document's node offers": (
        "wz_dissect_selector_term",
        "DELIBERATE. It answers a person pointing at a node of a rendered tree "
        "and asking to filter by it, add it, or exclude it: the gesture of a UI "
        "that shows the field document. A person at the command line reads a "
        "tree as text and types the selector, and the field list and the "
        "nearest names of a refusal reach `--select` through the one parser.",
        (11,),
    ),
    "diagnosing a declaration text without a capture": (
        "wz_dissect_declarations_diagnose",
        "DELIBERATE, on exactly the argument the row above makes, arriving for the "
        "second text a person types. The command line refuses a bad declaration at "
        "parse time and names the flag, which is the same answer delivered by "
        "running; a UI needs it before there is anything to run.",
        (15,),
    ),
    "diagnosing one key expression without a capture": (
        "wz_dissect_keyexpr_diagnose",
        "DELIBERATE, on the argument the two rows above make, arriving for the "
        "third text a person types: a pattern is judged WHILE it is typed, and "
        "the verdict names the chunk, the byte and the reason. The command line "
        "refuses a bad pattern at parse time through the same validator "
        "(`FormatMap::declare` asks it) and names the flag, which is the same "
        "answer delivered by running.",
        (15,),
    ),
    "a transport message built from fields the caller sets": (
        "wz_dissect_transport_build",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "and has to send a message it chose every field of (a conformance tool "
        "aimed at its own nodes) must not keep a second, unpinned understanding "
        "of the layout: it is the writing half of `wz_dissect_transport_message`, "
        "and the structural report says where each field of what it wrote sits, "
        "derived from the bytes by the same walker that reads them. The command "
        "line analyses captures and sends nothing, and `wz-replay` mutates bytes "
        "a capture already holds; neither builds a message from fields.",
        (),
    ),
    "the structural report of a transport message that already exists": (
        "wz_dissect_transport_layout",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "and mutates a captured frame (a length, a sequence number, reserved "
        "bits) must know what each field MEANS without rebuilding the frame "
        "from dissected values, which would put a second decoder and encoder in "
        "its tree. It is the reading half of the report "
        "`wz_dissect_transport_build` gives the bytes it built, in the same rows "
        "and the same closed vocabularies. The command line analyses captures "
        "and mutates nothing, and `wz-replay` mutates bytes without asking what "
        "a field is; neither reports a message's fields by kind.",
        (),
    ),
    "the structural report with the protected frames a Frame's messages carry": (
        "wz_dissect_transport_layout_e2e",
        "DELIBERATE, for the reason the report's own row gives, one layer down. A "
        "consumer that LINKS this library and makes a protected frame's CRC or "
        "counter wrong in a captured frame must find those fields inside the "
        "carried message's payload, at a place that moves with the key and the "
        "encoding; computing it would put a second reader of the network message "
        "and of the profile in its tree. The command line mutates nothing, and "
        "reads a protected frame's header in the field document's `e2e` block.",
        (),
    ),
    "the capture read as sessions, one row per zid pair": (
        "wz_dissect_pcap_session_table",
        "DELIBERATE for now. The door exists because a consumer that LINKS this "
        "library and draws a sessions list must not join the census to the field "
        "document and decide for itself what a session with two links, a "
        "handshake that is not in the capture, or an encrypted transport looks "
        "like: a second reading of that join is a second opinion about what a "
        "session is. The command line prints the planes it folds (`--nodes` "
        "gives the zids and the links, `--fields` the phase of each flow) and "
        "its reader joins them with their own eyes, so a flag that printed the "
        "table is a convenience and not a missing capability. The rows are built "
        "from `wz_capture::session_table`, which is ungated, so a flag would add "
        "no code that decides what a session is.",
        (),
    ),
    "the session table of an OPEN handle": (
        "wz_dissect_live_session_table",
        "DELIBERATE, for the reason the live census row gives and the container "
        "row above it: the command line holds no handle, and the document is the "
        "one the container door writes, over the handle's own dissection, so a "
        "consumer watching a running link keeps one reader and one schema.",
        (),
    ),
    # (ABI 69) -- the rows of that table that moved after a cursor. Filed in
    # the round that added the symbol.
    "the session table rows of an OPEN handle that moved AFTER a cursor": (
        "wz_dissect_live_session_table_since",
        "DELIBERATE, for the reason the row above gives and the cursor rows of "
        "the field document give: a consumer that LINKS this library redraws its "
        "sessions list at every step and needs the rows that moved and the rows "
        "that went, from the same writer. The command line prints a capture's "
        "table once, so there is no earlier answer for a later one to be "
        "relative to.",
        (),
    ),
    # (ABI 57) — keys for a handle already open. Filed in the round that added
    # the symbol.
    "keys handed to an OPEN handle, opening what it kept and what follows": (
        "wz_dissect_live_add_keylog",
        "DELIBERATE, for the reason the live census row gives. The command line "
        "takes its key logs before it reads (`--keylog`), and a run has no later "
        "moment for one to arrive in. A consumer that LINKS this library watches "
        "a link while a person picks a key file, so the keys arrive after the "
        "flows began, and the handle is what keeps the records they open.",
        (),
    ),
    "declarations written from a .proto schema": (
        "wz_dissect_declarations_from_proto",
        "DELIBERATE for now. The door exists because a consumer that LINKS this "
        "library and offers an 'add from file' must not read .proto itself: a "
        "second reader of the language is a second opinion about which field is "
        "which. The command line has the other half of the pair already -- "
        "`--payload-name` takes the lines this door produces -- and its operator "
        "reads a schema with the tools that ship with it, so a flag that took a "
        ".proto file is a convenience and not a missing capability. It is the "
        "obvious next flag if an operator asks, and the reader behind the door "
        "(`wz_capture::proto_schema`) is already ungated, so the flag would add "
        "no code that reads the language.",
        (),
    ),
    "two key expressions related, without a capture": (
        "wz_dissect_keyexpr_relate",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "and picks which declared mapping covers a key, or checks before sending "
        "that a key is one a subscriber would receive, must not keep a second "
        "matcher beside the router's: a second matcher disagrees exactly where "
        "`**` and `$*` are unusual. It asks the engines the C drop-in's "
        "`z_keyexpr_includes` and `z_keyexpr_intersects` ask. The command line "
        "analyses captures and relates no two key expressions; a flag that did "
        "would be a convenience and not a missing capability.",
        (),
    ),
    # A node's lifecycle answer read without a session library. Filed in the
    # round that added the symbol.
    "a node's answer about its sessions, read by a process that links no session": (
        "wz_dissect_lifecycle_read",
        "DELIBERATE. A consumer that asks a node's lifecycle verbs from one "
        "process and receives the answers in an observer process that links this "
        "library and no session library must read them with the reader the "
        "participant's library uses (`wz_capi_c_lifecycle_read`), into the same "
        "struct, rather than keep a second reader of the node's spelling. The "
        "command line reads captures and is handed no control-pipe line, so "
        "there is nothing on it for this to be parity with.",
        (),
    ),
    "the declaration rule that covers a key": (
        "wz_dissect_declarations_match",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "and holds a key and a declaration text must learn which mapping the "
        "decoder applies from the decoder's own first-covering-rule judgement "
        "and not from a second reading of the patterns. The command line reports "
        "the rule that won for each row of a capture (`matched_rule`), so the "
        "same answer reaches an operator by running; a flag that took a key and "
        "a declaration text and printed the rule is a convenience.",
        (),
    ),
    "a root message of a .proto schema described field by field": (
        "wz_dissect_proto_describe",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "and draws an input per field of a message must not read .proto itself: "
        "a second reader of the language is a second opinion about which field "
        "is which and of what type. It is the half between "
        "`wz_dissect_declarations_from_proto` (names and paths) and "
        "`wz_dissect_proto_encode` (values to bytes), over the same reader. The "
        "command line has no screen that asks a person for field values, and its "
        "operator reads a schema with the tools that ship with it.",
        (),
    ),
    "a selector's verdict over the rows after a cursor, and the rows that moved": (
        "wz_dissect_live_selection_since",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "and keeps a narrowed list current as rows arrive must not read the whole "
        "verdict document at every step, and judging only the new rows itself "
        "would be a second opinion about a verdict that can move after it is "
        "given. It is the half after `wz_dissect_live_selection`, over the same "
        "verdict, with the handle remembering what it said. The command line "
        "analyses a capture once, and a flag that kept a cursor between runs has "
        "no handle to keep it in.",
        (),
    ),
    # (ABI 58) -- filed in the round that added the symbols.
    "a selector's verdict over an OPEN handle's rows, samples read by declarations": (
        "wz_dissect_live_selection_declaring",
        "DELIBERATE, for the reason the `wz_dissect_live_selection` row gives: "
        "the command line has no handle and no list to narrow between "
        "keystrokes. The declaration text is the one the field doors already "
        "take, so the profile rules that decide a selector's `e2e` terms reach "
        "the narrowed list as they reach the field document.",
        (),
    ),
    "the same verdict after a cursor, remembered per selector and declaration text": (
        "wz_dissect_live_selection_since_declaring",
        "DELIBERATE, for the reason the `wz_dissect_live_selection_since` row "
        "gives: a cursor kept between calls needs a handle to keep it in. The "
        "handle keeps one memory per selector and declaration text, so a judge "
        "under one profile never revises a word another profile gave.",
        (),
    ),
    # (ABI 45) -- filed in the round that added the symbol.
    "the capture packets that carried the rows a selector picks": (
        "wz_dissect_live_selected_packets",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "writes the picked messages into a file of its own format, and must not "
        "re-derive which packets a stream message, a WebSocket message or a TLS "
        "unit was carried by: that is a second reader of a stream layout the "
        "handle already holds. The command line reads a capture once and prints "
        "rows; it writes no file of picked packets, so it has no list to hand "
        "out. A flag that wrote a cut capture would be a new capability of its "
        "own, decided apart from this door.",
        (),
    ),
    # (ABI 46) -- filed in the round that added the symbol.
    "every packet of one link type in a container, with its flags": (
        "wz_dissect_pcap_packets_of_link_type",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "writes records of a link type it defined into a pcapng beside the "
        "captured traffic, and must read them back without a second reader of "
        "the container numbering the packets apart from every door here. The "
        "command line dissects zenoh and reports the interfaces it could not "
        "read under `skips`; it has no use for records of a format it does not "
        "know, so it has nothing to print from them.",
        (),
    ),
    # (ABI 47) -- filed in the round that added the symbol.
    "the custom options of the packets of one link type in a container": (
        "wz_dissect_pcap_custom_options_of_link_type",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "records what it knows about a packet in a Custom Option of the packet's "
        "block, and must read it back without a second reader of the container "
        "deciding where an option ends. What the option means is its "
        "organization's, so the command line, which dissects zenoh, has "
        "nothing to print from it.",
        (),
    ),
    # (ABI 49) -- filed in the round that added the symbol.
    "the local-use options of the packets of one link type in a container": (
        "wz_dissect_pcap_local_options_of_link_type",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "records what it knows about a packet in an option whose code the format "
        "reserves for local use, having no organization number, and must read it "
        "back without a second reader of the container deciding where an option "
        "ends. What the option means is its writer's, so the command line, which "
        "dissects zenoh, has nothing to print from it.",
        (),
    ),
    "how many bytes of a followed container were consumed": (
        "wz_dissect_live_followed",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "and feeds a container through `wz_dissect_live_follow` cannot tell a cut "
        "capture from one still growing by the return code, and the figure is "
        "state the handle alone holds. The command line reads a whole file once "
        "and reports a truncation as an error with its offset, so it has no "
        "second call to ask the question in.",
        (),
    ),
    "how many selectors a handle keeps a continuing memory for": (
        "wz_dissect_live_set_selector_memories",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "and alternates between selectors on one open handle would otherwise find "
        "the memory of the census and of `selection_since` emptied by every change "
        "of selector. The count is state the handle alone holds. The command line "
        "analyses a capture once with one selector, so it has no second call and "
        "no selector to alternate with.",
        (),
    ),
    "a protected frame's header compared with the values a caller expects": (
        "wz_dissect_e2e_open_expecting",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "and shows a protected frame's verdict must be able to say that the Data "
        "ID is not the declared one, and comparing the opened header's `value` "
        "beside the document is a second reader of the profile. It is the half "
        "after `wz_dissect_e2e_open`, which judges the CRC, the length and the "
        "counter and holds the header against no declaration. The command line "
        "judges captures through the rule a declaration carries; a flag that took "
        "an expected value and printed the difference is a convenience.",
        (),
    ),
    "every message the files of a .proto schema declare": (
        "wz_dissect_proto_messages",
        "DELIBERATE. The door exists because a consumer that LINKS this library "
        "and lets a person pick a message to fill in must show the names first, "
        "and reading the .proto for them is a second reader of the language. It "
        "is the list in front of `wz_dissect_proto_describe`, which needs a root, "
        "over the same reader. The command line analyses captures and asks no "
        "person to pick a message; a flag that printed the list would be a "
        "convenience over the tools that ship with the schema.",
        (),
    ),
    "protobuf bytes written from field values under a .proto schema": (
        "wz_dissect_proto_encode",
        "DELIBERATE for now. The door exists because a consumer that LINKS this "
        "library and lets a person fill in a message must not write the wire "
        "format itself: a second writer beside the one reader is a second "
        "opinion about what a sint32 or a packed field looks like on the wire. "
        "The command line sends nothing (it analyses captures), so a flag that "
        "built a message would have no use in the analysis it runs, and the "
        "writer behind the door (`wz_capture::proto_encode`) is ungated, so a "
        "flag would add no code that writes the format.",
        (),
    ),
    "a protected frame built under a described profile": (
        "wz_dissect_e2e_wrap",
        "DELIBERATE for now. The door exists because a consumer that LINKS this "
        "library and produces frames behind an end-to-end protection header must "
        "not carry the CRC arithmetic, the feeding order or the mask-then-split "
        "rule itself: a second copy of them is a second opinion about what a "
        "valid frame is. The profile is data the caller passes on every call, so "
        "nothing about any one protocol is built in. The command line has no "
        "flag that builds a frame, and the mechanism behind the door "
        "(`wz_capture::e2e_frame`) is ungated, so a flag would add no code that "
        "computes a CRC.",
        (),
    ),
    "a protected frame opened under a described profile": (
        "wz_dissect_e2e_open",
        "DELIBERATE for now, on the argument the row above makes for the reading "
        "half. A command line that analysed a capture would reach this through "
        "the payload seam (a profile registered once and chosen per key "
        "pattern), which is a later step; until it exists the door is how a "
        "linking consumer reads one frame it holds.",
        (),
    ),
    "a protected frame opened with its body read by a .proto schema": (
        "wz_dissect_e2e_open_body",
        "DELIBERATE for now, on the argument the two rows above make. The door "
        "exists because a consumer that LINKS this library and holds the schema "
        "of a protected body must not read the protobuf wire format itself: a "
        "second reader beside the one writer is a second opinion about what a "
        "sint32 or a packed run is. The command line has no flag that takes a "
        ".proto file, and the reader behind the door (`wz_capture::proto_decode`) "
        "is ungated, so a flag would add no code that reads the format.",
        (),
    ),
    "the ABI revision": (
        "wz_dissect_abi_version",
        "Not an analysis capability -- it is how a consumer refuses a library whose "
        "memory rules moved. A command line has no such question.",
        (),
    ),
    "releasing a returned string": (
        "wz_dissect_string_free",
        "The memory contract. Not an analysis capability.",
        (),
    ),
    # R2108 (open-debt item 525) — filed here by the round that read the red
    # this omission caused. The rename round added the symbol and did not name
    # it, and Layer C0 refused the NEXT push rather than that one, which is the
    # lag this table's own header calls out.
    "asking the library where the record's fields are": (
        "wz_dissect_record_layout",
        "Not an analysis capability -- it is the record's LAYOUT, and it exists "
        "because the two pins that used to hold that layout (a Rust test and a "
        "C `offsetof` block) are edited by the same commit that changes it, so "
        "two pins that move together are one. A consumer asks the library "
        "instead. A command line reads fields by NAME out of a document and "
        "has no offset to be wrong about, so there is nothing here for it to "
        "have a counterpart of.",
        (),
    ),
    # R2102 (open-debt item 524) — the rest of the live family. The `push` half
    # is in BOTH above, because reading a link a packet at a time is a
    # capability both surfaces have; these four are the shape a LINKING consumer
    # needs and a terminal has no counterpart for.
    "a dissection that outlives the call": (
        "wz_dissect_live_open",
        "DELIBERATE and structural. A command line holds its dissection in its "
        "own process for as long as it runs, so it has no handle to be given "
        "and none to give back. This is also the ONE exception to this ABI's "
        "memory rule, which is why it is a symbol a consumer can see rather "
        "than a property it has to infer.",
        (),
    ),
    "decoded messages as BINARY records": (
        "wz_dissect_live_drain",
        "DELIBERATE. The command line RENDERS -- its output is for a person "
        "reading a terminal, and `--json` already covers the machine-readable "
        "form of the same walk. A live consumer wants the eight scalars that "
        "say a message arrived, at line rate, into a buffer it sized; a JSON "
        "round trip per message is work proportional to the traffic for fields "
        "that never vary. Records into a CALLER's buffer and not a callback is "
        "what keeps `no callbacks run` true (see item 237).",
        (),
    ),
    "what a live ceiling discarded before the CONSUMER took it": (
        "wz_dissect_live_lost",
        "DELIBERATE, and a different figure from `--health`'s "
        "`dropped_by_limits`, which both surfaces have. That one counts what "
        "the DISSECTION discarded; this counts what was discarded before this "
        "consumer drained it, which is a number that can only exist where "
        "there is a consumer draining incrementally. A terminal reading a file "
        "has no such gap to fall into.",
        (),
    ),
    "releasing a live handle": (
        "wz_dissect_live_close",
        "The other half of the memory contract, like `wz_dissect_string_free`. "
        "Not an analysis capability.",
        (),
    ),
    # R2171 (open-debt item 547) — the door between the file half and the
    # record half. Filed in the round that added the symbol, which is where
    # this table's own header says the answering belongs.
    # R2205 (open-debt item 560) — the BYTES under the description. Filed in
    # the round that added the symbol, which is where this table's own header
    # says the answering belongs.
    "the bytes one decoded message was framed out of": (
        "wz_dissect_live_message_bytes",
        "DELIBERATE. The terminal never needed a door for this and cannot want "
        "one: it holds the dissection in its own process, so the bytes are "
        "already beside the walk that produced them, and what it emits is a "
        "RENDERING for a person -- `--messages` and `--fields`, or `--json` for "
        "a machine. A flag that printed a message's raw bytes at a terminal "
        "would be a hex dump, which is a picture and not a capability; the "
        "capability is the bytes CROSSING a boundary, and only one of these two "
        "surfaces has a boundary to cross. This is the mirror image of "
        "`--csv` two rows up, where the reasoning runs the other way.",
        (4, 5),
    ),
    # The JOINED buffer of a completed fragment chain. Filed in the
    # round that added the symbol.
    "the buffer a completed fragment chain was joined in": (
        "wz_dissect_live_reassembled_bytes",
        "DELIBERATE, on the row above's reasoning: the terminal holds the "
        "dissection in its own process, and its `--fields` already renders the "
        "records walked out of a joined chain. What this symbol adds is the "
        "buffer CROSSING the boundary so a consumer can draw those spans on it, "
        "and only the ABI has a boundary to cross.",
        (),
    ),
    # The CAPTURED FRAME of a packet by number. Filed in the round
    # that added the symbol.
    "the captured frame of one packet, by the number a field row names": (
        "wz_dissect_pcap_frame_bytes",
        "DELIBERATE, on the two rows above's reasoning: the terminal holds the "
        "capture file in its own process and its `--fields` already prints each "
        "row's `first_byte`, so the packet is one it can open beside the "
        "walk; a flag that printed a packet's raw bytes would be a hex dump, "
        "which is a picture and not a capability. What this symbol adds is the "
        "frame CROSSING the boundary, in the coordinate space `frame_offset` "
        "indexes, so a consumer can highlight the byte a row names without "
        "decoding the capture framing itself, and only the ABI has a boundary "
        "to cross.",
        (),
    ),
    "a FROZEN capture read into binary records": (
        "wz_dissect_pcap_replay",
        "DELIBERATE, and it rides `decoded messages as BINARY records` above. "
        "The command line already reads a capture file -- that is nearly every "
        "flag it has -- so what is missing on its side is not the FILE, it is "
        "the record: a terminal renders for a person, and `--json` is the "
        "machine-readable form of the same walk. There is no flag that would "
        "hand a person 56-byte structs. What this symbol changes is on the ABI "
        "side only, and it is a gap the CLI never had: a linking consumer "
        "could reach the records solely by synthesising packets in its own "
        "code, because the record door took packets and the capture doors "
        "returned documents. A frozen capture is what a regression test holds "
        "still, and until this door existed it could not drive the binary "
        "half at all.",
        (),
    ),
    # (ABI 50, open-debt item 924) -- filed in the round that added the symbols.
    "a FROZEN capture LENT to a handle rather than copied into it": (
        "wz_dissect_pcap_replay_lent",
        "DELIBERATE. It answers exactly what `wz_dissect_pcap_replay` answers "
        "over the same bytes; what it changes is what the handle HOLDS, which "
        "is a question only a consumer that keeps a handle open beside its own "
        "copy of the capture can ask. The command line reads a file once and "
        "exits, holding one copy of nothing between calls, so it has no "
        "second copy to give up and no flag to add.",
        (),
    ),
    "a GROWING capture container LENT to an open handle": (
        "wz_dissect_live_follow_lent",
        "DELIBERATE, and it rides the lent replay row above: the same answers "
        "as `wz_dissect_live_follow` over the same bytes, with the handle "
        "keeping no copy of the TCP payloads in the container. The growing-"
        "container half a PERSON would want is `--growing`, filed in BOTH "
        "against `wz_dissect_live_follow`, and it is not double-counted here.",
        (),
    ),
    # (ABI 51, open-debt item 924, D7) -- filed in the round that added the symbol.
    "what an OPEN handle holds in memory, by structure": (
        "wz_dissect_live_memory",
        "DELIBERATE. It reports the cost of a handle that stays open beside the "
        "program that holds it, so that program can budget by it; the command "
        "line reads a file once and exits, holding no handle between calls, so "
        "there is no standing figure for it to report and no flag to add. The "
        "library's own memory gate reads the same document, which is the check "
        "that the figure is the heap and not a belief.",
        (),
    ),
    # R2453 (open-debt item 700) — the aggregate coming back OUT of an open
    # handle, which is the direction the row above leaves open. Filed in the
    # round that added the symbol, where this table's header says the answering
    # belongs.
    "the analysis planes of an OPEN handle": (
        "wz_dissect_live_census",
        "DELIBERATE, and structurally so. The command line has no handle to "
        "take: it holds its dissection in its own process, reads a capture and "
        "prints the planes, so `--census` is already the whole of "
        "what a terminal can be asked here. What has no counterpart is the "
        "ARGUMENT -- a dissection a caller keeps between windows -- for the "
        "same reason the `wz_dissect_live_open` row above gives. The half a "
        "PERSON would still want is not this symbol but the growing-container "
        "flag already filed as open debt against `wz_dissect_live_follow` "
        "above, and it is not double-counted here.",
        (),
    ),
    # The field document over an open handle, rows carrying the
    # handle's record coordinates. Filed in the round that added the symbol.
    "the field document of an OPEN handle, joined to its records": (
        "wz_dissect_live_fields_where",
        "DELIBERATE, for the reason the live census row above gives. What "
        "this symbol adds is a JOIN between two outputs of one handle -- "
        "rows and the 56-byte records -- and the command line emits no "
        "records to join to: its listing and its field document come out of "
        "the one dissection it already holds, so the two cannot disagree "
        "about which row is which. The coordinates are an answer to a "
        "question only a record consumer has.",
        (),
    ),
    # The selector's verdict over those rows, without the trees. Filed
    # in the round that added the symbol.
    "the selector's verdict over the rows of an OPEN handle": (
        "wz_dissect_live_selection",
        "DELIBERATE, for the reason the row above gives and one more. It is the "
        "same JOIN -- a row's coordinates against a drained record's -- with "
        "the part a narrowing consumer does not need taken out: the command "
        "line has no records to join to and no list to narrow between "
        "keystrokes, so its `--select` prints the picked rows and is finished. "
        "What has no counterpart is the REPEATED question: a consumer that "
        "re-asks on every chip toggle and would otherwise pay for every row's "
        "tree each time.",
        (),
    ),
    # The field document's rows after a cursor, over an open handle. Filed in
    # the round that added the symbol.
    "the rows of an OPEN handle's field document AFTER a cursor": (
        "wz_dissect_live_fields_since",
        "DELIBERATE, for the reasons the two rows above give and one more. It "
        "is the field document with the rows a caller already holds left out, "
        "and a terminal run holds no such caller: `wz-analyze` reads a capture "
        "once and prints the whole listing, so there is no earlier answer for a "
        "later one to be relative to. The cursor is a sequence number the HANDLE "
        "issues, and the command line has no handle whose issuing order could be "
        "asked about. What has no counterpart is the REPEATED question -- a list "
        "that refreshes once per feed step and would otherwise be handed, and "
        "would parse, every row it already has.",
        (),
    ),
    # The same rows, bounded to a window of sequence numbers. Filed in the round
    # that added the symbol.
    "a WINDOW of the rows of an OPEN handle's field document": (
        "wz_dissect_live_fields_since_window",
        "DELIBERATE, for the reasons the row above gives. It is the same "
        "document with one more integer in, a count of sequence numbers, so a "
        "consumer that links this library can bound the document and the string "
        "that builds it to a window. The command line writes the listing as a "
        "stream and prints it once, so there is no document to bound and no "
        "cursor to continue from.",
        (),
    ),
    # The typed values of a few payload field paths after a cursor. Filed in the
    # round that added the symbol.
    "the typed values of a few payload field paths for the records AFTER a cursor": (
        "wz_dissect_live_field_values_since",
        "DELIBERATE, for the reasons the field document's cursor rows give. It is a "
        "narrow reading of the payloads the field document decodes, for a consumer "
        "that LINKS this library and redraws a plot of one field as a capture "
        "grows: the cursor and the walk kept between calls are what it is for. The "
        "command line prints each decoded field once, with its type "
        "(`--payload-format`), so the values are already on its listing and there "
        "is no earlier answer for a later one to be relative to.",
        (),
    ),
    # (ABI 60) -- the binder with the zone a list shows times in. Filed in the
    # round that added the symbol.
    "the offset a list shows times in, written onto a selector's clock times": (
        "wz_dissect_selector_bind_in_zone",
        "DELIBERATE. A `time` literal with no offset is read in UTC by both "
        "surfaces, through the one parser. The door is for a list whose zone is "
        "a setting the reader chose and not text the reader typed; a person at "
        "the command line types the offset into the literal (`12:04+09:00`), "
        "and `--select` reads it as every door does.",
        (),
    ),
    # (ABI 65) -- the binder with a zone rule that goes forward and back. Filed
    # in the round that added the symbol.
    "a zone rule's offsets, written onto a selector's dates and clock times": (
        "wz_dissect_selector_bind_in_tz",
        "DELIBERATE. A `time` value with a POSIX TZ rule in brackets is read by "
        "both surfaces, through the one parser. The door is for a list whose zone "
        "is a setting the reader chose; a person at the command line types the "
        "rule or the offset into the literal, and `--select` reads it as every "
        "door does.",
        (),
    ),
    # (ABI 59) -- the same values, bounded to a window of sequence numbers.
    # Filed in the round that added the symbol.
    "a WINDOW of the typed values of a few payload field paths after a cursor": (
        "wz_dissect_live_field_values_since_window",
        "DELIBERATE, for the reasons the two rows above give. It is the values "
        "document with one more integer in, a count of sequence numbers, so a "
        "consumer that links this library can bound the document and the string "
        "that builds it to a window. The command line prints each decoded field "
        "once on its listing, so there is no document to bound and no cursor to "
        "continue from.",
        (),
    ),
    # The rows after a cursor without their field trees, in CBOR. Filed in the
    # round that added the symbols.
    "the rows AFTER a cursor without their field trees, as CBOR into a buffer the caller owns": (
        "wz_dissect_live_row_facts_since",
        "DELIBERATE, for the reasons the field document's cursor rows give. It is the "
        "field document's rows in the shape a consumer that LINKS this library and "
        "lists a live capture at line rate reads at every step: the trees left out, "
        "which it asks for one picked message at a time, and binary, which it parses "
        "without a text pass. The command line prints a capture once, with each "
        "message's fields on its listing, so there is no step to keep up with and no "
        "earlier answer for a later one to be relative to.",
        (),
    ),
    # (ABI 69) -- the same rows with flags, the first leaving out the flow
    # heads the caller holds. Filed in the round that added the symbol.
    "the rows AFTER a cursor without their field trees, leaving out the flow heads the caller holds": (
        "wz_dissect_live_row_facts_since_flagged",
        "DELIBERATE, for the reasons the row above gives. A consumer that LINKS "
        "this library and steps through a live capture of many flows holds every "
        "flow's head from the step before, and most of them have not moved; the "
        "flag writes those as their list id and their new rows. The command line "
        "prints a capture once and holds no earlier head to leave one out against.",
        (),
    ),
    "the row-facts document a handle kept because the caller's buffer was short": (
        "wz_dissect_live_row_facts_take",
        "DELIBERATE, for the reason `wz_dissect_live_message_bytes` gives: the "
        "capability is the bytes CROSSING a boundary into a buffer the caller sized, "
        "and the door that wrote them moves the handle's memory, so asking again is "
        "not how a caller sizes. The command line holds its documents in its own "
        "process and has no boundary for them to cross.",
        (),
    ),
    # The callback a long call asks how it is going. Filed in the round that added
    # the symbol.
    "a callback that a long call of an OPEN handle reports progress to and can be stopped by": (
        "wz_dissect_live_set_progress",
        "DELIBERATE. The door exists because a consumer that LINKS this library runs "
        "a census or a field document for tens of seconds inside its own interface "
        "and needs a way to draw progress and to stop. The command line is a "
        "process: its progress is on the terminal and its stop is the signal, so it "
        "has no callback to register and no handle to hold one.",
        (),
    ),
    # The two ceilings on decoded messages a caller chooses. Filed in the round
    # that added the symbol.
    "an OPEN handle whose ceilings on decoded messages the caller chooses": (
        "wz_dissect_live_open_bounded",
        "DELIBERATE, for the same reason the `wz_dissect_live_open` row above gives. "
        "The door exists because a consumer that LINKS this library keeps a list "
        "of a number of rows the person set, and the handle must hold what the list "
        "holds: a ceiling that is not the list's limit trims rows the list still "
        "shows or keeps rows it has dropped. The numbers are state of an open "
        "handle chosen at the moment it opens. The command line reads a capture "
        "once; its `--bounded` flag is the live-tap preset, and a figure per axis "
        "has no list to follow.",
        (),
    ),
    # A handle going on from one container of a capture into the next. Filed in
    # the round that added the symbol.
    "an OPEN handle going on into the next container of one capture": (
        "wz_dissect_live_follow_next",
        "DELIBERATE, for the reason the row for a dissection that outlives the "
        "call gives. The door exists for a linking consumer whose capture helper "
        "writes one capture as several files and who must keep one dissection "
        "across them, so the lost count, the session context and the packet "
        "numbers run on. The command line holds its dissection in its own process "
        "and has no handle to carry from one file to the next.",
        (),
    ),
    # A moved handle lent the next container of its capture. Filed in the round
    # that added the symbol.
    "an OPEN handle LENT the next container of one capture": (
        "wz_dissect_live_follow_next_lent",
        "DELIBERATE, for the reason the row for a handle going on into the next "
        "container gives, and the one for a container lent to a handle: a "
        "linking consumer keeps the files mapped and the handle reads them in "
        "place. The command line maps no file for a handle to keep reading.",
        (),
    ),
    # Which containers a handle still reads. Filed in the round that added the
    # symbol.
    "which containers an OPEN handle still reads": (
        "wz_dissect_live_oldest_container",
        "DELIBERATE: the answer exists for a caller that lent a handle its "
        "containers and must know when to release one. The command line lends "
        "no container and has nothing to release.",
        (),
    ),
    # (ABI 71) -- the instant before which a handle hands out no further
    # record. Filed in the round that added the symbol.
    "the instant before which an OPEN handle hands out no further record": (
        "wz_dissect_live_settled_ns",
        "DELIBERATE: the answer exists for a caller that LINKS this library, drains "
        "a feed that is still arriving and numbers what it drained in time order, "
        "so it must know when no earlier record can still come. The command line "
        "reads a capture to its end, where every record is out and the question "
        "has one answer.",
        (),
    ),
    # An open handle letting go of the containers its capture tool deleted.
    # Filed in the round that added the symbol.
    "an OPEN handle letting go of the containers its capture tool deleted": (
        "wz_dissect_live_release_containers",
        "DELIBERATE, for the reason the row for a handle going on into the next "
        "container gives: the door exists for a linking consumer that follows a "
        "capture written as rotating files and keeps one dissection across them, "
        "so when the tool deletes the oldest files the handle must let go of what "
        "it kept from them. The command line reads files that stay and holds no "
        "handle across a rotation.",
        (),
    ),
    # What an open handle holds now, beside its ceilings. Filed in the round
    # that added the symbol.
    "what an OPEN handle still HOLDS, beside its ceilings": (
        "wz_dissect_live_retention",
        "DELIBERATE, for the reason the rows above give and one more. The "
        "question is a window that keeps moving -- how much of a feed that is "
        "still arriving has been kept, and how far back it reaches -- and a "
        "terminal run has no such window: `wz-analyze` reads a capture to its "
        "last packet and prints what it kept, so what it HOLDS is the listing it "
        "just printed, and what its ceilings discarded is already printed "
        "beside it by `--bounded`. The ceilings and the losses have a "
        "counterpart there; the figure that changes between two looks does "
        "not, because a run has one look.",
        (),
    ),
    # What an open handle has lost or doubted. Filed in the round that added
    # the symbol.
    "what an OPEN handle has LOST OR DOUBTED, beside the flows it is over": (
        "wz_dissect_live_health",
        "DELIBERATE, for the reason the retention row above gives, and the "
        "counters themselves HAVE a counterpart: `--health` prints exactly the "
        "object this symbol renders, from the same emitter, for a capture that "
        "has ended. What has no counterpart is reading them while the feed is "
        "still arriving, which needs a handle a caller keeps between looks and "
        "a terminal run does not have. `flows_seen` is the one figure the "
        "terminal does not print, and it is the denominator of figures it does.",
        (),
    ),
    "declaring a live feed OVER": (
        "wz_dissect_live_end",
        "DELIBERATE. A terminal run cannot NOT end its feed: every flag "
        "`wz-analyze` has goes through `Dissection::from_capture`, which reads "
        "a file to its last packet and spends the gap patience there, so there "
        "is no moment at which a person could be offered this choice and none "
        "at which withholding it would mean anything. The choice exists on this "
        "surface only because a tap has no last packet -- see the door's own "
        "paragraph in `crates/wz-capi-dissect/include/wz_dissect.h`.",
        (),
    ),
}

# CLI flags that are not capabilities of the analysis surface at all.
NOT_A_CAPABILITY = {"-h, --help"}


# R2113 (open-debt item 531) — the FOURTH axis: DELIVERY SCOPE against surface.
#
# The three axes above are all `capability x surface`. None of them says a word
# about the delivered SCOPE, so "how far has the first tranche come" was
# answerable only in prose -- and the prose rotted, which is the whole reason
# this axis exists. The agent-side note that used to answer it was measured
# wrong in two separate places on the day this was filed: it counted the C
# doors at a figure the source refutes, and it called two capabilities absent
# from both surfaces that are today present on one. Nothing aged either
# sentence and nothing caught it. A gate ages.
#
# The scope is a numbering and nothing else here. Requirement numbers are the
# ONLY thing this file may carry from the delivery document -- no wording, no
# titles, no groupings -- and the axis is designed so that numbers alone are
# enough for it to work.
#
# The tranche membership is a CONTRACT rather than a measurement, so it is
# declared. What is derived is everything a declaration can get wrong on its
# own:
#
#   * the numbering must be a PARTITION -- contiguous from 1, every number in
#     exactly one tranche. A number quietly dropped from the scope leaves a
#     hole and the hole fails, so shrinking the scope cannot be done by
#     deleting a line.
#   * a number's REACH is computed from the live parse of the two surfaces,
#     not from this table: a row credits its number only while the flag is
#     still in `USAGE` and the symbol still in the ABI's source. A row that
#     goes stale takes its number red with it.
#   * an empty population FAILS, in three places -- no tranche, no annotated
#     row, no numbering.
DELIVERY_TRANCHES = {
    1: (1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11),
    2: (12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26),
}

# The tranches this axis GATES -- a SET, and the eligibility to be in it is
# DERIVED rather than asserted (R2135, unregistered open-debt item 533).
#
# It was a single number, and the reason it could not simply become two was
# recorded in prose: a half-annotated tranche would print a coverage figure
# that under-reports, and a confident under-report is what this axis exists to
# prevent. That reasoning was correct and it is still correct. The defect was
# WHERE IT LIVED -- in a comment here and in a closed debt item's body, neither
# of which any census counts. Ask "how far has delivery scope come" and the
# only machine answer was tranche 1's, with nothing saying a tranche 2 existed
# or why it was silent.
#
# So the rule is now enforced instead of described: a tranche may be gated only
# when EVERY number in it is accounted for -- reached by a live handle, or
# declared in `NO_REACH_PATH` with a reason. Naming a half-annotated tranche
# here FAILS and says which numbers are missing; it cannot quietly widen the
# denominator. And `scope_axis` reports EVERY tranche, gated or not, so the
# un-gated ones are visible in the output rather than only in prose.
GATED_TRANCHES = frozenset({1})

# First-tranche numbers NO capability of either surface reaches, each with the
# reason. This is the half that makes silence impossible: a number with no row
# and no entry here FAILS, so "nobody wrote it down" cannot read as green.
#
# It fails in the other direction too. The moment a row starts naming one of
# these numbers, the entry here is a contradiction and the gate says so --
# which is what keeps a decision from outliving the fact under it.
NO_REACH_PATH = {
    1: "OUT OF SURFACE. No capability of either consumption surface feeds this "
    "number: nothing in it is a dissection of captured bytes, so there is no "
    "flag for it to be asked for by and no symbol for it to be linked "
    "through. The entry exists so that the absence is a statement.",
    2: "OUT OF SURFACE, and reached elsewhere in this tree rather than nowhere. "
    "What feeds it is configuration EMISSION -- "
    f"`{config_reader_source.ZENOH_CONFIG_RS}` -- which neither of these "
    "two surfaces reads or writes; they take capture bytes and hand back "
    "documents. Its own instrument is `scripts/lib/deepenable_audit.py`, and "
    "answering for it here would put one fact under two labels. R2210 (item "
    "564) made the clause after the dash a DERIVATION rather than this "
    "sentence: `scripts/lib/analysis_surface_config_free.py` finds this entry "
    "by the file it names and goes red when either surface reaches "
    "configuration by dependency, by a copied key, or by a door or flag that "
    "carries the word -- none of which the contradiction check below can see, "
    "because it fires only when a capability ROW names this number.",
    3: "OUT OF SURFACE, on the same argument as the number above. What feeds it "
    "is the deployment manifest and its checker (`deploy/*.yaml`, "
    "`scripts/validate-deploy.sh`), which is not a dissection either.",
    # R2205 (open-debt item 560) — 4 LEFT THIS TABLE, and the gate is what
    # evicted it. The entry read "not decode work, so neither a flag nor a
    # symbol is the shape it would arrive in", and it was wrong in a way nobody
    # could see from inside this file: the RENDERING is not decode work, and
    # the bytes under the rendering are nothing else. The moment
    # `wz_dissect_live_message_bytes` named this number, the contradiction check
    # below refused the pair -- which is exactly the direction this table's own
    # header says keeps a decision from outliving the fact under it.
}


def source_blobs() -> dict[str, tuple[str, str]]:
    """Every tracked Rust/C source under `crates/`: (code, whole file).

    Read from `git ls-files` rather than a directory walk so a build artifact
    that happens to be lying in the tree cannot resolve a claim for a file
    nobody committed.

    R2131 (unregistered open-debt item 402) — TWO texts per file, because the
    two kinds of claim answer to different artifacts. `code` has its comments
    stripped, and it is what an IDENTIFIER must be found in: R2130's resolver
    searched whole files, so a reason could name something that exists nowhere
    but prose and still resolve -- measured, an invented token inserted as a
    comment resolved. The whole file stays for a PHRASE, which is a claim about
    what the documentation SAYS and can only be satisfied there.
    """
    listed = subprocess.run(
        ["git", "ls-files", "crates"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.split()
    out: dict[str, tuple[str, str]] = {}
    for name in listed:
        if name.rsplit(".", 1)[-1] not in ("rs", "c", "h"):
            continue
        try:
            raw = (ROOT / name).read_text()
        except (OSError, UnicodeDecodeError):
            continue
        out[name] = (rust_comments.strip_comments(raw), raw)
    return out


def _strings(value: object) -> list[str]:
    """Every string reachable inside a table's entry, at any nesting.

    A reason is a `str` in `ONLY_CLI` and a `str` inside a tuple in
    `SELF_REPORT`, and the next table to arrive will hold it somewhere else
    again. Walking the value is what keeps this axis from needing to know the
    shape of each table it reads.
    """
    if isinstance(value, str):
        return [value]
    if isinstance(value, dict):
        return [s for v in value.values() for s in _strings(v)]
    if isinstance(value, (list, tuple, set, frozenset)):
        return [s for v in value for s in _strings(v)]
    return []


def reason_claims() -> list[tuple[str, str, str]]:
    """(table, row, token) for every BACKTICKED token in EVERY reason table.

    Backticks are what makes a claim a claim. The prose around them argues; the
    thing inside them is asserted to EXIST, and this is the population that
    assertion is checked over. Derived from the tables rather than listed, so a
    reason rewritten to name something new is measured on the round that
    rewrites it.

    # R2212 — the TABLES are derived too, and that is the half this was missing

    Until this round the population named two tables by hand, and the file held
    four that carry prose. `NO_REACH_PATH` and `SELF_REPORT` between them
    asserted eight things that nothing resolved -- among them five FILE PATHS,
    which is the citation shape this repository has already watched rot
    unnoticed for months. A reason table that nobody named was a reason table
    nobody checked, and naming three instead of two would have rebuilt the same
    hole one table further out.

    So the population is every module-level UPPERCASE container, walked for
    strings. A table added to this file joins the axis by existing. Tables that
    carry no prose (`DELIVERY_TRANCHES`, `GATED_TRANCHES`) contribute nothing
    and cost nothing, which is the right answer rather than a list of which
    ones to skip.
    """
    out: list[tuple[str, str, str]] = []
    module = sys.modules[__name__]
    for name in sorted(dir(module)):
        if not name.isupper():
            continue
        value = getattr(module, name)
        if not isinstance(value, (dict, list, tuple, set, frozenset)):
            continue
        rows = value.items() if isinstance(value, dict) else enumerate(value)
        for row, entry in rows:
            for text in _strings(entry):
                for token in re.findall(r"`([^`]+)`", text):
                    out.append((name, str(row), token))
    return out


def tracked_paths() -> frozenset[str]:
    """Every tracked repo-relative path, from git rather than from a walk.

    The same reason `source_blobs` uses git: a build artifact lying in the tree
    must not be able to satisfy a citation nobody committed.
    """
    listed = subprocess.run(
        ["git", "ls-files", "-z"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    return frozenset(p for p in listed.split("\0") if p)


def _top_levels() -> frozenset[str]:
    """The repo's own top-level directory names, derived from what git tracks.

    This is what separates a PATH claim from a keyexpr or any other token that
    happens to carry a slash: `demo/**` is not a claim about this filesystem and
    must fall through to the identifier arms, while `deploy/*.yaml` is. Derived
    rather than listed, so a new top-level directory does not need this file
    edited to be citable.
    """
    return frozenset(p.split("/", 1)[0] for p in tracked_paths() if "/" in p)


def _is_repo_path(token: str) -> bool:
    """Whether the token's SHAPE makes it a claim about a tracked file."""
    if "/" not in token or any(ch.isspace() for ch in token):
        return False
    return token.split("/", 1)[0] in _top_levels()


def _path_claim_holds(token: str) -> bool:
    """Whether that claim is true: an exact tracked path, or a glob matching one.

    A glob is admitted because a reason legitimately cites a FAMILY of files
    (`deploy/*.yaml` is the deployment manifests, not one of them), and a glob
    that matches nothing fails exactly as a missing file does -- which is the
    direction that matters, since a family that emptied is a citation that has
    stopped pointing at anything.

    ⚠ `fnmatch`, so `*` CROSSES a slash, and that is a decision rather than an
    oversight: it is what `git ls-files 'deploy/*.yaml'` does with the same
    string, and these citations are written in the repository's own pathspec
    idiom. MEASURED while probing this arm -- `deploy/*.toml` reaches
    `deploy/mcu-freertos-demo/Cargo.toml`, which surprised the round that wrote
    it. A stricter matcher would make a citation mean one thing here and
    another at the shell, which is the second-copy hazard in a different
    costume.
    """
    paths = tracked_paths()
    if token in paths:
        return True
    if not any(ch in token for ch in "*?["):
        return False
    return any(fnmatch.fnmatch(path, token) for path in paths)


def resolve_claim(
    token: str, flags: set[str], symbols: set[str], blobs: dict[str, tuple[str, str]]
) -> str | None:
    """Where this token still exists, or None if it resolves nowhere.

    TYPED, in the order the token's own shape names a surface: a `--flag` is a
    claim about the command line's USAGE, a `wz_dissect_*` name is a claim about
    the ABI's exports, a REPO PATH is a claim about the filesystem, a name equal
    to a row key is a claim about this table, and anything else is a claim about
    the source. A token that satisfies none of them is an unfalsifiable claim,
    and those are what this axis refuses -- a reason may argue in prose, but it
    may not ASSERT something no artifact knows about.

    # R2212 — the PATH arm, and why it could not be skipped

    `NO_REACH_PATH` cites five files, and a path is invisible to every arm that
    was here: it has no leading dash, no `wz_dissect_` prefix, is no row key,
    and appears in tracked code only inside comments, which `source_blobs`
    strips by design. All five resolved NOWHERE the moment the population
    widened to reach them -- five TRUE claims that would have gone red, which is
    how a missing arm announces itself.

    Nothing about that is cosmetic. A cited path that rots is this repository's
    OWN recorded failure: CLAUDE.md carries the rule against machine-local paths
    because one sat in it for months pointing at a directory that no longer
    existed, and it was quoted rather than checked the whole time. The arm makes
    that class red instead of silent.
    """
    if token.startswith("-"):
        return "USAGE" if any(token in flag for flag in flags) else None
    if token.startswith("wz_dissect_"):
        return "ABI exports" if token in symbols else None
    if _is_repo_path(token):
        return "tracked files" if _path_claim_holds(token) else None
    if token in BOTH or token in ONLY_CLI or token in ONLY_CAPI:
        return "this table"
    # R2131 (item 402) — an IDENTIFIER answers to the code and a PHRASE answers
    # to the prose, and the token's own shape says which it is. A name with a
    # space in it is not something a compiler ever sees, so requiring it in
    # stripped code would refuse a true claim; a name without one is, so
    # accepting it from a comment would let a reason cite something that exists
    # only in the sentence citing it. MEASURED: of eleven claims, ten resolve in
    # stripped code and exactly one -- `no callbacks run`, the C header's stated
    # contract -- resolves only in prose, which is where that claim belongs.
    phrase = " " in token
    needle = token.split("::")[-1]
    for name, (code, whole) in blobs.items():
        if needle in (whole if phrase else code):
            return name
    return None


def cli_flags() -> set[str]:
    """Every option `wz-analyze --help` prints, read from the USAGE constant."""
    src = CLI.read_text()
    block = re.search(r'pub const USAGE: &str = "\\\n(.*?)\n";', src, re.S)
    if block is None:
        print(
            "analysis-surface-parity: FAIL -- wz-analyze's USAGE constant was not "
            "found. A surface read from nothing is not a surface.",
            file=sys.stderr,
        )
        sys.exit(1)
    return set(re.findall(r"^ {4}(-[A-Za-z0-9-]+(?:, --[a-z0-9-]+)?)", block.group(1), re.M))


def capi_symbols() -> set[str]:
    """Every `wz_dissect_*` function the ABI declares, read from its source."""
    src = CAPI.read_text()
    return set(re.findall(r'pub (?:unsafe )?extern "C" fn (wz_dissect_[a-z_0-9]+)', src))


# R311y912 (unregistered item 409) — the THIRD axis: a capability the command
# line delivers as a SELF-REPORT SECTION rather than as a flag.
#
# `USAGE` carries two of them, and both answer a question a consumer of either
# surface asks: which pcap link types this build decodes, and which extension
# BODIES it opens rather than showing as `value`. Neither is a flag and neither
# is a symbol, so the two checks above were blind to both — MEASURED when the
# `EXT BODIES READ` section was last widened, the banner's four numbers did not
# move by one.
#
# That is a different miss from an asymmetric ROW (item 242's "one-sided is a
# decision"): a row the gate can see has been decided, and a section it cannot
# see has not even been asked about. So the axis exists to force the same
# question the flag axis forces, and the answer for both sections today is that
# the ABI has no counterpart.
STRUCTURAL_HEADINGS = {"USAGE:", "OPTIONS:"}

SELF_REPORT = {
    # R311y913 (unregistered item 435) — both rows had `None` and an OPEN DEBT
    # tag for exactly one round, which is what an axis added to make a gap
    # countable is FOR. The door answers both questions in one document because
    # they are one question a consumer asks -- "what can you read?" -- and
    # because both lists are DERIVED (`readable_link_types_line`,
    # `readable_ext_bodies_line`), so the door, the help text and the dispatch
    # are one fact rather than three copies.
    "LINK TYPES READ:": (
        "wz_dissect_readable_surfaces",
        "An unread capture reports `messages decoded: 0`, and so does a capture "
        "with no zenoh traffic, so a consumer that cannot ask which link types "
        "this build decodes cannot tell its operator to re-capture.",
        (26,),
    ),
    "EXT BODIES READ:": (
        "wz_dissect_readable_surfaces",
        # R2212 — the second pair of backticks came OFF, and the edit is the
        # axis working rather than an exception to it. `value` is a citation:
        # the renderer emits that word and the claim is checkable. "there was
        # no structure here" was a simile the sentence invented to say what
        # `value` READS LIKE, and backticking it asserted the existence of a
        # string no artifact has ever held. Prose may argue; only a citation
        # may wear backticks.
        "An extension body this build does not open is COUNTED and NAMED and "
        "rendered as `value`, which reads exactly like a body that had no "
        "structure in it. Both surfaces now answer which ones it opens, from "
        "the same dispatch-driven renderer.",
        (10,),
    ),
    # R2114 (open-debt item 237) — the third self-report, and the only one a
    # consumer needs BEFORE it has anything to run. A deployment that describes
    # its own record layout has to know which type spellings this build reads,
    # and the alternative to asking is reading this reader's source -- which is
    # the barrier the item was about. Both surfaces answer from
    # `readable_field_types_line`, derived from the type table, so the help
    # text, the ABI's catalogue and every refusal are one fact.
    "PAYLOAD FIELD TYPES:": (
        "wz_dissect_readable_surfaces",
        "A layout is written before there is a capture to run it against, so a "
        "consumer that cannot ask which field types exist has to guess, and a "
        "guessed spelling is refused at the moment it is least useful. The "
        "door reports it beside the link types and the extension bodies "
        "because they are one question -- what can you read? -- and the "
        "document's revision moved to 2 rather than the key being added "
        "silently.",
        (15,),
    ),
}


def cli_self_report_headings() -> set[str]:
    """Every ALL-CAPS section heading `USAGE` carries.

    Read from the same constant the flags come from, and deliberately by SHAPE
    rather than from a list of known headings: a third section added later must
    be decided here, which is the property the flag axis already has and this
    one was missing.
    """
    src = CLI.read_text()
    block = re.search(r'pub const USAGE: &str = "\\\n(.*?)\n";', src, re.S)
    if block is None:
        return set()
    return set(re.findall(r"^([A-Z][A-Z /]*:)$", block.group(1), re.M))


# R2113 (open-debt item 531) — the scope axis's machinery.
#
# Every row of the four tables above, flattened to the two handles a consumer
# can reach it by and the requirement numbers it feeds. A self-report row's CLI
# handle is its SECTION HEADING, which is exactly what a consumer reads it by,
# so it credits reach on the same terms a flag does.
def rows() -> list[tuple[str, str | None, str | None, tuple[int, ...]]]:
    out: list[tuple[str, str | None, str | None, tuple[int, ...]]] = []
    for name, (flag, symbol, scope) in BOTH.items():
        out.append((name, flag, symbol, scope))
    for name, (flag, _reason, scope) in ONLY_CLI.items():
        out.append((name, flag, None, scope))
    for name, (symbol, _reason, scope) in ONLY_CAPI.items():
        out.append((name, None, symbol, scope))
    for heading, (symbol, _reason, scope) in SELF_REPORT.items():
        out.append((heading, heading, symbol, scope))
    return out


def annotated_rows() -> int:
    """How many rows name at least one requirement number."""
    return sum(1 for _, _, _, scope in rows() if scope)


def req(number: int) -> str:
    """A requirement's NUMBER, which is the only thing this file carries of it.

    The prefix is THIS repository's, deliberately, and the confidentiality gate
    is what settled that: the numbering scheme's own name is protected
    vocabulary, so writing it here would have made this file unpushable. The
    number is the whole of what crosses over, and the axis was designed to work
    on nothing else -- which is what let the rename cost one line.
    """
    return f"REQ-{number:03d}"


def tranche_accounting(
    reach: dict[int, list[str]],
) -> dict[int, tuple[int, int, tuple[int, ...]]]:
    """Per tranche: reached by a live handle, declared unreached, UNACCOUNTED.

    The third element is what makes a tranche's eligibility a measurement
    rather than a claim. A number is accounted for when the surfaces actually
    carry it or when `NO_REACH_PATH` says why they do not; anything else is a
    requirement nobody has written down, and a tranche holding one of those
    cannot be gated without publishing a coverage figure that under-reports.

    Computed for EVERY declared tranche, including the un-gated ones, because
    the un-gated ones are exactly what item 533 found nobody counting.
    """
    out: dict[int, tuple[int, int, tuple[int, ...]]] = {}
    for tranche, nums in DELIVERY_TRANCHES.items():
        reached = declared = 0
        unaccounted: list[int] = []
        for number in sorted(nums):
            if reach.get(number):
                reached += 1
            elif number in NO_REACH_PATH:
                declared += 1
            else:
                unaccounted.append(number)
        out[tranche] = (reached, declared, tuple(unaccounted))
    return out


def scope_axis(
    flags: set[str], symbols: set[str], headings: set[str]
) -> tuple[list[str], dict[int, tuple[int, int, tuple[int, ...]]]]:
    """Delivery scope against surface, measured in BOTH directions.

    Returns the findings and the per-tranche accounting for the banner --
    every tranche, so that a tranche this axis does not gate is still a
    number in the output rather than a sentence in a closed debt item.
    """
    findings: list[str] = []

    # (a) The numbering must be a PARTITION. This is what stops the declaration
    #     being quietly shrunk: a number removed from a tranche leaves a hole in
    #     a contiguous range, and the hole is what fails.
    numbering: list[int] = []
    for tranche, nums in sorted(DELIVERY_TRANCHES.items()):
        if not nums:
            findings.append(
                f"delivery tranche {tranche} is declared with no requirement in "
                f"it, so whatever it was meant to hold is now unmeasured"
            )
        numbering.extend(nums)
    space = set(numbering)
    duplicated = sorted(n for n in space if numbering.count(n) > 1)
    if duplicated:
        findings.append(
            f"requirement(s) {', '.join(req(n) for n in duplicated)} are in more "
            f"than one delivery tranche, so which tranche is gated depends on "
            f"reading order"
        )
    if not space:
        findings.append(
            "no requirement number is declared at all, so this axis would be "
            "green over an empty set -- which is indistinguishable from every "
            "requirement being reached"
        )
    else:
        hole = sorted(set(range(1, max(space) + 1)) - space)
        if hole:
            findings.append(
                f"the delivery numbering has a hole at "
                f"{', '.join(req(n) for n in hole)}. The scope is contiguous, so "
                f"a missing number is a requirement that was dropped from this "
                f"table rather than from the delivery -- a scope cannot be shrunk "
                f"by deleting a line"
            )

    # (b) Each number's REACH, derived from the live parse of the two surfaces
    #     rather than from this table. A row credits its number only while the
    #     handle it names is still there.
    reach: dict[int, list[str]] = {}
    for name, cli_handle, capi_handle, scope in rows():
        for number in scope:
            if number not in space:
                findings.append(
                    f"row `{name}` names {req(number)} and no delivery tranche "
                    f"declares that number -- either the scope moved or this is "
                    f"a typo, and both are answered here"
                )
                continue
            if cli_handle and (cli_handle in flags or cli_handle in headings):
                reach.setdefault(number, []).append(f"CLI `{cli_handle}` ({name})")
            if capi_handle and capi_handle in symbols:
                reach.setdefault(number, []).append(f"ABI `{capi_handle}` ({name})")

    if not annotated_rows():
        findings.append(
            "not one row names a requirement number, so every requirement below "
            "would be reported unreached for a reason that is about this file "
            "rather than about the surfaces"
        )

    # (c) ACCOUNTING, computed for EVERY tranche and not only the gated ones.
    #     This is the half item 533 was filed about: the second tranche's
    #     silence was a scoping decision, and a decision that lives only in
    #     prose is one no census counts.
    #
    #     A declaration that has outlived its fact is checked over the whole
    #     numbering rather than over the gated part alone -- a NO_REACH_PATH
    #     entry going stale is wrong wherever it sits, and confining that check
    #     to the gated tranche is how it would be missed in the one that is
    #     being annotated toward eligibility.
    for number in sorted(set(NO_REACH_PATH) & space):
        paths = sorted(set(reach.get(number, [])))
        if paths:
            findings.append(
                f"{req(number)} is declared to have no reach path and it HAS "
                f"one: {'; '.join(paths)}. The declaration has outlived the fact "
                f"under it -- drop the entry from NO_REACH_PATH"
            )
    for number in sorted(set(NO_REACH_PATH) - space):
        findings.append(
            f"NO_REACH_PATH declares {req(number)}, which no delivery tranche "
            f"holds. A declaration about a number outside the scope entirely is "
            f"prose wearing a table's clothes"
        )

    accounting = tranche_accounting(reach)

    # (d) Only a FULLY accounted tranche may be gated, and the gate says so
    #     rather than widening its denominator over a half-annotated one.
    if not GATED_TRANCHES:
        findings.append(
            "no delivery tranche is gated at all, so this axis would pass over "
            "an empty population -- which is the state item 533 was filed to "
            "make impossible"
        )
    for tranche in sorted(GATED_TRANCHES):
        if tranche not in DELIVERY_TRANCHES:
            findings.append(
                f"delivery tranche {tranche} is named as gated and no such "
                f"tranche is declared"
            )
            continue
        reached, declared, unaccounted = accounting[tranche]
        if not DELIVERY_TRANCHES[tranche]:
            findings.append(
                f"delivery tranche {tranche} is gated and holds no requirement, "
                f"so the axis would pass over an empty population"
            )
        for number in unaccounted:
            findings.append(
                f"{req(number)} is in gated delivery tranche {tranche} and no "
                f"row names it with a live handle, nor does NO_REACH_PATH say "
                f"why none does. Name it on the row of the capability that "
                f"feeds it, or declare it -- a requirement nobody wrote down "
                f"reads exactly like one that is delivered"
            )
    return findings, accounting


def main() -> int:
    flags = cli_flags()
    symbols = capi_symbols()
    if not flags or not symbols:
        print(
            f"analysis-surface-parity: FAIL -- read {len(flags)} flag(s) and "
            f"{len(symbols)} symbol(s). An empty population is indistinguishable "
            f"from total compliance, so it cannot pass.",
            file=sys.stderr,
        )
        return 1

    named_flags = {f for f, _, _ in BOTH.values() if f} | set(NOT_A_CAPABILITY)
    named_flags |= {f for f, _, _ in ONLY_CLI.values()}
    named_symbols = {s for _, s, _ in BOTH.values() if s}
    named_symbols |= {s for s, _, _ in ONLY_CAPI.values()}
    # R311y913 — a self-report row's symbol is a NAMED symbol like any other.
    # Measured by leaving it out for one run: the symbol axis then reported
    # `wz_dissect_readable_surfaces` as unnamed while the section axis reported
    # it as answered, which is two halves of one table disagreeing.
    named_symbols |= {s for s, _, _ in SELF_REPORT.values() if s}

    findings: list[str] = []
    for flag in sorted(named_flags - flags):
        findings.append(
            f"the table names CLI flag `{flag}` and wz-analyze's USAGE does not "
            f"have it -- the row is stale"
        )
    for symbol in sorted(named_symbols - symbols):
        findings.append(
            f"the table names C symbol `{symbol}` and wz-capi-dissect does not "
            f"export it -- the row is stale"
        )
    for flag in sorted(flags - named_flags):
        findings.append(
            f"wz-analyze has `{flag}` and this table does not name it. Add it to "
            f"BOTH, to ONLY_CLI with the reason the ABI cannot reach it, or to "
            f"NOT_A_CAPABILITY -- the question 'and the other surface?' is what "
            f"this gate exists to force somebody to answer"
        )
    for symbol in sorted(symbols - named_symbols):
        findings.append(
            f"wz-capi-dissect exports `{symbol}` and this table does not name it. "
            f"Add it to BOTH or to ONLY_CAPI with its reason"
        )

    # R311y912 — the self-report axis, in both directions like the two above.
    headings = cli_self_report_headings()
    if not headings:
        findings.append(
            "no section heading was read out of USAGE at all, so this axis "
            "would be green over an empty set"
        )
    for heading in sorted(set(SELF_REPORT) - headings):
        findings.append(
            f"this table declares the self-report section `{heading}` and "
            f"wz-analyze's USAGE no longer has it -- the row is stale"
        )
    for heading in sorted(headings - set(SELF_REPORT) - STRUCTURAL_HEADINGS):
        findings.append(
            f"wz-analyze's USAGE carries the self-report section `{heading}` and "
            f"this table does not name it. Add it to SELF_REPORT with the ABI "
            f"symbol that answers the same question, or with the reason there "
            f"is none -- a section is a capability a consumer reads, and until "
            f"this axis existed neither of the two here was ever asked about"
        )
    for symbol, _, _ in SELF_REPORT.values():
        if symbol and symbol not in symbols:
            findings.append(
                f"SELF_REPORT names C symbol `{symbol}` and wz-capi-dissect does "
                f"not export it -- the row is stale"
            )

    # R2113 (open-debt item 531) — the SCOPE axis, run beside the three above so
    # that one run answers both questions a consumer has.
    scope_findings, accounting = scope_axis(flags, symbols, headings)
    findings.extend(scope_findings)

    if findings:
        print("analysis-surface-parity: FAIL", file=sys.stderr)
        for f in findings:
            print(f"  - {f}", file=sys.stderr)
        print(
            f"\n  Edit {pathlib.Path(__file__).name} in the same commit as the "
            f"change.",
            file=sys.stderr,
        )
        return 1

    # R311y855 — the TAG is the head of the reason, and a reason that argues an
    # item is open without leading with the tag is a FAILURE rather than a
    # silent zero.
    #
    # Measured, in this gate's own second round: R311y854's health-counter row
    # said "... and it is an OPEN DEBT on the CLI side", which reads correctly
    # and counted as nothing, so the banner reported one open item where there
    # were two. A count that under-reports debt is worse than no count -- it is
    # the confident zero this workspace keeps paying for -- and the fix cannot
    # be "remember to put it first", which is what had just failed.
    # The self-report rows answer to the SAME tag rule, and they must: an axis
    # added to make debt visible that then under-counted it would be the exact
    # failure the rule below was written for, one axis over.
    one_sided = (
        list(ONLY_CLI.values()) + list(ONLY_CAPI.values()) + list(SELF_REPORT.values())
    )
    # R2113 — the scope axis's own declarations answer to the SAME rule. A
    # first-tranche number whose reason argues it is open without leading with
    # the tag would be counted as a settled decision, which is the one error
    # this whole block exists to refuse.
    tagged_reasons = [reason for _, reason, _ in one_sided]
    tagged_reasons += list(NO_REACH_PATH.values())
    mis_tagged = [
        reason
        for reason in tagged_reasons
        if "OPEN DEBT" in reason and not reason.startswith("OPEN DEBT")
    ]
    if mis_tagged:
        print("analysis-surface-parity: FAIL", file=sys.stderr)
        for reason in mis_tagged:
            print(
                f"  - a reason calls an item an OPEN DEBT without leading with "
                f"the tag, so it counts as nothing: {reason[:80]}...",
                file=sys.stderr,
            )
        return 1
    # R2130 (unregistered open-debt item 242) — A REASON MAY NOT ASSERT
    # SOMETHING NO ARTIFACT KNOWS ABOUT.
    #
    # Item 242 is open-debt item 47 sitting in this gate's own table: the rows
    # are checked, the REASONS beside them are not, and one of them was measured
    # wrong. The item proposed a slice -- a reason naming a JSON key could be
    # made to assert the key is absent from the other surface -- and warned that
    # its population might be zero. MEASURED before building it: it is zero.
    # Across all 18 one-sided rows there are 11 backticked tokens and not one of
    # them asserts a key's ABSENCE, so that gate would have been green over
    # nothing, which is this workspace's most expensive recurring defect.
    #
    # What IS live is the naming. Backticks are where a reason stops arguing and
    # starts asserting, and every one of those 11 names something that either
    # exists or does not: a flag in USAGE, a symbol in the exports, a row in this
    # table, an identifier in the source. That is the half of item 47 a machine
    # can hold -- a reason outliving the code it names.
    #
    # ⚠ WHAT THIS DOES NOT CATCH, stated rather than implied: both defects on
    # record were OVERSTATEMENTS whose vocabulary all resolved. R311y857's
    # health row said the CLI lacked counters it printed; R2102's live-tap row
    # said the ABI could feed a tap it could not. No resolver sees either, and
    # the item says so itself -- general mechanisation is not available here.
    # This closes the nameable half and leaves the semantic half to review.
    claims = reason_claims()
    if not claims:
        print(
            "analysis-surface-parity: FAIL -- no reason names anything at all. "
            "The population is derived from the table's own backticks; zero of "
            "them means this axis is checking nothing and reporting green.",
            file=sys.stderr,
        )
        return 1
    blobs = source_blobs()
    if not blobs:
        print(
            "analysis-surface-parity: FAIL -- no tracked source was read, so "
            "every claim below would resolve nowhere for the wrong reason.",
            file=sys.stderr,
        )
        return 1
    unresolved = [
        (table, row, token)
        for table, row, token in claims
        if resolve_claim(token, flags, symbols, blobs) is None
    ]
    if unresolved:
        print("analysis-surface-parity: FAIL", file=sys.stderr)
        for table, row, token in unresolved:
            print(
                f"  - {table}[{row!r}] gives a reason naming `{token}`, and "
                f"nothing on that surface has that name any more. Either the "
                f"reason is describing code that moved, or it is asserting "
                f"something unfalsifiable -- if it is prose, drop the backticks.",
                file=sys.stderr,
            )
        return 1

    open_debt = sum(1 for reason in tagged_reasons if reason.startswith("OPEN DEBT"))
    print(
        f"  analysis-surface-parity: {len(BOTH)} capability(ies) on both surfaces, "
        f"{len(ONLY_CLI)} CLI-only, {len(ONLY_CAPI)} ABI-only, "
        f"{len(SELF_REPORT)} self-report section(s), {open_debt} of those "
        f"an OPEN DEBT; {len(flags)} flag(s), {len(symbols)} symbol(s) and "
        f"{len(headings)} section(s) accounted for"
    )
    print(
        f"  analysis-surface-reasons: {len(claims)} claim(s) named by "
        f"{len({(t, r) for t, r, _ in claims})} reason(s) across "
        f"{len({t for t, _, _ in claims})} table(s) still resolve to a flag, a "
        f"symbol, a tracked path, a row or a source file"
    )
    # EVERY tranche, gated or not. The un-gated line is the whole repayment of
    # item 533: before it, a tranche this axis does not cover was invisible
    # here and its absence was explained only in prose, so "how far has
    # delivery scope come" had a machine answer that silently meant "tranche 1".
    for tranche in sorted(DELIVERY_TRANCHES):
        reached, declared, unaccounted = accounting[tranche]
        total = len(DELIVERY_TRANCHES[tranche])
        if tranche in GATED_TRANCHES:
            print(
                f"  analysis-surface-scope: delivery tranche {tranche} GATED -- "
                f"{total} requirement(s), {reached} reached by a named path on "
                f"at least one surface, {declared} declared unreached"
            )
        else:
            print(
                f"  analysis-surface-scope: delivery tranche {tranche} NOT gated "
                f"-- {total} requirement(s), {reached} already reached, "
                f"{len(unaccounted)} not yet written down "
                f"({', '.join(req(n) for n in unaccounted)}). It becomes "
                f"gateable when that count is zero and it is added to "
                f"GATED_TRANCHES"
            )
    print(
        f"  analysis-surface-scope: {annotated_rows()} row(s) carry a "
        f"requirement number; {len(GATED_TRANCHES)} of "
        f"{len(DELIVERY_TRANCHES)} tranche(s) gated"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
