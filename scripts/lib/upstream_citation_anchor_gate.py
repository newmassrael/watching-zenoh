#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R2241 (no register item) — a claim about upstream must still MEAN something
after upstream moves.

The citation is `no register item` in the sense `oracle_pin_gate.py` uses: the
item this answers -- unregistered open-debt 581 -- lives in the agent-memory
register, which has no store `debt-` id for `gate_provenance_lint.py` to
resolve. It is named in prose here instead.

## The class, measured rather than argued

`CLAUDE.md` requires a `file:line` citation for any source claim. For THIS
tree's own sources that is right: we move those lines, and the commit that
moves them fixes the citation. Upstream is different -- we do not move it, it
moves without us, and a stale line number is not an error but a SILENTLY
DIFFERENT claim. The owner's decision of 2026-09-01 is that upstream claims
must not use line numbers at all: "zenoh pin은 1.10.0 이후에도 계속 업데이트가
될수있어. file:line처럼 빨리 늙는 건 쓰지 않게해".

Measured against the pinned checkout on 2026-09-01, before this gate existed:
five `path:line` citations name a file that does not exist at the pin, two more
name a line past the end of the file they cite, and ten bare-path mentions name
a file that is gone. Seventeen claims that are wrong TODAY, and nothing in the
tree could say so.

## The anchor form, and why it had to be DECLARED rather than inferred

An anchor is spelled

    `<upstream path>` @ `<needle>`

and it holds when the path exists in the pinned checkout and the needle occurs
in that file. Both halves are checked; a needle that no longer occurs is RED,
which is the whole point -- a refactor that deletes the symbol kills the
citation LOUDLY instead of leaving it pointing at whatever now sits on that
line.

The form is declared because inferring it does not work, and that was measured
too. The first draft treated "a backticked token near a path mention" as the
anchor and reported 18 of 42 as unresolved; reading them showed the tokens were
mostly not anchors at all -- `wz-codecs` (our own crate), `{ router, peer,
client }` (a paraphrase), `scouting/{multicast,gossip}/autoconnect_strategy` (a
config key). A gate that guesses which backtick is load-bearing produces
findings about text nobody wrote as a citation. `@` was chosen because the tree
had ZERO occurrences of it in this position, so no legacy sentence can be
mistaken for an anchor.

## The buckets, and why the scanner places every occurrence in one

Every occurrence of an upstream path lands in exactly ONE bucket, and the
scanner FAILS rather than skipping anything it cannot place:

    ANCHORED  `path` @ `needle`   -- resolved on both halves, or RED
    LINE      path:N              -- the old form, held down by a budget
    BARE      a path, neither     -- named, and held down by its own budget

    ROOTLESS-LINE  seg/...:N      -- a path written WITHOUT its root
    ROOTLESS-BARE  seg/...        -- ditto, neither form

BARE is not an exemption. It is the population that predates the convention,
and like LINE it is locked by a ratchet that can only shrink: a count ABOVE
budget means this commit ADDED one (fix the citation, never the budget), and a
count BELOW means it removed one (lower the budget in the same commit). Open
debt 581 condition (2) asks for exactly this -- gradual, never a bulk rewrite,
but locked so the number cannot drift back up.

## The ROOT-LESS axis (R2317, unregistered open debt 647)

`_PATH` is root-anchored, and it has to be -- see its own comment. The cost is
that a citation written WITHOUT its root is not LINE, not BARE, and not
ANCHORED: it is INVISIBLE. It is counted in no budget, it never reaches the
resolution arm, and so it can never go red no matter how far upstream moves
away from it. Measured on this tree when the axis was added: 172 such
occurrences, and 49 of them named a file that does not exist at the pin --
while the gate printed "407 upstream citation(s)" as though that were the
population.

The invisible set is the one that rots fastest, because nothing grades it.

Root-less citations therefore get their OWN two buckets and their OWN
ratchets, rather than being folded into LINE and BARE. Folding them in would
have meant raising those budgets from 300/60 to 447/85, which is the move this
gate exists to refuse: a budget raised to admit a defect has stopped being a
ratchet.

⚠ THE POPULATION IS DERIVED, NOT LISTED. `ROOTLESS_SEGMENTS` declares which
first segments this axis GRADES, but `rootless_candidates()` derives, from the
tree's own root-anchored citations, every first segment that COULD be one --
and the residue is itself ratcheted. So the declaration cannot quietly be the
whole answer: a segment left undeclared shows up as a number that can only
shrink. That is the R2194 shape -- a declared table is an escape hatch unless a
separate derivation judges it.

The derivation is pin-free on purpose: a directory component of a citation the
tree ALREADY writes root-anchored is, by construction, an upstream directory
name. That runs in both arms, so the FORM arm (which has no checkout) grades
the residue too. Measured: the rule yields 50 candidate segments and admits
none of the tree's non-upstream path-like tokens -- no SCE path, no gate
fixture name, no `OUT_DIR` -- because none of those is a component of any
zenoh path this tree cites.

⚠ WHAT THIS AXIS DOES NOT SEE, stated rather than left implied: a root-less
citation whose FIRST SEGMENT is itself gone upstream (a 1.5.0 directory name)
is not a component of any current citation, so the derivation cannot propose
it, and an abbreviated spelling that was never a directory name at all cannot
be derived by anything. Both are measured residues, filed rather than papered
over.

## WHERE A ROOT-LESS CITATION RESOLVES -- the pin answers, per citation

A declared segment can name several directories at the pin, and the citation
is resolved only when EXACTLY ONE of them holds the file. That is R2322's
change (open debt 649) and it is a relocation of a rule, not a relaxation of
one: the demand for uniqueness used to fall on the SEGMENT, which made 37% of
the residue permanently undeclarable and the item unable to reach zero; it now
falls on the CITATION, which is the thing that actually makes a claim. Two
hits is refused with "write it with its root" -- the gate does not pick -- and
zero hits is the ordinary gone-path finding. Every occurrence therefore has a
route out of the residue, which is what a closing condition needs.

## ⛔ A GATE THAT CANNOT MEASURE MUST NOT REPORT GREEN

Item 581 condition (3). Three ways this refuses instead of passing:

  * no pinned checkout is reachable -> FAIL (not a skip);
  * the population of upstream citations is zero -> FAIL, because a scanner
    that found no subjects has not agreed with anything;
  * the ANCHORED population is zero -> FAIL, because the half that resolves
    needles would otherwise be a branch nothing ever takes. That arm was
    genuinely empty before this round; it is populated by migrating the
    seventeen wrong-today citations, which is what makes the check live.

## The second upstream and the basename axis (open-debt items 697, 708, 724)

