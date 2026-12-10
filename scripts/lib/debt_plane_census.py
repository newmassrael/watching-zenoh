#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

r"""R311y919 (no register item) — how many ANALYZER-PLANE debts are still open,
as a number a command produces rather than one a session remembers.

It closes no register item on purpose: it is the INSTRUMENT a repayment loop
measures itself with, not the repayment of anything. The debt it does surface is
its own -- item 454, that this input lives outside the repository.

## Why this exists

The analyzer's open debts live in an agent-memory register outside this
repository, and until this round the only way to answer "how many are left" was
to read it and judge. That was done twice in one session and gave two different
answers -- 25 by a keyword sweep and 73 by reading all 380 open items -- because
the register is written in Korean and names CONCEPTS ("the interest plane", "the
verdict", "the report") that share no token with any crate name. Open-debt item
190 had already recorded that a keyword sweep is structurally a FLOOR; this is
its third demonstration.

So the judgement is made once, written into the register as a ROSTER, and this
script is what reads it back. A repayment loop needs a completion condition it
cannot talk itself out of, and a number one command prints is that.

## What it checks, and why each direction matters

1. Every rostered number EXISTS in the register. A roster naming an item that
   was renumbered away is a roster that has stopped pointing at anything.
2. Every rostered number is OPEN. A closed item still on the roster inflates the
   remaining count, which is the direction that makes a loop run forever.
3. No open item's number exceeds `swept_through`. This is the ratchet: a debt
   filed after the sweep arrives UNJUDGED, and without this the roster goes
   quietly stale the moment the next round files a residue -- which every round
   in this series does.
4. The roster's two classes are disjoint, and the owner-decision class is
   reported separately rather than folded into the target. An item whose own
   text says "nobody has decided whether to" is not work a loop can finish, and
   counting it would make the completion condition unreachable.

## The PRIORITY queue (R2101) -- a claim the next round cannot walk past

The roster answers "how many are left". It does NOT answer "which one next",
and until R2101 nothing did: the loop picked, and a pick is a judgement made
once and forgotten. When the owner names an item to take FIRST -- as happened
on 2026-08-25 for item 524 -- that instruction had nowhere to live except
prose, and prose is what this whole file exists to replace.

So the roster block carries an ORDERED `priority` line, and its head is the
claim on the next round. Three properties make it a claim rather than a note:

* It is printed FIRST, above the count. A reader who runs this sees what to
  take before seeing how much is left.
* A standing claim EXITS 3. Not 0, because a queue with work in it is not a
  clean state; not 1, because the register is not broken. Two verdicts, two
  codes, so "you owe a pick" can never be misread as "the roster is damaged".
* The head STAYS the head until the item is closed. There is no way to
  discharge a claim except by closing the item it names, which is the ratchet
  that makes "pick it first" enforceable rather than advisory.

`WZ_DEBT_PRIORITY_ACK=<n>` is how a round declares it is taking the claim,
and it is checked against the HEAD specifically. Acking a different open item
FAILS and names the head -- otherwise the ack would be a way to acknowledge
the queue while working on something else, which is exactly the move it
exists to prevent.

Priority is a SEPARATE AXIS from the roster and deliberately not a subset of
it: three of the four items filed on 2026-08-25 are analyzer-plane `밖`
(a missing SONAME, an undeclared apt dependency, an argv default) and are
still work the owner can put at the front. What priority DOES require is that
the item was judged (`<= swept_through`) and is not held for an owner
decision -- a queue cannot order a round to take something nobody decided.

## The RANKING and LINEAGE axes (R2302, open-debt item 639)

The round discipline names four more axes and, until this round, NOTHING read
any of them -- they were prose, which is the failure the operator's standing
rule (10) names ("a reason written in prose is one nobody measures"). MEASURED
before the change: `grep -n 'critical\|ordinary\|unranked\|@from\|deferred'`
over this file returned ZERO lines, while the register already carried the
annotations on fifteen items. Declared, never judged.

* `critical` / `ordinary` -- which open item to take first. Rule (11) says to
  take from the critical line when it is not empty; there was no such line.
* `@from: <n>` / `@from: none` -- whether the item was CREATED by the round
  paying item `<n>`, or merely ENCOUNTERED while paying something. Rule (13)
  turns on that distinction, because charging an encountered debt to the round
  that tripped over it lengthens every chain and sinks old debt.
* chain depth -- DERIVED here from `@from:`, never read from prose. Item 637
  wrote "chain depth 2: 631 -> 634 -> 637" by hand; a hand-written depth is a
  second copy of a derivable fact, so this reader derives it and judges the
  hand-written one against the derivation rather than trusting it.
* `deferred` -- an item whose chain is deeper than `reaim_cap` is registered
  but NOT paid this round (rule 14). Declared deferral and derived deferral
  must agree in BOTH directions.

### Where an annotation lives, and why that is structural

An item's HEADER is its bold title span: from the item line to the line where
the `**` balance closes, counting only `**` OUTSIDE inline-code spans. That
last clause is not decoration -- item 435's title contains a literal
`char **` inside backticks, and a balance that counted it ran the header 15
lines into the body. MEASURED with the code-span rule: 662 of 662 item lines
close cleanly, 0 runaway.

The annotation RUN is what follows the first `@from:` that carries a VALUE.
That is also structural rather than tidy: item 639's own title lists the four
axis names, including a backticked `` `deferred` `` and a valueless
`` `@from:` ``, and any reader that scanned the whole header would have marked
the item that FILED this debt as deferred. Anchoring on `@from: <value>` and
reading only what follows excludes the axis-name prose by construction.

### `ranked_from`, and why the frontier is DECLARED but pinned

Hundreds of open items predate the discipline. Requiring a ranking on all of
them would make this gate red forever, and exempting them by a hand-written
list would be the escape hatch rule (6) forbids. So the roster DECLARES a
frontier and this reader pins it from both sides:

* every item at or above it must carry `@from:`, and every OPEN one must carry
  a ranking -- unclassified is RED, never a pass;
* no item BELOW it may carry a LINEAGE -- which is what stops a round from
  raising the frontier to dodge. Raising it leaves `@from:`-carrying items
  underneath; stripping those to fix that pushes the unranked count off its
  baseline. The two rules interlock, so the frontier has exactly one value the
  data admits and moving it means doing the work.
* below it a RANKING is welcome (R2310, see below). A ranking cannot be used
  to dodge anything: it makes the unranked count SMALLER, which is the
  direction the ratchet already wants.

### The `unranked` ratchet, and whether 0 is reachable

Rule (12) says the unranked count only falls. Rule (5) says to ask whether a
completion predicate has any path to 0 at all before trusting it, so: the
population is the OPEN items below the frontier, 312 of them when R2310
rewrote this paragraph. It falls when one of them closes, and -- since R2310 --
when one of them is given a `@rank:`, one item at a time. Nothing but filing an
item below the frontier can raise it, which numbers only growing makes
impossible. The path to 0 exists and is the ordinary course of the loop.

### Ranking an item that has no lineage -- `@rank:` (R2310, open-debt item 640)

Item 640's charge was that nothing was lowering the unranked count, and the
reason turned out to be structural rather than anyone's neglect: an item below
the frontier COULD NOT BE RANKED AT ALL. `ranks` was read only from the run
after a valued `@from:`, and giving an item below the frontier a `@from:` is
refused by the rule above. So the only way to rank one old item was to lower
the frontier over the whole span between, which means reconstructing a lineage
for every item in it -- and the lineages of closed items are history nobody
kept. "Not a round's work", as the item said, and in fact not any number of
rounds' work at that price.

`@rank: critical` / `@rank: ordinary` is the way down. It is read from the
whole header (outside inline code) rather than from after `@from:`, which is
why it needs to be a TOKEN: R2302 anchored the reading on `@from:` precisely
because item 639's own title listed the axis names and a whole-header word
scan read it as both rankings at once. MEASURED before choosing this, over
today's register: of the 312 open items below the frontier, a whole-header
scan outside inline code would call ZERO of them ranked. The token is not
needed to avoid a false positive today; it is needed so the next title that
DISCUSSES ranking does not become one.

What this actually buys is rule (11)'s field of view. The take order reads the
critical line, the critical line is the ranked items, and until R2310 nothing
below 625 could be on it -- so an old, urgent debt was invisible to the
mechanism that picks work, however loudly its own text shouted. R2310 ranked
four of them (47 and 328 critical, 83 and 85 ordinary) and the take order
printed "take item 328 next" for the first time.

Both spellings feed ONE set, so an item that says `critical` after its
`@from:` and again as a token is ranked once, while `critical` and `ordinary`
together still order nothing and stay a FAIL.

The baseline is DECLARED in the roster, not derived, for R2301's reason: a
baseline derived from the population it measures follows that population and
can never fail. It is judged in BOTH directions, the doc-link-budget idiom
this workspace already uses -- above it means an item arrived unranked, below
it means lower the number in the same commit.

### Lifting a hold -- `reaim_ttl` (R2308, open-debt item 641)

R2302 made `deferred` a real hold: item 637 stopped being takeable the moment
the depth derivation started running. What it did NOT give that hold was an
END. Rule (14) says a held item is "the first candidate when the cap lifts"
and NOTHING said when the cap lifts, so 637 was held indefinitely -- filed as
"registered, not unpaid" while being, in effect, unpayable.

The mismatch is that DEPTH IS STATIC and rule (14)'s reason is DYNAMIC. A
chain's depth never falls: `@from:` is written once and stays, so an item past
the cap is past it forever. But what the cap defends against is a round chasing
its own residue while older debt sinks, and that danger passes -- once other
rounds have run on other chains, taking the held item is no longer chasing
anything. So the hold needs a clock, and the clock is rounds.

* WHEN the hold started: the round stamp of the nearest ancestor on the item's
  `@from:` chain that is CLOSED and dated. Not the parent specifically --
  `@from: n` means "the round paying n created this", and that round may have
  filed the residue without managing to close n, which leaves the parent open
  and undated. Walking up to the nearest DATED ancestor is the derivation that
  survives that case; finding none is RED, below.
* WHAT time it is now: the highest round stamp on any closed item in the
  register. The register dates its own closures (`✅ CLOSED (R2301, ...)`), so
  this clock is read from the same file and needs no ledger, no `git`, and no
  second source that could disagree. MEASURED: 242 of 321 closed items carry a
  stamp, spanning R1834..R2307; the 79 without predate the convention and only
  ever lower a maximum, never raise it.
* The hold EXPIRES when `now - started >= reaim_ttl`, and this reader then
  prints the item on a RELEASED line ABOVE the critical line and puts it at the
  FRONT of the take order -- which is rule (14)'s "first candidate", turned
  from a sentence into the line a round actually reads.

Is 0 reachable (rule 5)? Yes, and structurally: `started` is fixed at the round
that filed the item and `now` only rises, so EVERY hold expires. Indefinite
deferral -- the thing item 641 was filed for -- is no longer a state this
reader can produce.

A hold nobody can date is RED, not a quiet hold. If no ancestor on the chain is
closed and dated, this reader has no start date, cannot expire the hold, and
says so with exit 1. That is the direction that matters: a hold that cannot be
dated is exactly a hold that cannot be lifted, which is the defect being paid
here, and letting it pass silently would rebuild it one item at a time.

`reaim_ttl` is DECLARED in the roster, like `ranked_from` and
`unranked_baseline` and for R2301's reason -- a ttl derived from the holds it
measures would follow them and could never expire anything. Its value is a
judgement about how long a chain stays hot: the deepest chain this register has
ever derived is 2 (631 -> 634 -> 637), so a chain occupies at most a couple of
consecutive rounds, and 5 is comfortably past that.

### Why the critical line does NOT change the exit code

The PRIORITY queue exits 3 because it is a claim on ONE round. A ranking is an
ordering over the whole open set, so making `critical` non-empty exit non-zero
would mean this census can never report clean while any critical item is open
-- a value with no path to 0, which is the trap rule (5) exists to catch. The
critical, released and deferred lines are printed, above the count, where rules
(11) and (14) say to read them. What DOES exit 1 is an axis nobody classified,
and a hold nobody can date.

## What it deliberately does NOT do

It does not judge. Nothing here decides whether an item is analyzer-plane -- the
roster is a human judgement recorded in the register, and a script that
re-derived it from keywords would reintroduce exactly the floor this file
exists to replace.

It also does not decide a RANKING. `critical` and `ordinary` are the operator's
words in the register; this file reads them, counts what carries neither, and
refuses to guess.

## `--same-file`: the open items that name one file (R4500, open-debt item 418)

An item's "the material is already there" can be refuted by a fact another item
recorded about the same file: both true, and the second voids the first's plan
(an item said a capture already held the traffic, two items away another said
this tree writes the half of that capture the plan needed foreign). Nothing set
them side by side, and a round found it only after starting the design. This
mode lists, per file name, the OPEN items whose text names it, for a person to
read together before starting either. It groups and does not judge: telling a
contradiction from agreement is the reader's part. A name named by more items
than `--max-group` (default 8) is ubiquitous (`run-ci.sh`) rather than a shared
subject, and is counted on one line instead of listed.

## Why it is NOT wired into a CI layer

Its input is machine-local: the register lives in the agent-memory directory,
which no clone and no CI runner has. A gate whose input is absent must FAIL
rather than skip -- "a population of zero is green" is this workspace's most
expensive recurring defect -- so wiring it into a hosted layer would make every
CI run red. It therefore exits 2 (not 0) when the register is unreadable, and
lives as a LOCAL tool until the roster moves into the store, which is where
`debt-carry-N48` already says debt items belong. That move is open-debt item
454.
"""

