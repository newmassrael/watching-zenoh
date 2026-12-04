#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R311y887 (debt-bounded-output-parity) — pin that EVERY BOUNDED READ SAYS
WHAT ITS CEILING COST.

## The failure this ends

wz has three doors that read a capture under `DissectionLimits`, and one
command-line flag. Each of them emits a document carrying `dropped_by_limits`,
the five counters that say what staying inside the ceilings threw away, and
each of them does so because a test written in the round it landed says so:

  * R311y748 for the bounded summary, and its group was asserted a round later;
  * R311y885 for the bounded census, which had NO such group until that round —
    a plane made short by an evicted flow read exactly like a quiet network;
  * R311y885 again for `wz-analyze --bounded`, whose group rode `--health`, so
    the combination a person actually types said nothing at all.

That is three habits, not a rule. A FOURTH door added without its own test is
silent again, and silent in the way that is hardest to notice: the document
comes back, the planes are short, and nothing in it is wrong — there is simply
no sentence saying a ceiling bit. R311y885's own residue said so and this file
is the answer to it.

`analysis_surface_parity.py` is the gate for which SURFACE reaches a capability.
This is the gate for what that capability's OUTPUT must contain, which is one
layer in, and it is deliberately the same shape: a table nobody can leave
un-updated, failing in BOTH directions.

## What it checks

1. Every entry point that builds a BOUNDED dissection is named in the table.
   The population is read from the code — a function whose body calls
   `from_capture_bounded` / `from_capture_declaring_bounded` — and not from a
   naming convention, because `wz_dissect_pcap_census_where_limited` takes its
   ceiling as an ARGUMENT and no `_bounded` suffix would have found it.
2. Every row names a door that still exists.
3. Every row names a TEST that exists and whose body asserts on
   `dropped_by_limits`. A row whose test was renamed away is a row that has
   stopped holding anything.
4. Every EMITTER a bounded door writes through renders the group at all. This
   is the half a per-door test cannot see: all three doors could pass their own
   assertions against one emitter and a fourth document could still have no
   group to carry.

## What it deliberately does NOT check

That the counters are CORRECT. That is what the pinned tests do, off a capture
whose 1 025 flows put one past the live-tap ceiling; a static reader cannot
evaluate arithmetic and should not pretend to. This gate answers "is there a
door that could bite and say nothing", which is the question that goes
unasked between rounds.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
CAPI = ROOT / "crates" / "wz-capi-dissect" / "src" / "lib.rs"
CLI = ROOT / "crates" / "wz-analyze" / "src" / "lib.rs"
CAPTURE_REPORT = ROOT / "crates" / "wz-capture" / "src" / "report.rs"
CAPTURE_CENSUS = ROOT / "crates" / "wz-capture" / "src" / "census_json.rs"
CAPTURE_FIELDS = ROOT / "crates" / "wz-capture" / "src" / "fields_json.rs"
CAPTURE_SESSIONS = ROOT / "crates" / "wz-capture" / "src" / "session_table_json.rs"
CAPI_SESSION_TESTS = ROOT / "crates" / "wz-capi-dissect" / "src" / "tests" / "session_table.rs"

# The group every bounded read's document must carry, spelled as the JSON KEY
# appears in Rust source — quotes included.
#
# R311y887 — the quotes are load-bearing and were added after the emitter damage
# probe went green TWICE. A bare `dropped_by_limits` is a substring of
# `dropped_by_limits_json`, the emitter FUNCTION, so a body that renamed the key
# it writes while still calling that function satisfied the check by the call.
# The gate must look for what the DOCUMENT carries, and only the quoted form is
# that.
GROUP = "dropped_by_limits"
GROUP_KEY = r"\"dropped_by_limits\""

# The same key written through a document writer (`wz_session_core::doc_out`),
# whose JSON and CBOR forms are one document: `out.key("dropped_by_limits")`.
# Still the quoted KEY the document carries, and not the emitter function's
# name, so the R311y887 reading above holds for this spelling too.
GROUP_WRITER_KEY = re.compile(r"\.key\(\s*\"dropped_by_limits\"\s*\)")

# The constructors that build a dissection under caps. A function calling one
# of these is a door this gate has an opinion about.
BOUNDED_CTORS = ("from_capture_bounded", "from_capture_declaring_bounded")