Everything above is about zenoh's Rust tree. zenoh-pico is cited by its
in-tree submodule path and gets the same three forms and the same two-way
ratchet on its own axis, resolved against the submodule when it is checked out
at the commit this tree records. A file name with a line number and no
directory is the third axis: the ones naming no file this checkout tracks are
held by a ratchet, since such a token can only be a claim about another tree.
`pico_verdict` says which of these refuses.
"""

from __future__ import annotations

import argparse
import collections
import contextlib
import io
import pathlib
import re
import subprocess
import sys
import tempfile
import typing

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts" / "lib"))

#: Tracked subtrees that are not this tree's prose. `vendor/` is foreign source,
#: `out/` is generated, and `docs/.atomic/` is the store -- whose ledger quotes
#: citations verbatim, so scanning it would grade history. `third-party/` is foreign source
#: too: crates.io packages copied whole with one arm changed (`THIRD_PARTY.md`), whose comments
#: name paths of THEIR own trees, so grading them would count another project's prose against
#: this tree's budgets and move them whenever a copy is added or upgraded.
#: R3688 -- the same holds of one FILE, the example configuration of the `zenoh` crate
#: (`crates/wz-zenoh/DEFAULT_CONFIG.json5`): upstream's own file, included by the documentation of
#: `Config` and held byte for byte to the pinned crate's by a differential test, so its one bare
#: path (upstream's own pointer, in its first lines, to a file that has since moved) cannot be
#: anchored without the copy ceasing to be upstream's.
SKIP_PREFIXES = (
    "vendor/",
    "out/",
    "docs/.atomic/",
    "third-party/",
    "crates/wz-zenoh/DEFAULT_CONFIG.json5",
)

#: An upstream zenoh source path. Root-anchored: without the lookbehind this
#: matches from the MIDDLE of a longer path -- a link-commons unicast path
#: yields a `commons/src/...` fragment, a path that never existed, which the
#: first draft then reported as "gone upstream". Thirty-four of a measured 334
#: were that artefact. (The fragment is DESCRIBED rather than written out: this
#: file is inside the population it scans, so a literal here would be a citation
#: -- see `selftest`'s case 8.)
#: The pin's TOP-LEVEL directories, as this gate knows them. DECLARED, and
#: judged against the pin by `upstream_roots_missing()` -- see its docstring for
#: why the list cannot simply be derived at import time.
#:
#: R2319 (open debt 653) added the last three. Before that the list held four
#: and the pin had eight, so a citation of `zenoh-ext/...` was ROOT-ANCHORED
#: and yet in no bucket at all: not ANCHORED, not LINE, not BARE, and -- because
#: `rootless_candidates` derives from paths that already match this pattern --
#: not a root-less candidate either. Twenty-four citations, all of them correct
#: at the time, graded by nothing. `ci` is deliberately absent: the tree cites
#: no path under it, and a root with no subject is a rule with no subject.
#:
#: ⚠ A TUPLE, not a regex to be re-parsed. The previous code recovered this list
#: with `re.findall(r"\w+", ...)` over the pattern's own alternation, and that
#: silently splits a HYPHENATED root: adding `zenoh-ext` yielded `zenoh` and
#: `ext`, which would have promoted `ext` to a known root and dropped its 17
#: residue occurrences -- five of them wrong today -- back out of sight. One
#: source, read directly.
UPSTREAM_ROOTS = (
    "io",
    "commons",
    "zenoh",
    "plugins",
    "zenoh-ext",
    "zenohd",
    "examples",
)
_PATH = rf"(?:{'|'.join(UPSTREAM_ROOTS)})/[\w/.-]+\.rs"
LINE_CITE = re.compile(rf"(?<![\w/.-])({_PATH}):(\d+)")
#: The two halves may sit on different COMMENT LINES, so the separator has to
#: be allowed to cross a line's comment leader. Without this the anchor is
#: invisible and silently demoted to a bare mention -- measured: the first
#: mutation of this gate (breaking a needle so it must red) came back rc=0,
#: because the citation it broke spanned `/// \`path\`` / `/// @ \`needle\`` and
#: `\s*` cannot step over `/// `. A gate that cannot see the form it defines
#: grades nothing.
#:
#: R2613 -- the allowance was ONE-SIDED for six rounds, and the sentence above
#: did not say so. A wrap falling BEFORE the `@` was tolerated (that is the
#: shape the R2241 mutation happened to have); the same citation wrapped AFTER
#: it -- `\`path\` @` / `\`needle\`` -- still hit a bare `\s*` against the next
#: line's leader and was demoted, which is verbatim the failure this comment
#: claims to prevent. Two rounds paid for it: R2577 read the demotion off the
#: hook message, and R2611 wrote a correct citation in the untolerated half and
#: could not push for two rounds. Which side the line breaks on is a fact about
#: the author's line width, never about the claim, so the leader is now
#: crossable on BOTH sides of the `@` and `selftest` case 4b grades both.
#:
#: ⚠ The separator still admits at most ONE leader per side, so it cannot run
#: across a blank line or a paragraph into an unrelated needle, and the needle
#: itself stays `[^\`\n]`, single-line by construction.
_LEADER = r"(?:\s*(?://[/!]?|#!?|\*)?\s*)"
ANCHOR_CITE = re.compile(
    rf"`({_PATH})`{_LEADER}@{_LEADER}`([^`\n]{{1,200}})`"
)
BARE_CITE = re.compile(rf"(?<![\w/.-])({_PATH})(?!:\d)")

#: THE ABSENCE MARKER (R2318, unregistered open debt 651).
#:
#: Some citations name an upstream path BECAUSE IT IS GONE -- a sentence saying
#: 1.10.0 folded the old lean-transport tx module into the transport, or that
#: upstream has no multicast close module with special logic. Those sentences
#: are TRUE, and every other form in this file would call them defects: the path
#: does not resolve, so repairing them into an anchor would make them FALSE. The
#: repair would run backwards.
#:
#: ⚠ THE TWO EXAMPLES ABOVE ARE DESCRIBED, NOT WRITTEN OUT, and that is not
#: style. The first draft of this comment spelled both paths, and since this
#: file is tracked it is INSIDE the population it scans -- the residue count
#: rose by exactly two the moment they were typed. The R2241 defect, walked into
#: again in the round that added a form for it; `selftest` case 8 now refuses
#: residue-visible literals as well as bucket-visible ones, so the next draft
#: cannot repeat it.
#:
#: So the claim gets a form of its own, and like the anchor it is DECLARED
#: rather than inferred. Inferring it does not work, and that was measured:
#: sweeping for the phrasings this tree actually uses (`the old`, `there is no`,
#: `replaced the flat`, `folded`, …) over the 195 non-resolving tokens fires on
#: 17, of which only 5 are absence claims -- 4 are ordinary stale citations and
#: 8 are not citations at all (a gate's own fixture strings, a zenoh-c path).
#: A keyword is a FLOOR and a false-positive generator at the same time.
#:
#: `@ REMOVED` was chosen the way `@` was: the tree had ZERO occurrences of it,
#: so no legacy sentence can be mistaken for one. (`@@` was rejected on the same
#: test -- it occurs twice.)
#:
#: THE CHECK RUNS BOTH WAYS, which is the whole point. The marker asserts an
#: ABSENCE, so it is RED when the path EXISTS at the pin -- if upstream re-adds
#: the file, the sentence has become false and says so. That is the same
#: property the anchor form has for needles, pointing the other direction.
#:
#: The path pattern here is deliberately PERMISSIVE where the other buckets are
#: strict: the marker DECLARES that this token is an upstream citation, so there
#: is nothing to infer and no fragment to guard against. Resolution is by
#: SUFFIX -- any pin file ending in this path falsifies the claim -- because a
#: path named as absent frequently has no root to resolve against.
GONE_CITE = re.compile(
    r"`((?:[\w.-]+/)+[\w.-]+\.rs)`(?:\s*(?://[/!]?|#!?|\*)?\s*)@\s*REMOVED\b"
)

#: THE THIRD DIRECTION (R2416, unregistered open debt 682).
#:
#: Between "the file has the needle" and "no file has that path" sits the case
#: an ordinary upstream refactor produces: THE MODULE SURVIVES AND THE THING IN
#: IT DOES NOT. `@ REMOVED` is false for it (the path resolves) and the anchored
#: form is false for it (the needle does not occur), so a true sentence could
#: only be written in a shape nothing here graded. R2337 added that shape --
#: `path` @ ABSENT `needle` -- and gave it an adjudicator for the STORE's atom
#: reasons in `store_reasons_resolve.py`, whose third pattern this mirrors
#: exactly.
#:
#: ⚠ IT WAS NOT ADDED HERE AT THE SAME TIME, and that omission is what open
#: debt 682 was really sitting on. `store_reason_citation_gate.py` borrows
#: `scan()` to grade those very reasons, and `scan()` masks the anchored form
#: and the REMOVED marker but knew nothing of this one -- so every ABSENT claim
#: fell through to BARE, a bucket whose own failure message says never raise its
#: budget. MEASURED at the moment this landed: the sibling gate reported 3
#: `@ ABSENT` claims and green, while this classifier charged the same 3 to a
#: bare budget of 7 against a count of 14. A form one gate DEFINES and another
#: gate FINES is not a budget breach; it is two readers of one grammar.
#:
#: RED WHEN THE NEEDLE COMES BACK -- that is the arm's whole point, and it is
#: the same property the other two forms have, pointed the third way: a
#: residual withdrawn because upstream dropped something becomes live again on
#: its own, without anyone remembering to look.
#:
#: ⚠ THERE IS DELIBERATELY NO `absent == 0` POPULATION GUARD in `run()`, unlike
#: the one `gone` carries a few hundred lines down, and the reason is measured
#: rather than assumed: the tracked-file population holds ZERO occurrences of
#: this form today (the only mentions are this comment and the sibling's own
#: documentation, neither of which writes a rooted path before the marker), so
#: such a guard would red on landing and say nothing true. The population lives
#: in the store, and `store_reasons_resolve.py` already guards it there -- rc 1
#: when no inventory reason carries an ABSENT claim. One guard, at the gate
#: whose population is non-empty.
ABSENT_CITE = re.compile(
    rf"`({_PATH})`(?:\s*(?://[/!]?|#!?|\*)?\s*)@\s*ABSENT\s*`([^`\n]{{1,200}})`"
)

#: First segments that spell an upstream path WITHOUT its root. DECLARED, and
#: judged for completeness by `rootless_candidates()` -- see the module doc.
#: `hat` is the segment R2317 made visible and repaired; the rest of the
#: derived candidate set is held down by `ROOTLESS_RESIDUE_BY_SEGMENT` below.
#:
#: ⚠ WHAT A DECLARATION MEANS CHANGED IN R2322 (open debt 649), and the reason
#: is a measurement rather than a preference. Until then a segment could only
#: be declared if it was a UNIQUE directory at the pin, because
#: `rootless_locations` resolved the SEGMENT to one place and every citation
#: under it inherited that answer. Seven of the residue's segments are not
#: unique there -- `net` 2, `api` 3, `transport` 2, `core` 3, `common` 5,
#: `shm` 3, `client` 2 -- so 271 of the 731 residue occurrences (37%) could
#: never be declared, and the item could not reach zero in that form.
#:
#: The repair is NOT to relax uniqueness, which would be the gate guessing.
#: It is to notice that uniqueness was being demanded of the wrong thing. A
#: segment is not a claim; a CITATION is. So the location is derived PER
#: CITATION across every directory the pin gives the segment, and the rule is
#: EXACTLY ONE of them holds that file. Measured over the whole 731:
#:
#:   * 658 resolve under exactly one -- graded, no repair;
#:   *  56 exist under two -- the transport module head is carried by both
#:     zenoh-codec and zenoh-protocol, the net module head by both zenoh-util
#:     and zenoh -- REFUSED, per occurrence, with "write it with its root";
#:   *  17 exist under none -- the ordinary gone-path finding.
#:
#: So the refusal survives intact and moves to where the ambiguity actually
#: is, and every occurrence has a route out of the residue: declare it, or
#: give it its root. That is a closing condition that reaches zero.
#:
#: ⚠ The OTHER hypothesis in item 649 -- declare a LONGER PREFIX, the routing
#: subtree rather than the net segment that contains it -- was measured and
#: does not reach zero: 149 of the 271 name a file sitting DIRECTLY under the
#: ambiguous segment (the api session module 44, the transport module head 8,
#: the core module head 5, …), so there is no longer prefix to lengthen to. It
#: covers `net` and nothing else.
#:
#: ⚠ Nor is the per-citation rule expressible as a declared segment -> location
#: TABLE, the item's first hypothesis: `api` alone resolves into TWO different
#: pin directories -- its session module under the zenoh crate, its
#: protocol-implementations subtree under zenoh-shm -- and one declared
#: location would have to be wrong for one of them. A table would also be a
#: second copy of upstream's layout, which is the thing `rootless_locations`
#: says it will not keep.
#:
#: ⚠⚠ EVERY upstream path in the paragraphs above is DESCRIBED, never written.
#: This file is tracked, so it is inside the population it scans, and a
#: literal here is indistinguishable from a citation someone made -- it would
#: move the very budgets this comment is explaining. The first draft of this
#: block wrote five of them out; `selftest` case 8b is what catches it, and
#: this is the third round to walk into the class (R2241, R2318, here).
ROOTLESS_SEGMENTS = ("hat", "api", "shm")

_ROOTLESS_PATH = rf"(?:{'|'.join(ROOTLESS_SEGMENTS)})/[\w/.-]+\.rs"
#: The SAME lookbehind as `_PATH`, and it is what makes this axis safe to add:
#: it blocks a match that starts after a `/`, so the `hat/...` INSIDE a
#: root-anchored citation is not counted a second time here. Measured on this
#: tree: 172 root-less occurrences and 16 root-anchored ones naming a file
#: under the same directory, with no overlap between the two counts.
ROOTLESS_LINE_CITE = re.compile(rf"(?<![\w/.-])({_ROOTLESS_PATH}):(\d+)")
ROOTLESS_BARE_CITE = re.compile(rf"(?<![\w/.-])({_ROOTLESS_PATH})(?!:\d)")

#: Any path-like token, whatever its first segment. Used ONLY to size the
#: undeclared residue; the lookbehind keeps it from matching from inside a
#: longer path, so a root-anchored citation contributes its own first segment
#: (a known root) and nothing else.
_ANY_TOKEN = re.compile(r"(?<![\w/.-])(\w[\w-]*)/[\w/.-]+\.rs")

#: Every form whose occurrence `scan` looks up in the pinned checkout when it is
#: given one. `_ANY_TOKEN` is not among them: it sizes the undeclared residue,
#: and a residue token is counted, never resolved.
RESOLVED_FORMS = (
    GONE_CITE,
    ABSENT_CITE,
    ANCHOR_CITE,
    LINE_CITE,
    BARE_CITE,
    ROOTLESS_LINE_CITE,
    ROOTLESS_BARE_CITE,
)


def resolved_spans(text: str) -> list[tuple[int, int]]:
    """The spans of `text` that the resolving arm grades against the pin.

    For a reader that finds a path in prose and has to say whether an oracle
    judges it: a path inside one of these spans is an upstream claim that
    `scan` resolves, and one outside all of them is a path no resolver here
    reads. Taking the answer from the grammar itself, rather than from a second
    copy of the roots and segments, is what keeps the two readers of one
    sentence from disagreeing. `scan` masks the forms in a fixed order; a form
    that matches only in the unmasked text matches inside a span an earlier
    form masked, so the union names no path outside what `scan` grades.
    """
    return sorted(m.span() for form in RESOLVED_FORMS for m in form.finditer(text))


#: THE SECOND UPSTREAM (open-debt items 697 and 724). Every form above is the
#: zenoh-Rust axis: its roots are that workspace's top-level directories and its
#: path ends in `.rs`, so a citation of zenoh-pico -- C, cited by its in-tree
#: path under the submodule -- fell into no bucket at all, and this gate's own
#: summary still said every occurrence was classified. Rewriting a pico line
#: citation into the anchored form moved no number, which is how that was
#: found. The pico axis is its own set of forms rather than one more root in
#: `UPSTREAM_ROOTS`, because both halves of `_PATH` -- the root vocabulary and
#: the extension -- are zenoh-Rust's.
#:
#: The extension set is the C one plus the configure template the pico build
#: generates its config header from; the trailing guard refuses a longer
#: extension, so the template is never read as the header it generates.
#:
#: These forms are NOT in `RESOLVED_FORMS`: that tuple tells other readers which
#: spans this file resolves against the pinned zenoh checkout, and the pico
#: forms resolve against the submodule instead (`pico_checkout`).
PICO_ROOT = "vendor/zenoh-pico"
_PICO_PATH = rf"{re.escape(PICO_ROOT)}/[\w/.-]+\.(?:c|h|h\.in)(?![\w-]|\.\w)"
PICO_ANCHOR_CITE = re.compile(
    rf"`({_PICO_PATH})`{_LEADER}@{_LEADER}`([^`\n]{{1,200}})`"
)
PICO_LINE_CITE = re.compile(rf"(?<![\w/.-])({_PICO_PATH}):(\d+)")
PICO_BARE_CITE = re.compile(rf"(?<![\w/.-])({_PICO_PATH})(?!:\d)")

#: THE BASENAME AXIS (open-debt item 708). A file name with a line number and
#: no directory names neither a tree nor a place in it: every form above needs
#: a `/`, so such a token sat in no bucket and not even in the root-less
#: residue, and the rot it carries is the worst kind -- a line that is still in
#: range and lands on plausible code. Which upstream a basename means can only
#: be read from its sentence, so the axis does not guess one. It counts the
#: basenames that name NO file this checkout tracks: such a token can only be
#: a claim about another tree (or about a file that is gone), and the repair is
#: always the rooted, anchored form. A basename this checkout also tracks is a
#: claim about either tree and is not counted; that residue is the sentence-
#: level judgement this axis cannot make.
BASENAME_LINE_CITE = re.compile(r"(?<![\w/.-])([\w-]+\.(?:rs|c|h)):(\d+)")


#: BUDGETS. Measured, frozen, and checked in BOTH directions -- see the module
#: doc. Not a threshold anyone chose.
#: R2349 — 300 -> 294. Six line citations into upstream's session API module
#: (the file this gate's own scan counts most often) became anchors, and every
#: one was WRONG at the pin: three named the ordinary pub/sub subscriber-declare
#: function where the liveliness history replay actually lives; two named an
#: unknown-extension match arm where the first-declaration-wins guard actually
#: lives; one named a timestamp-interception call where the query-return path
#: actually lives. Each real referent is now quoted as the anchor's needle at
#: the citation site, so this comment does not need to name a path — and MUST
#: NOT, since this file is tracked and its own literals land in the population
#: it grades (the residue rose by exactly two the last time that was forgotten).
#:
#: ⚠ THE CLAIMS WERE ALL TRUE — only the lines had moved, by hundreds. That is
#: why the repair converts the citation and never retracts the observation.
#: It is also why this budget can only shrink: the LINE bucket's resolution arm
#: asks ONLY "is this line past the end of the file", so an in-file drift like
#: these six resolves green while naming unrelated code. A line citation that
#: survives here is unverified, not verified.
#: 294 -> 293 (R2355). The retired `link_pipeline::configure_tcp_stream` doc
#: cited the tcp link family in the LINE form; the tuning moved to
#: `iface_bind::configure_tcp_stream` and its replacement doc cites all three
#: families in the anchored `path` @ `needle` form instead. One line-form
#: citation left the tree, so the ratchet follows it down in the same commit --
#: the only direction this number is allowed to move.
#: 293 -> 292 (R2367). `runtime_pool`'s module doc cited zenoh's `zenoh-runtime`
#: by line range at 49c8a53 -- a claim about zenoh 1.5.0, which is not the
#: upstream this tree pins. Re-measured at the pin the borrowed facts all still
#: held (five subsystems, the `app`/`acc`/`tx`/`rx`/`net` spellings, `rx` at two
#: workers, 50 blocking threads) while both line ranges had MOVED, which is
#: precisely the drift a line number reports as silence. The replacement names
#: `pub enum ZRuntime` and `pub struct RuntimeParam` in the anchored form, so one
#: line-form citation left the tree and the ratchet follows it down.
#:
#: 292 -> 291 (R2371). The `transport-stats` atom's module was rewritten against
#: the pin, and its remaining 1.5.0-era line citation went with it: the counter
#: it described (`tx_t_msgs` incremented per batch) is in a transport-side stats
#: module that does not exist at 1.10.0 at all. The replacement claims are
#: anchored on the stats crate that replaced it, so one more line-form citation
#: left the tree.
#: 291 -> 288, 60 -> 58 (R2422). The `session-extqos` atom was re-measured at the
#: pin for open-debt item 675, and the five line-form citations its claim surface
#: carried were all WRONG THERE, in three different ways: the QoS/QoSLink ext pair
#: moved from 147-148 to 144-145 when `RegionName` was added above it, the
#: qos/lowlatency bail moved from 264 to 286, and the LINE bucket had graded none
#: of it because it only asks whether a line is past the end of the file. Three of
#: those were rooted; the two bare ones named the establishment QoS ext module
#: without saying what in it. All five are now `path` @ `needle`.
#:
#: ⚠ The paths are DESCRIBED and not spelled, and that is not style: this file is
#: tracked, so it is inside the population it scans, and the first draft of this
#: very comment pushed the root-less residue up by two the moment it typed two of
#: them out. The warning three hundred lines below said so; writing it here as
#: well is what a second firing earns.
#: 288 -> 286 (R2812). The reply-keyexpr refusal became a `Result` the caller
#: reads, and the two doc paragraphs that justified the old responder-side
#: COUNT went with it. Both cited the upstream queryable module and the pico
#: primitives file by line; their replacements say the same thing as needles.
#: 286 -> 285 (R2934). The RouteTable engine's retirement (`c867f7b8`) deleted
#: the old routing modules and a line-form citation with them; that commit did
#: not lower this, and hosted run 36327713731 measured 285 before R2934 began.
#: 285 -> 284 (R3042). The shared-memory receive path moved out of the subscriber
#: registry into one type that a reply registry holds as well, and the comment that
#: justified the negotiation check went with it: it cited the transport's receive
#: callback and its `is_shm` predicate by line. The comment now says the same thing
#: with the callback as a needle. (Described, not spelled: see the warning above.)
#: 282 -> 281. The transport-OAM count in the codec gate's doc was retaken at the
#: 1.10.2 pin, and its line citation of the link-state network's OAM sender became
#: a needle.
#: 281 -> 280. The session observer's note dropped a line citation of the session API,
#: and the compression and handshake-cookie notes that arrived with line citations
#: carry them as needles.
LINE_BUDGET = 280
#: 58 -> 57 (R2862). The SHM payload provider's module doc named the upstream
#: POSIX shm implementation file with no anchor; the rewrite that mirrors the
#: metadata segment cites the files it follows by needle instead.
#: 57 -> 56 (R3042). The same moved comment named the transport's own `is_shm`
#: predicate with no anchor; the new one names the guard it stands for as a needle.
#: 56 -> 55. The fragment-extension test harness named upstream's extension module
#: as the source of an identity mask constant, with no anchor, and upstream declares
#: no such constant there; the rewrite cites the `eid` function it really follows as
#: a needle.
#: 54 -> 53. The reply extension count was retaken at the 1.10.2 pin, and its bare
#: mention of upstream's reply module became a needle on the struct it counts.
#: 53 -> 52. S6 steps 3 to 5 removed the engine's POSIX shared-memory files, and a
#: bare mention of upstream's segment module went with them.
#: 52 -> 51. The peer tables' note of upstream's drop of an unknown undeclaration
#: became a needle on one line.
BARE_BUDGET = 51
#: The root-less axis, after R2317 repaired the 49 citations that named a file
#: gone at the pin. Same two-directional ratchet as LINE and BARE.
#:
#: ⚠ These two ROSE in R2322 (59 -> 98, 16 -> 36) and that is a BASELINE, not
#: a raise. Declaring `api` and `shm` wrote no citation: it moved 59
#: occurrences that already existed out of the residue, which fell by exactly
#: 59 in the same commit. `ROOTLESS_TOTAL_BUDGET` below is what makes that a
#: measurement rather than a claim -- see its comment.
#:
#: R2577 — 98 -> 95. THREE root-less line citations left the tree in one commit
#: and none was retyped: they were the same dead claim in three places, a
#: LINE-NUMBERED reference into the router hat's pubsub file, cited as the
#: reason a router withholds a subscriber declaration from a face that
#: registered no interest. At the pin that file carries no interest logic at
#: all -- the router hat's subscriber-propagation function reaches net children
#: only. The filter lives on the hats that own a client's face, the peer and
#: broker hats' pubsub modules, on their remote-interests check; so those sites
#: now name that file and needle WITH its root, which is why this ratchet falls
#: rather than merely moving.
#: ⚠ R2582 — this paragraph used to QUOTE both files with their upstream root
#: in the same breath as the sentence below claiming it described rather than
#: quoted, and this gate's own `--selftest` refuses its own source carrying an
#: upstream path literal. Layer C0 runs that selftest with `|| return 1`, so the
#: hosted layer died on it for five pushes (R2577..R2582) while every local gate
#: stayed green: the pre-push hook runs this gate's `--check` as gate 2f and
#: never its `--selftest`. Described now, which is what the next line always
#: said it was doing.
#: ⚠ The dead citation is DESCRIBED here rather than quoted: writing it out
#: would have re-added the very root-less occurrence this entry records
#: removing, and the first draft of this comment did exactly that (793 against
#: a budget of 791, caught by this gate on its own source).
#: R2578 — 95 -> 94. The FOURTH copy of the same dead claim, found while adding
#: a leg to the fixture that carried it: its module doc named line numbers in
#: the router hat as the reason a router withholds a declaration. Same repair as
#: R2577's, onto the hats that actually carry the filter. Four sites for one
#: wrong sentence is the number worth remembering -- a citation is copied far
#: more often than it is checked.
#: R2578 — 94 -> 93. The FIFTH copy, in `run-ci.sh`'s own lane comment, found
#: while moving that lane's count guard for a new case. Five sites for one wrong
#: sentence, across a source comment, an atom reason, a fixture's module doc, a
#: budget comment in THIS file, and a CI lane -- and each was found only because
#: something else brought a reader to the file. That is the measurement behind
#: "a citation is copied far more often than it is checked".
# 93 -> 92 (R2687). The peer's introspection accessors were rewritten and their
# docs re-cited: the replaced `group_interest_sources` carried a root-less
# line-form citation of upstream's sourced-accessor module, and the text that
# replaced it gives the same subject a ROOTED path with an anchored needle. A
# repair rather than a deletion, which is the direction this ratchet wants; it
# is lowered here so the next round cannot spend the slack.
#
# ⚠ THE PATH IS DESCRIBED, NOT SPELLED, and the first draft of this note spelled
# it — then followed it with the WORD "needle" instead of a backticked one,
# which is a rooted path carrying no anchor: a BARE-form citation. This gate
# refused its own source over it, 59 against a budget of 58. R2577 paid for
# exactly this class in exactly this file. A budget note explaining a citation
# must not BE one.
# R2871 — 92 -> 90, DOWNWARD by a removal: R2866 retired the router's
# `FaceTier` classifier, and the two docs that went with it each cited the
# router hat's whatami branch by line number with no root.
# R2874 — 90 -> 89, DOWNWARD by a removal R2873 (`92ef7c47`) made and did not
# lower: moving the client token store into the broker hat rewrote its field
# doc, and the router token hat's registration line, cited by number with no
# root, went with the old wording. R2874 found it as a red gate at HEAD before
# its own diff touched a citation.
# R2934 — 89 -> 80, DOWNWARD by the removals `c867f7b8` made when it deleted
# the RouteTable engine's modules; measured at the red tip, not chosen.
# Item 751 (the multicast designated router) -- 80 -> 78, DOWNWARD by a removal:
# the doc of the deleted election function cited the router hat's election by
# line number with no root, twice, and the text that replaced it cites nothing
# upstream. Read off the gate at the red tip, not chosen.
# 76 -> 74, DOWNWARD by two removals: the last stale line (the audit note on
# the router answering a second history subscriber, now anchored with its root
# in the broker hat), and the time crate's note that denied a publish auto-stamp
# while citing the session's publish path by number, deleted with the denial.
ROOTLESS_LINE_BUDGET = 74
# R2862 — 36 -> 35. The auth segment's helpers moved into the shared POSIX
# segment module, and the retry-count note that named the upstream segment file
# with no root went with them; its replacement is anchored.
# R2934 — 35 -> 27, the same `c867f7b8` module deletion as ROOTLESS_LINE_BUDGET.
# 26 -> 25: the reply sink's two root-less mentions of the session API went with the
# sink's rework, and the reply hold that took its place names it once.
ROOTLESS_BARE_BUDGET = 25
#: Root-less LINE citations whose file EXISTS at the pin but whose line number
#: is past its end -- 1.5.0 line numbers on files that shrank. Measured, not
#: chosen, and graded only by the RESOLUTION arm (it takes a checkout to know).
#: See `_rootless_finding` for why this is a ratchet and the gone-path case is
#: a finding.
#: Zero: every such citation has been re-anchored with its root, and a new one
#: reds. Cite a line as `path` @ `needle` with its root instead.
ROOTLESS_STALE_LINE_BUDGET = 0
#: Occurrences under a DERIVED candidate segment this axis does not yet grade.
#: This is the residue of open debt 647 made monotone rather than argued: it
#: can only shrink, so declaring a segment forces it down in the same commit,
#: and writing a NEW root-less citation of an undeclared segment reds.
#: R2350 — 672 -> 671. The `storage-history` round rewrote its own upstream
#: citations into the anchor form, and one of them was pico's `z_get` example
#: cited as a root-less fragment. It is now written with its IN-TREE root
#: (`vendor/zenoh-pico/...`), which is where that file actually lives here, so
#: the occurrence left this residue rather than moving between buckets.
#: R2371 — 671 -> 668. The same `transport-stats` rewrite: its module doc carried
#: three root-less citations into the transport-side stats module and its link /
#: rx call sites (`unicast/universal/...`), all naming 1.5.0 paths that are gone
#: at the pin. They did not move between buckets — the claims they supported were
#: re-measured and re-anchored on the stats crate, so the occurrences left the
#: root-less population outright.
#: R2422 — 668 -> 661. The same `session-extqos` re-measurement: seven root-less
#: citations under UNGRADED first segments supported that atom's claims about
#: where the handshake outcome is applied and where egress selection reads it.
#: Every one named a line that had MOVED at the pin — the two `link.reconfigure`
#: sites, the egress `select`, the acceptor's src-endpoint seed, the `prio`/`rel`
#: metadata keys — and being root-less, nothing graded any of them. They were
#: re-anchored WITH their roots, so the occurrences left this residue rather than
#: moving between buckets. (Their paths are described rather than spelled, for the
#: reason the LINE_BUDGET note above now carries.)
#: R2634 — 660 -> 659. The router-hat demo host's weight-install block was
#: rewritten to drive the config seam instead of translating rows inline, and
#: the root-less citation that block carried went with the prose it annotated.
#: Down is the direction this arm wants; the replacement text cites upstream in
#: the rooted `path` @ `needle` form, which lands in the anchored bucket rather
#: than here.
#: R2665 — 659 -> 658. `accept_loop.rs`'s reconcile doc carried a root-less
#: line-form citation of a zenoh orchestrator symbol that occurs ZERO times at
#: the pin, on a line that is the middle of an ordinary peer-connect loop. (The
#: retired path is NOT quoted here, for the reason the note below records: doing
#: so re-adds the occurrence being removed — measured, this budget bounced
#: straight back to 659 on the first attempt.) It was stale in the way these
#: ratchets cannot see: the path resolved and the line was inside the file, so
#: every arm passed. The replacement names what upstream actually does in the
#: rooted `path` @ `needle` form, so the occurrence leaves this bucket for the
#: anchored one. Registered as open debt 769 — the line-form population is
#: verified for PATH and end-of-file only, never for whether the line supports
#: the claim, and this is ONE measured instance of 288, not a survey of them.
# 658 -> 657 (R2687), the same repair seen from the residue axis: the citation
# that gained a root left the ungraded-candidate bucket with it.
# 657 -> 656 (R2755). ⚠ THE ROUND THAT PAID THIS DID NOT WRITE THE CITATIONS IT
# PAID FOR, and that is a property of this axis rather than an accident. The
# candidate set is DERIVED from the directory components of the tree's rooted
# citations, so writing ONE correctly-rooted citation in a directory nothing had
# cited with its root before teaches this axis a new segment — and every
# pre-existing root-less token under that segment becomes visible at once.
# MEASURED: R2750's `b5716558` added `io/zenoh-links/zenoh-link-quic/src/
# unicast.rs` @ `fn get_fd`, in the exact anchored form this gate asks for, and
# the residue rose by 15 in files that commit never opened. Rooting the
# `zenoh-link-quic` occurrences then made `zenoh-link-quic_datagram` a candidate
# the same way, for 5 more. The gate's refusal says "This commit ADDED one ...
# give it its root", which is true of neither the commit nor the text; open
# debt 799 holds what that costs a reader.
# 656 -> 653 (R2800): three line-form citations of the backend-traits `get` /
# `get_all_entries` signatures, re-anchored with their root on the lines that
# declare them when the read seam took upstream's owned, fallible shape.
# 653 -> 652 (R2801): the old filesystem backend's module doc cited the storage
# manager's service module by a root-less line range; the doc went with the
# backend it described, and the rewrite states that fact by symbol instead.
# 652 -> 651 (R2810): the `rel=0` constant's doc cited `Reliability`'s
# discriminants by a root-less line range; the constant went when the locator
# learned to parse `rel` as upstream does, and its replacement cites
# `impl FromStr for Reliability {` with its root.
# 651 -> 649 (R2850, paid by R2852): R2850 deleted the router's separate
# ingress face and rewrote the egress face's docs, and root-less line
# citations went with that text (among them the udp multicast link's
# `multicast.rs:316-347` range and the multicast establishment's
# `establishment.rs:54`). Its commit did not lower this budget; the next
# round measured 649 at that commit's tip, before touching any of these files.
# 649 -> 648 (R2892, paid by R2894): the peer forwarder's stamp moved out of
# `forward_push`, and its comment's root-less line citation of the dispatcher's
# stamp went with it; the text that replaced it cites `treat_timestamp!(` with
# its root.
# 648 -> 626 (R2934): the RouteTable engine's modules, deleted by `c867f7b8`,
# carried these root-less occurrences; that commit did not lower the budget.
# 626 -> 621 (R2944): measured, not derived. `55fa9e49` (R2943's landed tip)
# already measured 625 — one removal landed with no budget move, the same
# unpaid shape as `c867f7b8`'s — and R2944 retired four more with the
# node-wide QoS band's docs (two line citations of zenoh's endpoint metadata
# constants, one of its priority-range parser with its neighbour) and the
# locator doc's line citation of the endpoint's priority-range selection, all
# rewritten with rooted citations or dropped. (Written without the line
# spellings on purpose: a budget note that repeats them is counted by the
# scan it budgets.)
# 621 -> 623 (R2945): a RAISE, and the one kind this ratchet can owe. R2944's
# row in `docs/hosted-red-acks.md` (`73dc025e`, landed) quoted a hosted log's
# two dispatcher module paths with no root. That file is an append-only record
# -- a row is corrected by a new row, never edited -- so the two occurrences
# cannot be given roots; the store's ledger is skipped for exactly that reason,
# and this file is not. Measured on a copy with those two paths rooted: this
# budget and the total below return to 621 / 728, and the bare-form budget then
# reads 59 / 57, so the only form that would have passed is `path` @ `needle`.
# An ack row is graded with `--check` on the tree BEFORE it is committed;
# `--prose` does not read this axis.
# 623 -> 621 (R3042): measured, and the two occurrences are the ones the line and
# bare budgets above lost in the same move: the moved comment's two root-less
# citations of the transport's receive callback and its shared-memory predicate,
# rewritten with a root and a needle. (Written without their spellings on purpose.)
#
# THE RESIDUE BUDGET IS A TABLE, ONE ROW PER SEGMENT (open debt 799). Everything
# above tracks ONE figure -- the sum of the rows below, 621 when the table was
# cut -- and the notes keep that figure's name for history. The sum could not
# say who moved it: a rooted citation in a directory nothing had cited with its
# root teaches this axis a NEW segment and pulls the root-less tokens already
# under it into the count, in files the commit never opened (R2755: +14 from one
# correct line, then +5 more when the repair exposed the next segment). The
# refusal said "this commit ADDED one", true of neither the commit nor its text.
# Per-segment rows make the same movement legible: a missing row is an EXPOSED
# segment and the refusal names the rooted citation that taught it, a rising row
# is a token written under a known segment, a falling row is a repair. The sum
# is `rootless_undeclared_budget()`, derived so the two cannot disagree.
#
# A row is a MEASUREMENT seeded where the tree stood, never a target. Rows only
# fall; a row that reaches zero is deleted; a segment that gets DECLARED loses
# its row (its tokens are graded by the line and bare budgets instead).
ROOTLESS_RESIDUE_BY_SEGMENT: dict[str, int] = {
    "auth": 5,
    # 4 -> 3: a root-less citation of the transport codec went with the code the merged lanes
    # removed from the session drive.
    "codec": 3,
    # 48 -> 47: the router forwarder's note on its forward-path stamp, rewritten when the
    # stamp moved to the first route with a destination, cites the dispatcher's
    # `if !route.is_empty()` with its root in place of a root-less line citation.
    # 47 -> 46: a root-less mention of the dispatcher went with the code it described.
    "dispatcher": 46,
    "establishment": 33,
    "ext": 13,
    "lowlatency": 3,
    "memory_backend": 11,
    "protocol": 7,
    # 4 -> 2: two went with the query views lane S11 (value records) replaced.
    "replication": 2,
    # 2 -> 1: the codec gate's transport-OAM count, retaken at the 1.10.2 pin, cites
    # the gossip OAM sender with its root and a needle.
    "routing": 1,
    "runtime": 1,
    # 25 -> 23: two went with the query views lane S11 (value records) replaced.
    "storages_mgt": 23,
    # 75 -> 74: a root-less citation of the unicast link went with the same removal.
    "unicast": 74,
    "universal": 6,
    "zenoh-backend-traits": 8,
    "zenoh-codec": 40,
    "zenoh-config": 12,
    "zenoh-link": 1,
    "zenoh-link-commons": 4,
    "zenoh-link-tcp": 2,
    "zenoh-link-tls": 5,
    # 11 -> 7: the session core's locator no longer reads the multicast TTL and join keys
    # (the group locator does), and its four root-less citations of them went with that code.
    "zenoh-link-udp": 7,
    "zenoh-link-ws": 2,
    "zenoh-plugin-rest": 2,
    "zenoh-plugin-storage-manager": 4,
    # 42 -> 41: the same count cites the transport body's random generator with its
    # root and a needle.
    # 41 -> 40: one went with the code the twelfth pico ABI integration removed.
    # 40 -> 38: the locator grammar, moved into its own module with a third citation of the
    # endpoint module, cites all three with their root and a needle.
    # 38 -> 36: two went with the query views lane S11 (value records) replaced.
    "zenoh-protocol": 36,
    "zenoh-runtime": 2,
    "zenoh-util": 3,
}


def rootless_undeclared_budget() -> int:
    """The residue budget as one figure: the sum of the per-segment rows."""
    return sum(ROOTLESS_RESIDUE_BY_SEGMENT.values())


#: EVERY root-less occurrence, graded or not: `rootless_line + rootless_bare +
#: residue`. One ratchet over the union of the three above, and it exists
#: because those three CANNOT express the invariant that matters.
#:
#: Item 649 recorded the hole precisely: "this is a distinction the gate cannot
#: draw mechanically". A round that DECLARES a segment makes existing citations
#: visible, so the two root-less budgets rise -- and a round that WRITES a new
#: root-less citation of a declared segment raises exactly the same numbers.
#: The gate's own message says only "never raise the budget", so telling the
#: two apart was left to a human writing a sentence in a commit, which is the
#: shape rule (10) exists to refuse.
#:
#: The two are not alike at all under this total. A DECLARATION conserves it:
#: the occurrence leaves the residue and arrives in a bucket, one out and one
#: in. A NEW CITATION does not: nothing leaves, so the total rises and the
#: gate reds whatever the individual budgets were set to. So a declaring round
#: no longer argues -- it moves three numbers and leaves this one alone, and
#: that IS the proof. R2322 is the first: 731 -> 672 residue against 59 -> 98
#: and 16 -> 36, and 806 unchanged.
#:
#: Down is the direction we want and it means a citation was REPAIRED -- given
#: its root (it becomes an ordinary rooted citation) or marked `@ REMOVED`
#: (the absence arm grades it instead). Lower this in that same commit.
#:
#: ⚠ It can also move when the CANDIDATE SET does, since the residue is
#: derived: a new rooted citation naming a directory this tree had never cited
#: promotes that segment to a candidate and its root-less tokens become
#: visible. That is a real event and reds correctly -- it is R2317's finding
#: happening again, one segment at a time.
#: R2350 — 806 -> 805, the same single occurrence as the budget above: pico's
#: `z_get` example given its in-tree root. The total falls because the citation
#: left the root-less population entirely, which is the one direction this
#: number is allowed to move.
#: R2371 — 805 -> 802, the same three occurrences as the budget above: the
#: `transport-stats` module's root-less 1.5.0 citations, retired rather than
#: rerooted, because the paths they named do not exist at the pin.
#: R2422 — 802 -> 795, the same seven occurrences as the budget above: the
#: `session-extqos` claim surface's root-less citations, re-anchored with their
#: roots rather than retired, so they left the root-less population entirely.
#: R2577 — 794 -> 791, the same three occurrences as the budget above: the dead
#: router-hat claim, re-anchored with its root onto the hats that actually carry
#: the filter, so they left the root-less population rather than moving between
#: its halves. (Named in prose here for the reason that entry records: quoting
#: the retired path would re-add the occurrence being removed.)
#: R2578 — 791 -> 790, the same single occurrence as the budget above.
#: R2578 — 790 -> 789, the same single occurrence as the budget above.
#: R2634 — 789 -> 788, the same single occurrence as the budget above.
#: R2665 — 788 -> 787, the same single occurrence as the budget above.
# 787 -> 785 (R2687). TWO, where the line and residue axes each moved by one —
# the rewrite replaced both peer accessors, and the queryable twin's doc carried
# a root-less citation of its own. The total is the axis that cannot be moved by
# declaring a segment, so a fall here is always a citation genuinely rooted or
# marked @ REMOVED; these were rooted.
# 785 -> 784 (R2755): twenty citations gained their root, and two of those were
# RE-POINTED rather than merely prefixed — `get_quic_addr` / `get_quic_host` and
# the QUIC endpoint internals live under `io/zenoh-link-commons/src/quic/` at
# this pin, not under `zenoh-link-quic/src/`, so the old paths named a file the
# pin does not have. ⚠ A root-less citation hides that: nothing resolves it, so
# a path that has MOVED reads exactly like one that has not.
# 784 -> 781 (R2800): the same three occurrences as the budget above, rooted
# rather than retired, so they left the root-less population entirely.
# 781 -> 780 (R2801): the same single occurrence as the budget above, retired
# with the doc that carried it.
# 780 -> 779 (R2810): the same single occurrence as the budget above, retired
# with the constant whose doc carried it.
# 779 -> 777 (R2850, paid by R2852): the same two occurrences as the budget
# above, retired with the text R2850 deleted.
# 777 -> 776 (R2862): the auth segment's note on where upstream's segment used
# to live named the array module with no root; R2862's rooted citation of a
# sibling module made that directory a graded segment, and the note now carries
# its root and an anchor.
# R2871 — 776 -> 774, the same two line-form removals as ROOTLESS_LINE_BUDGET.
# R2874 — 774 -> 773, the same R2873 line-form removal as ROOTLESS_LINE_BUDGET.
# R2894 — 773 -> 772, the same R2892 removal as ROOTLESS_UNDECLARED_BUDGET.
# R2934 — 772 -> 733, the `c867f7b8` module deletion's line and bare removals.
# R2944 — 733 -> 728, the same five removals as ROOTLESS_UNDECLARED_BUDGET.
# R2945 — 728 -> 730, the same frozen ack row as ROOTLESS_UNDECLARED_BUDGET.
# R3042 — 730 -> 728, the same two removals as ROOTLESS_UNDECLARED_BUDGET.
# Integration of 2026-10-10 — 728 -> 727, the single `transport` occurrence a
# worker's rewrite gave its root (the per-segment row went 32 -> 31 with it).
# R3494 — 727 -> 725, the two `key_expr` occurrences (`key_expr/...` paths a reason cites) that
# now resolve to a tracked file, the `zenoh-keyexpr` crate's own `key_expr` module; its row left
# the per-segment table with them.
# R3538 — 725 -> 677, the `core` and `transport` occurrences (48) that now resolve to the
# `zenoh-protocol` crate's own modules of those names; their rows left the table with them.
# R3540 — 677 -> 656, the 21 `common` occurrences that resolve to that crate's `common` module.
# R3706 — 504 -> 502, the two `builders` occurrences (`builders/...` paths a reason cites) that now
# resolve to a tracked file, the top crate's own `api/builders` directory; its row left the table.
# Item 751 -- 502 -> 500, the same two line-form removals as ROOTLESS_LINE_BUDGET.
# 484 -> 483, the citation of the TLS link's utility file in the base64 dependency's manifest
# comment, which left `wz-runtime-tokio` when the PEM readers moved to `wz-tls-pem`.
# 483 -> 482, the `unicast` row 77 -> 76 with it: the config reader's note on the acceptor's
# handshake sizes, a line-form citation at an old release, left with the rewrite that offers the
# frame SN width the file names (ef13546679).
# 482 -> 480, the same two line-form removals as ROOTLESS_LINE_BUDGET.
# 480 -> 478, the `establishment` row 34 -> 33 and the `ext` row 14 -> 13: the
# driver loop's note on the refused shared-memory extension was rewritten
# without its two root-less citations, and the four root-less `unicast` tokens
# the establishment-reject tests that came with it were written with now carry
# their root and a needle.
# 478 -> 475, the `lowlatency` row 4 -> 3, the `unicast` row 76 -> 75 and the
# `universal` row 7 -> 6: the inbound dispatch test's note on the link and
# transport close paths was rewritten without its three root-less line
# citations, and the two root-less needle citations the close-scope work wrote
# under `unicast` and `universal` (the receiver's session-scope branch, the
# link's own close) now carry their root. (Written without their spellings on
# purpose.)
# 475 -> 474, the `dispatcher` row 48 -> 47: the router forwarder's stamp note now cites
# the dispatcher's empty-route test with its root and a needle.
# 474 -> 472, the `routing` row 2 -> 1 and the `zenoh-protocol` row 42 -> 41: the
# codec gate's transport-OAM count, retaken at the 1.10.2 pin, cites both with roots.
# 472 -> 470, the root-less bare budget 26 -> 25 and the `dispatcher` row 47 -> 46.
# 470 -> 466, the `zenoh-link-udp` row 11 -> 7: the multicast TTL and join keys left the
# session core's locator for the group locator, and four root-less citations went with them.
# 466 -> 465, the `zenoh-protocol` row 41 -> 40: one went with the code the twelfth pico
# ABI integration removed.
# 465 -> 461, the `codec` row 4 -> 3, the `unicast` row 75 -> 74 and the `zenoh-protocol` row
# 40 -> 38, as noted on each row.
# 461 -> 455, the `replication`, `storages_mgt` and `zenoh-protocol` rows two each, as noted
# on each row.
ROOTLESS_TOTAL_BUDGET = 455

#: The pico axis's two legacy forms, held both ways like `LINE_BUDGET`. MEASURED
#: when the axis landed, by reading `PICO_LINE_CITE` and the plain path pattern
#: with GNU grep over `tracked_files()`: 796 pico path tokens, of which 311 carry
#: a line, 359 sit in an anchored citation (`PICO_ANCHOR_CITE`, read with the
#: file as one record so a wrapped citation counts), and 126 are bare. Every one
#: of the 359 needles and every line and bare path was then looked up in the
#: submodule at the gitlink's commit; seven did not resolve and were repaired in
#: the same commit, so the axis lands with no finding. Part of the bare count is
#: not prose: a build or test script naming a pico source file is a bare token
#: too, and is held by the same ratchet, since a path that moved breaks it the
#: same way.
#: 311 -> 309: two line citations of pico sources went with the code they annotated.
#: 309 -> 308: the write-filter citations of the peer tables written as anchors.
#: 308 -> 307: integration wave int-1202 left one pico line citation fewer.
#: 307 -> 306: lane U6c (query rows own their Final) left one fewer.
#: 306 -> 304: two went with the query views lane S11 (value records) replaced.
PICO_LINE_BUDGET = 304
#: 126 -> 125: a bare pico path went with the door bodies the merged lanes deleted.
PICO_BARE_BUDGET = 125
#: The basename axis, held both ways. MEASURED with the same grep: 2079
#: `BASENAME_LINE_CITE` tokens over `tracked_files()`, of which 1187 name a file
#: no `git ls-files` path ends in (530 `.c`, 280 `.h`, 378 `.rs`). Tracking a
#: new file whose name one of them uses moves that token out of this count; the
#: refusal says so, and the number moves down with it.
#: 1187 -> 1186: the interest body codec's note that bits 5 and 6 were pico's
#: CURRENT and FUTURE went with the claim, which was wrong, and its line
#: citation of pico's network header with it.
#: 1186 -> 1184: two basename line citations went with the code they annotated.
#: 1184 -> 1183: one more went with the code the int-fix lanes removed.
#: 1183 -> 1180: the serial locator grammar, moved into its own module, cites pico's
#: serial parser and tty open by rooted path and needle instead of by file name and line.
#: 1180 -> 1170: ten went with the code the twelfth pico ABI integration removed.
#: 1170 -> 1169: a pico transport line citation went with the code it annotated.
#: 1169 -> 1164: line citations of foreign files went with the code they annotated.
#: 1164 -> 1162: the vendored copy of tokio left the tree, and with it the file names that had
#: kept 61 citations out of this count (the storage replication notes' citations of upstream's
#: replication core, the uhlc id module's, a massif fixture frame and a census row of a deleted
#: lane). 60 are now a rooted path and a needle, the fixture frame carries no line table and the
#: row names the commit that deleted its subject. Three more went with code the merged lanes
#: removed.
#: 1162 -> 1161: the session core's manifest cites upstream's replication core by rooted path
#: and needle on its bincode test dependency.
#: 1161 -> 1160: integration wave int-1202 left one basename line citation fewer.
#: 1160 -> 1159: S7 rows 9 and 158 no longer cite the deleted registry/owed.rs.
#: 1159 -> 1131: zext.h split into the zext/ headers, whose notes name the codes by ZEXT_ERR_*.
#: 1131 -> 1129: origin/main merged into the release integration removed two.
#: 1129 -> 1127: origin/main cfb52e6f13 merged into the release integration: two went with the
#: code lane S11 (value records) replaced.
BASENAME_LINE_BUDGET = 1127

#: A LIVE invocation of the RESOLUTION arm. R2242 split this gate in two and,
#: in doing so, made `--resolve` a flag someone can simply stop passing: delete
#: the Layer Z line and the form arm goes on printing "DEFERRED to Layer Z"
#: while nothing resolves anything and every lane stays green. That is
#: condition (3) -- a skip must not report green -- defeated one level up, by
#: the very split that exists to honour it. So the arm that DEFERS is the arm
#: that has to prove the deferral arrives somewhere.
RESOLVE_WIRED = re.compile(r"upstream_citation_anchor_gate\.py\s+--check\s+--resolve")


def resolution_arm_is_wired(root: pathlib.Path) -> bool:
    """Does this tree still RUN the half the form arm defers?

    NON-COMMENT lines only. `lane-reach` paid for that distinction one file
    over -- "a stem named ONLY inside a run-ci comment is not run by it" -- and
    here it is a live case rather than a hypothetical: Layer C0's own comment
    block discusses resolving at length without invoking it. Counting prose
    would make this check satisfiable by the sentence that describes the
    problem. Measured on this tree while the check was being written: one live
    invocation, zero comment-only mentions, and the C0 block carries no literal
    of the flag -- so deleting the Layer Z line really does flip it.

    Checked HERE rather than by a separate Layer C0 lint on purpose. A second
    lint would be a second derivation of "is the resolution arm wired", and two
    derivations can disagree -- which is exactly why `upstream_root()` reuses
    `upstream_anchors()` instead of discovering the pin a second time.

    An ABSENT `run-ci.sh` answers False, not "not applicable": a tree that
    cannot be asked whether it wires the other arm has not answered yes.
    """
    runci = root / "scripts" / "run-ci.sh"
    if not runci.is_file():
        return False
    for line in runci.read_text(errors="replace").splitlines():
        if line.lstrip().startswith("#"):
            continue
        if RESOLVE_WIRED.search(line):
            return True
    return False


class Finding(typing.NamedTuple):
    where: str
    detail: str


def own_directory_names(files: list[str]) -> set[str]:
    """Every directory-name component of the given tracked paths -- the names
    that are THIS tree's, so a path beginning with one is not a claim about
    upstream. Split out so a caller whose scanned population is NOT the tracked
    tree (the store gate scans materialised reasons, flat files with no
    directories) can still be judged against the tree's own directory names.
    """
    own_dirs: set[str] = set()
    for f in files:
        own_dirs.update(pathlib.PurePosixPath(f).parts[:-1])
    return own_dirs


def rootless_candidates(
    root: pathlib.Path, files: list[str], own_dirs: set[str] | None = None
) -> set[str]:
    """Which first segments COULD spell an upstream path without its root?

    DERIVED, pin-free, from the tree's own root-anchored citations: every
    directory component of a path this tree already writes with its root is an
    upstream directory name by construction. Minus the roots themselves (they
    are not root-LESS) and minus any directory name of THIS tree, because
    `src/lib.rs` and `session/publisher.rs` are ours and naming them is not a
    claim about upstream.

    Pin-free is the point. The completeness check has to run in the FORM arm
    too -- that arm is what every hosted C0 job runs, and a residue graded only
    where a checkout exists is a residue graded almost nowhere.

    ⚠ MEASURED, because the looser rule was tried first and is wrong: dropping
    the "component of a rooted citation" requirement and keeping only "not a
    directory of this tree" yields 80 segments and 203 tokens that match no
    upstream file -- and almost all of that is not upstream at all (SCE's
    `sce-build/...`, this repo's own gate fixtures `alpha/...` and `beta/...`,
    `OUT_DIR/...`). A check that reports those has stopped being about
    citations. The component rule admits none of them.
    """
    return set(rootless_candidate_teachers(root, files, own_dirs))


def rootless_candidate_teachers(
    root: pathlib.Path, files: list[str], own_dirs: set[str] | None = None
) -> dict[str, list[str]]:
    """Each candidate segment, with the files whose ROOTED citations teach it.

    This is `rootless_candidates` with its provenance kept. The derivation is
    what makes the residue ratchet unattributable: one correctly rooted
    citation in a directory nothing had cited with its root before turns that
    directory name into a candidate, and every root-less token already under it
    becomes visible at once (open debt 799). The set alone cannot say WHICH
    file did that, so a refusal built from the set can only blame the commit's
    own text. The teachers are what let the refusal name the file that exposed
    the segment, which is a different file from the ones that hold the tokens.
    """
    # `own_dirs` is the tree's directory names. Omitted, it is derived from
    # `files`, which is right exactly when `files` ARE the tracked tree.
    if own_dirs is None:
        own_dirs = own_directory_names(files)
    roots = set(UPSTREAM_ROOTS)
    teachers: dict[str, set[str]] = {}
    for rel in files:
        try:
            text = cited_text(root / rel)
        except (OSError, UnicodeError):
            continue
        for pat in (BARE_CITE, LINE_CITE, ANCHOR_CITE):
            for m in pat.finditer(text):
                for seg in pathlib.PurePosixPath(m.group(1)).parts[:-1]:
                    if seg not in own_dirs and seg not in roots:
                        teachers.setdefault(seg, set()).add(rel)
    return {seg: sorted(rels) for seg, rels in teachers.items()}


def segment_occurrences_by_file(
    root: pathlib.Path, files: list[str]
) -> dict[str, collections.Counter[str]]:
    """For each FIRST SEGMENT that begins a path-like token, how many times it
    does so in each file. One pass, because three callers want slices of the
    same tally: the residue wants the segments this axis does not grade, `run`
    wants the ones it does, and the refusal wants WHERE a segment's tokens are.

    ⚠ A path marked `@ REMOVED` is EXCLUDED, because it is graded -- by the
    absence arm, which reds if upstream brings it back. Leaving it in would make
    the residue mean two different things at once ("not graded" and "graded by
    the other arm"), and would charge item 649 for work item 651 already did.
    Measured when this was missed: marking the five live sites left the residue
    unchanged at 736 instead of dropping it to 731.
    """
    by_seg: dict[str, collections.Counter[str]] = {}
    for rel in files:
        try:
            text = cited_text(root / rel)
        except (OSError, UnicodeError):
            continue
        text = GONE_CITE.sub(lambda m: " " * len(m.group(0)), text)
        for m in _ANY_TOKEN.finditer(text):
            by_seg.setdefault(m.group(1), collections.Counter())[rel] += 1
    return by_seg


def first_segment_occurrences(
    root: pathlib.Path, files: list[str]
) -> collections.Counter[str]:
    """How often does each FIRST SEGMENT begin a path-like token, summed over
    the files. See `segment_occurrences_by_file` for what is excluded.
    """
    return collections.Counter(
        {seg: sum(per.values())
         for seg, per in segment_occurrences_by_file(root, files).items()}
    )


def rootless_residue_by_segment(
    root: pathlib.Path, files: list[str], own_dirs: set[str] | None = None
) -> dict[str, int]:
    """The residue, segment by segment: every candidate segment this axis does
    not grade that has at least one root-less token under it. A segment with
    none is absent rather than zero, so the mapping is exactly the rows a
    per-segment budget has to carry.
    """
    cands = set(rootless_candidates(root, files, own_dirs)) - set(ROOTLESS_SEGMENTS)
    if not cands:
        return {}
    tally = first_segment_occurrences(root, files)
    return {seg: tally[seg] for seg in sorted(cands) if tally[seg]}


def rootless_undeclared(
    root: pathlib.Path, files: list[str], own_dirs: set[str] | None = None
) -> int:
    """How many occurrences sit under a candidate segment this axis does not
    grade? The residue, sized rather than described.
    """
    return sum(rootless_residue_by_segment(root, files, own_dirs).values())


def residue_ratchet_report(
    budget: dict[str, int],
    measured: dict[str, int],
    teachers: dict[str, list[str]],
    by_file: dict[str, collections.Counter[str]],
    declared: tuple[str, ...] | set[str],
    *,
    budget_name: str,
) -> list[str]:
    """One refusal paragraph per segment whose residue differs from its row.

    THE RESIDUE IS RATCHETED PER SEGMENT, NOT AS ONE SUM (open debt 799). The
    sum cannot say who made it move: a commit that writes ONE rooted citation
    in a directory nothing had cited with its root teaches this axis a new
    segment and pulls every pre-existing root-less token under it into the
    count, in files that commit never opened. The old refusal said "This commit
    ADDED one", which was true of neither the commit nor its text, and a
    session that believed it split the tree three ways, measured eight commits,
    found a delta of zero and gave up on attribution. A row per segment turns
    the same number into three distinguishable events:

      * a segment with NO row -- newly a candidate. The cause is a rooted
        citation, and the refusal names its file and the files holding the
        tokens it exposed.
      * a segment whose count ROSE -- a root-less citation was written (or
        moved) under a segment already known.
      * a segment whose count FELL, or whose row has no subject any more.

    Repairing an exposure is not a one-step edit and the text says so: rooting
    the exposed tokens can expose the next segment, because the tokens are
    rooted with paths that teach their own directories. R2755 met it twice in
    one round (the QUIC link, then its datagram sibling). The repair is a fixed
    point, and a refusal that stops at the first step invites a round per step.
    """
    declared = set(declared)

    def where(seg: str, limit: int = 4) -> str:
        per = by_file.get(seg)
        if not per:
            return "(no file holds one any more)"
        top = sorted(per.items(), key=lambda kv: (-kv[1], kv[0]))
        shown = ", ".join(f"{f} x{n}" for f, n in top[:limit])
        more = len(top) - limit
        return shown + (f" and {more} more file(s)" if more > 0 else "")

    def taught_by(seg: str, limit: int = 3) -> str:
        files = teachers.get(seg, [])
        if not files:
            return "no rooted citation"
        shown = ", ".join(files[:limit])
        more = len(files) - limit
        return shown + (f" and {more} more" if more > 0 else "")

    out: list[str] = []
    for seg in sorted(set(budget) | set(measured)):
        want, got = budget.get(seg, 0), measured.get(seg, 0)
        if want == got:
            continue
        if seg in declared:
            out.append(
                f"segment `{seg}` is DECLARED in ROOTLESS_SEGMENTS, so its "
                f"occurrences are graded by the line and bare budgets and "
                f"have no residue row: delete its row from {budget_name}."
            )
        elif seg not in budget:
            out.append(
                f"NEW candidate segment `{seg}`: {got} root-less occurrence(s) "
                f"now count and the budget has no row for it. A segment becomes "
                f"a candidate when a ROOTED citation names a directory of that "
                f"name -- here {taught_by(seg)} -- so these tokens may have "
                f"been in the tree all along and merely become VISIBLE; they "
                f"sit in {where(seg)}. The exposing citation and the tokens "
                f"are usually in different files, so the commit's own text is "
                f"not the place to look. Give each token its root in the "
                f"`path` @ `needle` form, and repeat until no new segment "
                f"appears (rooting them can expose the next segment -- the "
                f"repair is a fixed point). Adding the row is not the repair."
            )
        elif got == 0 and seg not in measured:
            out.append(
                f"segment `{seg}` has a budget of {want} but no root-less "
                f"occurrence under it counts any more -- it is no longer a "
                f"candidate (the last rooted citation that taught it is gone) "
                f"or every token was given its root: delete its row from "
                f"{budget_name}."
            )
        elif got > want:
            out.append(
                f"segment `{seg}` grew from {want} to {got} root-less "
                f"occurrence(s): one was written under a segment this axis "
                f"already knows. They sit in {where(seg)}. Give the new one "
                f"its root, in the `path` @ `needle` form; never raise the row."
            )
        else:
            out.append(
                f"segment `{seg}` fell from {want} to {got} root-less "
                f"occurrence(s), which is the direction we want: set its row "
                f"in {budget_name} to {got} in this same commit so the ratchet "
                f"holds."
            )
    return out


def upstream_roots_missing(
    root: pathlib.Path, files: list[str], ref: pathlib.Path
) -> set[str]:
    """Pin top-level directories this tree CITES but `UPSTREAM_ROOTS` omits.

    The declared list is judged here rather than derived at import, and the
    reason is the arm split: `_PATH` is a module constant the FORM arm needs,
    and the form arm has no checkout to derive from. So the list is DECLARED and
    this -- in the RESOLUTION arm, which has the pin -- is the separate
    derivation that keeps the declaration honest. That is the R2194 shape: a
    declared table is an escape hatch unless something else judges it.

    ⚠ "CITES" is load-bearing. The condition is not "every pin top-level
    directory is declared" but "every one the tree actually names is". `ci` is a
    pin top-level directory with zero citations here, and demanding it would add
    a root with no subject -- the residual R311y794 removed from the SPDX list
    for the same reason. So a directory earns its place by being named.

    The token scan is deliberately root-agnostic: it looks for `<dir>/...rs`
    where `<dir>` is a pin top-level name, which is what a citation of an
    undeclared root looks like BEFORE the root is declared. Declared roots are
    excluded because their citations are already graded.
    """
    top = {p.name for p in ref.iterdir() if p.is_dir() and not p.name.startswith(".")}
    undeclared = top - set(UPSTREAM_ROOTS)
    if not undeclared:
        return set()
    pat = re.compile(
        rf"(?<![\w/.-])({'|'.join(re.escape(d) for d in sorted(undeclared))})"
        r"/[\w/.-]+\.rs"
    )
    seen: set[str] = set()
    for rel in files:
        try:
            text = cited_text(root / rel)
        except (OSError, UnicodeError):
            continue
        for m in pat.finditer(text):
            seen.add(m.group(1))
    return seen


def rootless_locations(ref: pathlib.Path) -> dict[str, tuple[pathlib.Path, ...]]:
    """Where COULD each DECLARED segment live at the pin? Globbed, never
    written down -- a location constant here would be a second copy of
    upstream's layout, and the one thing this gate knows about upstream is
    that it moves.

    EVERY directory is returned, not the unique one, and that is the R2322
    change (open debt 649). This function used to answer `None` for a segment
    the pin carries twice, which made the whole segment undeclarable; the
    per-citation rule in `_rootless_finding` is what replaced it, and it needs
    the candidates rather than a verdict about them. The refusal did not go
    away -- it moved to the citation, which is the thing that makes a claim.

    An EMPTY tuple means the pin has no such directory at all. That is a
    declaration with no subject and `run` fails on it whether or not the tree
    cites anything under it: a segment the pin does not have grades nothing,
    and a population of zero must not report green.
    """
    out: dict[str, tuple[pathlib.Path, ...]] = {}
    for seg in ROOTLESS_SEGMENTS:
        hits = sorted({p.parent for p in ref.glob(f"**/{seg}") if p.is_dir()})
        out[seg] = tuple(hits)
    return out


def tracked_files(root: pathlib.Path) -> list[str]:
    out = subprocess.run(
        ["git", "-C", str(root), "ls-files"],
        capture_output=True,
        text=True,
        check=True,
    ).stdout.split()
    return [f for f in out if not f.startswith(SKIP_PREFIXES)]


_TOML_ESCAPES = {
    "b": "\b", "t": "\t", "n": "\n", "f": "\f", "r": "\r", '"': '"', "\\": "\\",
}


def toml_decoded(text: str) -> str:
    """`text` with each TOML basic string's escapes replaced by the characters
    they stand for, and everything else -- comments, literal strings, keys and
    the delimiters themselves -- left as written.

    A citation in a TOML string is a claim made by the string's VALUE: that is
    what the generators emit and what a reader of the configuration reads, so a
    needle quoting C source written as `\\"a\\"` in a basic string names the
    `"a"` the source has. Read raw, the backslash would be looked for in the
    source and the needle would never resolve. A literal string has no escapes,
    so its backslash stays and is looked for as written."""
    out: list[str] = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if c == "#":
            end = text.find("\n", i)
            end = n if end < 0 else end
            out.append(text[i:end])
            i = end
        elif c == "'":
            delim = "'''" if text.startswith("'''", i) else "'"
            end = text.find(delim, i + len(delim))
            end = n if end < 0 else end + len(delim)
            out.append(text[i:end])
            i = end
        elif c == '"':
            multi = text.startswith('"""', i)
            delim = '"""' if multi else '"'
            out.append(delim)
            i += len(delim)
            while i < n and not text.startswith(delim, i):
                ch = text[i]
                if ch == "\n" and not multi:
                    break
                if ch == "\\" and i + 1 < n:
                    esc = text[i + 1]
                    if esc in _TOML_ESCAPES:
                        out.append(_TOML_ESCAPES[esc])
                        i += 2
                        continue
                    width = {"u": 4, "U": 8}.get(esc, 0)
                    digits = text[i + 2:i + 2 + width]
                    if width and len(digits) == width and all(
                            d in "0123456789abcdefABCDEF" for d in digits):
                        code = int(digits, 16)
                        if code <= 0x10FFFF:
                            out.append(chr(code))
                            i += 2 + width
                            continue
                    if multi and esc in " \t\r\n":
                        # A line-ending backslash: the value skips the
                        # whitespace and newlines up to the next character.
                        i += 1
                        while i < n and text[i] in " \t\r\n":
                            i += 1
                        continue
                out.append(ch)
                i += 1
            if multi:
                # Up to two quotes before the closing three belong to the value.
                while text.startswith('""""', i):
                    out.append('"')
                    i += 1
            if text.startswith(delim, i):
                out.append(delim)
                i += len(delim)
        else:
            out.append(c)
            i += 1
    return "".join(out)


def cited_text(path: pathlib.Path) -> str:
    """The text of a tracked file as its citations are read: a TOML file's
    basic strings decoded (`toml_decoded`), every other file as written."""
    text = path.read_text(errors="replace")
    return toml_decoded(text) if path.suffix == ".toml" else text


def upstream_root() -> pathlib.Path | None:
    """The pinned zenoh checkout, DERIVED through the discovery this tree
    already has rather than a second one of our own.

    `upstream_feature_census.upstream_anchors()` is the chain
    `build-zenohd.sh` mirrors -- an explicit `ZENOHD_SRC`, then the metadata
    beside the provisioned oracle, then the shallow clone, then the cargo git
    checkout, then the registry. Two derivations could disagree about WHICH
    upstream the tree means, and that disagreement is exactly what open debt
    578 was opened for.

    ⚠ THE VERSION IS CHECKED, and it is not optional. `upstream_anchors()`
    globs `~/.cargo/git/checkouts/zenoh-*/*/zenoh/Cargo.toml` and returns them
    SORTED, so a machine that still holds the previous pin's checkout offers it
    first -- measured here: the first draft of this gate resolved every citation
    against `49c8a53` (1.5.0) while the tree pins `c479f0c` (1.10.0), and
    reported a completely different finding set with no sign anything was
    wrong. A checkout whose manifest does not declare the pinned version is
    skipped, and running out of candidates is a FAIL rather than a fallback.
    """
    try:
        import upstream_feature_census as ufc
    except ImportError:
        return None
    want = ufc.UPSTREAM_VERSION
    for kind, path in ufc.upstream_anchors():
        if kind != "manifest" or not path.is_file():
            continue
        # `<root>/zenoh/Cargo.toml` -> `<root>`
        root = path.parent.parent
        if not (root / "commons" / "zenoh-protocol" / "src" / "lib.rs").is_file():
            continue
        if checkout_at_pin(root, want):
            return root
    return None


def checkout_at_pin(root: pathlib.Path, want: str | None = None) -> bool:
    """Whether a zenoh checkout declares the pinned version (`want`, by default
    `UPSTREAM_VERSION`), read the way `upstream_root` reads it: the `zenoh`
    crate's manifest, else the workspace manifest it inherits from.

    The one answer for every reader that keeps a checkout of its own (open-debt
    item 718): a hand-kept root that came before the version-keyed ones in a
    resolver's order won whatever release it held. A root whose version cannot
    be read is not at the pin.
    """
    if want is None:
        try:
            import upstream_feature_census as ufc
        except ImportError:
            return False
        want = ufc.UPSTREAM_VERSION
    for manifest in (root / "zenoh" / "Cargo.toml", root / "Cargo.toml"):
        if not manifest.is_file():
            continue
        m = re.search(
            r'^version\s*=\s*"([^"]+)"', manifest.read_text(errors="replace"), re.M
        )
        if m and m.group(1) == want:
            return True
    return False


def scan(
    files: list[str],
    root: pathlib.Path,
    ref: pathlib.Path,
    rootless_loc: dict[str, tuple[pathlib.Path, ...]] | None = None,
):
    """Every occurrence, in exactly one bucket. Returns (counts, findings).

    `rootless_loc` is every directory the pin gives each DECLARED segment, and
    `None` means "do not resolve the root-less axis" -- the form arm's shape,
    where the counts are still wanted but no path can be looked up.
    """
    counts = {"anchored": 0, "line": 0, "bare": 0, "rootless_line": 0,
              "rootless_bare": 0, "rootless_stale_line": 0, "gone": 0,
              "absent": 0}
    findings: list[Finding] = []
    lens: dict[str, int] = {}

    def nlines(rel: str) -> int:
        if rel not in lens:
            lens[rel] = len((ref / rel).read_text(errors="replace").splitlines())
        return lens[rel]

    for rel in files:
        try:
            text = cited_text(root / rel)
        except (OSError, UnicodeError):
            continue
        # THE ABSENCE MARKER IS MASKED FIRST, before every other form.
        #
        # Its span has to go for the same reason an anchored span does: the path
        # inside it would otherwise ALSO be counted as BARE (`ANCHOR_CITE` needs
        # a backticked needle, so it does not match this form and cannot mask
        # it). For the five live sites that would be harmless, since all five
        # are root-less and land in the residue -- but a ROOTED absence claim
        # would push `BARE_BUDGET`, which sits exactly on 60, up by one and red
        # the gate for saying something true. Masking here is what stops that,
        # and the selftest builds a ROOTED fixture precisely because the live
        # population cannot exercise this line.
        gone_spans: list[tuple[int, int]] = []
        for m in GONE_CITE.finditer(text):
            counts["gone"] += 1
            gone_spans.append(m.span())
            path = m.group(1)
            # `rootless_loc is None` is this scan's FORM-ARM signal (see the
            # parameter's docstring): count the occurrence, resolve nothing.
            # Sniffing `ref` instead would be a second, disagreeing derivation
            # of "is there a checkout", which is the mistake `upstream_root`
            # exists to avoid one function over.
            if rootless_loc is None:
                continue
            hits = list(ref.glob(f"**/{path}"))
            if hits:
                findings.append(
                    Finding(
                        rel,
                        f"`{path}` is marked @ REMOVED, but the pin HAS it at "
                        f"`{hits[0].relative_to(ref).as_posix()}`. The sentence "
                        "asserts an absence that is no longer true -- upstream "
                        "brought the path back, so re-read the claim (it is now "
                        "an ordinary citation, or it is wrong)",
                    )
                )
        if gone_spans:
            masked_g = list(text)
            for a, b in gone_spans:
                for i in range(a, b):
                    masked_g[i] = " "
            text = "".join(masked_g)

        # THE ABSENCE-OF-A-NEEDLE MARKER, masked for the same reason the one
        # above is: `ANCHOR_CITE` cannot match it (a word stands between the
        # `@` and the backtick), so without this its path is counted a second
        # time as BARE -- which is exactly how the live store came to sit seven
        # over a bare budget nothing was allowed to raise.
        absent_spans: list[tuple[int, int]] = []
        for m in ABSENT_CITE.finditer(text):
            counts["absent"] += 1
            absent_spans.append(m.span())
            path, needle = m.group(1), m.group(2)
            # `rootless_loc is None` is the FORM-ARM signal, as in the block
            # above: count the occurrence, resolve nothing.
            if rootless_loc is None:
                continue
            if not (ref / path).is_file():
                findings.append(
                    Finding(
                        rel,
                        f"`{path}` is marked @ ABSENT, but the pin has no such "
                        "file at all. That claim is about a path which is GONE, "
                        "and the marker for it is @ REMOVED -- this one asserts "
                        "that a file WHICH EXISTS no longer carries a needle",
                    )
                )
            elif needle in (ref / path).read_text(errors="replace"):
                findings.append(
                    Finding(
                        rel,
                        f"`{needle}` is BACK in `{path}` at the pin, so the "
                        "sentence asserting its absence has stopped being true. "
                        "A residual withdrawn because upstream dropped this is "
                        "live again -- re-read the claim, do not delete the "
                        "marker",
                    )
                )
        if absent_spans:
            masked_a = list(text)
            for a, b in absent_spans:
                for i in range(a, b):
                    masked_a[i] = " "
            text = "".join(masked_a)

        # ANCHORED next, and its spans are removed so the path inside an
        # anchor is not counted a second time as BARE.
        anchored_spans: list[tuple[int, int]] = []
        for m in ANCHOR_CITE.finditer(text):
            counts["anchored"] += 1
            anchored_spans.append(m.span())
            path, needle = m.group(1), m.group(2)
            if not (ref / path).is_file():
                findings.append(
                    Finding(
                        f"{rel}",
                        f"anchor cites `{path}`, which does not exist at the pin",
                    )
                )
                continue
            if needle not in (ref / path).read_text(errors="replace"):
                findings.append(
                    Finding(
                        f"{rel}",
                        f"anchor `{needle}` does not occur in `{path}` at the pin",
                    )
                )
        masked = list(text)
        for a, b in anchored_spans:
            for i in range(a, b):
                masked[i] = " "
        rest = "".join(masked)

        for m in LINE_CITE.finditer(rest):
            counts["line"] += 1
            path, n = m.group(1), int(m.group(2))
            if not (ref / path).is_file():
                findings.append(
                    Finding(rel, f"`{path}:{n}` names a file that is gone at the pin")
                )
            elif n > nlines(path):
                findings.append(
                    Finding(
                        rel,
                        f"`{path}:{n}` is past the end of that file "
                        f"({nlines(path)} lines) at the pin",
                    )
                )
        for m in ROOTLESS_LINE_CITE.finditer(rest):
            counts["rootless_line"] += 1
            got, stale = _rootless_finding(
                rel, m.group(1), int(m.group(2)), ref, rootless_loc, nlines
            )
            findings.extend(got)
            counts["rootless_stale_line"] += stale
        # LINE spans are masked in turn, so `path.rs:12` is not ALSO counted as
        # a bare mention of `path.rs`. Masking with spaces rather than deleting
        # keeps every offset stable across the passes.
        blank = lambda _m: " " * len(_m.group(0))  # noqa: E731
        without_lines = LINE_CITE.sub(blank, rest)
        without_lines = ROOTLESS_LINE_CITE.sub(blank, without_lines)
        for m in BARE_CITE.finditer(without_lines):
            counts["bare"] += 1
            path = m.group(1)
            if not (ref / path).is_file():
                findings.append(
                    Finding(rel, f"`{path}` names a file that is gone at the pin")
                )
        for m in ROOTLESS_BARE_CITE.finditer(without_lines):
            counts["rootless_bare"] += 1
            got, _ = _rootless_finding(
                rel, m.group(1), None, ref, rootless_loc, nlines
            )
            findings.extend(got)
    return counts, findings


class PicoCheckout(typing.NamedTuple):
    """What the pico axis can resolve against in one tree."""

    #: The submodule's working tree, when it is at the recorded commit.
    ref: pathlib.Path | None
    #: Whether this tree's index records the submodule at all.
    recorded: bool
    #: Why `ref` is None, for the notice.
    why: str


def pico_checkout(root: pathlib.Path) -> PicoCheckout:
    """The submodule checkout the pico axis resolves against.

    It is used only at the commit the index records for it: a submodule left at
    another commit would grade every citation against the wrong source, the
    mistake `upstream_root` refuses for the zenoh pin. Whether the index records
    it at all decides whether the axis has a subject (see `pico_verdict`).
    """
    try:
        staged = subprocess.run(
            ["git", "-C", str(root), "ls-files", "-s", "--", PICO_ROOT],
            capture_output=True, text=True, check=True,
        ).stdout.split()
    except (OSError, subprocess.CalledProcessError):
        staged = []
    if len(staged) < 2 or staged[0] != "160000":
        return PicoCheckout(None, False, f"this tree records no {PICO_ROOT} submodule")
    sub = root / PICO_ROOT
    if not (sub / ".git").exists():
        return PicoCheckout(None, True, f"{PICO_ROOT} is not checked out here")
    try:
        head = subprocess.run(
            ["git", "-C", str(sub), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return PicoCheckout(None, True, f"{PICO_ROOT} has no readable HEAD")
    if head != staged[1]:
        return PicoCheckout(
            None, True,
            f"{PICO_ROOT} is checked out at {head[:10]} and this tree records "
            f"{staged[1][:10]}",
        )
    return PicoCheckout(sub, True, "")


def scan_pico(
    files: list[str], root: pathlib.Path, pico_ref: pathlib.Path | None
) -> tuple[dict[str, int], list[Finding]]:
    """The pico axis: every occurrence in one of three buckets, and, when
    `pico_ref` is the submodule's checkout, a finding for each citation it does
    not support. The anchored spans are masked before the other two forms read
    the text, and the line spans before the bare form, as `scan` does."""
    counts = {"anchored": 0, "line": 0, "bare": 0}
    findings: list[Finding] = []
    cache: dict[str, str | None] = {}

    def source(path: str) -> str | None:
        if path not in cache:
            f = pico_ref / path[len(PICO_ROOT) + 1:] if pico_ref else None
            cache[path] = f.read_text(errors="replace") if f and f.is_file() else None
        return cache[path]

    blank = lambda _m: " " * len(_m.group(0))  # noqa: E731
    for rel in files:
        try:
            text = cited_text(root / rel)
        except (OSError, UnicodeError):
            continue
        spans: list[tuple[int, int]] = []
        for m in PICO_ANCHOR_CITE.finditer(text):
            counts["anchored"] += 1
            spans.append(m.span())
            if pico_ref is None:
                continue
            body = source(m.group(1))
            if body is None:
                findings.append(Finding(
                    rel, f"anchor cites `{m.group(1)}`, which the submodule does not have"))
            elif m.group(2) not in body:
                findings.append(Finding(
                    rel, f"anchor `{m.group(2)}` does not occur in `{m.group(1)}` "
                    "at the submodule's commit"))
        masked = list(text)
        for a, b in spans:
            for i in range(a, b):
                masked[i] = " "
        rest = "".join(masked)
        for m in PICO_LINE_CITE.finditer(rest):
            counts["line"] += 1
            if pico_ref is None:
                continue
            body = source(m.group(1))
            if body is None:
                findings.append(Finding(
                    rel, f"`{m.group(1)}:{m.group(2)}` names a file the submodule does not have"))
            elif int(m.group(2)) > len(body.splitlines()):
                findings.append(Finding(
                    rel, f"`{m.group(1)}:{m.group(2)}` is past the end of that file "
                    f"({len(body.splitlines())} lines) at the submodule's commit"))
        for m in PICO_BARE_CITE.finditer(PICO_LINE_CITE.sub(blank, rest)):
            counts["bare"] += 1
            if pico_ref is not None and source(m.group(1)) is None:
                findings.append(Finding(
                    rel, f"`{m.group(1)}` names a file the submodule does not have"))
    return counts, findings


def tracked_names(root: pathlib.Path) -> set[str]:
    """The file name of every path `git ls-files` lists, the skipped trees
    included: a basename this checkout tracks anywhere is a claim about it."""
    out = subprocess.run(
        ["git", "-C", str(root), "ls-files"],
        capture_output=True, text=True, check=True,
    ).stdout.split()
    return {p.rsplit("/", 1)[-1] for p in out}


def scan_basenames(files: list[str], root: pathlib.Path, names: set[str]) -> int:
    """`BASENAME_LINE_CITE` tokens whose file name is not in `names`."""
    n = 0
    for rel in files:
        try:
            text = cited_text(root / rel)
        except (OSError, UnicodeError):
            continue
        n += sum(1 for m in BASENAME_LINE_CITE.finditer(text) if m.group(1) not in names)
    return n


def pico_verdict(
    counts: dict[str, int],
    findings: list[Finding],
    basenames: int,
    recorded: bool,
) -> tuple[int, list[str]]:
    """`(rc, refusals)` for the pico and basename axes, read against the module's
    budgets at call time so the selftest can drive every branch."""
    refusals: list[str] = []
    if recorded and sum(counts.values()) == 0:
        refusals.append(
            f"this tree records the {PICO_ROOT} submodule and the pico axis found "
            "ZERO citations of it -- the pattern stopped matching, which a green "
            "run would hide")
    if recorded and counts["anchored"] == 0:
        refusals.append(
            "no pico citation uses the anchored form, so the half of the pico axis "
            "that RESOLVES a needle has no subject and could never fail")
    for f in findings:
        refusals.append(f"{f.where}: {f.detail}")
    for name, got, budget in (
        ("pico line-form", counts["line"], PICO_LINE_BUDGET),
        ("pico bare", counts["bare"], PICO_BARE_BUDGET),
        ("foreign basename line-form", basenames, BASENAME_LINE_BUDGET),
    ):
        if got > budget:
            refusals.append(
                f"{got} {name} citation(s), budget {budget}. This commit ADDED one. "
                "Write it as `<rooted path>` @ `<needle>`; never raise the budget.")
        elif got < budget:
            refusals.append(
                f"{got} {name} citation(s), budget {budget}. This commit REMOVED one "
                "(or, for a basename, tracked a file of that name): lower the "
                f"budget to {got} in this same commit so the ratchet holds.")
    return (1 if refusals else 0), refusals


def _rootless_finding(
    rel: str,
    path: str,
    n: int | None,
    ref: pathlib.Path,
    rootless_loc: dict[str, tuple[pathlib.Path, ...]] | None,
    nlines,
) -> tuple[list[Finding], int]:
    """Resolve ONE root-less citation. Returns (findings, stale-line count).

    THE PATH IS A FINDING; THE LINE NUMBER IS A RATCHET, and the split is
    deliberate rather than convenient:

    * a path that does not exist at the pin is a claim about a file that is
      GONE, and there is no reading of it that is still true. Open debt 647's
      own subject, and R2317 repaired all 49 of them.
    * a line number past the end of a file that DOES exist is the ordinary rot
      the LINE form was always going to suffer -- which is why the rooted
      population has a budget rather than an amnesty. The root-less population
      had no grading at all until this round, so it arrives with a backlog:
      46 measured. Those are counted by `rootless_stale_line` and held by a
      two-directional ratchet, so the backlog can only shrink and a NEW stale
      line reds. Filed as its own debt rather than folded into 647, because it
      is a different defect with a different repair.

    A budget is not an exemption HERE for the same reason it is not one for
    BARE: the number is printed every run, it is checked in both directions,
    and nothing can raise it.

    THREE VERDICTS, not two, since R2322 (open debt 649). The pin can carry a
    declared segment in several directories, and the citation is resolved only
    when EXACTLY ONE of them holds the file. Zero is the gone-path finding
    above; MORE THAN ONE is a citation that does not say which it meant, and
    it is refused rather than guessed at. The rule the old shape enforced --
    "a declared segment must be a unique directory" -- is the same rule, moved
    off the segment and onto the claim, which is what let 37% of the residue
    become declarable at all.

    `rootless_loc is None` is the form arm and yields nothing -- the counts are
    the form arm's whole product. It is NOT a skip that reports green: `run()`
    prints that the arm resolved nothing and refuses to be the only arm wired.
    """
    if rootless_loc is None:
        return [], 0
    seg = path.split("/", 1)[0]
    bases = rootless_loc.get(seg, ())
    shown = f"`{path}`" + (f":{n}" if n is not None else "")
    # THE PIN DECIDES, PER CITATION -- R2322, open debt 649. Every directory
    # the pin gives this segment is tried, and the citation is resolved only
    # when EXACTLY ONE of them holds the file. Two hits is the case the
    # segment-level uniqueness rule used to catch, and it is still refused;
    # what changed is that a segment living in two places no longer condemns
    # the citations that are unambiguous anyway. Reported per occurrence
    # rather than once per segment, because the repair is per citation: each
    # one has to say which of the two it meant.
    hits = [b for b in bases if (b / path).is_file()]
    if len(hits) > 1:
        where = ", ".join(f"`{h.relative_to(ref).as_posix()}`" for h in hits)
        return [
            Finding(
                rel,
                f"{shown} is root-less and the pin carries that file under "
                f"{len(hits)} of `{seg}/`'s directories ({where}), so this "
                "citation does not say which one it means. Write it with its "
                "root, in the `path` @ `needle` form",
            )
        ], 0
    if not hits:
        if not bases:
            return [
                Finding(
                    rel,
                    f"{shown} is root-less under declared segment `{seg}/`, "
                    "which is not a directory at the pin at all -- the "
                    "declaration has no subject there and nothing can resolve "
                    "under it",
                )
            ], 0
        tried = ", ".join(f"`{b.relative_to(ref).as_posix()}`" for b in bases)
        return [
            Finding(
                rel,
                f"{shown} is root-less and exists under none of `{seg}/`'s "
                f"{len(bases)} director{'y' if len(bases) == 1 else 'ies'} at "
                f"the pin ({tried})",
            )
        ], 0
    full = (hits[0] / path).relative_to(ref).as_posix()
    if n is not None and n > nlines(full):
        return [], 1
    return [], 0


def run(root: pathlib.Path, ref: pathlib.Path | None, resolve: bool) -> int:
    """`resolve=False` runs the FORM arm only; `resolve=True` adds the
    RESOLUTION arm and requires a checkout.

    THE SPLIT IS A MEASUREMENT, not a convenience. Scanning this tree against
    the pinned checkout and against an EMPTY directory gives identical counts
    (20/303/62 both ways when it was measured) and 6 findings versus 385: the
    classification and the budgets need no upstream source at all, and every
    finding needs one. So the two arms can live in different lanes without
    either becoming a skip.

    They have to. The hosted C0 jobs (`ci`, `validate-codegen`) provision no
    zenoh source -- no `build-zenohd`, no `ZENOHD_SRC`, no cargo checkout -- so
    a single-armed gate wired there would fail on EVERY hosted run under its own
    condition (3). R2241 shipped exactly that. The form arm belongs in C0, where
    it can always measure; the resolution arm belongs in Layer Z, which builds
    zenohd and therefore has a source tree, and where "no checkout" is a real
    failure rather than a fact about the runner.

    `upstream_feature_census.py` already splits this way for the same reason,
    and it PRINTS the deferral rather than letting a green shape arm read as a
    graded surface. So does this.
    """
    if resolve and ref is None:
        print(
            "  upstream-citation-anchor: FAIL -- no pinned zenoh checkout is "
            "reachable, so no citation could be resolved. That is a skip, and a "
            "skip must not report green (open debt 581 condition 3). Point "
            "ZENOHD_SRC at a checkout of the pinned tag.",
            file=sys.stderr,
        )
        return 1
    files = tracked_files(root)
    # With `resolve=False` the scan still walks every occurrence -- the buckets
    # and the budgets are what the form arm is -- but its findings are DROPPED
    # rather than reported, because without a real checkout every one of them
    # would be "this path is gone" about a path that is merely unreachable here.
    rootless_loc = rootless_locations(ref) if resolve and ref is not None else None
    counts, findings = scan(
        files, root, ref if ref is not None else root / ".git", rootless_loc
    )
    if not resolve:
        findings = []
    total = (counts["anchored"] + counts["line"] + counts["bare"]
             + counts["rootless_line"] + counts["rootless_bare"]
             + counts["gone"] + counts["absent"])
    # The candidate set keeps its PROVENANCE (which file's rooted citation
    # taught each segment) and the tally keeps its LOCATIONS (which file holds
    # each segment's root-less tokens), because the residue is ratcheted per
    # segment and a refusal has to say where each moved segment came from.
    teachers = rootless_candidate_teachers(root, files)
    candidates = set(teachers)
    by_file = segment_occurrences_by_file(root, files)
    residue = {
        seg: sum(by_file[seg].values())
        for seg in sorted(candidates - set(ROOTLESS_SEGMENTS))
        if seg in by_file
    }
    undeclared = sum(residue.values())
    undeclared_budget = rootless_undeclared_budget()

    where = f"pin at {ref}" if resolve else "FORM arm only"
    print(
        f"  upstream-citation-anchor: {total} upstream citation(s) across "
        f"{len(files)} tracked file(s) -- {counts['anchored']} anchored, "
        f"{counts['line']} line-form (budget {LINE_BUDGET}), "
        f"{counts['bare']} bare (budget {BARE_BUDGET}), "
        f"{counts['rootless_line']}/{counts['rootless_bare']} root-less "
        f"line/bare (budgets {ROOTLESS_LINE_BUDGET}/{ROOTLESS_BARE_BUDGET}) "
        f"over {len(ROOTLESS_SEGMENTS)} declared segment(s), "
        f"{counts['gone']} marked @ REMOVED, "
        f"{counts['absent']} marked @ ABSENT; {where}"
    )
    print(
        f"  upstream-citation-anchor: root-less residue -- {undeclared} "
        f"occurrence(s) under {len(candidates - set(ROOTLESS_SEGMENTS))} derived "
        f"candidate segment(s) this axis does not yet grade "
        f"(budget {undeclared_budget} over {len(ROOTLESS_RESIDUE_BY_SEGMENT)} "
        f"per-segment row(s)); open debt 647. "
        f"{counts['rootless_line'] + counts['rootless_bare'] + undeclared} "
        f"root-less occurrence(s) in all (budget {ROOTLESS_TOTAL_BUDGET}) -- "
        "declaring a segment moves an occurrence between these, it never "
        "changes the total"
    )
    if resolve:
        print(
            "  upstream-citation-anchor: root-less stale lines -- "
            f"{counts['rootless_stale_line']} citation(s) name a line past the "
            f"end of a file that still exists (budget "
            f"{ROOTLESS_STALE_LINE_BUDGET}). The PATH of every root-less "
            "citation resolved; these line NUMBERS did not."
        )
    if not resolve:
        print(
            "  upstream-citation-anchor: the RESOLUTION arm (does each path and "
            "needle still exist upstream?) is DEFERRED to Layer Z, which has a "
            "pinned source tree. This run graded the FORM only -- do not read "
            "it as "
            "'every citation resolves'."
        )

    rc = 0
    if total == 0:
        print(
            "  upstream-citation-anchor: FAIL -- ZERO upstream citations found. "
            "A scanner that located no subjects has agreed with nothing; either "
            "the pattern stopped matching or the population moved.",
            file=sys.stderr,
        )
        return 1
    if counts["anchored"] == 0:
        print(
            "  upstream-citation-anchor: FAIL -- no citation uses the anchored "
            "form, so the half of this gate that RESOLVES a needle has a "
            "population of zero and could never fail.",
            file=sys.stderr,
        )
        rc = 1
    for f in findings:
        print(f"  upstream-citation-anchor: {f.where}: {f.detail}", file=sys.stderr)
    if findings:
        print(
            f"  upstream-citation-anchor: FAIL -- {len(findings)} citation(s) do "
            "not resolve against the pinned checkout. Repair the CITATION (move "
            "it to the `path` @ `needle` form, or correct the path); do not "
            "widen this gate.",
            file=sys.stderr,
        )
        rc = 1
    if resolve and ref is not None:
        missing_roots = upstream_roots_missing(root, files, ref)
        if missing_roots:
            print(
                "  upstream-citation-anchor: FAIL -- this tree cites "
                f"{sorted(missing_roots)}, which {'is' if len(missing_roots) == 1 else 'are'} "
                "a TOP-LEVEL directory of the pin that `UPSTREAM_ROOTS` does not "
                "list. Such a citation is root-anchored and yet lands in no "
                "bucket at all -- not anchored, not line, not bare, and not a "
                "root-less candidate either, since the candidate rule derives "
                "from paths this pattern already matches. Add the root, and "
                "move its citations to the `path` @ `needle` form in the same "
                "commit so the LINE and BARE ratchets do not have to move "
                "(open debt 653).",
                file=sys.stderr,
            )
            rc = 1
    if counts["gone"] == 0:
        print(
            "  upstream-citation-anchor: FAIL -- no citation uses the "
            "`path` @ REMOVED form, so the arm that checks an ASSERTED ABSENCE "
            "has a population of zero and could never fail. That arm reds when "
            "upstream brings a path BACK; with no subjects it grades nothing "
            "(open debt 581 condition 3, and 651's own reason for existing).",
            file=sys.stderr,
        )
        rc = 1
    if not candidates:
        print(
            "  upstream-citation-anchor: FAIL -- the root-less candidate "
            "derivation found NO segment. It reads the directory components of "
            "this tree's own root-anchored citations, so an empty answer means "
            "those stopped matching, not that the residue is clean.",
            file=sys.stderr,
        )
        rc = 1
    # ⚠ THERE IS DELIBERATELY NO "every DECLARED segment must also be DERIVED"
    # check, and the reason is worth writing down because the first draft had
    # one. The derivation exists to PROPOSE segments nobody declared -- that is
    # what the residue ratchet is for -- and it proposes from root-anchored
    # citations. A declared segment need not have one: the whole point of the
    # axis is citations written WITHOUT a root. Requiring the derivation to
    # re-propose it tests the tree's prose, not the declaration, and it reds on
    # any tree whose root-less citations are the only ones it has. What DOES
    # validate a declaration is the pin's own answer, per citation, about which
    # of the segment's directories holds the file.
    #
    # ⚠ NOR IS THERE a "every declared segment must have a SUBJECT" check --
    # neither "this tree cites it" nor "the pin has a directory for it" -- and
    # R2322 wrote both before measuring and then deleted them. The reason they
    # looked necessary was wrong: a declaration was supposed to be able to make
    # the residue fall without repairing anything. It cannot. The residue is
    # `sum(tally[seg] for seg in candidates - declared)`, so declaring a
    # segment nobody cites subtracts exactly ZERO, and declaring one the pin
    # lost changes no number either -- any citation under it reds per
    # occurrence, which is where the real consequence lives. A check whose
    # stated failure cannot happen is the thing this file keeps refusing
    # elsewhere, so it does not get to exist here because it reads well.
    for name, budget in (
        ("line", LINE_BUDGET),
        ("bare", BARE_BUDGET),
        ("rootless_line", ROOTLESS_LINE_BUDGET),
        ("rootless_bare", ROOTLESS_BARE_BUDGET),
    ):
        got = counts[name]
        if got > budget:
            print(
                f"  upstream-citation-anchor: FAIL -- {got} {name}-form "
                f"citation(s), budget {budget}. This commit ADDED one. Write it "
                "as `path` @ `needle` instead; never raise the budget.",
                file=sys.stderr,
            )
            rc = 1
        elif got < budget:
            print(
                f"  upstream-citation-anchor: FAIL -- {got} {name}-form "
                f"citation(s), budget {budget}. This commit REMOVED one, which "
                f"is the direction we want: lower {name.upper()}_BUDGET to "
                f"{got} in this same commit so the ratchet holds.",
                file=sys.stderr,
            )
            rc = 1
    if resolve and counts["rootless_stale_line"] != ROOTLESS_STALE_LINE_BUDGET:
        got = counts["rootless_stale_line"]
        moved = "ADDED" if got > ROOTLESS_STALE_LINE_BUDGET else "REMOVED"
        print(
            f"  upstream-citation-anchor: FAIL -- {got} root-less line-form "
            f"citation(s) name a line past the end of a file that DOES exist "
            f"at the pin, budget {ROOTLESS_STALE_LINE_BUDGET}. This commit "
            f"{moved} one. Up means a new stale line was written: cite it as "
            "`path` @ `needle` with its root instead. Down means one was "
            "repaired: lower ROOTLESS_STALE_LINE_BUDGET to "
            f"{got} in this same commit so the ratchet holds.",
            file=sys.stderr,
        )
        rc = 1
    # THE RESIDUE, ONE SEGMENT AT A TIME (open debt 799). The sum used to be
    # the only thing checked, and a sum cannot say whether a commit WROTE a
    # root-less token or merely made existing ones visible by rooting a citation
    # of a directory nobody had cited with its root. Each row that disagrees
    # gets its own paragraph naming the segment and where it came from.
    row_reports = residue_ratchet_report(
        ROOTLESS_RESIDUE_BY_SEGMENT, residue, teachers, by_file,
        ROOTLESS_SEGMENTS, budget_name="ROOTLESS_RESIDUE_BY_SEGMENT",
    )
    if row_reports:
        print(
            f"  upstream-citation-anchor: FAIL -- the root-less residue is "
            f"{undeclared} against a budget of {undeclared_budget}, and "
            f"{len(row_reports)} segment(s) moved:",
            file=sys.stderr,
        )
        for report in row_reports:
            print(f"      - {report}", file=sys.stderr)
        rc = 1
    # THE CONSERVATION CHECK. The three numbers above partition every root-less
    # occurrence in the tree, so their sum is what a DECLARATION cannot change
    # and a NEW CITATION cannot help changing. See ROOTLESS_TOTAL_BUDGET.
    rootless_total = counts["rootless_line"] + counts["rootless_bare"] + undeclared
    if rootless_total != ROOTLESS_TOTAL_BUDGET:
        if rootless_total > ROOTLESS_TOTAL_BUDGET:
            print(
                f"  upstream-citation-anchor: FAIL -- {rootless_total} "
                f"root-less occurrence(s) in all, budget "
                f"{ROOTLESS_TOTAL_BUDGET}. Declaring a segment CANNOT move "
                "this number -- an occurrence only leaves the residue for a "
                "bucket -- so a rise is a root-less token that was either "
                "WRITTEN or EXPOSED: a rooted citation of a directory nothing "
                "had cited with its root makes that directory a candidate and "
                "brings every token already under it into the count, in files "
                "this commit may never have touched. The per-segment lines "
                "above say which. Give each token its root, in the `path` @ "
                "`needle` form; never raise this budget.",
                file=sys.stderr,
            )
        else:
            print(
                f"  upstream-citation-anchor: FAIL -- {rootless_total} "
                f"root-less occurrence(s) in all, budget "
                f"{ROOTLESS_TOTAL_BUDGET}. This commit REMOVED one, which is "
                "the direction we want: a citation was given its root or "
                "marked @ REMOVED. Lower ROOTLESS_TOTAL_BUDGET to "
                f"{rootless_total} in this same commit so the ratchet holds.",
                file=sys.stderr,
            )
        rc = 1
    # The second upstream and the basename axis (open-debt items 697, 708,
    # 724). The pico submodule is in-tree, so its citations are resolved
    # whenever it is checked out at the recorded commit, in either arm.
    pico = pico_checkout(root)
    pico_counts, pico_findings = scan_pico(files, root, pico.ref)
    basenames = scan_basenames(files, root, tracked_names(root))
    print(
        f"  upstream-citation-anchor: pico axis -- {sum(pico_counts.values())} "
        f"citation(s) of {PICO_ROOT}: {pico_counts['anchored']} anchored, "
        f"{pico_counts['line']} line-form (budget {PICO_LINE_BUDGET}), "
        f"{pico_counts['bare']} bare (budget {PICO_BARE_BUDGET}); "
        + ("resolved against the submodule at its recorded commit"
           if pico.ref is not None else f"FORM only: {pico.why}")
        + f". Basename axis -- {basenames} line citation(s) of a file name this "
        f"checkout does not track (budget {BASENAME_LINE_BUDGET})."
    )
    pico_rc, pico_refusals = pico_verdict(
        pico_counts, pico_findings, basenames, pico.recorded
    )
    for line in pico_refusals:
        print(f"  upstream-citation-anchor: FAIL -- {line}", file=sys.stderr)
    rc = rc or pico_rc
    if not resolve and not resolution_arm_is_wired(root):
        print(
            "  upstream-citation-anchor: FAIL -- this run DEFERRED resolution "
            "to Layer Z, and no live (non-comment) line of scripts/run-ci.sh "
            "invokes this gate with `--check --resolve`. A half deferred to "
            "nothing is a skip reporting green, which is the rule this gate "
            "enforces one level down (open debt 581 condition 3). Restore the "
            "Layer Z invocation; do not relax this check.",
            file=sys.stderr,
        )
        rc = 1
    if rc == 0:
        # The two arms must not claim the same thing. A FORM-arm run that said
        # "every citation resolves" would be the escape hatch this whole split
        # exists to avoid -- it graded no path and no needle.
        print(
            "  upstream-citation-anchor: OK -- every anchored citation resolves "
            "against the pinned checkout, every root-less path resolves under "
            "EXACTLY ONE of the directories the pin gives its segment, every "
            "path marked @ REMOVED is still ABSENT there, and all four legacy "
            "forms plus the three root-less ratchets sit exactly on their "
            "budget; the pico and basename ratchets too."
            if resolve
            else "  upstream-citation-anchor: OK (FORM) -- every zenoh-Rust "
            "occurrence and every rooted pico occurrence is classified, and "
            "all four legacy forms and the pico and basename ratchets sit "
            "exactly on their budget. Nothing here was resolved against the "
            "zenoh pin, so neither the root-less paths nor the stale-line "
            "ratchet was graded. A pico path written without its in-tree root, "
            "and a basename this checkout also tracks, are in no bucket."
        )
    return rc


def selftest() -> int:
    """Drive each verdict from a fixture, including the shapes an earlier
    reading swallowed: a path matched from the middle of a longer one, an
    anchor whose needle is gone, and a population of zero.

    ⚠ EVERY upstream path below is ASSEMBLED from segments rather than written
    as a literal, and that is load-bearing rather than style. This file is
    tracked, so it is IN the population it scans, and a literal
    zenoh-transport path written out in a fixture is indistinguishable from a
    claim someone made about upstream. R2241 shipped it with literals and the
    gate reported SIX findings against its own test data the moment `git add`
    put it under `git ls-files` -- the R2191 class ("a gate whose population
    comes from `git ls-files` cannot see itself before the commit"), walked into
    with the lesson already written down.

    Assembly rather than an exclusion list, because the two are not the same
    thing. An exclusion excuses a FILE and would hide a real citation written
    beside the fixtures; assembly removes only what was never a citation, and a
    control run confirms it: a literal path in a probe file counts 1 and finds
    1, the assembled twin counts 0, and a citation written as prose in a
    neighbouring file still counts 1 and finds 1.
    """
    failures: list[str] = []
    # Segment tuples, joined at runtime. `_p` never appears in this source as a
    # path, which is the whole point.
    def _p(*seg: str) -> str:
        return "/".join(seg)

    UNICAST = _p("io", "zenoh-link-commons", "src", "unicast.rs")
    GONE = _p("io", "zenoh-transport", "src", "shm.rs")
    #: The root-less axis's fixtures. `SEG` is the declared segment, and it is
    #: read from `ROOTLESS_SEGMENTS` rather than written, so a future round that
    #: declares a different segment cannot leave these rows testing a name the
    #: gate no longer grades.
    SEG = ROOTLESS_SEGMENTS[0]
    ROOTED_RL = _p("zenoh", "src", "net", "routing", SEG, "peer", "mod.rs")
    RL = _p(SEG, "peer", "mod.rs")
    RL_GONE = _p(SEG, "vanished", "mod.rs")
    #: A SECOND segment, never declared, so the residue ratchet has a subject.
    #: It has to be a component of a root-anchored citation the fixture also
    #: carries -- otherwise the derivation does not propose it and the residue is
    #: zero, which is the trap this pair exists to avoid.
    OTHER = "dispatcher"
    ROOTED_OTHER = _p("zenoh", "src", "net", "routing", OTHER, "tables.rs")
    RL_OTHER = _p(OTHER, "tables.rs")
    #: A path under a RESIDUE-CANDIDATE segment that does not exist at the pin,
    #: so it can be MARKED. This is what makes the residue's masking testable:
    #: `GONE` is rooted at a known root and the residue never counted it either
    #: way, so a fixture built on `GONE` cannot tell masked from unmasked.
    RL_OTHER_GONE = _p(OTHER, "vanished.rs")
    with tempfile.TemporaryDirectory() as td:
        base = pathlib.Path(td)
        ref = base / "ref"
        (ref / "commons" / "zenoh-protocol" / "src").mkdir(parents=True)
        (ref / "commons" / "zenoh-protocol" / "src" / "lib.rs").write_text("mod x;\n")
        (ref / "io" / "zenoh-link-commons" / "src").mkdir(parents=True)
        (ref / "io" / "zenoh-link-commons" / "src" / "unicast.rs").write_text(
            "fn a() {}\nfn keeper() {}\n"
        )
        (ref / "zenoh" / "src" / "net" / "routing" / SEG / "peer").mkdir(parents=True)
        (ref / ROOTED_RL).write_text("fn hat_keeper() {}\nfn b() {}\n")
        (ref / "zenoh" / "src" / "net" / "routing" / OTHER).mkdir(parents=True)
        (ref / ROOTED_OTHER).write_text("fn other_keeper() {}\n")
        # A SECOND ref where the declared segment is TWO directories and BOTH
        # carry the cited file. That is the R2322 shape: the segment is now
        # declarable, and it is the CITATION that must be refused, because the
        # pin gives it two answers. The file is written into both on purpose --
        # a fixture with two empty directories reds for the GONE reason instead
        # and would pass while testing nothing (the R2317 class: a control that
        # cannot fail the way the rule says).
        ref2 = base / "ref2"
        for extra in ("a", "b"):
            (ref2 / extra / SEG / "peer").mkdir(parents=True)
            (ref2 / extra / RL).write_text("fn twin() {}\n")
        # A THIRD ref that has no such directory at all, so the DECLARATION
        # itself has no subject at the pin.
        ref3 = base / "ref3"
        (ref3 / "unrelated").mkdir(parents=True)
        floc = rootless_locations(ref)
        if len(floc.get(SEG, ())) != 1:
            failures.append(
                f"the fixture ref has one `{SEG}` directory but "
                f"rootless_locations() reported {floc.get(SEG)}"
            )
        if len(rootless_locations(ref2).get(SEG, ())) != 2:
            failures.append(
                f"two `{SEG}` directories must BOTH be returned -- collapsing "
                "them to one is the gate guessing which was meant, and "
                "dropping them both would make the segment undeclarable again "
                "(open debt 649)"
            )
        if rootless_locations(ref3).get(SEG) != ():
            failures.append(
                f"a pin with no `{SEG}` directory must yield an EMPTY tuple, "
                "which is what `run` fails the declaration on"
            )

        def scan_text(body: str, loc=None, pin: pathlib.Path | None = None):
            # `pin` defaults to the one-directory ref. It is an argument at all
            # because a location map and the checkout it was globbed from must
            # be the SAME tree -- `_rootless_finding` renders a hit relative to
            # the pin and would raise if they disagreed. Production cannot
            # disagree (`run` derives both from one `ref`); only a fixture can,
            # and a fixture that did would be testing an impossible state.
            src = base / "src"
            src.mkdir(exist_ok=True)
            (src / "f.rs").write_text(body)
            return scan(["f.rs"], src, pin if pin is not None else ref, loc)

        # 1. The root-anchoring defect: a path matched from the middle of a
        #    longer one must NOT be reported as a missing file.
        c, f = scan_text(f"// `{UNICAST}:2`\n")
        if f:
            failures.append(f"a mid-path match leaked: {f}")
        if c["line"] != 1:
            failures.append(f"expected 1 line-form, got {c}")

        # 2. A line past the end reds.
        c, f = scan_text(f"// {UNICAST}:99\n")
        if not f:
            failures.append("a line past EOF did not red")

        # 3. A gone path reds, in BOTH the line and the bare form.
        c, f = scan_text(f"// {GONE}:5\n")
        if not f:
            failures.append("a gone path in line form did not red")
        c, f = scan_text(f"// see {GONE} for the fsm\n")
        if not f:
            failures.append("a gone path in bare form did not red")
        if c["bare"] != 1:
            failures.append(f"expected 1 bare, got {c}")

        # 4. An anchor that resolves is OK and is NOT double-counted as bare.
        c, f = scan_text(f"// `{UNICAST}` @ `fn keeper()`\n")
        if f:
            failures.append(f"a resolving anchor red: {f}")
        if (c["anchored"], c["bare"], c["line"]) != (1, 0, 0):
            failures.append(f"anchored occurrence was double-counted: {c}")

        # 4b. AND it is still an anchor when the line breaks, on EITHER side of
        # the `@`. The form's own comment has promised this since R2241 while
        # the pattern delivered only the first half; nothing graded it, so the
        # promise and the code disagreed for six rounds (R2613). Both rows are
        # asserted together because a one-sided fixture is exactly what let the
        # one-sided pattern read as correct.
        for where, fixture in (
            ("before", f"/// `{UNICAST}`\n/// @ `fn keeper()`\n"),
            ("after", f"/// `{UNICAST}` @\n/// `fn keeper()`\n"),
        ):
            c, f = scan_text(fixture)
            if f:
                failures.append(f"an anchor wrapped {where} the `@` red: {f}")
            if (c["anchored"], c["bare"], c["line"]) != (1, 0, 0):
                failures.append(
                    f"an anchor wrapped {where} the `@` was not read as one: {c}"
                )

        # 5. An anchor whose needle is GONE reds -- the arm the whole form is for.
        c, f = scan_text(f"// `{UNICAST}` @ `fn vanished()`\n")
        if not f:
            failures.append("an anchor with a missing needle did not red")

        # 6. An anchor naming a gone FILE reds too (both halves are checked).
        c, f = scan_text(f"// `{GONE}` @ `fn a()`\n")
        if not f:
            failures.append("an anchor on a gone file did not red")

        # 6c. THE ABSENCE-OF-A-NEEDLE FORM (R2416, open debt 682). Five rows,
        #     and both mutations were run before they were written down:
        #     removing the masking reds three of them (the double-count row it
        #     exists for, plus the two whose fixture then leaks a second
        #     finding), and removing the needle-is-back branch reds exactly one
        #     -- the row written for it, and nothing else.
        #     ⚠ EVERY ROW BELOW PASSES `floc`, and that is load-bearing rather
        #     than symmetry with the root-less rows: `rootless_loc is None` is
        #     this scanner's FORM-ARM signal, so a row written without it runs
        #     the arm that resolves NOTHING and both finding rows pass
        #     vacuously. Measured here -- the first draft omitted it and the two
        #     rows that must red came back with an empty finding list.
        c, f = scan_text(f"// `{UNICAST}` @ ABSENT `fn vanished()`\n", floc)
        if c["absent"] != 1 or f:
            failures.append(
                f"an ABSENT claim that HOLDS must count and not red: {c} {f}"
            )
        # The masking row. This is the one the live population could not
        # exercise for seven rounds, and the whole item's cost sat on it.
        if c["bare"] != 0:
            failures.append(
                f"an ABSENT claim was ALSO charged as bare -- the form one gate "
                f"defines cannot be fined by another: {c}"
            )
        c, f = scan_text(f"// `{UNICAST}` @ ABSENT `fn keeper()`\n", floc)
        if len(f) != 1:
            failures.append(
                f"a needle that came BACK did not red, which is the only "
                f"direction this form exists to catch: {f}"
            )
        c, f = scan_text(f"// `{GONE}` @ ABSENT `fn keeper()`\n", floc)
        if len(f) != 1:
            failures.append(
                f"ABSENT on a path the pin does not have at all did not red -- "
                f"that claim wants the REMOVED marker: {f}"
            )
        # The form arm counts it and resolves nothing, exactly like `gone`.
        # The body is written through `scan_text` first so this row does not
        # inherit whichever fixture the row above happened to leave behind --
        # a case whose input is a side effect is a case that can rot silently.
        scan_text(f"// `{UNICAST}` @ ABSENT `fn keeper()`\n")
        c, f = scan(["f.rs"], base / "src", ref, None)
        if c["absent"] != 1 or f:
            failures.append(f"the form arm resolved the ABSENT axis: {c} {f}")

        # 6b. THE ROOT-LESS AXIS (R2317). Six rows, and the FIRST is the one the
        #     axis lives or dies on: adding `hat` to a pattern must not make the
        #     `hat/...` INSIDE a root-anchored citation count twice. That is
        #     case 1's defect on the new axis, and the lookbehind is what stops
        #     it -- delete the lookbehind and this row reds while every other
        #     row stays green.
        #     ⚠ THE FIXTURE HAS TO USE THE **LINE** AND **BARE** FORMS, and that
        #     was measured the hard way: the first draft used the ANCHORED form
        #     and the row could not fail, because `scan` MASKS anchored spans
        #     before the root-less passes run -- so the inner segment was
        #     invisible whether the lookbehind was there or not. A control run
        #     with the lookbehind deleted came back GREEN. These two forms are
        #     NOT masked when the root-less passes see them, so they are the
        #     only fixtures that can exercise it.
        c, f = scan_text(f"// {ROOTED_RL}:1\n", floc)
        if (c["line"], c["rootless_line"], c["rootless_bare"]) != (1, 0, 0):
            failures.append(
                f"a root-anchored LINE citation was also counted on the "
                f"root-less axis: {c}"
            )
        c, f = scan_text(f"// see {ROOTED_RL} for it\n", floc)
        if (c["bare"], c["rootless_line"], c["rootless_bare"]) != (1, 0, 0):
            failures.append(
                f"a root-anchored BARE citation was also counted on the "
                f"root-less axis: {c}"
            )
        c, f = scan_text(f"// `{ROOTED_RL}` @ `fn hat_keeper()`\n", floc)
        if (c["anchored"], c["rootless_line"], c["rootless_bare"]) != (1, 0, 0):
            failures.append(
                f"a ROOT-ANCHORED citation was also counted on the root-less "
                f"axis: {c}"
            )
        # A root-less citation lands on the root-less axis and NOWHERE else.
        c, f = scan_text(f"// {RL}:1\n", floc)
        if (c["rootless_line"], c["line"], c["bare"], c["anchored"]) != (1, 0, 0, 0):
            failures.append(f"a root-less line citation was misfiled: {c}")
        if f:
            failures.append(f"a resolving root-less citation red: {f}")
        c, f = scan_text(f"// see {RL} for it\n", floc)
        if (c["rootless_bare"], c["bare"]) != (1, 0):
            failures.append(f"a root-less bare citation was misfiled: {c}")
        # A root-less path that does not exist under the derived location REDS.
        c, f = scan_text(f"// {RL_GONE}:1\n", floc)
        if not f:
            failures.append("a root-less citation of a GONE path did not red")
        # A root-less line PAST EOF is the ratchet, not a finding -- the split
        # `_rootless_finding` documents.
        c, f = scan_text(f"// {RL}:99\n", floc)
        if f:
            failures.append(f"a root-less stale LINE produced a finding: {f}")
        if c["rootless_stale_line"] != 1:
            failures.append(f"a root-less stale LINE was not counted: {c}")
        # `rootless_loc=None` is the FORM arm: counts, no resolution.
        c, f = scan_text(f"// {RL_GONE}:1\n", None)
        if c["rootless_line"] != 1 or f:
            failures.append(f"the form arm resolved the root-less axis: {c} {f}")
        # 6b. THE THREE-WAY VERDICT (R2322, open debt 649). The pin decides per
        #     citation, and only EXACTLY ONE hit resolves.
        #
        #     Two hits: the citation does not say which it meant, and the gate
        #     refuses rather than picking. This is the rule the segment-level
        #     uniqueness demand used to carry, relocated onto the claim; the
        #     assertion names the reason so that a future round cannot satisfy
        #     it with the GONE branch, which is the way this fixture would rot.
        loc2 = rootless_locations(ref2)
        c, f = scan_text(f"// {RL}:1\n", loc2, ref2)
        if not f:
            failures.append(
                "a root-less citation whose file exists under BOTH of its "
                "segment's pin directories did not red -- the gate resolved an "
                "ambiguous claim, which is guessing"
            )
        elif "does not say which one it means" not in f[0].detail:
            failures.append(
                f"an ambiguous root-less citation red for the wrong reason: "
                f"{f[0].detail}"
            )
        #     A path under the SAME two-directory segment that neither carries
        #     is still the ordinary gone finding, so the ambiguity branch has
        #     not swallowed it.
        c, f = scan_text(f"// {RL_GONE}:1\n", loc2, ref2)
        if not f or "exists under none of" not in f[0].detail:
            failures.append(
                f"a gone path under a multi-directory segment did not red as "
                f"gone: {f}"
            )
        #     Zero directories: the DECLARATION has no subject at the pin.
        c, f = scan_text(f"// {RL}:1\n", rootless_locations(ref3), ref3)
        if not f or "not a directory at the pin at all" not in f[0].detail:
            failures.append(
                f"a declared segment absent from the pin did not red as a "
                f"subjectless declaration: {f}"
            )
        #     And the control: with the single-directory ref, that same
        #     citation resolves and produces nothing. Without this row every
        #     assertion above is satisfiable by a `_rootless_finding` that
        #     always reds.
        c, f = scan_text(f"// {RL}:1\n", floc)
        if f:
            failures.append(
                f"the unambiguous control citation red under a one-directory "
                f"segment: {f}"
            )

        # 6c. THE CANDIDATE DERIVATION, both directions. It reads the directory
        #     components of ROOT-ANCHORED citations, so a tree that cites one
        #     proposes the segment, and a tree that cites none does not.
        cand_src = base / "cand"
        (cand_src / "src").mkdir(parents=True)
        # The fixture file sits under `src/` on purpose: `src` is then a
        # directory of the SCANNED tree, which is what the exclusion row below
        # actually tests. With the file at the root there is no such directory
        # and that row passes without exercising anything.
        cand_f = cand_src / "src" / "f.rs"
        CAND = ["src/f.rs"]
        cand_f.write_text(f"// `{ROOTED_RL}` @ `fn hat_keeper()`\n")
        got = rootless_candidates(cand_src, CAND)
        if SEG not in got:
            failures.append(
                f"the derivation did not propose `{SEG}` from a root-anchored "
                f"citation that names it: {sorted(got)}"
            )
        if "src" in got:
            failures.append(
                "the derivation proposed `src`, which is a directory of the "
                "scanned tree -- ours, not upstream's"
            )
        cand_f.write_text("// nothing upstream here\n")
        if rootless_candidates(cand_src, CAND):
            failures.append("the derivation invented a candidate from no citation")
        # The RESIDUE is sized from the tree, and only for UNDECLARED segments.
        cand_f.write_text(
            f"// `{ROOTED_RL}` @ `fn hat_keeper()`\n"
            f"// `{ROOTED_OTHER}` @ `fn other_keeper()`\n"
            f"// {RL}:1\n"
            f"// {RL_OTHER}:1\n"
        )
        n = rootless_undeclared(cand_src, CAND)
        if n != 1:
            failures.append(
                "the residue must count the UNDECLARED segment only (1 here: "
                f"the `{OTHER}` token, not the declared `{SEG}` one), got {n}"
            )
        # And it must be ZERO when the only root-less token's segment was never
        # proposed -- the arm that keeps SCE paths and gate fixtures out.
        cand_f.write_text(
            f"// `{ROOTED_RL}` @ `fn hat_keeper()`\n"
            f"// {_p('sce-build', 'src', 'generator.rs')}:1\n"
        )
        if rootless_undeclared(cand_src, CAND) != 0:
            failures.append(
                "the residue counted a token whose segment no root-anchored "
                "citation proposes -- that is how a non-upstream path gets in"
            )

        # 6d. THE ABSENCE MARKER (R2318, open debt 651). Five rows.
        #
        #     Row 2 is the one the LIVE population cannot provide: all five
        #     sentences in the tree are root-less, so only a fixture can ask
        #     whether a ROOTED marker is masked out of BARE. Without the mask
        #     that path counts as a bare mention and pushes a budget that sits
        #     exactly on its value. R2317's lookbehind row was dead for exactly
        #     this reason -- a fixture that cannot reach the branch.
        c, f = scan_text(f"// `{GONE}` @ REMOVED\n", floc)
        if c["gone"] != 1:
            failures.append(f"an absence marker was not counted: {c}")
        if f:
            failures.append(f"a TRUE absence marker red: {f}")
        if (c["bare"], c["line"], c["anchored"]) != (0, 0, 0):
            failures.append(
                f"a marked path was ALSO counted in another bucket: {c}"
            )
        # Row 2: the ROOTED form, masked out of BARE.
        c, f = scan_text(f"// see `{GONE}` @ REMOVED for the fsm\n", floc)
        if (c["gone"], c["bare"]) != (1, 0):
            failures.append(
                f"a ROOTED absence marker leaked into the bare bucket: {c}"
            )
        # Row 3: THE TWO-DIRECTIONAL CHECK. A marker on a path the pin HAS is
        # a sentence that has become false, and it must red.
        c, f = scan_text(f"// `{UNICAST}` @ REMOVED\n", floc)
        if not f:
            failures.append(
                "a marker on a path the pin STILL HAS did not red -- the "
                "absence arm only grades in one direction"
            )
        # Row 4: a root-less marker works too (the live population's shape).
        c, f = scan_text(f"// `{RL_GONE}` @ REMOVED\n", floc)
        if c["gone"] != 1 or f:
            failures.append(f"a root-less absence marker misbehaved: {c} {f}")
        # Row 5: the FORM arm counts it and resolves nothing.
        c, f = scan_text(f"// `{UNICAST}` @ REMOVED\n", None)
        if c["gone"] != 1 or f:
            failures.append(
                f"the form arm resolved an absence marker: {c} {f}"
            )

        # 6e. THE DECLARED ROOT LIST, judged BOTH ways (R2319, open debt 653).
        #
        #     `UPSTREAM_ROOTS` is declared because `_PATH` is a module constant
        #     the FORM arm needs and that arm has no checkout. So the RESOLUTION
        #     arm carries this derivation instead -- and the condition is "every
        #     pin top-level directory the tree CITES is declared", not "every one
        #     exists". `ci` is the live proof of the difference: a pin top-level
        #     directory with zero citations here, which must NOT be demanded.
        (ref / "ci").mkdir()
        (ref / "ci" / "x.rs").write_text("fn ci_keeper() {}\n")
        roots_src = base / "roots"
        (roots_src / "src").mkdir(parents=True)
        ROOTS_F = ["src/f.rs"]
        # (a) an UNDECLARED pin root the tree cites -> reported.
        (roots_src / "src" / "f.rs").write_text(f"// {_p('ci', 'x.rs')}:1\n")
        got_roots = upstream_roots_missing(roots_src, ROOTS_F, ref)
        if got_roots != {"ci"}:
            failures.append(
                f"an undeclared pin root the tree cites was not reported: "
                f"{sorted(got_roots)}"
            )
        # (b) the SAME undeclared root, NOT cited -> silent. This is the row that
        #     keeps the check from demanding a root with no subject.
        (roots_src / "src" / "f.rs").write_text("// nothing upstream here\n")
        if upstream_roots_missing(roots_src, ROOTS_F, ref):
            failures.append(
                "an undeclared pin root with NO citation was reported -- that "
                "demands a root with no subject, which is the residual R311y794 "
                "removed from the SPDX list"
            )
        # (c) a DECLARED root, cited -> silent.
        (roots_src / "src" / "f.rs").write_text(f"// {UNICAST}:1\n")
        if upstream_roots_missing(roots_src, ROOTS_F, ref):
            failures.append("a DECLARED root's citation was reported as missing")
        # (d) THE HYPHEN HAZARD, pinned by its CONSEQUENCE rather than by its
        #     shape. Recovering the root list with `\\w+` over the pattern's own
        #     alternation splits a hyphenated root -- `zenoh-ext` yields `zenoh`
        #     and `ext` -- and the stray tail is then treated as a KNOWN ROOT,
        #     which silently drops that segment out of the candidate set and its
        #     occurrences out of the residue.
        #
        #     ⚠ A first draft of this row asserted properties of the re-parse
        #     itself and was DEAD: a control that made `rootless_candidates`
        #     use the re-parse left it green, because the row never asked what
        #     the CODE does. So it asks for the consequence: a rooted citation
        #     whose path contains the stray tail as a directory component must
        #     still PROPOSE that component as a candidate.
        strays = sorted(
            set(re.findall(r"\w+", _PATH.split("/")[0])) - set(UPSTREAM_ROOTS)
        )
        if not strays:
            failures.append(
                "no hyphenated root remains, so this row pins nothing -- either "
                "restore one or delete the row rather than leaving it vacuous"
            )
        for stray in strays:
            (roots_src / "src" / "f.rs").write_text(
                f"// `{_p('io', 'zenoh-transport', 'src', stray, 'probe.rs')}`"
                " @ `fn x()`\n"
            )
            if stray not in rootless_candidates(roots_src, ROOTS_F):
                failures.append(
                    f"`{stray}` is a stray tail of a hyphenated root and was "
                    "NOT proposed as a candidate -- the root list is being "
                    "re-parsed instead of read, which hides that segment's "
                    "residue"
                )

        # 8. THE FIXTURE PATHS ARE ASSEMBLED, and this is the arm that keeps
        #    that true. A future edit that inlines one back as a literal makes
        #    this file cite upstream, which is exactly the R2241 defect; the
        #    check is on THIS SOURCE, so it cannot be satisfied by the fixture.
        #    R2317 extended it to the ROOT-LESS patterns for the same reason:
        #    this file now defines a pattern that matches `<seg>/....rs`, so a
        #    literal of that shape written here would be a citation too.
        own = pathlib.Path(__file__).read_text(errors="replace")
        leaked = (
            [m.group(1) for m in BARE_CITE.finditer(own)]
            + [m.group(1) for m in LINE_CITE.finditer(own)]
            + [m.group(1) for m in ROOTLESS_BARE_CITE.finditer(own)]
            + [m.group(1) for m in ROOTLESS_LINE_CITE.finditer(own)]
        )
        if leaked:
            failures.append(
                f"this file writes upstream path literal(s) {sorted(set(leaked))}; "
                "assemble them from segments so the gate does not cite upstream"
            )
        # 8b. THE RESIDUE HAS THE SAME HOLE, and R2318 fell in it. The rows
        #     above check the patterns this file DECLARES -- but a literal under
        #     an UNDECLARED candidate segment matches none of them while still
        #     being counted by `rootless_undeclared`. Writing two such paths
        #     into the new marker's own documentation raised the residue by
        #     exactly two, and every check above stayed green. So this row asks
        #     the residue counter itself, over THIS FILE, which is the only
        #     question that could have caught it.
        #     ⚠ It applies the SAME candidate filter `rootless_undeclared` does.
        #     Without it the row flags this file's own prose examples of paths
        #     that are OURS -- a session module, a crate root -- which are
        #     exactly what the candidate rule excludes, and which the residue
        #     therefore never counted.
        own_cands = rootless_candidates(ROOT, tracked_files(ROOT))
        own_seg = collections.Counter()
        for m in _ANY_TOKEN.finditer(GONE_CITE.sub("", own)):
            if m.group(1) in own_cands:
                own_seg[m.group(0)] += 1
        if own_seg:
            failures.append(
                "this file writes path literal(s) the RESIDUE counts "
                f"{sorted(own_seg)}; describe them in prose or assemble them -- "
                "a gate that cites upstream in its own comments grades itself"
            )

        # 7. A population of zero must FAIL, not pass vacuously.
        src = base / "empty"
        src.mkdir()
        (src / "f.rs").write_text("// nothing to see\n")
        c, f = scan(["f.rs"], src, ref)
        if c["anchored"] + c["line"] + c["bare"] != 0:
            failures.append("the empty fixture was not empty")

        # 9. EVERY VERDICT `run()` CAN REACH, driven from a fixture.
        #
        # Until R2242 this file tested `scan()` and left `run()` -- the layer
        # that turns counts into a verdict -- reachable only from `main()`. Its
        # branches had been exercised by hand on the real tree and by nothing
        # that would run again, so a future edit could delete any of them and
        # this selftest would stay green. That is the shape this whole gate
        # exists to refuse, one level up.
        #
        # `all green` is not decoration: without a case that returns 0, "every
        # branch reds" cannot be told from "this gate refuses everything".
        # Budgets are module constants, so they are swapped around each call and
        # restored -- the alternative is a fixture that can never exercise a
        # ratchet, which is the same vacuity in a different place.
        # `runci` writes a `scripts/run-ci.sh` and is NOT git-added on purpose:
        # `resolution_arm_is_wired` reads the filesystem, and leaving the file
        # untracked keeps it out of `tracked_files`, so these fixtures' citation
        # counts stay exactly what their `body` says. A tracked one would work
        # too (the wiring line carries no upstream path) but it would couple two
        # unrelated numbers.
        def git_fixture(
            name: str,
            body: str | None,
            runci: str | None = None,
            fname: str = "f.rs",
            more: dict[str, str] | None = None,
        ) -> pathlib.Path:
            d = base / name
            d.mkdir()
            subprocess.run(["git", "-C", str(d), "init", "-q"], check=True)
            if runci is not None:
                (d / "scripts").mkdir()
                (d / "scripts" / "run-ci.sh").write_text(runci)
            if body is not None:
                (d / fname).write_text(body)
                subprocess.run(["git", "-C", str(d), "add", fname], check=True)
            # `more` is further files, for the rows whose subject is the
            # RELATION between two files (a teaching citation in one, the
            # root-less tokens it exposes in another).
            for extra, text in (more or {}).items():
                (d / extra).write_text(text)
                subprocess.run(["git", "-C", str(d), "add", extra], check=True)
            return d

        # The fixture REF, not the machine's checkout: this selftest has to be
        # runnable where no pinned tree exists, which is most of CI.
        #
        # ⚠ EVERY fixture below carries a `@ REMOVED` line (R2318), because the
        # absence arm has a population guard like the anchored one: `gone == 0`
        # is a FAIL. Without it each fixture would red for a second, unrelated
        # reason and no row would pin the guard it was written for. `GONE` is
        # the right path to mark: it does not exist in the fixture ref, so the
        # assertion is TRUE and the marker adds nothing but its own count.
        # `empty_repo` is the ONE exception -- its whole point is zero citations.
        MARK = f"// `{GONE}` @ REMOVED\n"
        empty_repo = git_fixture("repo_empty", None)
        line_repo = git_fixture("repo_line", f"// {UNICAST}:1\n" + MARK)
        anchor_repo = git_fixture(
            "repo_anchor", f"// `{UNICAST}` @ `fn keeper()`\n" + MARK
        )
        # A fixture carrying BOTH forms, so a budget row is not shadowed by the
        # anchored==0 guard. Measured: with a line-only fixture, disabling the
        # budget guard left the selftest green because `anchored == 0` caught
        # the same run -- a control group that cannot separate two guards has
        # not tested either.
        mixed_repo = git_fixture(
            "repo_mixed", f"// `{UNICAST}` @ `fn keeper()`\n// {UNICAST}:1\n" + MARK
        )
        # The FINDINGS guard is the resolution arm's whole verdict, and nothing
        # covered it until R2242 measured that too: disabling it left this
        # selftest green AND `--check --resolve` green on the real tree. This
        # fixture is built so findings is the ONLY guard that can fire -- two
        # anchored citations (so `anchored != 0`), zero line and bare (so both
        # budgets sit at 0), one needle alive and one dead.
        dead_needle_repo = git_fixture(
            "repo_dead_needle",
            f"// `{UNICAST}` @ `fn keeper()`\n// `{UNICAST}` @ `fn vanished()`\n"
            + MARK,
        )
        # A fixture that EXERCISES the root-less axis through `run()`: one
        # root-anchored anchor (so `anchored != 0` and the derivation proposes
        # the segment) plus one root-less line citation.
        rootless_repo = git_fixture(
            "repo_rootless",
            f"// `{ROOTED_RL}` @ `fn hat_keeper()`\n// {RL}:1\n" + MARK,
        )
        # The same, with a root-less token under an UNDECLARED candidate segment,
        # so the residue ratchet has a population of one.
        residue_repo = git_fixture(
            "repo_residue",
            f"// `{ROOTED_OTHER}` @ `fn other_keeper()`\n// {RL_OTHER}:1\n" + MARK,
        )
        # An UNMARKED tree: citations, but no `@ REMOVED` anywhere. Built so the
        # `gone == 0` population guard is the ONLY thing that can fire, because
        # a control run proved nothing else asserted it -- forcing the count
        # non-zero left this selftest green.
        unmarked_repo = git_fixture(
            "repo_unmarked", f"// `{UNICAST}` @ `fn keeper()`\n"
        )
        # A MARKED path whose segment IS a residue candidate. This is the only
        # shape that can tell masked from unmasked in `rootless_undeclared`: the
        # other fixtures mark a ROOTED path, which the residue never counted, so
        # un-masking it changed nothing and that guard was dead too.
        marked_residue_repo = git_fixture(
            "repo_marked_residue",
            f"// `{ROOTED_OTHER}` @ `fn other_keeper()`\n"
            f"// `{RL_OTHER_GONE}` @ REMOVED\n",
        )
        #: EVERY budget this module carries, so a fixture cannot silently inherit
        #: the real tree's numbers. R2317 added four and the first selftest run
        #: after that reported 120 failures for exactly this reason -- the helper
        #: swapped two of six.
        _BUDGETS = (
            "LINE_BUDGET",
            "BARE_BUDGET",
            "ROOTLESS_LINE_BUDGET",
            "ROOTLESS_BARE_BUDGET",
            "ROOTLESS_STALE_LINE_BUDGET",
            "ROOTLESS_RESIDUE_BY_SEGMENT",
            "ROOTLESS_TOTAL_BUDGET",
            "PICO_LINE_BUDGET",
            "PICO_BARE_BUDGET",
            "BASENAME_LINE_BUDGET",
        )
        keep = {name: globals()[name] for name in _BUDGETS}

        def verdict(root: pathlib.Path, r, resolve: bool, line_b: int, bare_b: int,
                    **over):
            """`run()` with every budget replaced. The residue budget is the
            per-segment TABLE (open debt 799), so its default is an empty
            mapping rather than 0 and an override is a mapping."""
            globals()["LINE_BUDGET"], globals()["BARE_BUDGET"] = line_b, bare_b
            for name in _BUDGETS[2:]:
                empty = {} if name == "ROOTLESS_RESIDUE_BY_SEGMENT" else 0
                globals()[name] = over.get(name, empty)
            try:
                return run(root, r, resolve=resolve)
            finally:
                globals().update(keep)

        def refusal(root: pathlib.Path, r, resolve: bool, **over) -> str:
            """The stderr a `verdict()` run prints, for the rows that grade
            WHAT THE REFUSAL SAYS and not only that it refuses."""
            err, out = io.StringIO(), io.StringIO()
            with contextlib.redirect_stderr(err), contextlib.redirect_stdout(out):
                verdict(root, r, resolve, 0, 0, **over)
            return err.getvalue()

        # ⚠ MEASURED OVERLAP, recorded rather than hidden: disabling the
        # zero-population guard does NOT make the first row fail, because an
        # empty tree also has no anchored citation and the next guard catches
        # it. So that row pins "an empty tree reds", not "this branch reds" --
        # the two are redundant on this fixture and no fixture can separate them
        # (a tree with zero citations cannot have a non-zero anchored count).
        # The redundancy is deliberate defence, not dead code: if the PATTERN
        # ever stops matching, both fire. The rows that ARE separable were
        # checked by mutation and each one reds alone.
        for label, got, want in (
            ("a population of zero",
             verdict(empty_repo, ref, True, keep["LINE_BUDGET"],
                     keep["BARE_BUDGET"],
                     **{k: keep[k] for k in _BUDGETS[2:]}), 1),
            ("no anchored citation", verdict(line_repo, ref, True, 1, 0), 1),
            ("a budget exceeded", verdict(mixed_repo, ref, True, 0, 0), 1),
            ("a budget undershot", verdict(mixed_repo, ref, True, 9, 0), 1),
            ("the mixed fixture otherwise clean", verdict(mixed_repo, ref, True, 1, 0), 0),
            ("a dead needle, findings the only guard",
             verdict(dead_needle_repo, ref, True, 0, 0), 1),
            ("no checkout, resolving", verdict(anchor_repo, None, True, 0, 0), 1),
            ("a clean tree", verdict(anchor_repo, ref, True, 0, 0), 0),
            # R2317 -- the root-less axis's six verdicts, R2322's conservation
            # pair below them. Each fixture is built so the row's own guard is
            # the only one that can fire.
            ("a root-less tree on all four budgets",
             verdict(rootless_repo, ref, True, 0, 0, ROOTLESS_LINE_BUDGET=1,
                     ROOTLESS_TOTAL_BUDGET=1), 0),
            ("the root-less line budget exceeded",
             verdict(rootless_repo, ref, True, 0, 0), 1),
            ("the root-less line budget undershot",
             verdict(rootless_repo, ref, True, 0, 0, ROOTLESS_LINE_BUDGET=9), 1),
            ("the root-less stale-line ratchet, off by one",
             verdict(rootless_repo, ref, True, 0, 0, ROOTLESS_LINE_BUDGET=1,
                     ROOTLESS_STALE_LINE_BUDGET=1, ROOTLESS_TOTAL_BUDGET=1), 1),
            ("the residue ratchet on budget",
             verdict(residue_repo, ref, True, 0, 0,
                     ROOTLESS_RESIDUE_BY_SEGMENT={OTHER: 1},
                     ROOTLESS_TOTAL_BUDGET=1), 0),
            ("the residue ratchet off budget",
             verdict(residue_repo, ref, True, 0, 0), 1),
            # R2322 -- THE CONSERVATION RATCHET, and these two rows are the only
            # ones that can exercise it. Every other guard is satisfied here:
            # line, bare, stale and residue all sit exactly on their number, so
            # the sum is fully determined and nothing but ROOTLESS_TOTAL_BUDGET
            # itself can disagree with it. That is the point of the check --
            # it sees the move the four individual budgets cannot, a
            # declaration's transfer versus a newly written citation.
            ("the conservation ratchet, total too low",
             verdict(rootless_repo, ref, True, 0, 0, ROOTLESS_LINE_BUDGET=1,
                     ROOTLESS_TOTAL_BUDGET=0), 1),
            ("the conservation ratchet, total too high",
             verdict(residue_repo, ref, True, 0, 0,
                     ROOTLESS_RESIDUE_BY_SEGMENT={OTHER: 1},
                     ROOTLESS_TOTAL_BUDGET=2), 1),
            # R2318 -- the absence arm's two population guards. Both were DEAD
            # when first written and a control run said so; these are the rows
            # that make them live.
            ("an UNMARKED tree reds on the gone==0 guard alone",
             verdict(unmarked_repo, ref, True, 0, 0), 1),
            ("a MARKED residue-candidate path leaves the residue",
             verdict(marked_residue_repo, ref, True, 0, 0), 0),
        ):
            if got != want:
                failures.append(f"run() on {label}: expected rc={want}, got {got}")

        # 10. THE FORM ARM MUST NOT RESOLVE, MUST NOT CLAIM IT DID, AND MUST
        #     REFUSE TO DEFER INTO A VOID.
        #
        # The three rows below are the escape hatch `--resolve` opened and the
        # bolt on it. Row 1 is the wiring defect R2242 repaid: with the other
        # arm wired, no checkout is FINE here. Rows 2 and 3 are the bolt --
        # delete the Layer Z line and the form arm reds; write it in a COMMENT
        # and it still reds, which is the distinction `lane-reach` measured one
        # file over. The `#` row is not decoration: without it the check would
        # be satisfiable by the prose that describes the deferral, and Layer
        # C0's real comment block does discuss resolving without invoking it.
        WIRED = (
            "#!/usr/bin/env bash\n"
            "python3 scripts/lib/upstream_citation_anchor_gate.py"
            " --check --resolve\n"
        )
        COMMENTED = (
            "#!/usr/bin/env bash\n"
            "#   python3 scripts/lib/upstream_citation_anchor_gate.py"
            " --check --resolve\n"
            "echo 'the resolution arm used to run here'\n"
        )
        wired_repo = git_fixture(
            "repo_wired", f"// `{UNICAST}` @ `fn keeper()`\n" + MARK, runci=WIRED
        )
        commented_repo = git_fixture(
            "repo_commented",
            f"// `{UNICAST}` @ `fn keeper()`\n" + MARK,
            runci=COMMENTED,
        )
        for label, got, want in (
            ("the form arm, other arm wired, no checkout",
             verdict(wired_repo, None, False, 0, 0), 0),
            ("the form arm when run-ci.sh only MENTIONS --resolve in a comment",
             verdict(commented_repo, None, False, 0, 0), 1),
            ("the form arm when there is no run-ci.sh at all",
             verdict(anchor_repo, None, False, 0, 0), 1),
            # The wiring check belongs to the FORM arm alone. A resolving run
            # already grades every needle, so making it also demand its own
            # invocation would be a gate asserting it was called.
            ("the RESOLUTION arm, unaffected by the wiring check",
             verdict(anchor_repo, ref, True, 0, 0), 0),
        ):
            if got != want:
                failures.append(f"run() on {label}: expected rc={want}, got {got}")

        # 11. THE PROSE SHAPE THAT REACHED HOSTED LAYER C0 (open-debt item 897).
        #
        # A capture README named two upstream source lines the way a sentence
        # does -- a parenthesised root-less path with a line RANGE after it, and
        # the same with a single line -- and the push went out because the
        # pre-push hook did not run this gate. Hosted C0 then read the residue
        # at one above its budget and the total at one above its own. Every
        # fixture above is a source-file comment; none was prose in a markdown
        # file, and none used a range, so the gate's grip on THIS shape was
        # assumed rather than driven. The two bodies below are that paragraph
        # before and after its repair, and the rows are the three verdicts the
        # push met: the form arm the hook runs, the resolution arm hosted runs,
        # and a control that sits the budgets on the bad count so the rows
        # above it are known to fail on the budgets and on nothing else.
        #
        # ASSEMBLED from segments, like every path in this function: this file
        # is tracked and a literal here would be a citation of its own.
        RL_NET = _p("net", "runtime", "orchestrator.rs")
        RL_SRC = _p("src", "lib.rs")
        ROOTED_NET = _p("zenoh", "src", "net", "runtime", "orchestrator.rs")
        ROOTED_SRC = _p("commons", "zenoh-protocol", "src", "lib.rs")
        NEEDLE_NET = "let scout: ScoutingMessage = Scout {"
        NEEDLE_SRC = "pub const VERSION: u8 = 0x09;"
        ref4 = base / "ref4"
        for rel, text in (
            (ROOTED_NET, f"fn a() {{}}\n    {NEEDLE_NET}\n"),
            (ROOTED_SRC, f"{NEEDLE_SRC}\n"),
        ):
            (ref4 / rel).parent.mkdir(parents=True)
            (ref4 / rel).write_text(text)
        README_BAD = (
            "* **That a stock node emits these bytes.** The Scout is wz's own.\n"
            "  The scouting initiator builds its Scout with `zid: None`\n"
            f"  (`{RL_NET}:1010-1014`); this file's Scouts do carry one.\n"
            "  The version byte `0x09` is zenoh's\n"
            f"  (`zenoh-protocol` 1.10.1, `{RL_SRC}:31`).\n"
        )
        README_FIXED = (
            "* **That a stock node emits these bytes.** The Scout is wz's own.\n"
            "  The scouting initiator builds its Scout with `zid: None`\n"
            f"  (`{ROOTED_NET}` @ `{NEEDLE_NET}`);\n"
            "  this file's Scouts do carry one.\n"
            "  The version byte `0x09` is zenoh's\n"
            f"  (`{ROOTED_SRC}` @ `{NEEDLE_SRC}`).\n"
        )
        # The anchored citations in the BAD body are what make `net` and `src`
        # candidate segments at all (the derivation reads the tree's own
        # root-anchored paths), so the bad body carries one of each, apart from
        # the two root-less spellings it is about.
        ANCHORS = (
            f"// `{ROOTED_NET}` @ `{NEEDLE_NET}`\n"
            f"// `{ROOTED_SRC}` @ `{NEEDLE_SRC}`\n"
        )
        readme_bad = git_fixture(
            "repo_readme_bad", README_BAD + ANCHORS + MARK,
            runci=WIRED, fname="README.md",
        )
        readme_fixed = git_fixture(
            "repo_readme_fixed", README_FIXED + ANCHORS + MARK,
            runci=WIRED, fname="README.md",
        )
        for label, got, want in (
            ("README prose with two root-less lines, form arm (the hook's)",
             verdict(readme_bad, None, False, 0, 0), 1),
            ("README prose with two root-less lines, resolution arm (hosted's)",
             verdict(readme_bad, ref4, True, 0, 0), 1),
            ("the same two lines once the budgets sit on their count",
             verdict(readme_bad, ref4, True, 0, 0,
                     ROOTLESS_RESIDUE_BY_SEGMENT={"net": 1, "src": 1},
                     ROOTLESS_TOTAL_BUDGET=2), 0),
            ("the repaired paragraph, form arm",
             verdict(readme_fixed, None, False, 0, 0), 0),
            ("the repaired paragraph, resolution arm",
             verdict(readme_fixed, ref4, True, 0, 0), 0),
        ):
            if got != want:
                failures.append(f"run() on {label}: expected rc={want}, got {got}")

        # 12. THE EXPOSURE (open debt 799), driven end to end. The shape is the
        #     one R2755 met: the root-less tokens sit in a file nobody touched,
        #     and ONE correctly rooted citation in a different file turns their
        #     segment into a candidate. The fixtures are a before and an after:
        #     `expose_before` carries the tokens and no teacher, `expose_after`
        #     is the same tree plus the single teaching line. The ONLY change
        #     between them is that line, so the refusal on `after` must name it.
        EXPOSE_TOKENS = f"// {RL_OTHER}:1\n// {RL_OTHER}:2\n"
        TEACHER = f"// `{ROOTED_OTHER}` @ `fn other_keeper()`\n"
        ANCHOR_ONLY = f"// `{UNICAST}` @ `fn keeper()`\n" + MARK
        expose_before = git_fixture(
            "repo_expose_before", ANCHOR_ONLY, more={"tokens.rs": EXPOSE_TOKENS}
        )
        expose_after = git_fixture(
            "repo_expose_after", ANCHOR_ONLY,
            more={"tokens.rs": EXPOSE_TOKENS, "teacher.rs": TEACHER},
        )
        # A teacher alone, no tokens: a rooted citation that exposes nothing
        # must cost nothing, or every first citation of a directory reds.
        teacher_only = git_fixture(
            "repo_teacher_only", ANCHOR_ONLY, more={"teacher.rs": TEACHER}
        )
        exposed = refusal(expose_after, ref, True)
        for label, got, want in (
            ("before the teaching citation: tokens alone are not a candidate",
             verdict(expose_before, ref, True, 0, 0), 0),
            ("a teaching citation that exposes no token costs nothing",
             verdict(teacher_only, ref, True, 0, 0), 0),
            ("after it, with no row: refused",
             verdict(expose_after, ref, True, 0, 0), 1),
            ("after it, once the row exists",
             verdict(expose_after, ref, True, 0, 0,
                     ROOTLESS_RESIDUE_BY_SEGMENT={OTHER: 2},
                     ROOTLESS_TOTAL_BUDGET=2), 0),
        ):
            if got != want:
                failures.append(f"run() on {label}: expected rc={want}, got {got}")
        # WHAT THE REFUSAL SAYS is the item's subject. Every needle below is a
        # sentence the old refusal could not have written.
        for what, needle in (
            ("names the exposed segment", f"NEW candidate segment `{OTHER}`"),
            ("names the file holding the rooted citation that taught it",
             "teacher.rs"),
            ("names the file holding the exposed tokens, with the count",
             "tokens.rs x2"),
            ("says the repair is a fixed point", "fixed point"),
            ("does not blame the commit's own text",
             "usually in different files"),
        ):
            if needle not in exposed:
                failures.append(f"the exposure refusal never {what} ({needle!r})")
        if "This commit ADDED one" in exposed:
            failures.append(
                "the exposure refusal still says `This commit ADDED one`, the "
                "sentence R2755 proved can be false of both commit and text"
            )
        # The remaining per-segment events, each against a tree it is TRUE of.
        grown = refusal(expose_after, ref, True,
                        ROOTLESS_RESIDUE_BY_SEGMENT={OTHER: 1},
                        ROOTLESS_TOTAL_BUDGET=1)
        fell = refusal(expose_after, ref, True,
                       ROOTLESS_RESIDUE_BY_SEGMENT={OTHER: 3},
                       ROOTLESS_TOTAL_BUDGET=3)
        gone_seg = refusal(expose_before, ref, True,
                           ROOTLESS_RESIDUE_BY_SEGMENT={OTHER: 2},
                           ROOTLESS_TOTAL_BUDGET=2)
        declared = refusal(expose_before, ref, True,
                           ROOTLESS_RESIDUE_BY_SEGMENT={SEG: 1},
                           ROOTLESS_TOTAL_BUDGET=1)
        for what, text, needle in (
            ("a rising row says it grew", grown, f"segment `{OTHER}` grew from 1 to 2"),
            ("a falling row says to lower it", fell,
             f"segment `{OTHER}` fell from 3 to 2"),
            ("a row with no candidate behind it says to delete it", gone_seg,
             "no longer a candidate"),
            ("a row for a DECLARED segment says to delete it", declared,
             "is DECLARED in ROOTLESS_SEGMENTS"),
        ):
            if needle not in text:
                failures.append(f"{what}: refusal lacks {needle!r}")
        # The sum's own message must stop claiming a commit wrote the tokens.
        total_msg = refusal(expose_after, ref, True,
                            ROOTLESS_RESIDUE_BY_SEGMENT={OTHER: 2})
        if "EXPOSED" not in total_msg:
            failures.append(
                "the conservation refusal does not mention exposure, so a "
                "commit that only taught a segment is told it wrote a token"
            )
        # THE TABLE ITSELF. A zero row is a segment with no subject, a row for a
        # declared segment is a count that is graded elsewhere; both would be
        # silently dead weight, and `run()` only sees them on the real tree.
        dead = [s for s, n in keep["ROOTLESS_RESIDUE_BY_SEGMENT"].items() if n <= 0]
        double = sorted(set(keep["ROOTLESS_RESIDUE_BY_SEGMENT"]) & set(ROOTLESS_SEGMENTS))
        if dead or double:
            failures.append(
                f"ROOTLESS_RESIDUE_BY_SEGMENT carries dead rows: zero {dead}, "
                f"declared {double}"
            )

        # 13. THE PICO AND BASENAME AXES (open-debt items 697, 708, 724). The
        #     paths are assembled for the reason case 8 gives. The CONTROL is
        #     the dead needle: the same fixture with its needle broken must
        #     turn the verdict from 0 to 1, or a pico axis that resolved nothing
        #     would pass exactly as one that resolved everything.
        PICO_SRC = _p(PICO_ROOT, "src", "net", "filtering.c")
        PICO_CFG = _p(PICO_ROOT, "include", "zenoh-pico", "config.h.in")
        pico_ref = base / "pico"
        (pico_ref / "src" / "net").mkdir(parents=True)
        (pico_ref / "src" / "net" / "filtering.c").write_text(
            "int a;\nint pico_keeper(void) { return 0; }\nint b;\n")
        (pico_ref / "include" / "zenoh-pico").mkdir(parents=True)
        (pico_ref / "include" / "zenoh-pico" / "config.h.in").write_text("#define X 1\n")
        psrc = base / "pico_src"
        psrc.mkdir()

        def pico_text(body: str, pref: pathlib.Path | None = pico_ref):
            (psrc / "f.rs").write_text(body)
            return scan_pico(["f.rs"], psrc, pref)

        good = (f"// `{PICO_SRC}` @\n// `int pico_keeper(void)`\n"
                f"// {PICO_SRC}:2 and {PICO_CFG}\n")
        c, f = pico_text(good)
        if c != {"anchored": 1, "line": 1, "bare": 1} or f:
            failures.append(
                "pico axis: a wrapped anchor, a line and a template path must "
                f"count one each with no finding, got {c} {f}")
        # A TOML basic string is read as its value: an escaped quote in a needle
        # is the quote the source has. A literal string and a Rust comment keep
        # the backslash, so the same text there names nothing.
        toml_in = (r'a = "x\"y\u0041" # "\"' + "\n" + r"b = '\"'" + "\n"
                   + 'c = """q\\' + "\n" + '   r""""' + "\n")
        toml_want = (r'a = "x"yA" # "\"' + "\n" + r"b = '\"'" + "\n"
                     + 'c = """qr""""' + "\n")
        if toml_decoded(toml_in) != toml_want:
            failures.append(
                "toml_decoded: escapes in basic strings only, comments and literal "
                f"strings as written: got {toml_decoded(toml_in)!r}, want {toml_want!r}")
        PICO_NAMES = _p(PICO_ROOT, "src", "net", "names.c")
        (pico_ref / "src" / "net" / "names.c").write_text('const char *uri = "a/b";\n')
        quoted = "`" + PICO_NAMES + "` @ `const char *uri = " + r'\"a/b\";' + "`"
        for name, body, want_findings in (
            ("q.toml", f'reason = "{quoted}"\n', 0),
            ("q.toml", f"reason = '{quoted}'\n", 1),
            ("q.rs", f"// {quoted}\n", 1),
        ):
            (psrc / name).write_text(body)
            qc, qf = scan_pico([name], psrc, pico_ref)
            if qc["anchored"] != 1 or len(qf) != want_findings:
                failures.append(
                    f"pico axis: an escaped-quote needle in {body.strip()!r} must "
                    f"count one anchor with {want_findings} finding(s), got {qc} {qf}")
        saved = {k: globals()[k] for k in _BUDGETS[-3:]}
        try:
            globals().update(PICO_LINE_BUDGET=0, PICO_BARE_BUDGET=0, BASENAME_LINE_BUDGET=0)
            if pico_verdict(c, f, 0, True)[0] != 1:
                failures.append("pico axis: budgets of 0 must refuse one line and one bare")
            globals().update(PICO_LINE_BUDGET=1, PICO_BARE_BUDGET=1)
            if pico_verdict(c, f, 0, True)[0] != 0:
                failures.append("pico axis: a clean fixture on budget refused: "
                                f"{pico_verdict(c, f, 0, True)[1]}")
            dead_c, dead_f = pico_text(good.replace("pico_keeper", "pico_gone"))
            if pico_verdict(dead_c, dead_f, 0, True)[0] != 1:
                failures.append("pico axis: a DEAD needle did not turn the verdict to 1")
            past_c, past_f = pico_text(good.replace(":2 ", ":9 "))
            if pico_verdict(past_c, past_f, 0, True)[0] != 1:
                failures.append("pico axis: a line past the end did not refuse")
            form_c, form_f = pico_text(good.replace("pico_keeper", "pico_gone"), None)
            if form_f or form_c != c:
                failures.append(
                    "pico axis: with no checkout it must count the same and "
                    f"resolve nothing, got {form_c} {form_f}")
            if pico_verdict({"anchored": 0, "line": 0, "bare": 0}, [], 0, True)[0] != 1:
                failures.append(
                    "pico axis: a tree that records the submodule and cites none "
                    "of it must refuse")
            if pico_verdict({"anchored": 0, "line": 1, "bare": 1}, [], 0, False)[0] != 0:
                failures.append(
                    "pico axis: a tree with no submodule must not demand an anchor")
            # The basename ratchet, both ways, over a name the fixture tracks
            # and one it does not. Assembled for the reason case 8 gives.
            base_body = ("// " + "orchestrator.rs" + ":" + "12 and "
                         + "f.rs" + ":" + "3\n")
            (psrc / "f.rs").write_text(base_body)
            n = scan_basenames(["f.rs"], psrc, {"f.rs"})
            if n != 1:
                failures.append(f"basename axis: one foreign name expected, got {n}")
            if pico_verdict({"anchored": 1, "line": 1, "bare": 1}, [], n, True)[0] != 1:
                failures.append("basename axis: one token over a budget of 0 did not refuse")
            globals()["BASENAME_LINE_BUDGET"] = 2
            if pico_verdict({"anchored": 1, "line": 1, "bare": 1}, [], n, True)[0] != 1:
                failures.append("basename axis: one token under a budget of 2 did not refuse")
        finally:
            globals().update(saved)
        # The axis is wired into `run()`: a fixture tree with one pico line and
        # budgets of 0 refuses, and the same tree on budget passes.
        pico_repo = git_fixture(
            "repo_pico", f"// `{UNICAST}` @ `fn keeper()`\n// {PICO_SRC}:2\n" + MARK)
        for label, got, want in (
            ("a pico line over a budget of 0", verdict(pico_repo, ref, True, 0, 0), 1),
            ("a pico line on budget",
             verdict(pico_repo, ref, True, 0, 0, PICO_LINE_BUDGET=1), 0),
        ):
            if got != want:
                failures.append(f"run() on {label}: expected rc={want}, got {got}")
        if PICO_BARE_CITE.search(own) or PICO_LINE_CITE.search(own) or PICO_ANCHOR_CITE.search(own):
            failures.append(
                "this file writes a pico path literal; assemble it from segments "
                "so the gate does not cite the submodule")

    # R2615 — `resolve_mode`, the hook's opportunistic decision, graded on all
    # SIX combinations rather than the two the hook happens to take. The mode
    # lived in `main()` for exactly as long as it took to notice that nothing
    # could see it, which is the shape R2613 had just paid for one gate over.
    # The notice rows assert the CONSTANT, not a paraphrase: a skip that stops
    # announcing itself is the failure this mode exists to avoid, and a test
    # comparing against its own copy of the words would not catch it.
    for label, got, want in (
        ("neither flag", resolve_mode(False, False, None), (False, None)),
        ("neither flag, pin present", resolve_mode(False, False, ref), (False, None)),
        ("--resolve with a pin", resolve_mode(True, False, ref), (True, None)),
        # `--resolve` without a pin must still reach run(), which is what FAILS
        # on it. Deciding False here would turn Layer Z's hard failure into a
        # quiet form-only pass -- the regression this mode must not cause.
        ("--resolve with NO pin still demands resolution",
         resolve_mode(True, False, None), (True, None)),
        ("--resolve-if-pinned with a pin resolves",
         resolve_mode(False, True, ref), (True, None)),
        ("--resolve-if-pinned with NO pin announces",
         resolve_mode(False, True, None), (False, FORM_ONLY_NOTICE)),
        ("both flags with NO pin: explicit wins",
         resolve_mode(True, True, None), (True, None)),
    ):
        if got != want:
            failures.append(f"resolve_mode on {label}: expected {want}, got {got}")

    # `resolved_spans` answers for another reader, so it is held to what `scan`
    # does with the same four paths: an anchored rooted path and a declared
    # root-less one are looked up at the pin, an undeclared root-less token is
    # residue, and a path under no upstream root is not upstream's.
    WZ_PATH = _p("crates", "wz-probe", "src", "lib.rs")
    probe = f"`{UNICAST}` @ `fn keeper(` then {RL} beside {RL_OTHER} and {WZ_PATH}"
    spans = resolved_spans(probe)

    def _graded(token: str) -> bool:
        at = probe.index(token)
        return any(a <= at and at + len(token) <= b for a, b in spans)

    placed = tuple(_graded(t) for t in (UNICAST, RL, RL_OTHER, WZ_PATH))
    if placed != (True, True, False, False):
        failures.append(
            f"resolved_spans graded (anchored, declared root-less, residue, wz) "
            f"as {placed}, expected (True, True, False, False)"
        )

    for f in failures:
        print(f"  upstream-citation-anchor: SELFTEST FAIL -- {f}", file=sys.stderr)
    if failures:
        return 1
    print(
        "  upstream-citation-anchor: selftest passed -- the rooted scan cases "
        "(mid-path match, line past EOF, gone path in both forms, a resolving "
        "anchor not double-counted, a dead needle, a gone anchored file, an "
        "empty population, and this file writing no upstream path literal of "
        "its own), NINE on the root-less axis (a root-anchored LINE, BARE and "
        "ANCHORED citation each NOT double-counted on it; a root-less line and "
        "a root-less bare filed there and nowhere else; a gone root-less path "
        "as a finding; a stale root-less line as a RATCHET and not a finding; "
        "the form arm counting without resolving; and a declared segment the "
        "pin cannot uniquely place reding per occurrence), FIVE on the "
        "candidate derivation (it proposes a segment a rooted citation names, "
        "excludes a directory of the scanned tree, invents nothing from no "
        "citation, sizes the residue over UNDECLARED segments only, and leaves "
        "a token no rooted citation proposes out of it), FIVE on the absence "
        "marker (counted and not double-counted; the ROOTED form masked out of "
        "BARE, which the live population cannot exercise; a marker on a path "
        "the pin STILL HAS reding, which is the arm's other direction; the "
        "root-less form; and the form arm counting without resolving), plus "
        "22 run() "
        "verdicts -- zero population, no anchored citation, a budget exceeded, "
        "a budget undershot, a mixed tree otherwise clean, a dead needle with "
        "findings as the only live guard, no checkout while resolving, a clean "
        "tree returning 0, EIGHT on the root-less budgets (all four on budget, "
        "the line budget exceeded and undershot, the stale-line ratchet off by "
        "one, the residue ratchet on and off budget, and the R2322 "
        "conservation total off in each direction while all four of the "
        "others sit exactly on their number), the form arm passing "
        "with no checkout, and FOUR on the deferral itself: the other arm "
        "wired (0), named only in a run-ci comment (1), no run-ci.sh at all "
        "(1), and the resolution arm unaffected by any of it (0). "
        "MUTATION-CHECKED, each guard against the rows that exist for it: "
        "disabling the budget guard reds the budget row, disabling the findings "
        "guard reds the dead-needle row, and making `resolution_arm_is_wired` "
        "always answer True reds the comment-only and absent rows and nothing "
        "else. R2317 ran the same control over its six new guards and one came "
        "back GREEN -- the lookbehind row, whose fixture used the ANCHORED form, "
        "which `scan` masks before the root-less passes; re-cast on the LINE "
        "and BARE forms it reds. The other five red as written: dropping the "
        "gone-path finding, the stale count, the refusal to guess between two "
        "candidate directories, the residue count, and the component rule in "
        "the candidate derivation. R2318 ran it again over the absence marker's "
        "five guards and TWO came back green: nothing asserted that an UNMARKED "
        "tree reds, and every marked fixture used a ROOTED path the residue "
        "never counted, so un-masking it changed nothing. Both have rows now, "
        "and all five red. Item 897 added FIVE rows on the shape that reached "
        "hosted C0 through a push the hook did not grade: README prose naming "
        "two root-less source lines, one with a line RANGE, read by the form "
        "arm and by the resolution arm (both red), the same text with the "
        "budgets on its count (green, so the red rows fail on the budgets and "
        "on nothing else), and the paragraph repaired to the anchored form in "
        "both arms (green). Mutation-checked: skipping markdown in the residue "
        "tally reds three of them, and disabling the residue and conservation "
        "ratchets reds both red rows; and `resolved_spans` grades an anchored "
        "and a declared root-less path and neither a residue token nor a wz path. "
        "The pico and basename axes (items 697, 708, 724): a wrapped pico "
        "anchor, a line and a template path counted once each; a DEAD needle "
        "and a line past the end turning the verdict to 1 (the control); no "
        "checkout counting the same and resolving nothing; a recorded submodule "
        "with no citation refused; the basename ratchet both ways; and run() "
        "refusing a pico line over budget and passing it on budget"
    )
    return 0


#: THE FORM-ONLY NOTICE. A constant so the selftest asserts the SAME string the
#: hook prints, rather than a paraphrase that could drift away from it.
FORM_ONLY_NOTICE = (
    "  upstream-citation-anchor: the RESOLUTION arm did NOT run -- no checkout "
    "declaring the pinned version is reachable on this machine. The FORM arm "
    "below graded shape only; a citation naming a path or needle that no longer "
    "exists upstream will reach origin and be caught by hosted Layer Z."
)


def resolve_mode(
    explicit: bool, opportunistic: bool, ref: pathlib.Path | None
) -> tuple[bool, str | None]:
    """`(resolve, notice)` for one invocation -- R2615.

    WHY THE OPPORTUNISTIC MODE IS A THIRD MODE rather than a softening of
    `--resolve`. `--resolve` must keep FAILING without a checkout: in Layer Z,
    which builds zenohd, an absent source IS the failure (open debt 581
    condition 3), and letting that arm fall back would silently retire the only
    lane grading resolution today. `--resolve-if-pinned` is for the other
    caller -- a git hook, where the checkout's presence is a fact about the
    DEVELOPER'S MACHINE and not about the push being made, so refusing the push
    would punish the wrong subject.

    It is safe by construction rather than by care: `upstream_root()` already
    returns None for a checkout whose manifest does not declare the pinned
    version, so this either grades against the RIGHT source or grades nothing
    and says so. It cannot grade against a stale pin -- the failure that
    function's own docstring records having measured.

    THE NOTICE IS NOT OPTIONAL when the arm is skipped. A skip that prints
    nothing is indistinguishable from a pass, which is the whole class this
    gate's deferral comments keep naming; it is returned here rather than
    printed so a caller cannot forget it and a test can read it.

    ⚠ `explicit` WINS. `--resolve --resolve-if-pinned` together must still fail
    without a pin: the opportunistic flag may only ADD resolution, never remove
    a demand the caller already made.
    """
    if explicit:
        return True, None
    if not opportunistic:
        return False, None
    if ref is not None:
        return True, None
    return False, FORM_ONLY_NOTICE


def check_prose(paths: list[str]) -> int:
    """Grade a round's own prose BEFORE `append-round.sh` freezes it.

    THE LEDGER IS OUTSIDE EVERY OTHER ARM OF THIS GATE, BY DESIGN.
    `SKIP_PREFIXES` holds `docs/.atomic/`, and that exclusion is deliberate --
    grading frozen history would demand repairs to entries that must not
    change, which is why the list is not to be widened. The consequence nobody
    had drawn: ledger prose is a population carrying upstream claims with NO
    oracle, exactly the gap `store_reason_citation_gate` was built to close one
    field over, still open in the field beside it. MEASURED over all 2740
    entries: 97 anchored citations, ONE of which does not resolve -- Round
    2723's, which anchors the serial link's unicast module to a needle
    qualifying `get_port_mut` as `pub(crate)`, where the pin declares it with no
    such qualifier. One percent, and permanent: nothing can ever catch it.

    So this runs BEFORE the append, which is the only moment the prose is still
    editable, and it therefore never asks a frozen entry to change -- it does
    not reopen what `SKIP_PREFIXES` closed.

    ⚠ IT REFUSES UN-ANCHORED FORMS, AND THE REASON IS NOT A BUDGET. Because the
    store is skipped, a bare citation here costs no ratchet and breaks no push.
    It costs something quieter: a citation with no needle cannot be checked by
    anyone, ever, so a false one survives as audit trail. Anchoring is what
    makes the claim gradable at all. DERIVED rather than imposed -- rounds
    2702-2741 wrote 8 anchored citations, 0 line-form and 0 bare, so this
    refuses nothing the tree already does.

    ⚠ `rootless_loc` IS NOT OPTIONAL HERE. Passing `None` selects `scan`'s FORM
    arm, which counts the absence markers and resolves nothing -- a FALSE
    `@ REMOVED` (a path the pin still has) then passes at rc=0. Measured: the
    first draft omitted it and the control for that case came back green while
    every other control was already red.
    """
    if not paths:
        print("ledger-citation: FAIL -- no prose file given", file=sys.stderr)
        print(
            "  A gate that scanned nothing must not report green.",
            file=sys.stderr,
        )
        return 1

    rels, missing = [], []
    for given in paths:
        resolved = pathlib.Path(given).resolve()
        if resolved.is_file():
            rels.append(str(resolved).lstrip("/"))
        else:
            missing.append(given)
    if missing:
        for name in missing:
            print(f"ledger-citation: FAIL -- {name} is not readable", file=sys.stderr)
        return 1

    ref = upstream_root()
    if ref is None:
        print(
            "ledger-citation: SKIP -- no pinned checkout on this machine, so "
            "the form arm alone would pass a citation naming nothing",
            file=sys.stderr,
        )
        return 0

    counts, findings = scan(rels, pathlib.Path("/"), ref, rootless_locations(ref))
    unanchored = (
        counts["bare"]
        + counts["line"]
        + counts["rootless_bare"]
        + counts["rootless_line"]
    )
    print(
        f"ledger-citation: {len(rels)} prose file(s), {counts['anchored']} "
        f"anchored, {counts['bare']} bare, {counts['line']} line-form, "
        f"{counts['rootless_bare']}/{counts['rootless_line']} root-less "
        f"bare/line, {counts['gone']} @ REMOVED, {counts['absent']} @ ABSENT"
    )

    rc = 0
    if unanchored:
        print(
            f"ledger-citation: FAIL -- {unanchored} upstream citation(s) in "
            "this round's prose are not anchored, and a changelog entry FREEZES "
            "on append.",
            file=sys.stderr,
        )
        print(
            "  Write it as `path` @ `needle`, BOTH halves backticked and on ONE "
            "line. The anchor's leader set is // /// //! # #! * and a markdown "
            "'- ' bullet is not in it, so a citation wrapped across two bullets "
            "is silently demoted to bare.",
            file=sys.stderr,
        )
        rc = 1
    for finding in findings:
        print(f"ledger-citation: FAIL -- {finding}", file=sys.stderr)
        rc = 1
    return rc


def main() -> int:
    ap = argparse.ArgumentParser(
        prog="upstream_citation_anchor_gate.py",
        description="Upstream claims must resolve against the pinned checkout.",
    )
    ap.add_argument("--check", action="store_true", help="read the real tree")
    ap.add_argument("--selftest", action="store_true", help="drive the verdicts")
    ap.add_argument(
        "--resolve",
        action="store_true",
        help="also resolve every path and needle against the pinned checkout "
        "(requires one; without this flag only the FORM arm runs)",
    )
    ap.add_argument(
        "--resolve-if-pinned",
        action="store_true",
        help="resolve when a correctly-pinned checkout is reachable, and "
        "ANNOUNCE a form-only run when none is (for a git hook, where the "
        "checkout is a fact about the machine and not about the push)",
    )
    ap.add_argument(
        "--prose",
        nargs="*",
        metavar="FILE",
        help="grade a ROUND'S OWN prose files before they are appended to the "
        "changelog, refusing any upstream citation that is not anchored (see "
        "`check_prose`)",
    )
    args = ap.parse_args()
    if args.selftest:
        return selftest()
    if args.prose is not None:
        return check_prose(args.prose)
    ref = upstream_root()
    resolve, notice = resolve_mode(args.resolve, args.resolve_if_pinned, ref)
    if notice:
        print(notice, file=sys.stderr)
    return run(ROOT, ref, resolve=resolve)


if __name__ == "__main__":
    sys.exit(main())