from __future__ import annotations

import os
import pathlib
import re
import sys
import typing

DEFAULT_REGISTER = (
    pathlib.Path.home()
    / ".claude"
    / "projects"
    / "-home-coin-watching-zenoh"
    / "memory"
    / "project_open_debt_unregistered.md"
)

BEGIN = "<!-- ANALYZER-ROSTER-BEGIN -->"
END = "<!-- ANALYZER-ROSTER-END -->"

# The register numbers items in THREE shapes and a reader that knows only one
# reports dozens of items as absent. Both forms, always -- see the register's
# own "이 파일을 기계로 셀 때" section, and open-debt item 295.
ITEM_FORMS = (
    re.compile(r"^-\s*\*\*\s*(?:[^\w\s]+\s*)*(\d{1,3})\.\s", re.M),
    re.compile(r"^(\d{1,3})\.\s", re.M),
)


def register_path() -> pathlib.Path:
    """The register, overridable so a damage probe can point at a fixture."""
    override = os.environ.get("WZ_DEBT_REGISTER")
    return pathlib.Path(override) if override else DEFAULT_REGISTER


def item_lines(text: str) -> tuple[dict[int, str], dict[int, str]]:
    """`(live titles, archived titles)`, split by whether a fold encloses them.

    R2250b (open-debt item 603). The register's own closing convention writes
    the CLOSED verdict ABOVE and folds the item's original wording BELOW, into
    `<details>`. Reading the file as flat text and letting the last match win
    therefore returns the ARCHIVED title, which carries no verdict word because
    it was written before there was one -- so an item closed by the convention
    this repository actually uses reads back as open. MEASURED on the register
    at the time this was written: seven of them, `558 559 580 582 595 598 600`,
    two of which sit on the analyzer roster.

    ⚠ The population GROWS every time a round closes an item properly, which is
    why the defect survived: closing 600 by the convention took the count from
    six to seven. It also escaped the guard one level up -- "item N is CLOSED
    and still on the roster" can never fire for an item whose title is read as
    open.

    The depth scan is the one `unclosed_folds` already does, deliberately reused
    rather than reimplemented: one balance, no HTML parser, for the reason
    stated there.
    """
    live: dict[int, str] = {}
    archived: dict[int, str] = {}
    depth = 0
    for line in text.split("\n"):
        if "<details>" in line:
            depth += 1
        for form in ITEM_FORMS:
            m = form.match(line)
            if m:
                (archived if depth > 0 else live)[int(m.group(1))] = line
                break
        if "</details>" in line:
            depth = max(0, depth - 1)
    return live, archived


def items(text: str) -> dict[int, str]:
    """Every item's number mapped to its LIVE title line.

    An item that exists only in archived form keeps that title, so a number is
    never silently absent; what an archive must not do is OVERWRITE a live
    verdict, which is what `item_lines` separates.
    """
    live, archived = item_lines(text)
    return {**archived, **live}


#: The words a title uses to say an item is discharged. DERIVED from the
#: register, not chosen: `CLOSED` (277 titles), `REFUTED` (3, where the round
#: that filed the item disproved it) and `DUPLICATE` (1, item 213, kept under
#: its number on purpose). `PAID` is NOT here although the operator's counting
#: recipe names it -- no title uses it, and `verdict_findings` refuses a word
#: this register does not carry, because a vocabulary entry that can never
#: match is an exemption nothing judges.
VERDICTS = ("CLOSED", "REFUTED", "DUPLICATE")

#: The mark a discharged title carries beside its word. Two of the three words
#: are always preceded by it; `DUPLICATE` is not, which is why the word list
#: exists at all rather than just this.
DISCHARGED = "✅"


def is_open(title: str) -> bool:
    if DISCHARGED in title:
        return False
    return not any(word in title for word in VERDICTS)


def verdict_findings(live: dict[int, str]) -> list[str]:
    """The vocabulary, judged in BOTH directions against the register.

    Forward: a title marked discharged whose verdict word this reader does not
    know is a FAIL and not an open item -- unclassified is red, or the mark
    becomes a way to close an item the counter keeps counting.

    Backward: a word in `VERDICTS` that no live title uses is a FAIL too. That
    is the arm that keeps this list from growing into a table of possibilities
    nobody has to justify, and it is the one that removed `PAID`.
    """
    out: list[str] = []
    for number, title in sorted(live.items()):
        if DISCHARGED in title and not any(w in title for w in VERDICTS):
            out.append(
                f"item {number} is marked {DISCHARGED} and its title carries no "
                f"verdict this reader knows ({', '.join(VERDICTS)}). An "
                f"unclassified verdict must be a FAIL: read as open it keeps "
                f"being counted, read as closed by the mark alone the word list "
                f"stops meaning anything"
            )
    for word in VERDICTS:
        if not any(word in title for title in live.values()):
            out.append(
                f"`{word}` is in VERDICTS and no live title uses it. A word that "
                f"cannot match is an entry nothing judges -- drop it in the "
                f"commit that stops using it"
            )
    return out


#: The lineage token, and it REQUIRES a value. A bare `` `@from:` `` occurs in
#: item 639's own title, which lists the axis names -- see the module doc.
FROM_RE = re.compile(r"@from:\s*(none|\d{1,3})")

#: The two ranking words. A header carrying BOTH is a FAIL, not a coin toss.
RANK_WORDS = ("critical", "ordinary")

#: R2310 (open-debt item 640) — the ranking's OWN token, so an item can be
#: ranked WITHOUT being given a lineage. Before this, `ranks` was read only
#: from the run after a valued `@from:`, which meant the 312 open items below
#: the frontier could not be ranked at all: giving one a `@from:` is refused
#: below the frontier (that refusal is what stops a round raising the frontier
#: to dodge), so the only way down was to lower the frontier over a whole
#: span and reconstruct every lineage in it. `@rank: <word>` is that way down,
#: one item at a time.
#:
#: A TOKEN and not a bare word, for R2302's reason: item 639's title listed
#: the axis NAMES and a whole-header word scan read it as both rankings at
#: once. MEASURED over today's register before choosing this: of the 312 open
#: items below the frontier, a whole-header scan outside inline code would
#: call ZERO of them ranked -- so the token is not needed to avoid a false
#: positive today, it is needed so that the next title which discusses ranking
#: does not become one.
RANK_RE = re.compile(r"@rank:\s*(critical|ordinary)")

#: The deferral marker and the hand-written depth beside it. The depth is
#: OPTIONAL -- what is not optional is that it agree with the derivation.
DEFER_RE = re.compile(r"\bdeferred\b")
DECLARED_DEPTH_RE = re.compile(r"(?:사슬 깊이|chain depth)\s*(\d+)")

#: The round a closed item was discharged in, as the register itself writes it:
#: `✅ CLOSED (R2301, 원장 `Round 2301`)`. Both spellings, because the second is
#: the ledger's own and some titles carry only one of them. The `\b` after the
#: digits is what excludes the pre-2026-08 `R311yNNN` numbering -- `R311y919`
#: has a word character where this pattern needs a boundary, so it never reads
#: as round 311. MEASURED over the register: 242 stamps, R1834..R2307, and
#: nothing below 100, i.e. no false positive from an ordinary number in a title.
ROUND_RE = re.compile(r"\bR(\d{1,5})\b|\bRound\s+(\d{1,5})\b")


def round_stamp(header: str) -> int | None:
    """The round number a closed item's header is dated by, or `None`.

    FIRST match, not the largest: the discharge stamp opens the title, and a
    later round quoted in the same header is context rather than the date.
    """
    m = ROUND_RE.search(header)
    if not m:
        return None
    return int(m.group(1) or m.group(2))


def outside_code(blob: str) -> str:
    """`blob` with every inline-code span removed.

    An UNCLOSED backtick swallows the rest, which is exactly what a header cut
    mid-span looks like and is why this is a split rather than a regex over
    matched pairs. Markdown agrees: `**` inside backticks is literal text.
    """
    parts = blob.split("`")
    return "".join(parts[i] for i in range(0, len(parts), 2))


class Item(typing.NamedTuple):
    """One register item, split at the boundary every axis reader uses.

    `header` is the bold title span; `tail` is the rest of the item, from the
    line after that span to the line the next item starts on. The split is
    derived ONCE, here, because a rule that re-derived it would be measuring a
    different boundary than `axes()` reads -- and "measure with the checker's
    own instrument" is precisely the defect `stranded_findings` exists to
    catch.
    """

    number: int
    header: str
    tail: str
    archived: bool
    unbalanced: bool


def read_items(text: str) -> list[Item]:
    """Every item in the register, in file order, header split from body.

    A header is the item's bold title span, joined into one string. It ends at
    the line where the `**` balance outside inline code first closes; a blank
    line or the next item line stops it too, and reaching either without a
    close is reported rather than swallowed -- a runaway header would read an
    item's BODY as its annotation run.
    """
    lines = text.split("\n")
    starts: set[int] = set()
    marks: list[tuple[int, int, int]] = []  # (line index, number, fold depth)
    depth = 0
    for i, line in enumerate(lines):
        if "<details>" in line:
            depth += 1
        for form in ITEM_FORMS:
            m = form.match(line)
            if m:
                starts.add(i)
                marks.append((i, int(m.group(1)), depth))
                break
        if "</details>" in line:
            depth = max(0, depth - 1)

    out: list[Item] = []
    for idx, (i, number, fold) in enumerate(marks):
        stop = marks[idx + 1][0] if idx + 1 < len(marks) else len(lines)
        got: list[str] = []
        closed = False
        last = i
        for j in range(i, len(lines)):
            if j > i and (j in starts or not lines[j].strip()):
                break
            got.append(lines[j].strip())
            last = j
            if outside_code(" ".join(got)).count("**") >= 2 and (
                outside_code(" ".join(got)).count("**") % 2 == 0
            ):
                closed = True
                break
        out.append(
            Item(
                number=number,
                header=" ".join(got),
                tail="\n".join(lines[last + 1 : stop]),
                archived=fold > 0,
                unbalanced=not closed,
            )
        )
    return out


#: A file an item names, by path or bare name, with a suffix this tree uses.
FILE_NAME = re.compile(
    r"(?<![\w.-])((?:[\w.-]+/)*[\w-]+\.(?:rs|py|sh|c|h|toml|md|scxml|ya?ml|json5?|cmake))\b"
)