# door -> (file holding its test, test function name, one-line note)
#
# The note is the deliverable, same as in `analysis_surface_parity.py`: it says
# which document the door emits and therefore which emitter has to carry the
# group.
DOORS = {
    "wz_dissect_pcap_summary_bounded": (
        CAPI,
        "the_bounded_door_reports_a_bound_that_bit",
        "emits the SUMMARY document; the group rides its `health` object.",
    ),
    "wz_dissect_pcap_census_bounded": (
        CAPI,
        "the_census_reports_what_its_caps_cost",
        "emits the CENSUS document, which gained the group in R311y885 — it "
        "had none, so this door would have bitten in silence.",
    ),
    "wz_dissect_pcap_census_where_limited": (
        CAPI,
        "a_narrowed_census_can_be_bounded_and_says_what_the_bound_cost",
        "emits the census NARROWED by a selector, under a preset passed as an "
        "argument. Found by its CONSTRUCTOR and not by its name, which is why "
        "the population rule here is not a suffix match.",
    ),
    "wz_dissect_pcap_fields_limited": (
        CAPI,
        "the_field_layer_can_be_bounded_and_says_what_the_bound_cost",
        "emits the FIELD document, which gained the group in R311y917 — the "
        "plane that walks every message in the capture was the last one with "
        "no ceiling at all, and its emitter had nothing to say one with.",
    ),
    "wz_dissect_pcap_fields_where_limited": (
        CAPI,
        "a_narrowed_field_document_can_be_bounded_and_says_what_the_bound_cost",
        "emits the FIELD document NARROWED by a selector. It is the join of "
        "the two doors above it — the census one takes a selector, the fields "
        "one emits rows — and it inherits the obligation from both: a reader "
        "asking which rows matched must not be handed a truncated answer that "
        "looks complete.",
    ),
    "wz_dissect_pcap_session_table_keyed": (
        CAPI_SESSION_TESTS,
        "the_keyed_session_table_can_be_bounded_and_says_what_the_bound_cost",
        "emits the SESSION TABLE, under a preset passed as an argument. A flow "
        "the ceiling evicts has no row, so a table made short by it must say so "
        "in the one place a consumer already looks. (ABI 57) This row named "
        "`wz_dissect_pcap_session_table` until both doors began writing through "
        "one function, which this keyed door's body holds; the older door, "
        "marked as replaced by it, answers the same bytes with no key log, and "
        "the test holds that too.",
    ),
    "wz_dissect_pcap_summary_keyed": (
        CAPI,
        "the_keyed_summary_reports_a_bound_that_bit",
        "emits the SUMMARY document under a preset passed as an argument (ABI "
        "57), the join of the plain and the bounded summary doors; the group "
        "rides its `health` object, and with no key log each preset answers "
        "what the older door of that preset answers.",
    ),
    "--bounded": (
        CLI,
        "a_bound_is_never_silent_even_without_the_health_flag",
        "the command line's flag. The group rides `--bounded` itself and not "
        "`--health`, because asking for a ceiling is asking to be told when it "
        "bites.",
    ),
}