def same_file_groups(
    text: str, max_group: int = 8
) -> tuple[list[tuple[str, list[int]]], list[tuple[str, int]]]:
    """`(groups, ubiquitous)`: each file name named by two to `max_group` OPEN,
    live items with those items; and each name named by more, with its count.

    A name is a file's last path segment, so `tests/x.rs` and `x.rs` meet."""
    by_name: dict[str, set[int]] = {}
    for item in read_items(text):
        if item.archived or not is_open(item.header):
            continue
        for m in FILE_NAME.finditer(item.header + "\n" + item.tail):
            by_name.setdefault(m.group(1).rsplit("/", 1)[-1], set()).add(item.number)
    groups = sorted(
        ((name, sorted(nums)) for name, nums in by_name.items() if 2 <= len(nums) <= max_group),
        key=lambda g: (-len(g[1]), g[0]),
    )
    ubiquitous = sorted(
        ((name, len(nums)) for name, nums in by_name.items() if len(nums) > max_group),
        key=lambda g: (-g[1], g[0]),
    )
    return groups, ubiquitous


SAME_FILE_FIXTURE = """\
- **30. open: the traffic is already in `a_interop.rs`.**
  It sits at crates/x/tests/a_interop.rs:12 and only the bridge is missing.
- **31. open: this tree writes one half of a_interop.rs itself.**
- **32. ✅ CLOSED -- also named a_interop.rs.**
- **33. open, naming only b.rs.**
"""


def same_file_selftest() -> list[str]:
    """Failures of the `--same-file` grouping over a fixture."""
    failures = []
    groups, ubiquitous = same_file_groups(SAME_FILE_FIXTURE)
    if groups != [("a_interop.rs", [30, 31])] or ubiquitous:
        failures.append(f"same-file: groups {groups} ubiquitous {ubiquitous}, want a_interop.rs: 30 31")
    groups, ubiquitous = same_file_groups(SAME_FILE_FIXTURE, max_group=1)
    if groups or ubiquitous != [("a_interop.rs", 2)]:
        failures.append(f"same-file: max_group=1 gave {groups} / {ubiquitous}")
    return failures


def item_headers(text: str) -> tuple[dict[int, str], dict[int, str], list[int]]:
    """`(live headers, archived headers, unbalanced item numbers)`.

    The shape every axis reader here already asks for, over `read_items`.
    """
    live: dict[int, str] = {}
    archived: dict[int, str] = {}
    unbalanced: list[int] = []
    for item in read_items(text):
        (archived if item.archived else live)[item.number] = item.header
        if item.unbalanced:
            unbalanced.append(item.number)
    return live, archived, sorted(set(unbalanced))


class Headers(typing.NamedTuple):
    """What the header boundary measured, as the line that prints it needs it."""

    read: int  # items the register parsed to -- the population
    carried: int  # of those, the ones annotating inside their title span
    stranded: int  # of those, the ones whose run fell into the body


def stranded_findings(text: str) -> tuple[list[str], Headers]:
    """The runaway header's COMPLEMENT -- and no balance check can see it.

    `item_headers` reports a title span that never closes, because then the
    body would be read as the annotation run. The other direction closes the
    span EARLY: a closing verdict written as ``- **N. CLOSED (R) -- ... 원래
    제목:**`` re-uses the `**` that used to end the title, so the balance
    stays EVEN while the `@from:` / `@rank:` run the title carried is left
    below it, in the body, where no axis reader looks.

    MEASURED when this was written: three items closed that way across two
    rounds -- 783 and 784 (R2707), 785 (R2708) -- and all three were reported
    by the frontier rule as "carries no `@from:`", a message that names the
    WRONG repair: every one of them carried its token two lines further down.
    The instrument said "never annotated" for "annotated, then cut out", and
    the two want opposite edits.

    It is also the frontier interlock's escape hatch. The rule that no item
    BELOW `ranked_from` may carry a lineage is what stops a round raising the
    frontier to dodge -- and it reads HEADERS. An edit that moves a token out
    of a header without deleting it therefore satisfies that rule while the
    lineage is still written down, which is the one move the interlock claims
    the data cannot admit.

    A valued token is the discriminator, as everywhere else here: prose that
    discusses the axis writes a bare ``@from:``, which `FROM_RE` does not
    match, so a token with a VALUE in a body is an annotation that lost its
    home -- or a quotation that must be written the way prose writes it. The
    finding names both repairs rather than guessing which was meant.
    """
    items = read_items(text)
    findings: list[str] = []
    carried = 0
    stranded = 0

    if not items:
        # Rule (5) / the operator's standing rule: a population of zero must
        # FAIL. Every rule below this one iterates the items, so a reader that
        # parsed none of them reports all of them satisfied -- green because it
        # found nothing to judge, which is the one green that means nothing.
        findings.append(
            "the register parsed to ZERO items, so every rule below iterates an "
            "empty population and reports satisfied. A reader that finds no "
            "population has not measured the register -- check `ITEM_FORMS` "
            "against how the file actually numbers its items"
        )

    for item in items:
        head_from = FROM_RE.search(item.header)
        head_rank = RANK_RE.search(outside_code(item.header))
        if head_from is not None:
            carried += 1
        for token, in_header, in_tail in (
            ("@from:", head_from, FROM_RE.search(item.tail)),
            ("@rank:", head_rank, RANK_RE.search(outside_code(item.tail))),
        ):
            if in_header is not None or in_tail is None:
                continue
            stranded += 1
            findings.append(
                f"item {item.number}'s title span carries no `{token}` and its BODY "
                f"carries `{in_tail.group(0)}` -- no axis reader looks there, so the "
                f"item reads as unannotated while its annotation is written down two "
                f"lines below. A closing verdict that closes the bold early "
                f"(`... 원래 제목:**`) cuts the header exactly here and leaves the "
                f"balance EVEN, which is why the runaway-header rule cannot see it. "
                f"Move the run back INSIDE the title span -- or, if the body is "
                f"quoting another item's annotation, write the token bare "
                f"(`{token}` with no value), which is how prose says it here"
            )

    return findings, Headers(len(items), carried, stranded)


class Axis(typing.NamedTuple):
    """One item's four axis values, read from its annotation run."""

    parent: str | None  # "none", a number as text, or None when unannotated
    ranks: tuple[str, ...]  # the ranking words present; not exactly one is a FAIL
    deferred: bool
    declared_depth: int | None


def axes(headers: dict[int, str]) -> dict[int, Axis]:
    """Every item's axis values.

    Lineage, deferral and the declared depth are read from the run AFTER a
    valued `@from:`. The RANKING is read from that run too AND from the
    `@rank:` token anywhere in the header (R2310), because an item below the
    frontier has no `@from:` to hang a word off and must still be rankable.
    Both spellings feed ONE set, so saying `critical` twice is not "both".
    """
    out: dict[int, Axis] = {}
    for number, header in headers.items():
        tokened = {m.group(1) for m in RANK_RE.finditer(outside_code(header))}
        m = FROM_RE.search(header)
        if not m:
            out[number] = Axis(None, _ranks(tokened), False, None)
            continue
        run = header[m.end() :]
        worded = {w for w in RANK_WORDS if re.search(rf"\b{w}\b", run)}
        depth_m = DECLARED_DEPTH_RE.search(run)
        out[number] = Axis(
            m.group(1),
            _ranks(tokened | worded),
            bool(DEFER_RE.search(run)),
            int(depth_m.group(1)) if depth_m else None,
        )
    return out


def _ranks(words: set[str]) -> tuple[str, ...]:
    """The ranking words present, in `RANK_WORDS` order and without repeats.

    A tuple so `Axis` stays hashable, deduplicated so a header that says
    `ordinary` in both spellings is ranked once rather than reported as a
    header claiming two rankings.
    """
    return tuple(w for w in RANK_WORDS if w in words)


def chain_depth(
    number: int, table: dict[int, Axis], frontier: int
) -> tuple[int | None, str | None]:
    """`(depth, error)` -- derived from `@from:`, never read from prose.

    A parent BELOW the frontier is a ROOT, by the frontier's definition: the
    discipline starts there and an older ancestor was never asked for lineage.
    A parent that does not exist, or a cycle, is an error rather than a depth,
    because a chain that does not terminate cannot answer rule (14).
    """
    depth = 0
    seen: list[int] = [number]
    cur = number
    while True:
        axis = table.get(cur)
        if axis is None or axis.parent is None or axis.parent == "none":
            return depth, None
        parent = int(axis.parent)
        if parent < frontier:
            return depth, None
        if parent not in table:
            return None, (
                f"item {cur} declares `@from: {parent}` and the register has no "
                f"such item -- a lineage that points at nothing cannot be walked"
            )
        if parent in seen:
            chain = " -> ".join(str(n) for n in seen + [parent])
            return None, f"the `@from:` chain {chain} is a CYCLE"
        seen.append(parent)
        cur = parent
        depth += 1


class Roster(typing.NamedTuple):
    """What the roster block declares, as independent named facts.

    A tuple rather than separate returns, because R2101 added the fourth and a
    positional 4-tuple is how a caller silently reads `priority` as `swept`.
    """

    target: set[int]
    owner: set[int]
    swept: int
    priority: list[int]
    ranked_from: int
    unranked_baseline: int
    reaim_cap: int
    reaim_ttl: int
    unstamped_baseline: int
    # Open-debt item 477: `(item, times)` for every number a class names more
    # than once. `target` and `owner` are sets, so the repeat is gone by the
    # time a caller sees them; this is the one place it can still be told.
    repeated: list[tuple[int, int]]


#: The roster keys that carry a single integer. Named in ONE place because a
#: key parsed but not required, or required but not parsed, is how a declared
#: baseline quietly stops being read.
SCALAR_KEYS = (
    "swept_through",
    "ranked_from",
    "unranked_baseline",
    "reaim_cap",
    "reaim_ttl",
    "unstamped_baseline",
)


def roster(text: str) -> Roster:
    """The rostered target set, the owner-decision set, the ORDERED priority
    queue, and the declared scalars named by `SCALAR_KEYS`."""
    try:
        block = text.split(BEGIN, 1)[1].split(END, 1)[0]
    except IndexError:
        raise SystemExit(
            f"debt-plane-census: FAIL -- no {BEGIN} block in the register. "
            f"The roster IS the denominator; without it this script would "
            f"report zero remaining, which reads exactly like done."
        )
    # Lists while reading, sets once read: a number on two lines of one class
    # used to be absorbed by the union, so closing it on one line left it on
    # the other and the plane did not shrink (item 477, measured at R2030).
    target_named: list[int] = []
    owner_named: list[int] = []
    # A LIST, not a set: the head is the claim, so order is the whole content
    # of this line. Reading it into a set would leave the queue looking right
    # and pointing at whichever number happened to sort first.
    priority: list[int] = []
    scalars: dict[str, int] = {}
    for line in block.splitlines():
        line = line.strip()
        if line.startswith("plane:analyzer-owner-decision"):
            owner_named += [int(n) for n in re.findall(r"\d{1,3}", line.split("=", 1)[1])]
        elif line.startswith("plane:analyzer"):
            target_named += [int(n) for n in re.findall(r"\d{1,3}", line.split("=", 1)[1])]
        elif line.startswith("priority"):
            priority += [int(n) for n in re.findall(r"\d{1,3}", line.split("=", 1)[1])]
        else:
            for key in SCALAR_KEYS:
                if line.startswith(key):
                    scalars[key] = int(line.split("=", 1)[1].strip())
                    break
    missing = [k for k in SCALAR_KEYS if k not in scalars]
    if missing:
        # A declared baseline that is ABSENT must not read as satisfied. Each
        # of these pins something the reader below would otherwise have to
        # invent, and an invented baseline follows its population.
        raise SystemExit(
            f"debt-plane-census: FAIL -- the roster names no "
            f"{', '.join('`' + k + '`' for k in missing)}"
        )
    swept = scalars["swept_through"]
    repeated = sorted(
        {
            (n, named.count(n))
            for named in (target_named, owner_named)
            for n in named
            if named.count(n) > 1
        }
    )
    return Roster(
        set(target_named),
        set(owner_named),
        swept,
        priority,
        scalars["ranked_from"],
        scalars["unranked_baseline"],
        scalars["reaim_cap"],
        scalars["reaim_ttl"],
        scalars["unstamped_baseline"],
        repeated,
    )


def unclosed_folds(text: str) -> list[int]:
    """Line numbers of every `<details>` the register never closes.

    R2088 -- MEASURED, on the real register. A round that closes an item folds
    its old wording into `<details><summary>...`, and R2081 opened one for item
    500 without closing it. Every item after 500 -- seven of them, all open --
    then rendered INSIDE that collapsed fold, so a person reading the register
    in anything that understands HTML saw the debt backlog end at 500 while this
    script happily counted the items behind it.

    That is the sharpest possible version of the failure this file exists to
    prevent: the instrument and the human were reading different documents, and
    the instrument was the one that was right. `is_open` looks at a title line
    and never at structure, so nothing here could have noticed -- verified by
    running this script against a fixture with an unclosed fold, which printed a
    clean count and exited 0.

    Deliberately a LINE SCAN and not an HTML parse: the register is Markdown
    with a handful of literal tags in it, and a parser would bring opinions
    about everything else in the file. What is wanted is one balance.
    """
    depth = 0
    opened: list[int] = []
    for i, line in enumerate(text.splitlines(), 1):
        if "<details>" in line:
            depth += 1
            opened.append(i)
        if "</details>" in line:
            depth -= 1
            if opened:
                opened.pop()
    return opened


#: R2250b -- the fixture carries ONE TITLE PER VERDICT WORD and one item closed
#: the way this register actually closes things: the verdict above, the original
#: folded below. Without those shapes the vocabulary arms are never executed,
#: and item 16 is the exact case item 603 was filed for -- under the previous
#: reader its folded original won and the item read back as open.
#: R2302 (item 639) adds items 18-20, the RANKED frontier. 18 is a root, 19 its
#: child, 20 its grandchild -- the shortest fixture that reaches a chain past a
#: `reaim_cap` of 1, which is the arm no shallower fixture can execute. 20 also
#: writes its depth by hand so the "declared disagrees with derived" arm has a
#: subject. Item 17 carries a literal `char **` inside backticks: without the
#: code-span rule its header runs into the body, which is the shape MEASURED on
#: the real register at item 435.
#: R2308 (item 641) dates two of the closures. 18 is CLOSED and stamped -- it
#: is 20's nearest DATED ancestor, and 19 between them stays OPEN and undated so
#: the walk has to pass through a parent it cannot date, which is the case a
#: parent-only reader gets wrong. 17's stamp is the clock handle: raising it
#: moves `now` without touching the hold's start, which is what drives the
#: released / boundary / still-held arms apart.
#: R2712 -- the item block is a FIELD so an arm can empty it. A reader whose
#: population is zero reports every rule satisfied, and the only fixture that
#: can execute that arm is one with no items in it.
SELFTEST_ITEMS = """\
- **10. an open analyzer item.**
- **11. another open one.**
- **12. ✅ CLOSED -- a discharged item.**
- **13. an open item nobody put on any list.{r13}**
- **14. ⛔ DUPLICATE of 10 -- kept under its own number on purpose.**
- **15. ✅ REFUTED (Round 1) -- the round that filed it disproved it.**
- **16. ✅ CLOSED -- discharged, with its original folded below.**

  <details><summary>original</summary>

- **16. the open-looking wording this item had before it was closed.**

  </details>

- **17. ✅ CLOSED (R{r17}) -- a title quoting `wz_surfaces(char **buf)` in code.**
- **18. ✅ CLOSED{s18} -- a root at the ranking frontier. `@from: none` · ordinary**
- **19. a child of 18. `@from: {p19}` · {k19}{r19}**
- **20. {v20}a grandchild of 19. `@from: 19` · ordinary{d20x}**"""

SELFTEST_ROSTER = """\
{items}
{extra}
{begin}
plane:analyzer = 10 11
plane:analyzer-owner-decision = 13
{roster_extra}
priority = {priority}
swept_through = {swept}
ranked_from = {ranked_from}
unranked_baseline = {unranked_baseline}
reaim_cap = {reaim_cap}
reaim_ttl = {reaim_ttl}
unstamped_baseline = {unstamped_baseline}
{end}
"""