# The emitters a bounded door's document is written by. Each must render the
# group; a door pointed at an emitter that does not is silent whatever its own
# test says.
EMITTERS = {
    CAPTURE_REPORT: ("health_json", "the summary document's health object"),
    # The census renders through `census_document`, which `census_json_where`
    # and the resumable door both call, so the two doors cannot drift apart.
    # `census_json_where` is a wrapper that supplies fresh folds; this is the
    # same rename the field document's entry below records twice.
    CAPTURE_CENSUS: ("census_document", "the census document"),
    # R2458 (open-debt item 703) — the name moved to `fields_json_grouped`.
    # `fields_json` is now a two-line wrapper that supplies a session grouping
    # and delegates, so the body that RENDERS is the grouped one; pointing this
    # at the wrapper would grade a function that emits no key at all. The gate
    # caught its own subject being renamed out from under it, which is what an
    # emitter table is for.
    #
    # R2765 (open debt 788) — AND IT CAUGHT IT A SECOND TIME, by the same
    # mechanism and for the same reason. `fields_json_grouped` became a
    # delegating wrapper in its turn when a selector-taking door arrived: both
    # doors render through one body so the unselected document cannot drift
    # from the selected one, and that body is `fields_json_selected`. The
    # lesson the note above draws is now measured twice — a renderer this table
    # names by function name WILL be refactored out from under it, and the gate
    # failing is the mechanism working rather than a false alarm.
    #
    # A THIRD TIME, when the row-facts document gained a CBOR form: the field
    # document and the row-facts document are now written by one generic body,
    # `document_selected::<W: DocOut>`, and `fields_json_selected` hands it the
    # JSON writer. The body that renders is the generic one, and it writes the
    # key through the writer (`GROUP_WRITER_KEY`).
    CAPTURE_FIELDS: ("document_selected", "the field document"),
    # c13ef36428 moved the session table's foot, where the key is written, out
    # of `session_table_json` into `push_table_foot`, which it and the
    # since-a-cursor door `session_table_since_json` both call. The body that
    # renders the key is the shared foot, the same move the rows above record.
    CAPTURE_SESSIONS: ("push_table_foot", "the session table document"),
}


def _strip_comments(text: str) -> str:
    """Drop whole-line `//` and `///` lines.

    R311y887 — this gate's FIRST finding was its own, and it came from here.
    A slice that runs to the next function's marker also holds that function's
    DOC COMMENT, and `wz_dissect_pcap_census_bounded`'s doc names
    `Dissection::from_capture_bounded` in prose. So the unbounded census door
    was reported as bounded: a population read off text that mentions a
    constructor rather than off code that calls one.

    Dropping comment LINES is enough and is deliberately not a tokenizer. A
    comment naming a constructor must not count — a door is bounded because it
    calls one, and prose about a sibling is exactly the evidence this gate was
    fooled by once.
    """
    return "\n".join(
        line for line in text.splitlines() if not line.lstrip().startswith("//")
    )


def _extern_c_bodies(src: str) -> dict[str, str]:
    """Every `extern "C"` function in `src`, sliced to the next one, comments
    removed.

    Slicing between markers rather than brace-matching on purpose: the bodies
    here hold Rust format strings full of `{{`, and a brace counter that has to
    know about those is a parser this gate does not need. The last function runs
    to the test module, which is where the file's `extern "C"` items stop.
    """
    marks = [
        (m.start(), m.group(1))
        for m in re.finditer(r'pub (?:unsafe )?extern "C" fn (wz_[a-z_0-9]+)', src)
    ]
    end = src.find("\nmod tests {")
    if end < 0:
        end = len(src)
    bodies: dict[str, str] = {}
    for i, (at, name) in enumerate(marks):
        stop = marks[i + 1][0] if i + 1 < len(marks) else end
        bodies[name] = _strip_comments(src[at:stop])
    return bodies


def _fn_body(src: str, name: str) -> str | None:
    """One `fn name(` and everything up to the next `fn` at any indent, COMMENTS
    REMOVED.

    R311y887 — the comment stripping is here because the damage probe for the
    emitter arm went GREEN without it. `census_json_where`'s body carries the
    line "It is the SAME rendering `health_json` embeds
    (`report::dropped_by_limits_json`)", and that comment contains the very
    substring this gate searches for — so renaming the emitted KEY left the arm
    satisfied by prose explaining the key. That is this workspace's measured
    shape: a text-driven check contented by a comment about the thing rather
    than the thing.
    """
    # A generic fn names its parameters between its name and its `(`.
    m = re.search(rf"\bfn {re.escape(name)}\s*(?:<[^>{{}}]*>)?\s*\(", src)
    if m is None:
        return None
    rest = src[m.end() :]
    nxt = re.search(r"\n\s*(?:pub )?(?:async )?fn ", rest)
    return _strip_comments(rest[: nxt.start()] if nxt else rest)


STR_CONST = re.compile(
    r"\bconst\s+([A-Z][A-Z0-9_]*)\s*:\s*&(?:'static\s+)?str\s*=\s*(.*?);", re.S
)
"""A module-level `&str` constant and its whole definition."""