def selftest() -> int:
    """R2101 -- drive every PRIORITY arm against fixtures, because a gate whose
    arms are never executed cannot be told apart from one that always passes.

    This is the objection Layer C0g raised against `apt-install.sh` and Layer
    C0i against `append-round.sh`, answered the same way. The census itself
    cannot be a CI layer -- its input is an agent-memory register no runner
    carries -- but THIS function's input is a fixture string, so the logic is
    gradable even where the register is absent. That split is the point: the
    reader stays local, the RULES it enforces do not.
    """
    import subprocess
    import tempfile

    same_file_failures = same_file_selftest()
    for line in same_file_failures:
        print(f"  FAIL  {line}")

    cases: list[tuple[str, dict[str, str], int, str]] = [
        # (label, roster fields, expected exit, a substring the output must carry)
        # `args` and `extra` are optional fields; see `args_for` / the template.
        ("head is named first", {"priority": "10 11"}, 3, "take item 10 next"),
        ("ack of the head clears it", {"priority": "10 11"}, 0, "acknowledged"),
        ("ack of a NON-head fails", {"priority": "10 11"}, 1, "does not name the head"),
        ("empty queue says so", {"priority": ""}, 0, "queue empty"),
        ("a CLOSED item on the queue fails", {"priority": "12"}, 1, "is CLOSED and still"),
        ("an ABSENT item on the queue fails", {"priority": "99"}, 1, "no such item"),
        ("a DUPLICATE on the queue fails", {"priority": "10 10"}, 1, "appears twice"),
        # Item 477 -- the roster lines, which a set union used to dedupe in
        # silence. The control is the same second line naming a NEW item: it
        # must be read (the open count moves from 2 to 3) and must pass.
        (
            "an item on two roster lines of one class fails",
            {"priority": "", "roster_extra": "plane:analyzer = 10"},
            1,
            "item 10 appears 2 times on the roster's lines of one class",
        ),
        (
            "an item twice on one owner-decision line fails",
            {"priority": "", "roster_extra": "plane:analyzer-owner-decision = 13"},
            1,
            "item 13 appears 2 times on the roster's lines of one class",
        ),
        (
            "a second roster line naming a NEW item is read and passes",
            {"priority": "", "roster_extra": "plane:analyzer = 19"},
            0,
            "analyzer open = 3 ",
        ),
        ("an UNJUDGED item on the queue fails", {"priority": "10", "swept": "9"}, 1, "past `swept_through"),
        ("an OWNER-DECISION item on the queue fails", {"priority": "13"}, 1, "held for an OWNER DECISION"),
        # R2250b (item 603). A folded original must not reopen its item: 10, 11,
        # 13 and the three ranked items are the open ones, and 16's archived
        # wording is the shape that used to win.
        ("a folded original does not reopen its item", {"priority": ""}, 0, "open = 5  closed = 6"),
        # The verdict vocabulary, forward: a mark with a word this reader does
        # not know is a FAIL rather than an open item.
        (
            "a discharge mark with an unknown word fails",
            {"priority": "", "extra": "- **21. ✅ DISCHARGED -- a word nobody taught this reader.**"},
            1,
            "no verdict this reader knows",
        ),
        # R2302 (item 639) -- the ranking and lineage axes. Every arm below was
        # unreachable before this round because nothing read the axes at all.
        (
            "an item past the frontier with no `@from:` fails",
            {"priority": "", "extra": "- **21. no lineage at all. ordinary**"},
            1,
            "carries no `@from:`",
        ),
        (
            "an OPEN item past the frontier with no ranking fails",
            {"priority": "", "extra": "- **21. lineage but no ranking. `@from: none`**"},
            1,
            "carries no ranking",
        ),
        (
            "a header claiming BOTH rankings fails",
            {"priority": "", "extra": "- **21. `@from: none` · critical · ordinary**"},
            1,
            "a ranking that says both orders nothing",
        ),
        # The frontier is pinned from BELOW as well: raising it past an
        # annotated item is the dodge this arm forbids.
        (
            "an annotated item BELOW the frontier fails",
            {"priority": "", "ranked_from": "19"},
            1,
            "sits BELOW `ranked_from = 19`",
        ),
        (
            "a `@from:` pointing at no item fails",
            {"priority": "", "extra": "- **21. `@from: 99` · ordinary**"},
            1,
            "the register has no such item",
        ),
        (
            "a lineage CYCLE fails",
            {
                "priority": "",
                "extra": "- **21. `@from: 22` · ordinary**\n- **22. `@from: 21` · ordinary**",
            },
            1,
            "is a CYCLE",
        ),
        # Depth is DERIVED. Both directions of the deferral rule, and the
        # hand-written depth judged against the derivation.
        (
            "a chain past the cap that does not say `deferred` fails",
            {"priority": "", "extra": "- **21. `@from: 20` · ordinary**"},
            1,
            "does not say `deferred`",
        ),
        (
            "a `deferred` the derivation does not support fails",
            {"priority": "", "reaim_cap": "2"},
            1,
            "a deferral the derivation does not support",
        ),
        (
            "a hand-written chain depth that disagrees fails",
            {"priority": "", "d20": "5"},
            1,
            "the derivation is the fact",
        ),
        # The ratchet, both directions. 10, 11 and 13 are the open unranked
        # items below the frontier.
        (
            "an unranked count ABOVE the baseline fails",
            {"priority": "", "unranked_baseline": "2"},
            1,
            "an item arrived unranked",
        ),
        (
            "an unranked count BELOW the baseline fails",
            {"priority": "", "unranked_baseline": "4"},
            1,
            "lower it to 3 in this same edit",
        ),
        # The header derivation itself. A title whose bold never closes would
        # otherwise read its own BODY as an annotation run.
        (
            "a title whose bold never closes fails",
            {"priority": "", "extra": "- **21. `@from: none` · ordinary, and no closing mark."},
            1,
            "bold title span never closes",
        ),
        # R2712 -- and the COMPLEMENT, which the balance rule above cannot see
        # because closing the span early keeps the balance even. The two arms
        # are a control pair on one shape: the only difference between them is
        # the `**` after `원래 제목:`.
        (
            "an annotation run left OUTSIDE the header fails",
            {
                "priority": "",
                "extra": (
                    "- **21. ✅ CLOSED (R2001) -- a verdict written above. 원래 제목:** "
                    "the wording this item had.\n  `@from: none` · ordinary**"
                ),
            },
            1,
            "carries no `@from:` and its BODY carries",
        ),
        (
            "the same item with the bold closed at the END passes",
            {
                "priority": "",
                "extra": (
                    "- **21. ✅ CLOSED (R2001) -- a verdict written above. 원래 제목: "
                    "the wording this item had.\n  `@from: none` · ordinary**"
                ),
            },
            0,
            "0 left a run in the body",
        ),
        # ...and the direction that makes this structural rather than a better
        # message. Item 9 sits BELOW the frontier, where a lineage is REFUSED
        # -- that refusal is what stops a round raising `ranked_from` to dodge.
        # It reads HEADERS, so cutting the header leaves the lineage written
        # down and the rule satisfied. MEASURED: this fixture exits 0 under the
        # reader this arm was added to.
        (
            "a lineage hidden in the BODY below the frontier fails",
            {
                "priority": "",
                "extra": (
                    "- **9. ✅ CLOSED (R2001) -- a verdict written above. 원래 제목:** "
                    "the wording this item had.\n  `@from: none` · ordinary**"
                ),
            },
            1,
            "item 9's title span carries no `@from:`",
        ),
        # A population of zero must FAIL. Every rule in this reader iterates
        # the items, so a reader that parses none of them reports all of them
        # satisfied -- the one green that means nothing was measured.
        (
            "a register that parses to ZERO items fails",
            {"priority": "", "items": ""},
            1,
            "parsed to ZERO items",
        ),
        # The lines rules (11) and (14) are told to read. Printed, not exiting:
        # see the module doc on why a ranking must not move the exit code.
        ("the critical line names the take", {"priority": ""}, 0, "CRITICAL -- take item 19 next"),
        (
            "the deferred line names the held and counts down",
            {"priority": ""},
            0,
            "DEFERRED -- 1 item(s) still held by `reaim_cap = 1`: 20(R2000, 5 round(s) to go)",
        ),
        # R2308 (item 641) -- the deferral CLOCK, both directions plus its
        # boundary. Item 20's parent 19 is OPEN and undated on purpose: the
        # hold has to date from the nearest CLOSED ancestor (18) or a residue
        # filed by a round that could not close its parent is undatable forever.
        (
            "a hold dates from the nearest CLOSED ancestor, not the parent",
            {"priority": ""},
            0,
            "20(R2000, 5 round(s) to go)",
        ),
        (
            "a hold past the ttl is RELEASED and named as the take",
            {"priority": "", "r17": "2010"},
            0,
            "RELEASED -- take item 20 next; 1 hold(s) expired at `reaim_ttl = 5` "
            "with the register now at R2010: 20(held from R2000, 10 rounds)",
        ),
        (
            "the ttl boundary releases AT the ttl",
            {"priority": "", "r17": "2005"},
            0,
            "RELEASED -- take item 20 next",
        ),
        (
            "one round short of the ttl is still held",
            {"priority": "", "r17": "2004"},
            0,
            "DEFERRED -- 1 item(s) still held by `reaim_cap = 1`: 20(R2000, 1 round(s) to go)",
        ),
        (
            "raising the ttl puts an expired hold back under it",
            {"priority": "", "r17": "2010", "reaim_ttl": "20"},
            0,
            "DEFERRED -- 1 item(s) still held by `reaim_cap = 1`: 20(R2000, 10 round(s) to go)",
        ),
        (
            "a hold with no dated ancestor fails",
            {"priority": "", "s18": ""},
            1,
            "no ancestor on its `@from:` chain is a CLOSED item carrying a round stamp",
        ),
        (
            "a released hold does not suppress the critical take",
            {"priority": "", "r17": "2010"},
            0,
            "CRITICAL -- take item 19 next",
        ),
        (
            "the counting mode splits held from released",
            {"priority": "", "r17": "2010"},
            0,
            "deferred = 0 held / 1 released",
        ),
        # R2310 (item 640) — the `@rank:` token, which is the ONLY way an item
        # below the frontier can be ranked. Item 13 is one of the three open
        # unranked items down there, so ranking it must move the baseline.
        (
            "a `@rank:` below the frontier is READ and lowers the baseline",
            {"priority": "", "r13": " @rank: critical"},
            1,
            "lower it to 2 in this same edit",
        ),
        (
            "a ranked item below the frontier is CLEAN once the baseline follows",
            {"priority": "", "r13": " @rank: critical", "unranked_baseline": "2"},
            0,
            "CRITICAL -- take item 19 next (2 open: 19 13)",
        ),
        # The point of the whole change: rule (11)'s take order can now SEE an
        # old item. Before R2310 item 13 could not carry a ranking at all.
        (
            "an OLD critical item appears in the take order",
            {"priority": "", "r13": " @rank: critical", "unranked_baseline": "2"},
            0,
            "13)",
        ),
        # A lineage down there is still refused -- that refusal is what stops a
        # round raising the frontier to dodge, and the ranking must not weaken it.
        (
            "a `@from:` below the frontier still fails",
            {"priority": "", "ranked_from": "19"},
            1,
            "carries a lineage annotation and sits BELOW",
        ),
        # The two spellings feed one set: the same word twice is one ranking...
        (
            "the same ranking in both spellings is not `both`",
            {"priority": "", "r19": " @rank: critical"},
            0,
            "CRITICAL -- take item 19 next",
        ),
        # ...and two DIFFERENT words still order nothing.
        (
            "a `@rank:` disagreeing with the worded ranking fails",
            {"priority": "", "r19": " @rank: ordinary"},
            1,
            "a ranking that says both orders nothing",
        ),
        # R2311b (open-debt item 328) -- the claims axis. Each arm is a shape
        # that reached a reader WITHOUT the sentence that dated it.
        (
            "a description quoting a STALE count fails",
            {"priority": "", "mem_desc": "store 부채는 active 36 이다"},
            1,
            "states `active 36` and the live store says 4",
        ),
        (
            "a description quoting the CURRENT count passes",
            {"priority": "", "mem_desc": "store 부채는 active 4 이다"},
            0,
            "STORE -- total 9 / active 4 / deprecated 5",
        ),
        (
            "a description naming the command instead of the count passes",
            {"priority": "", "mem_desc": "수는 여기서 읽지 마라 — --list-inventory 를 돌려라"},
            0,
            "queue empty",
        ),
        (
            "a description quoting a stale TOTAL fails",
            {"priority": "", "mem_desc": "총 85 / active 4"},
            1,
            "states `총 85` and the live store says 9",
        ),
        (
            "an EMPTY population fails rather than passing",
            {"priority": "", "mem_empty": "1"},
            1,
            "lost its subject",
        ),
        # R2313b (open-debt item 643) -- the stamp axis. The clock only moves
        # when a close is dated, so an undated close is what these arms catch.
        (
            "an undated CLOSE above the baseline fails",
            {"priority": "", "unstamped_baseline": "2"},
            1,
            "carry no round stamp, 1 above",
        ),
        (
            "an undated count BELOW the baseline fails too",
            {"priority": "", "unstamped_baseline": "4"},
            1,
            "BELOW `unstamped_baseline",
        ),
        (
            "the clock is printed beside the count it comes from",
            {"priority": ""},
            0,
            "STAMPED -- clock at R2000, 3 undated close(s)",
        ),
        # R2314 (item 643) -- a CLOSED item past the cap is PAID, not deferred.
        # Found by closing item 643 itself: dropping its `deferred` clause,
        # exactly as closing should, redded the round that paid it.
        (
            "a CLOSED item past the cap need not say `deferred`",
            {"priority": "", "v20": "✅ CLOSED (R2001) -- ", "d20x": "", "unstamped_baseline": "3"},
            0,
            "queue empty",
        ),
        (
            "an OPEN item past the cap still must say `deferred`",
            {"priority": "", "d20x": ""},
            1,
            "does not say `deferred`",
        ),
        # R2315 (open-debt item 644) -- the RANK claim. It stands only when
        # every other ordering axis is silent, so each arm has to put the
        # fixture in that state or prove the claim yields.
        (
            "an all-silent census claims the lowest unranked item",
            {
                "priority": "",
                "r13": " @rank: ordinary",
                "unranked_baseline": "2",
                "k19": "ordinary",
                "v20": "✅ CLOSED (R2001) -- ",
                "d20x": "",
            },
            3,
            "RANK -- every ordering axis is silent, so rank item",
        ),
        (
            "acking the RANK head clears the claim",
            {
                "priority": "",
                "r13": " @rank: ordinary",
                "unranked_baseline": "2",
                "k19": "ordinary",
                "v20": "✅ CLOSED (R2001) -- ",
                "d20x": "",
            },
            0,
            "acknowledged: this round is ranking item",
        ),
        (
            "acking a NON-head RANK item fails",
            {
                "priority": "",
                "r13": " @rank: ordinary",
                "unranked_baseline": "2",
                "k19": "ordinary",
                "v20": "✅ CLOSED (R2001) -- ",
                "d20x": "",
            },
            1,
            "does not name the head",
        ),
        # R2324 -- CLOSING the head discharges the RANK claim, which R2315's
        # own comment denied ("the RANK claim's own discharge, which is NOT a
        # close"). It was never tested either way, and R2323 found out the hard
        # way by closing the live head and watching the claim move to the next
        # item. The pair below is the control: the SAME fixture with the SAME
        # baseline, differing only in whether the lowest item carries a verdict.
        (
            "an open item below the head becomes the head",
            {
                "priority": "",
                "extra": "- **9. an open item below the head.**",
                "r13": " @rank: ordinary",
                "unranked_baseline": "3",
                "k19": "ordinary",
                "v20": "✅ CLOSED (R2001) -- ",
                "d20x": "",
            },
            3,
            "so rank item 9 next",
        ),
        (
            "CLOSING the head discharges the claim onto the next item",
            {
                "priority": "",
                "extra": "- **9. ✅ CLOSED (R2001) -- the round that took it paid it.**",
                "r13": " @rank: ordinary",
                "unranked_baseline": "2",
                "k19": "ordinary",
                "v20": "✅ CLOSED (R2001) -- ",
                "d20x": "",
            },
            3,
            "so rank item 10 next",
        ),
        (
            "a standing CRITICAL take suppresses the RANK claim",
            {"priority": ""},
            0,
            "CRITICAL -- take item",
        ),
        (
            "a standing PRIORITY queue suppresses the RANK claim",
            {"priority": "10", "r13": " @rank: ordinary", "unranked_baseline": "2"},
            3,
            "PRIORITY -- take item 10 next",
        ),
    ]
    env_for = {
        "ack of the head clears it": {"WZ_DEBT_PRIORITY_ACK": "10"},
        "ack of a NON-head fails": {"WZ_DEBT_PRIORITY_ACK": "11"},
        # The fixture's lowest open unranked item once 13 is ranked and 19/20
        # are quiet: item 10. READ OFF the arm above rather than assumed -- the
        # first guess had 10 and 11 the wrong way round, and the arms caught it.
        "acking the RANK head clears the claim": {"WZ_DEBT_RANK_ACK": "10"},
        "acking a NON-head RANK item fails": {"WZ_DEBT_RANK_ACK": "11"},
    }
    args_for = {
        "a folded original does not reopen its item": ["--count"],
        "the counting mode splits held from released": ["--count"],
    }

    failures = 0
    for label, fields, want_rc, want_text in cases:
        body = SELFTEST_ROSTER.format(
            begin=BEGIN,
            end=END,
            # Item 20 is the fixture's DEFERRED grandchild. `v20` turns it into
            # a CLOSED one so R2314's fix -- both deferral rules are about OPEN
            # work -- has an arm; `d20x` carries the deferral clause so an arm
            # can drop it.
            # Item 19's ranking is a FIELD so an arm can quiet the CRITICAL
            # line: the RANK claim stands only when every other axis is silent,
            # and a fixture that always has a critical take can never reach
            # that state.
            items=fields.get("items", SELFTEST_ITEMS).format(
                v20=fields.get("v20", ""),
                d20x=fields.get(
                    "d20x", " ·\n  ⚠ **deferred**(사슬 깊이 " + fields.get("d20", "2") + ")"
                ),
                p19=fields.get("p19", "18"),
                k19=fields.get("k19", "critical"),
                r17=fields.get("r17", "2000"),
                s18=fields.get("s18", " (R2000)"),
                r13=fields.get("r13", ""),
                r19=fields.get("r19", ""),
            ),
            priority=fields.get("priority", ""),
            roster_extra=fields.get("roster_extra", ""),
            swept=fields.get("swept", "30"),
            extra=fields.get("extra", ""),
            ranked_from=fields.get("ranked_from", "18"),
            unranked_baseline=fields.get("unranked_baseline", "3"),
            reaim_cap=fields.get("reaim_cap", "1"),
            reaim_ttl=fields.get("reaim_ttl", "5"),
            # The fixture's six closed items carry three stamps, so 3 is the
            # value every other arm is judged at -- derived from the fixture,
            # not chosen, or the stamp axis would red under all of them.
            unstamped_baseline=fields.get("unstamped_baseline", "3"),
        )
        with tempfile.NamedTemporaryFile("w", suffix=".md", delete=False) as fh:
            fh.write(body)
            fixture = fh.name
        # R2311b (item 328) -- THE MEMORY FOLDER IS PINNED, not inherited.
        # Left to default it is the fixture's parent, i.e. the system temp
        # directory, and a stray copy of the real register left there by an
        # earlier probe supplied this axis's whole population by accident: all
        # 39 arms passed for a reason that had nothing to do with their
        # fixtures. A population the ENVIRONMENT can provide is the trap
        # R2185 named, met again here.
        memdir = tempfile.mkdtemp()
        if not fields.get("mem_empty"):
            pathlib.Path(memdir, "base_claims.md").write_text(
                "---\nname: base_claims\n"
                "description: \"counts live in the command, not here\"\n"
                "---\n\n총 9 / active 4 / deprecated 5.\n",
                encoding="utf-8",
            )
        if fields.get("mem_desc"):
            pathlib.Path(memdir, "quoting.md").write_text(
                f"---\nname: quoting\ndescription: \"{fields['mem_desc']}\"\n"
                "---\n\n총 9 / active 4 / deprecated 5.\n",
                encoding="utf-8",
            )
        env = dict(os.environ)
        env.pop("WZ_DEBT_PRIORITY_ACK", None)
        env["WZ_DEBT_REGISTER"] = fixture
        env["WZ_DEBT_MEMORY_DIR"] = memdir
        env["WZ_DEBT_STORE_COUNTS"] = "9/4/5"
        env.update(env_for.get(label, {}))
        run = subprocess.run(
            [sys.executable, __file__, *args_for.get(label, [])],
            capture_output=True,
            text=True,
            env=env,
        )
        got = run.stdout + run.stderr
        ok = run.returncode == want_rc and want_text in got
        if not ok:
            failures += 1
            print(f"  FAIL  {label}")
            print(f"        want rc={want_rc} and {want_text!r}; got rc={run.returncode}")
            for line in got.splitlines():
                print(f"        | {line}")
        else:
            print(f"  ok    {label}  (rc={run.returncode})")
        pathlib.Path(fixture).unlink()

    print(f"debt-plane-census selftest: {len(cases) - failures}/{len(cases)} arm(s) pass")
    return 1 if failures or same_file_failures else 0