def _with_constants(src: str, body: str) -> str:
    """`body` with every `&str` constant it NAMES replaced by that constant's
    own text.

    R2042 (open-debt item 359) — one indirection, and only one.

    This gate reads a test's body for the quoted group key. A module that spells
    the same expected object in eight assertions and then extracts it to a
    constant has not stopped asserting on the key; the gate simply cannot see
    through a name, and would push an author back towards eight copies of one
    string — which is the drift `OVER_TAP_CAP` beside them was extracted to
    prevent.

    Substituted rather than "accept any constant reference": the key still has
    to be THERE, in the text the assertion compares against. Renaming the key
    inside the constant reds this gate exactly as renaming it inline did.
    """
    consts = {name: text for name, text in STR_CONST.findall(src)}
    out = body
    for name, text in consts.items():
        if re.search(rf"\b{re.escape(name)}\b", out):
            out += "\n" + text
    return out


def main() -> int:
    capi = CAPI.read_text()
    cli = CLI.read_text()

    # (1) THE POPULATION, read from the code.
    found: set[str] = set()
    for name, body in _extern_c_bodies(capi).items():
        if any(ctor in body for ctor in BOUNDED_CTORS):
            found.add(name)
    # The command line has one bounded arm rather than a door per document: it
    # builds ONE dissection and every document folds over it. The flag is the
    # thing a person reaches for, so the flag is what the table names.
    if any(ctor in _strip_comments(cli) for ctor in BOUNDED_CTORS):
        found.add("--bounded")

    if not found:
        print(
            "bounded-output-parity: FAIL -- found NO bounded reader in either "
            "surface. An empty population is indistinguishable from total "
            "compliance, so it cannot pass; the constructor names this gate "
            "looks for have probably been renamed.",
            file=sys.stderr,
        )
        return 1

    findings: list[str] = []

    # (2) both directions between the code and the table.
    for door in sorted(found - set(DOORS)):
        findings.append(
            f"`{door}` builds a bounded dissection and this table does not name "
            f"it. Add it with the test that asserts its document carries "
            f"`{GROUP}` -- a door that can bite and cannot say so is the whole "
            f"reason this gate exists"
        )
    for door in sorted(set(DOORS) - found):
        findings.append(
            f"the table names `{door}` and no bounded reader by that name is "
            f"left in the source -- the row is stale"
        )

    # (3) every row's test exists and asserts on the group.
    for door, (path, test, _note) in sorted(DOORS.items()):
        if door not in found:
            continue  # already reported as stale above
        src = path.read_text()
        body = _fn_body(src, test)
        if body is not None:
            # R2042 (item 359) — resolve any `&str` constant the body names,
            # so extracting one expected object out of eight copies does not
            # read as the test giving up its claim. See `_with_constants`.
            body = _with_constants(src, body)
        if body is None:
            findings.append(
                f"`{door}`'s row names test `{test}`, which is not in "
                f"{path.name} -- a renamed test holds nothing"
            )
        elif GROUP_KEY not in body:
            findings.append(
                f"`{door}`'s row names test `{test}` and that test does not "
                f"assert on the `{GROUP}` KEY. It may still assert something "
                f"true; it is not asserting the thing this row claims"
            )

    # (4) the emitters render the group at all.
    for path, (fn, what) in sorted(EMITTERS.items(), key=lambda kv: kv[0].name):
        body = _fn_body(path.read_text(), fn)
        if body is None:
            findings.append(
                f"`{fn}` is not in {path.name}, so {what} has no emitter this "
                f"gate can read"
            )
        elif GROUP_KEY not in body and not GROUP_WRITER_KEY.search(body):
            findings.append(
                f"`{fn}` in {path.name} does not render the `{GROUP}` KEY, so "
                f"{what} cannot say what a ceiling cost however many doors are "
                f"pinned"
            )

    if findings:
        print("bounded-output-parity: FAIL", file=sys.stderr)
        for f in findings:
            print(f"  - {f}", file=sys.stderr)
        print(
            f"\n  Edit {pathlib.Path(__file__).name} in the same commit as the "
            f"change.",
            file=sys.stderr,
        )
        return 1

    print(
        f"  bounded-output-parity: {len(found)} bounded reader(s), each pinned to a "
        f"test that asserts `{GROUP}`; {len(EMITTERS)} emitter(s) render it"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