class Ranking(typing.NamedTuple):
    """What the axes say once derived, for the lines rules (11) and (14) read."""

    critical: list[int]
    ordinary: list[int]
    unranked: list[int]
    deferred: list[int]


def axis_findings(
    text: str, found: dict[int, str], rst: Roster
) -> tuple[list[str], Ranking]:
    """The four axes, judged. Unclassified is RED -- never a quiet pass.

    `found` is the open/closed map the caller already built, so open-ness is
    read from the same title line every other rule here reads it from.
    """
    live, archived, unbalanced = item_headers(text)
    headers = {**archived, **live}
    table = axes(headers)
    findings: list[str] = []

    for number in unbalanced:
        findings.append(
            f"item {number}'s bold title span never closes, so its header runs "
            f"into its body and whatever the body says would be read as its "
            f"annotation run -- close the `**` on the title"
        )

    frontier = rst.ranked_from
    for number in sorted(found):
        axis = table.get(number, Axis(None, (), False, None))
        # R2310 (item 640) — below the frontier a RANKING is welcome and a
        # LINEAGE is still refused. The refusal is what stops a round raising
        # the frontier to dodge: doing so leaves `@from:`-carrying items
        # underneath, and stripping those to fix it pushes the unranked count
        # off its baseline. A ranking cannot be used that way -- an item
        # ranked below the frontier is one FEWER unranked item, which moves
        # the baseline DOWN, which is the direction this gate wants.
        if number < frontier:
            if axis.parent is not None or axis.deferred:
                findings.append(
                    f"item {number} carries a lineage annotation and sits BELOW "
                    f"`ranked_from = {frontier}`. Lower the frontier to include "
                    f"it -- and every item in between -- or drop the `@from:`; a "
                    f"frontier with lineage underneath is one a later round can "
                    f"raise to dodge this gate. (A `@rank:` down here is fine and "
                    f"is how the unranked baseline comes down one item at a time.)"
                )
            continue
        if axis.parent is None:
            findings.append(
                f"item {number} is at or above `ranked_from = {frontier}` and its "
                f"title carries no `@from:` -- write `@from: <n>` when the round "
                f"paying <n> CREATED it, `@from: none` when the round merely met "
                f"it. Unclassified is RED: read as `none` it would shorten every "
                f"chain that runs through it"
            )
        if len(axis.ranks) > 1:
            findings.append(
                f"item {number}'s annotation run carries {' and '.join(axis.ranks)}; "
                f"a ranking that says both orders nothing"
            )
        elif not axis.ranks and is_open(found[number]):
            findings.append(
                f"open item {number} is at or above `ranked_from = {frontier}` and "
                f"carries no ranking -- write `critical` or `ordinary` beside its "
                f"`@from:`. Rule (12) makes `unranked` a ratchet, and a ratchet "
                f"that admits new entries is not one"
            )

    # Depth, DERIVED. The declared depth beside a `deferred` marker is judged
    # against it rather than trusted -- a hand-written depth is a second copy.
    for number in sorted(n for n in found if n >= frontier):
        axis = table.get(number, Axis(None, (), False, None))
        if axis.parent is None:
            continue
        depth, error = chain_depth(number, table, frontier)
        if error is not None:
            findings.append(error)
            continue
        assert depth is not None
        if axis.declared_depth is not None and axis.declared_depth != depth:
            findings.append(
                f"item {number} writes chain depth {axis.declared_depth} and its "
                f"`@from:` chain derives {depth} -- the derivation is the fact, so "
                f"correct the sentence"
            )
        over = depth > rst.reaim_cap
        # R2314 (open-debt item 643): BOTH deferral rules are about OPEN work.
        # A deferral says "registered, not paid this round", which a CLOSED
        # item has answered by being paid -- requiring it to keep saying
        # `deferred` demands that a discharged item still describe itself as
        # waiting. Found by closing item 643 itself: its title stopped saying
        # `deferred`, exactly as it should, and this rule redded the round that
        # paid it. It would have fired for every deferred item ever closed.
        if over and not axis.deferred and is_open(found[number]):
            findings.append(
                f"open item {number} has derived chain depth {depth}, past "
                f"`reaim_cap = {rst.reaim_cap}`, and does not say `deferred`. "
                f"Rule (14) registers it and does NOT pay it this round; say so "
                f"in the title or the next round picks it up as ordinary work"
            )
        if axis.deferred and not over and is_open(found[number]):
            findings.append(
                f"item {number} says `deferred` and its derived chain depth is "
                f"{depth}, within `reaim_cap = {rst.reaim_cap}` -- a deferral the "
                f"derivation does not support is work being held for no reason"
            )

    openn = [n for n in sorted(found) if is_open(found[n])]
    critical = [n for n in openn if "critical" in table.get(n, Axis(None, (), False, None)).ranks]
    ordinary = [n for n in openn if "ordinary" in table.get(n, Axis(None, (), False, None)).ranks]
    unranked = [n for n in openn if not table.get(n, Axis(None, (), False, None)).ranks]
    deferred = [n for n in openn if table.get(n, Axis(None, (), False, None)).deferred]

    # The ratchet, judged in BOTH directions. Below the frontier only: at and
    # above it the ranking is REQUIRED outright, so folding those in would let
    # a missing ranking read as a budget line rather than as the RED it is.
    tail = [n for n in unranked if n < frontier]
    if len(tail) > rst.unranked_baseline:
        findings.append(
            f"{len(tail)} open items below `ranked_from = {frontier}` carry no "
            f"ranking and `unranked_baseline` says {rst.unranked_baseline}. The "
            f"count only falls (rule 12); a rise means an item arrived unranked"
        )
    elif len(tail) < rst.unranked_baseline:
        findings.append(
            f"only {len(tail)} open items below `ranked_from = {frontier}` carry "
            f"no ranking and `unranked_baseline` still says "
            f"{rst.unranked_baseline} -- lower it to {len(tail)} in this same "
            f"edit, or the ratchet stops ratcheting"
        )

    return findings, Ranking(critical, ordinary, unranked, deferred)


class Holds(typing.NamedTuple):
    """The deferral clock, once derived: which holds still stand and which the
    ttl has lifted, plus the `now` every one of them was judged against."""

    held: list[int]
    released: list[int]
    started: dict[int, int]  # item -> the round its hold started in
    now: int | None  # the register's latest closure, or None when it dates none


def deferral_status(
    headers: dict[int, str], found: dict[int, str], rst: Roster, deferred: list[int]
) -> tuple[list[str], Holds]:
    """R2308 (open-debt item 641) -- every hold, dated and judged against
    `reaim_ttl`.

    The population is DERIVED: it is the deferred list rule (14) already
    produces, never a hand-written set of items to check. An undatable hold is
    a finding rather than a skip, because a hold that cannot be dated is
    precisely a hold that cannot be lifted -- the defect this pays.
    """
    table = axes(headers)
    stamps = {
        n: round_stamp(h)
        for n, h in headers.items()
        if n in found and not is_open(found[n])
    }
    dated = {n: r for n, r in stamps.items() if r is not None}
    now = max(dated.values()) if dated else None

    findings: list[str] = []
    held: list[int] = []
    released: list[int] = []
    started: dict[int, int] = {}

    for number in sorted(deferred):
        # Walk the chain the same way `chain_depth` does -- the frontier ends
        # it, because an ancestor below the frontier was never asked for
        # lineage and cannot be relied on to carry a stamp either.
        cur = number
        seen = {number}
        start: int | None = None
        while True:
            axis = table.get(cur)
            if axis is None or axis.parent is None or axis.parent == "none":
                break
            parent = int(axis.parent)
            if parent < rst.ranked_from or parent in seen or parent not in table:
                break
            seen.add(parent)
            if parent in dated:
                start = dated[parent]
                break
            cur = parent
        if start is None:
            findings.append(
                f"item {number} says `deferred` and no ancestor on its `@from:` "
                f"chain is a CLOSED item carrying a round stamp, so the hold has "
                f"no start date. A hold nothing can date is a hold nothing can "
                f"lift -- close the ancestor with its round, or drop the `@from:` "
                f"that puts this item on a chain nobody finished"
            )
            continue
        started[number] = start
        assert now is not None  # a dated ancestor is itself a dated closure
        if now - start >= rst.reaim_ttl:
            released.append(number)
        else:
            held.append(number)

    return findings, Holds(held, released, started, now)


# R2311b (open-debt item 328) -- a store-`debt-` inventory count claim.
#
# The SHAPE, derived from the corpus rather than chosen: a store claim pairs a
# count of `active` rows with the total or the deprecated half. The A3 atom
# claims that also say `active N` say `atoms N` beside it and never `총`/
# `deprecated`, which is what keeps them out of this population -- measured
# across the whole memory folder: 3 files, 12 lines, no A3 line among them.
_ACTIVE = re.compile(r"active\s*\*{0,2}\s*(\d+)")
_TOTAL = re.compile(r"총\s*(?:inventory\s*)?\*{0,2}\s*(\d+)")
_DEPRECATED = re.compile(r"deprecated\s*(?:\([^)]*\))?\s*\*{0,2}\s*(\d+)")


def store_claim(line: str) -> bool:
    """Does this line state a store-`debt-` inventory count?"""
    return bool(_ACTIVE.search(line) and (_TOTAL.search(line) or _DEPRECATED.search(line)))


def front_matter_description(text: str) -> str:
    """The `description:` value, which is what recall surfaces WITHOUT the file.

    Returned as one blob: YAML folds it over several lines and the numbers this
    axis judges are wherever the fold put them.
    """
    lines = text.splitlines()
    if not lines or lines[0].strip() != "---":
        return ""
    out: list[str] = []
    taking = False
    for line in lines[1:]:
        if line.strip() == "---":
            break
        if re.match(r"^[A-Za-z_][A-Za-z0-9_]*\s*:", line):
            taking = line.startswith("description:")
            if taking:
                out.append(line.split(":", 1)[1])
            continue
        if taking:
            out.append(line)
    return "\n".join(out)


def live_store_counts() -> tuple[tuple[int, int, int] | None, str]:
    """`((total, active, deprecated), note)` measured from the live store.

    `WZ_DEBT_STORE_COUNTS` ("total/active/deprecated") replaces the
    measurement so the selftest can drive both verdicts on a runner that has no
    store at all. It replaces the MEASUREMENT and nothing else: the comparison,
    the population and every finding below stay exactly as they are, which is
    what keeps the override from being a way to make this axis agree with
    whatever a description happens to say.
    """
    override = os.environ.get("WZ_DEBT_STORE_COUNTS", "").strip()
    if override:
        try:
            t, a, d = (int(p) for p in override.split("/"))
            return (t, a, d), "WZ_DEBT_STORE_COUNTS"
        except ValueError:
            return None, f"WZ_DEBT_STORE_COUNTS={override!r} is not `total/active/deprecated`"
    import subprocess

    try:
        run = subprocess.run(
            ["mnemosyne-cli", "query", "--list-inventory"],
            capture_output=True,
            text=True,
            timeout=120,
        )
    except (OSError, subprocess.SubprocessError) as exc:
        return None, f"mnemosyne-cli could not be run ({exc})"
    if run.returncode != 0:
        return None, f"mnemosyne-cli exited {run.returncode}"
    total = active = deprecated = 0
    for row in run.stdout.splitlines():
        parts = row.split()
        if len(parts) < 2 or not parts[0].startswith("debt-"):
            continue
        total += 1
        if parts[1] == "active":
            active += 1
        elif parts[1] == "deprecated":
            deprecated += 1
    if total == 0:
        return None, "the store lists no `debt-` rows at all"
    return (total, active, deprecated), "mnemosyne-cli"


def memory_dir() -> pathlib.Path:
    """The folder the register lives in, overridable for the selftest."""
    override = os.environ.get("WZ_DEBT_MEMORY_DIR")
    return pathlib.Path(override) if override else register_path().parent


def claim_findings() -> tuple[list[str], str]:
    """R2311b (open-debt item 328) -- a number in the place read WITHOUT context.

    Item 328 is not a coverage defect and not a stale number as such. It is
    that `project_open_debt_classified` said the store's counts were
    "수도 집합도 불변" -- invariant in count AND in set -- and that word read as
    a reason to SKIP re-measuring, for 71 rounds. A stale number invites doubt;
    an invariance claim retires it.

    So this axis does not chase every stale number in agent memory, which would
    be unpayable. It judges the ONE place a number is read without the sentence
    that dated it: the front-matter `description`, which is what recall surfaces
    when nobody has opened the file. A count there must agree with the LIVE
    store or not be there at all -- the sibling register's description shows the
    form that never goes stale, naming the command instead of the number.

    The population is DERIVED: every memory file whose BODY states a store
    inventory count. Fixing a description does not remove its file from the
    population, so the check cannot be silenced by the repair -- and a population
    of zero is a FAILURE, not a pass.
    """
    root = memory_dir()
    if not root.is_dir():
        return [f"the memory folder {root} is absent, so this axis graded nothing"], ""

    population: list[pathlib.Path] = []
    for path in sorted(root.glob("*.md")):
        text = path.read_text(encoding="utf-8", errors="replace")
        body = text.split("\n---\n", 2)[-1] if text.startswith("---") else text
        if any(store_claim(line) for line in body.splitlines()):
            population.append(path)
    if not population:
        return [
            "no memory file states a store `debt-` inventory count, so this axis "
            "lost its subject. A population of zero must not read as a pass -- "
            "either the claim shape moved or the folder is wrong"
        ], ""

    live, note = live_store_counts()
    if live is None:
        return [
            f"the live store could not be measured ({note}), so the claims below "
            f"cannot be judged. A gate that cannot read its input must not report "
            f"green -- item 328 is precisely about a claim nobody re-measured"
        ], ""
    total, active, deprecated = live

    findings: list[str] = []
    for path in population:
        desc = front_matter_description(
            path.read_text(encoding="utf-8", errors="replace")
        )
        if not desc:
            continue
        for label, pattern, want in (
            ("active", _ACTIVE, active),
            ("총", _TOTAL, total),
            ("deprecated", _DEPRECATED, deprecated),
        ):
            for got in pattern.findall(desc):
                if int(got) != want:
                    findings.append(
                        f"{path.name}'s description states `{label} {got}` and the "
                        f"live store says {want}. A description is read WITHOUT the "
                        f"sentence that dated it, so a number there is read as "
                        f"current. Name the command instead of the count -- "
                        f"`project_open_debt_unregistered` already does"
                    )
    return findings, f"total {total} / active {active} / deprecated {deprecated} ({note})"


def stamp_findings(
    headers: dict[int, str], found: dict[int, str], rst: Roster
) -> tuple[list[str], int, int | None]:
    """R2313b (open-debt item 643) -- the clock only moves when a close is dated.

    `deferral_status` reads "now" as the LARGEST round stamp on any closed
    item, so a round that closes something and forgets the stamp leaves the
    clock where it was and every hold waits that much longer. Nothing required
    the stamp; it was a convention.

    THE LINE THIS DRAWS, AND WHY IT IS NOT THE ONE THE ITEM SKETCHED. Item 643
    proposed requiring the stamp only at or above `ranked_from`, on the ground
    that the 79 undated closes are old-format entries far below it -- and it
    added that drawing the line is itself a judgement, to be re-measured on
    starting. Measured: of the eighteen items closed since R2290, FIVE are
    below the frontier, including both of the two most recent rounds, because
    the ranking axis now points the take order at old items. A frontier rule
    would have exempted exactly the closes that matter most and gated almost
    nothing. So the requirement is on EVERY close, and the 79 already there are
    held by a baseline instead -- which is also what the item's second
    condition asks for: what is being measured is whether the next close
    carries a stamp, not whether the past ones do.
    """
    closed = [n for n, title in found.items() if not is_open(title)]
    if not closed:
        return (
            [
                "no item in the register is CLOSED, so the stamp axis has no "
                "population. A count of zero must not read as a pass"
            ],
            0,
            None,
        )
    stamps = {n: round_stamp(headers.get(n, "")) for n in closed}
    unstamped = sorted(n for n, r in stamps.items() if r is None)
    dated = [r for r in stamps.values() if r is not None]
    clock = max(dated) if dated else None

    findings: list[str] = []
    if len(unstamped) > rst.unstamped_baseline:
        # NOT "the highest-numbered ones are the new ones". The ranking axis
        # points the take order at OLD items, so the close that just lost its
        # stamp is as likely to be item 47 as item 645 -- a control group that
        # stripped exactly that stamp had this message naming 465/511/523, none
        # of them the culprit. The round knows which item it closed; this says
        # so instead of guessing.
        findings.append(
            f"{len(unstamped)} CLOSED item(s) carry no round stamp, "
            f"{len(unstamped) - rst.unstamped_baseline} above "
            f"`unstamped_baseline = {rst.unstamped_baseline}`. A close nobody "
            f"dated leaves this reader's clock where it was, so every hold waits "
            f"that much longer. Stamp the item THIS round closed -- write "
            f"`(R<round>, 원장 `Round <round>`)` into its title; do NOT raise "
            f"the baseline"
        )
    elif len(unstamped) < rst.unstamped_baseline:
        findings.append(
            f"{len(unstamped)} undated CLOSED item(s), BELOW "
            f"`unstamped_baseline = {rst.unstamped_baseline}`. Lower it to "
            f"{len(unstamped)} in this same edit, or the ratchet stops holding "
            f"the ground you just took"
        )
    return findings, len(unstamped), clock


def main() -> int:
    if "--selftest" in sys.argv:
        return selftest()
    path = register_path()
    if not path.is_file():
        # EXIT 2, never 0. The register is machine-local, and a reader that
        # cannot see its input must not report a clean count -- see the module
        # doc's last section.
        print(
            f"debt-plane-census: UNREADABLE -- {path} is absent. This tool reads "
            f"an agent-memory register that no clone carries; it is local-only "
            f"until open-debt item 454 moves the roster into the store.",
            file=sys.stderr,
        )
        return 2
    text = path.read_text(encoding="utf-8")
    live, archived = item_lines(text)
    found = {**archived, **live}

    if "--same-file" in sys.argv:
        max_group = 8
        if "--max-group" in sys.argv:
            at = sys.argv.index("--max-group")
            if at + 1 >= len(sys.argv) or not sys.argv[at + 1].isdigit():
                print("debt-plane-census: --max-group takes a number", file=sys.stderr)
                return 2
            max_group = int(sys.argv[at + 1])
        groups, ubiquitous = same_file_groups(text, max_group)
        for name, nums in groups:
            print(f"  same file `{name}`: items {' '.join(str(n) for n in nums)}")
        print(
            f"  debt-plane-census: {len(groups)} file name(s) shared by 2-{max_group} open "
            f"item(s); {len(ubiquitous)} named by more"
            + (": " + ", ".join(f"{n} ({c})" for n, c in ubiquitous[:12]) if ubiquitous else "")
        )
        return 0

    if "--count" in sys.argv:
        # R2250b (open-debt item 603), the OTHER consumer. The only reader of
        # this register inside the repository is this file; the reader that
        # actually gets the count wrong every round is the operator's ad-hoc
        # regex, rewritten from memory at each round start. It has now been
        # wrong twice in two different ways on the same file -- 329 by not
        # knowing about folds, then 325 by a verdict vocabulary that counted
        # ✅ REFUTED as open and ⛔ DUPLICATE as closed. Neither is a defect in
        # the register; both are a predicate re-typed instead of run.
        opened = sorted(n for n, title in found.items() if is_open(title))
        closed = sorted(n for n in found if n not in set(opened))
        # R2712 -- register DAMAGE belongs in this mode too, for the same
        # reason the verdict vocabulary does: the `debt-ranking` line below is
        # derived from headers, so an item whose run was cut out of its header
        # shifts `unranked` here without anything saying so.
        strand_lines, heads_seen = stranded_findings(text)
        print(
            f"  debt-plane-census: HEADERS -- {heads_seen.read} item(s) read; "
            f"{heads_seen.carried} annotate inside the title span, "
            f"{heads_seen.stranded} left a run in the body"
        )
        for line in verdict_findings(live) + strand_lines:
            print(f"  debt-plane-census: FAIL -- {line}", file=sys.stderr)
        print(
            f"  debt-register: open = {len(opened)}  closed = {len(closed)}  "
            f"max = {max(found) if found else 0}  "
            f"(archived titles ignored: {len(set(archived) & set(live))})"
        )
        if opened:
            print(f"  newest open: {' '.join(str(n) for n in opened[-8:])}")
        # The ranking axes belong in the counting mode too: this is the output
        # the operator's round-start recipe reads, and `unranked` is the number
        # rule (12) ratchets. Its FINDINGS stay with the default mode, which is
        # where the roster the ratchet is judged against is parsed.
        rst = roster(text)
        _, rank = axis_findings(text, found, rst)
        h_live, h_arch, _ = item_headers(text)
        heads, hold = deferral_status({**h_arch, **h_live}, found, rst, rank.deferred)
        print(
            f"  debt-ranking: critical = {len(rank.critical)}  ordinary = "
            f"{len(rank.ordinary)}  unranked = {len(rank.unranked)}  deferred = "
            f"{len(hold.held)} held / {len(hold.released)} released"
            f"{' / ' + str(len(heads)) + ' undatable' if heads else ''}"
        )
        return 1 if verdict_findings(live) or strand_lines else 0

    rst = roster(text)
    target, owner, swept, priority = rst.target, rst.owner, rst.swept, rst.priority

    findings: list[str] = []
    findings.extend(verdict_findings(live))
    strand_lines, heads_seen = stranded_findings(text)
    findings.extend(strand_lines)
    axis_lines, rank = axis_findings(text, found, rst)
    findings.extend(axis_lines)
    claim_lines, store_line = claim_findings()
    findings.extend(claim_lines)
    h_live, h_arch, _ = item_headers(text)
    stamp_lines, undated, clock = stamp_findings({**h_arch, **h_live}, found, rst)
    findings.extend(stamp_lines)
    hold_lines, hold = deferral_status({**h_arch, **h_live}, found, rst, rank.deferred)
    findings.extend(hold_lines)
    for line_no in unclosed_folds(text):
        findings.append(
            f"the `<details>` opened at line {line_no} is never closed, so every "
            f"item after it renders inside that collapsed fold. The count below "
            f"would still be right and the file would still read as if the "
            f"backlog ended there -- close it in the same edit"
        )
    for n in sorted(target | owner):
        if n not in found:
            findings.append(f"the roster names item {n} and the register has no such item")
    for n in sorted(target | owner):
        if n in found and not is_open(found[n]):
            findings.append(
                f"item {n} is CLOSED and still on the roster -- a closed item left "
                f"here inflates the remaining count, which is the direction that "
                f"makes a repayment loop never finish"
            )
    for n, times in rst.repeated:
        findings.append(
            f"item {n} appears {times} times on the roster's lines of one class; "
            f"a close that removes it from one line leaves it counted from the "
            f"other, so the plane does not shrink when the item is paid. Keep "
            f"one mention"
        )
    both = target & owner
    if both:
        findings.append(
            f"item(s) {sorted(both)} are in BOTH classes; the owner-decision set is "
            f"the target's complement, not a label on top of it"
        )
    unjudged = sorted(n for n, t in found.items() if is_open(t) and n > swept)
    if unjudged:
        findings.append(
            f"open item(s) {unjudged} are numbered past `swept_through = {swept}`, so "
            f"nothing has judged whether they are analyzer-plane. Judge them and move "
            f"the marker in the same edit"
        )

    # R2101 -- the priority queue, checked in the four directions that can make
    # a claim lie about what is next.
    seen: set[int] = set()
    for n in priority:
        if n in seen:
            findings.append(
                f"item {n} appears twice on the priority line; a queue that names "
                f"one item twice has two heads after the first is closed"
            )
        seen.add(n)
        if n not in found:
            findings.append(f"the priority queue names item {n} and the register has no such item")
        elif not is_open(found[n]):
            findings.append(
                f"item {n} is CLOSED and still on the priority queue -- a discharged "
                f"claim left here keeps pointing the next round at finished work"
            )
        if n > swept:
            findings.append(
                f"priority item {n} is numbered past `swept_through = {swept}`; a "
                f"queue cannot order a round to take something nothing has judged"
            )
        if n in owner:
            findings.append(
                f"priority item {n} is held for an OWNER DECISION; a queue cannot "
                f"order a round to take work nobody has decided to do"
            )

    # PRINTED above the verdict, on a red run as well as a green one. The
    # population is the signal -- an exit code cannot tell "nothing is wrong"
    # apart from "nothing was read", and this line can.
    print(
        f"  debt-plane-census: HEADERS -- {heads_seen.read} item(s) read; "
        f"{heads_seen.carried} annotate inside the title span, "
        f"{heads_seen.stranded} left a run in the body"
    )

    if findings:
        print("debt-plane-census: FAIL")
        for f in findings:
            print(f"  - {f}")
        # R2311b (item 328): the footer names the roster because every finding
        # used to come from it. The claims axis reads a DIFFERENT file, so a
        # footer that sends the reader to the roster would send them to the
        # wrong edit -- it now names the round instead of the place.
        print("\n  Fix what each line above names, in this same round.")
        return 1

    # The claim is printed FIRST, above the count -- a reader must see what to
    # take before seeing how much is left, or the count is what they act on.
    ack = os.environ.get("WZ_DEBT_PRIORITY_ACK", "").strip()
    outstanding = 0
    if priority:
        head = priority[0]
        rest = " ".join(str(n) for n in priority[1:])
        print(f"  debt-plane-census: PRIORITY -- take item {head} next.")
        if rest:
            print(f"    then: {rest}")
        if ack and ack != str(head):
            print(
                f"    FAIL -- WZ_DEBT_PRIORITY_ACK={ack} does not name the head. "
                f"The claim is item {head}; acking anything else would be a way "
                f"to acknowledge the queue while working on something else."
            )
            return 1
        if ack:
            print(f"    acknowledged: this round is taking item {head}.")
        else:
            outstanding = 3
    else:
        # SAID, not silent. An empty queue is a state a reader must be able to
        # tell apart from a queue this script failed to read.
        print("  debt-plane-census: PRIORITY -- queue empty; pick from the roster.")

    # Rule (11) reads this line; before R2302 nothing printed it. Newest first,
    # matching the roster's own "most recent, because an old item's reason has
    # gone stale" order, and DEFERRED items are withheld because rule (14) says
    # they are registered and not paid.
    # R2308 (item 641) -- printed ABOVE the critical line and taken BEFORE it,
    # because rule (14) calls a lifted hold the first candidate. Newest first,
    # for the same staleness reason the critical line is.
    if hold.released:
        first = sorted(hold.released, reverse=True)
        detail = " ".join(
            f"{n}(held from R{hold.started[n]}, {hold.now - hold.started[n]} rounds)"
            for n in first
        )
        print(
            f"  debt-plane-census: RELEASED -- take item {first[0]} next; "
            f"{len(first)} hold(s) expired at `reaim_ttl = {rst.reaim_ttl}` "
            f"with the register now at R{hold.now}: {detail}."
        )
    else:
        # SAID, for the same reason the empty queue is: a reader must be able
        # to tell "no hold has expired" from "this reader never looked".
        print("  debt-plane-census: RELEASED -- none; no hold has reached its ttl.")

    takeable = [n for n in reversed(rank.critical) if n not in set(hold.held)]
    if takeable:
        print(
            f"  debt-plane-census: CRITICAL -- take item {takeable[0]} next "
            f"({len(takeable)} open: {' '.join(str(n) for n in takeable)})."
        )
    else:
        # SAID, for the same reason the empty queue is.
        print("  debt-plane-census: CRITICAL -- none open; take by rule (11)'s fallback.")
    if hold.held:
        print(
            f"  debt-plane-census: DEFERRED -- {len(hold.held)} item(s) still held by "
            f"`reaim_cap = {rst.reaim_cap}`: "
            f"{' '.join(f'{n}(R{hold.started[n]}, {rst.reaim_ttl - (hold.now - hold.started[n])} round(s) to go)' for n in hold.held)}. "
            f"Registered, not unpaid; each lifts on its own at `reaim_ttl`."
        )
    elif hold.released:
        print(
            "  debt-plane-census: DEFERRED -- none still held; every chain past "
            "the cap has expired its hold."
        )
    else:
        print("  debt-plane-census: DEFERRED -- none; no chain is past the cap.")
    # R2315 (open-debt item 644) -- THE TRIGGER THAT MAKES THE SPEED NON-ZERO.
    #
    # R2310 made an old item rankable one at a time and item 644 recorded what
    # that left: `unranked_baseline` follows the tail down, so a round is free
    # to rank nothing and the ratchet stays green. Measured on starting, the
    # count sat at 308 for four consecutive rounds.
    #
    # The item sketched R2308's `reaim_ttl` shape -- "red if it has not shrunk
    # in N rounds" -- and named the constraint that stops it: the register is
    # outside this repository, so there is no history and no previous value to
    # compare against. MEASURED: no `.git` anywhere at or above the memory
    # folder, and no snapshot beside it. The constraint holds.
    #
    # So this does not work around the missing history; it removes the need for
    # it. The claim is DERIVED FRESH each run -- the lowest-numbered open
    # unranked item below the frontier -- so the reader recomputes the same
    # answer without remembering anything. And it stands only when every other
    # ordering axis is silent, which is why it is not the per-round tax the
    # item warns against: it spends a judgement exactly when nothing else is
    # queued, and yields the moment anything is.
    #
    # It ADJUDICATES rather than advises, which is R2308's lesson: an exit-3
    # claim with an ack, the same mechanism R2101 built for PRIORITY, because a
    # line that only speaks leaves the deciding to a person and that is the
    # defect itself.
    # The tail is what the ratchet already counts, so the claim and the number
    # it is judged against are the SAME derivation rather than two spellings.
    tail = sorted(n for n in rank.unranked if n < rst.ranked_from)
    rank_head: int | None = None
    if not priority and not hold.released and not takeable and not hold.held and tail:
        rank_head = tail[0]
    if rank_head is not None:
        rack = os.environ.get("WZ_DEBT_RANK_ACK", "").strip()
        print(
            f"  debt-plane-census: RANK -- every ordering axis is silent, so rank "
            f"item {rank_head} next ({len(tail)} unranked below "
            f"`ranked_from = {rst.ranked_from}`)."
        )
        if rack and rack != str(rank_head):
            print(
                f"    FAIL -- WZ_DEBT_RANK_ACK={rack} does not name the head. The "
                f"claim is item {rank_head}; acking anything else would be a way "
                f"to acknowledge the claim while ranking something easier."
            )
            return 1
        if rack:
            print(f"    acknowledged: this round is ranking item {rank_head}.")
        else:
            outstanding = 3
    print(
        f"  debt-plane-census: RANKED -- critical {len(rank.critical)} / ordinary "
        f"{len(rank.ordinary)} / unranked {len(rank.unranked)} (baseline "
        f"{rst.unranked_baseline} below `ranked_from = {rst.ranked_from}`)."
    )

    # R2311b (item 328) -- PRINTED, not only judged. The defect was that
    # re-measuring felt optional, so the measurement is put in front of every
    # round for free rather than left to be asked for.
    if store_line:
        print(f"  debt-plane-census: STORE -- {store_line}")
    # R2313b (item 643): the clock is PRINTED beside the count it is derived
    # from, because a clock nobody sees is a clock nobody notices standing still.
    print(
        f"  debt-plane-census: STAMPED -- clock at R{clock}, "
        f"{undated} undated close(s) (baseline {rst.unstamped_baseline})"
    )

    remaining = sorted(n for n in target if n in found and is_open(found[n]))
    print(
        f"  debt-plane-census: analyzer open = {len(remaining)} "
        f"({len(owner)} held for an owner decision, swept through {swept})"
    )
    if remaining:
        print(f"  remaining: {' '.join(str(n) for n in remaining)}")
    if outstanding and priority:
        print(
            f"  exit 3: a claim is outstanding. It is discharged by CLOSING item "
            f"{priority[0]}, not by running this again -- set "
            f"WZ_DEBT_PRIORITY_ACK={priority[0]} while the round is doing that."
        )
    elif outstanding:
        # R2315 (item 644): the RANK claim's own discharge. Writing the priority
        # sentence here would have told the round to close an item the claim
        # never named -- and it crashed instead, because that sentence reads
        # `priority[0]` and the queue is empty exactly when this claim stands.
        #
        # R2324 -- IT HAS TWO DISCHARGES, NOT ONE, and R2315's comment here used
        # to say "which is NOT a close". That is false and the file's own
        # derivation says so: `unranked` is built from `openn`, so an item that
        # CLOSES leaves the set exactly as one that gains a `@rank:` does, and
        # the head moves on. R2323 found this by accident -- it closed the live
        # head as REFUTED and the claim moved to the next item -- and it was
        # untested in either direction until the selftest pair added with this
        # comment. MEASURED both ways there: with the lowest item open the claim
        # names it, and with the SAME fixture closing it the claim names the
        # next one.
        #
        # Naming both matters because they are not equal work. Ranking ORDERS an
        # item; closing PAYS it, and the loop's north star is payment. An old
        # item's premises are also the likeliest to be stale (rule 47), so
        # re-measuring the head is the move most likely to end with a close --
        # which is why the cheaper-sounding verb is named second here.
        print(
            f"  exit 3: a claim is outstanding. It is discharged EITHER by "
            f"CLOSING item {rank_head} -- re-measure its premises first, an old "
            f"item's reasons go stale -- OR by RANKING it: write `@rank: "
            f"critical` or `@rank: ordinary` into its title. Both lower "
            f"`unranked_baseline`, so lower it in the same edit either way. Not "
            f"by running this again. Set WZ_DEBT_RANK_ACK={rank_head} while the "
            f"round is doing that."
        )
    return outstanding


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
