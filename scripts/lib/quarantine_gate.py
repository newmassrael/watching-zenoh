#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3353 (no register item) -- the quarantine list of flaky lanes, `deploy/quarantine.json`, and
its gate.

The citation is the round that first kept verification receipts, which a quarantine entry cites
as its evidence (`scripts/lib/postsubmit.py`, "Flakes"); the register item of the postsubmit
tier lives in the operator's notes, which have no store id.

## What a quarantine is

RFC 0001, 8.3 (`docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md`): a
lane found flaky (it passed and failed at one digest) keeps running, as an observation that never
gates, while the debt that owns its fix is paid. The list is tracked, so what a tip treats as
quarantined is a function of the tree, and every entry lapses: a quarantine is a debt with a
date, not a place to forget a lane. Layer C0 turns red on an entry's expiry.

The grain is a lane or one part of it (`C1cs:shard-0-of-2`), at one digest or at every digest:
a finer grain (a leg, a test filter) needs the lane to skip it, which no lane does yet.

## The file

    {
      "about": "...",
      "entries": [
        {
          "lane":     "Z8:shard-1-of-6",   a lane of scripts/lib/lanes.toml, or one part of one
          "scope":    "digest",            "digest": at `digest` only; "lane": at every digest
          "digest":   "<64 hex>",          the digest the flake was seen at (scope digest only)
          "why":      "...",               what was seen, in a sentence or more
          "flake":    "postsubmit/flakes/<lane>/<digest>/<sha256>.json",
                                           the flake record in the receipt store that holds both
                                           runs and their logs (`postsubmit.py`)
          "debt":     "...",               the register item that owns the fix
          "declared": "YYYY-MM-DD",
          "expires":  "YYYY-MM-DD",        required: at most MAX_TERM_DAYS after `declared`
          "release":  {"stress_runs": 60, "promote_after_green": 2}
                                           optional: what lifts it before its date (RFC 0001,
                                           8.4: a fix that names the debt, then that many passes
                                           in a row at the fixed digest, then that many green
                                           tips); the defaults are the RFC's
          "renewals": [{"on": "...", "until": "...", "why": "..."}]
                                           optional: each extends the expiry by at most
                                           MAX_TERM_DAYS from the day it was made, with a reason
          "note":     "..."                optional
        }
      ]
    }

## --check (Layer C0): each a FAIL

  FIELD      an entry missing a field, with one of the wrong shape, or with a field this file
             does not know; a scope digest without a digest, a scope lane with one
  NO-EXPIRY  an entry with no `expires`: nothing would ever lift it
  TERM       an expiry or a renewal more than MAX_TERM_DAYS ahead of its date, before its
             date, a renewal that does not extend the expiry, or one with no reason
  EXPIRED    today is past the expiry (the last renewal's `until`)
  LANE       an entry whose lane is not one of scripts/lib/lanes.toml
  FLAKE      a `flake` that is not the store path of a flake record of that lane and digest
  DUPLICATE  two entries of one lane, scope and digest

## Interface

    load(text) -> (entries, problems)             the file read and checked, without the date
    check(doc, lane_ids, today) -> problems
    active(entries, lane_id, digest, today) -> entry | None
                                                  the entry that quarantines a lane's run, if any

Exit codes: 0 every entry holds; 1 a rule failed; 2 usage.

Modes (one required): --check [--today YYYY-MM-DD], --selftest.
"""

from __future__ import annotations

import json
import re
import sys
from datetime import date
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import lane_decl  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
QUARANTINE = "deploy/quarantine.json"

#: The longest term of an entry or a renewal, as for a soft job (`soft_job_gate.py`).
MAX_TERM_DAYS = 90
MIN_PROSE = 20
SCOPES = ("digest", "lane")
REQUIRED = ("lane", "scope", "why", "flake", "debt", "declared", "expires")
OPTIONAL = ("digest", "release", "renewals", "note")
RELEASE_KEYS = {"stress_runs": 60, "promote_after_green": 2}
RENEWAL_KEYS = ("on", "until", "why")
FLAKES_PREFIX = "postsubmit/flakes"

EXIT_OK, EXIT_FAIL, EXIT_USAGE = 0, 1, 2

DATE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
DIGEST = re.compile(r"^[0-9a-f]{64}$")


def _date(value) -> date | None:
    if not isinstance(value, str) or not DATE.match(value):
        return None
    try:
        return date.fromisoformat(value)
    except ValueError:
        return None


def _prose(value) -> bool:
    return isinstance(value, str) and len(value.strip()) >= MIN_PROSE


def _count(value) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and value >= 1


def safe(name: str) -> str:
    """A lane id as a directory name of the store, as `gate_ledger.safe` writes it."""
    return re.sub(r"[^A-Za-z0-9._-]", "_", name)


def expiry_of(entry: dict) -> date | None:
    """The date an entry lapses on: its last renewal's `until`, else its own `expires`."""
    renewals = entry.get("renewals")
    if isinstance(renewals, list) and renewals and isinstance(renewals[-1], dict):
        return _date(renewals[-1].get("until"))
    return _date(entry.get("expires"))


def check_entry(i: int, entry, lane_ids: set[str], today: date) -> list[str]:
    if not isinstance(entry, dict):
        return [f"FIELD entry #{i + 1}: not an object"]
    tag = f"entry #{i + 1} ({entry.get('lane')})"
    out = []
    if "expires" not in entry:
        out.append(f"NO-EXPIRY {tag}: an entry names the date it lapses on; nothing else lifts it")
    for key in REQUIRED:
        if key not in entry and key != "expires":
            out.append(f"FIELD {tag}: `{key}` is missing")
    for key in entry:
        if key not in REQUIRED and key not in OPTIONAL:
            out.append(f"FIELD {tag}: `{key}` is not a field this file knows")
    lane = entry.get("lane")
    if not isinstance(lane, str) or not lane.strip():
        out.append(f"FIELD {tag}: `lane` is a lane id")
    elif lane.split(":", 1)[0] not in lane_ids:
        out.append(f"LANE {tag}: {lane.split(':', 1)[0]} is not a lane of {lane_decl.DECL_PATH}")
    scope, digest = entry.get("scope"), entry.get("digest")
    if scope not in SCOPES:
        out.append(f"FIELD {tag}: `scope` is one of {list(SCOPES)}")
    elif scope == "digest" and not (isinstance(digest, str) and DIGEST.match(digest)):
        out.append(f"FIELD {tag}: a scope digest names its `digest`, 64 hex digits")
    elif scope == "lane" and "digest" in entry:
        out.append(f"FIELD {tag}: a scope lane holds at every digest, so it names none")
    for key in ("why", "debt"):
        if key in entry and not (_prose(entry[key]) if key == "why" else
                                 isinstance(entry[key], str) and entry[key].strip()):
            out.append(f"FIELD {tag}: `{key}` is {'a sentence or more' if key == 'why' else 'not empty'}")
    flake = entry.get("flake")
    if "flake" in entry:
        parts = flake.split("/") if isinstance(flake, str) else []
        want_lane = safe(lane) if isinstance(lane, str) else None
        if (len(parts) != 5 or "/".join(parts[:2]) != FLAKES_PREFIX or parts[2] != want_lane
                or not DIGEST.match(parts[3]) or not re.fullmatch(r"[0-9a-f]{64}\.json", parts[4])):
            out.append(f"FLAKE {tag}: `flake` is {FLAKES_PREFIX}/<lane>/<digest>/<sha256>.json "
                       f"of this lane in the receipt store (read {flake!r})")
        elif scope == "digest" and isinstance(digest, str) and parts[3] != digest:
            out.append(f"FLAKE {tag}: the flake record is of digest {parts[3][:12]}, not of the "
                       f"entry's {digest[:12]}")
    release = entry.get("release")
    if "release" in entry and not (isinstance(release, dict) and release
                                   and set(release) <= set(RELEASE_KEYS)
                                   and all(_count(v) for v in release.values())):
        out.append(f"FIELD {tag}: `release` maps {sorted(RELEASE_KEYS)} to counts of 1 or more")
    if "note" in entry and not (isinstance(entry["note"], str) and entry["note"].strip()):
        out.append(f"FIELD {tag}: `note` is empty")
    declared, expires = _date(entry.get("declared")), _date(entry.get("expires"))
    if "declared" in entry and declared is None:
        out.append(f"FIELD {tag}: `declared` is an ISO date")
    if "expires" in entry and expires is None:
        out.append(f"FIELD {tag}: `expires` is an ISO date")
    if declared and expires:
        if expires < declared:
            out.append(f"TERM {tag}: expires {expires}, before it was declared ({declared})")
        elif (expires - declared).days > MAX_TERM_DAYS:
            out.append(f"TERM {tag}: expires {(expires - declared).days} days after it was "
                       f"declared; a term is at most {MAX_TERM_DAYS} days")
    if "renewals" in entry:
        renewals = entry["renewals"]
        if not isinstance(renewals, list) or not renewals:
            out.append(f"FIELD {tag}: `renewals` is a non-empty list of {{on, until, why}}")
            renewals = []
        current = expires
        for n, ren in enumerate(renewals):
            rtag = f"{tag}, renewal #{n + 1}"
            if not isinstance(ren, dict) or set(ren) != set(RENEWAL_KEYS):
                out.append(f"FIELD {rtag}: a renewal is exactly {{on, until, why}}")
                current = None
                continue
            on, until = _date(ren.get("on")), _date(ren.get("until"))
            if on is None or until is None:
                out.append(f"FIELD {rtag}: `on` and `until` are ISO dates")
                current = None
                continue
            if not _prose(ren.get("why")):
                out.append(f"TERM {rtag}: a renewal says why the lane is still flaky")
            if current is not None and until <= current:
                out.append(f"TERM {rtag}: until {until} does not extend the expiry {current}")
            if declared is not None and on < declared:
                out.append(f"TERM {rtag}: made on {on}, before the entry was declared")
            if (until - on).days > MAX_TERM_DAYS:
                out.append(f"TERM {rtag}: reaches {(until - on).days} days past the day it was "
                           f"made; a term is at most {MAX_TERM_DAYS} days")
            current = until
    lapse = expiry_of(entry)
    if lapse is not None and today > lapse:
        out.append(f"EXPIRED {tag}: lapsed on {lapse}. Remove it (the fix landed and held), or "
                   f"renew it with a reason under `renewals`")
    return out


def check(doc, lane_ids: set[str], today: date) -> list[str]:
    if not isinstance(doc, dict) or not isinstance(doc.get("entries"), list):
        return [f"FIELD {QUARANTINE}: an object with an `entries` list"]
    problems = [f"FIELD {QUARANTINE}: `{k}` is not a field this file knows"
                for k in doc if k not in ("about", "entries")]
    seen: dict[tuple, int] = {}
    for i, entry in enumerate(doc["entries"]):
        problems += check_entry(i, entry, lane_ids, today)
        if isinstance(entry, dict):
            key = (str(entry.get("lane")), str(entry.get("scope")), str(entry.get("digest")))
            if key in seen:
                problems.append(f"DUPLICATE entry #{i + 1}: the lane, scope and digest of entry "
                                f"#{seen[key] + 1}")
            seen.setdefault(key, i)
    return problems


def load(text: str | None) -> tuple[list[dict], list[str]]:
    """The entries of the file's text, and what keeps them from being read; no file is no entry."""
    if text is None:
        return [], []
    try:
        doc = json.loads(text)
    except ValueError as exc:
        return [], [f"FIELD {QUARANTINE}: not JSON ({exc})"]
    if not isinstance(doc, dict) or not isinstance(doc.get("entries"), list):
        return [], [f"FIELD {QUARANTINE}: an object with an `entries` list"]
    return [e for e in doc["entries"] if isinstance(e, dict)], []


def active(entries: list[dict], lane_id: str, digest: str, today: date) -> dict | None:
    """The entry that quarantines lane `lane_id` at `digest` on `today`: of the lane itself or of
    the lane the part belongs to, at that digest or at every one, and not lapsed."""
    names = {lane_id, lane_id.split(":", 1)[0]}
    for entry in entries:
        if entry.get("lane") not in names:
            continue
        if entry.get("scope") == "digest" and entry.get("digest") != digest:
            continue
        if entry.get("scope") not in SCOPES:
            continue
        lapse = expiry_of(entry)
        if lapse is None or today > lapse:
            continue
        return entry
    return None


def run_check(today: date) -> int:
    path = ROOT / QUARANTINE
    if not path.is_file():
        print(f"quarantine gate FAIL: {QUARANTINE} is missing", file=sys.stderr)
        return EXIT_FAIL
    try:
        doc = json.loads(path.read_text(encoding="utf-8"))
    except ValueError as exc:
        print(f"quarantine gate FAIL: {QUARANTINE} is not JSON: {exc}", file=sys.stderr)
        return EXIT_FAIL
    lane_ids = set(lane_decl.ids((ROOT / lane_decl.DECL_PATH).read_text(encoding="utf-8")))
    if not lane_ids:
        print(f"quarantine gate FAIL: {lane_decl.DECL_PATH} names no lane", file=sys.stderr)
        return EXIT_FAIL
    problems = check(doc, lane_ids, today)
    if problems:
        print(f"quarantine gate FAIL: {len(problems)} problem(s)", file=sys.stderr)
        for p in problems:
            print(f"    {p}", file=sys.stderr)
        return EXIT_FAIL
    entries = doc["entries"]
    nearest = min((expiry_of(e) for e in entries if expiry_of(e) is not None), default=None)
    print(f"  quarantine gate: {len(entries)} entry(ies), each dated; nearest expiry {nearest or 'none'}")
    return EXIT_OK


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + str(detail)}")
        if not ok:
            failures.append(name)

    d1, d2, rec = "1" * 64, "2" * 64, "a" * 64 + ".json"
    good = {
        "lane": "Z8:shard-1-of-6", "scope": "digest", "digest": d1,
        "why": "passed and failed at one digest on two machines",
        "flake": f"{FLAKES_PREFIX}/Z8_shard-1-of-6/{d1}/{rec}", "debt": "debt item 1",
        "declared": "2026-12-05", "expires": "2027-03-01",
    }
    lanes = {"Z8", "C1cs"}
    today = date(2026, 12, 5)

    def kinds(entry, when=today) -> list[str]:
        return sorted({p.split(" ", 1)[0] for p in check({"entries": [entry]}, lanes, when)})

    expect("a whole entry holds", kinds(good) == [], check({"entries": [good]}, lanes, today))
    expect("an empty list holds", check({"about": "x", "entries": []}, lanes, today) == [])
    # Red when an entry with no date is let through: it would never lift.
    no_date = {k: v for k, v in good.items() if k != "expires"}
    expect("an entry with no expiry is refused", kinds(no_date) == ["NO-EXPIRY"], kinds(no_date))
    # Red when the term or the calendar is not read.
    expect("a term past MAX_TERM_DAYS is refused", kinds(dict(good, expires="2027-03-06")) == ["TERM"])
    early = dict(good, expires="2026-12-01")
    expect("an expiry before the declaration is refused", kinds(early, date(2026, 11, 30)) == ["TERM"],
           kinds(early, date(2026, 11, 30)))
    expect("an entry past its date is refused", kinds(good, date(2027, 3, 2)) == ["EXPIRED"])
    expect("an entry on its date holds", kinds(good, date(2027, 3, 1)) == [])
    renewed = dict(good, renewals=[{"on": "2027-02-20", "until": "2027-05-01",
                                    "why": "the fix is written and waits for its stress sample"}])
    expect("a renewal with a reason extends the date", kinds(renewed, date(2027, 4, 1)) == [])
    lazy = dict(good, renewals=[{"on": "2027-02-20", "until": "2027-05-01", "why": "later"}])
    expect("a renewal without a reason is refused", kinds(lazy) == ["TERM"], kinds(lazy))
    # Red when an entry names something that is not there or is not its evidence.
    expect("a lane not declared is refused", kinds(dict(good, lane="Q9")) == ["FLAKE", "LANE"],
           kinds(dict(good, lane="Q9")))
    expect("a flake record of another digest is refused",
           kinds(dict(good, flake=f"{FLAKES_PREFIX}/Z8_shard-1-of-6/{d2}/{rec}")) == ["FLAKE"])
    expect("a flake path outside the store's flakes is refused", kinds(dict(good, flake="/tmp/x.json")) == ["FLAKE"])
    expect("a scope digest without a digest is refused",
           kinds({k: v for k, v in good.items() if k != "digest"}) == ["FIELD"])
    whole = dict({k: v for k, v in good.items() if k != "digest"}, scope="lane")
    expect("a scope lane holds without a digest", kinds(whole) == [], check({"entries": [whole]}, lanes, today))
    expect("an unknown field is refused", kinds(dict(good, owner="x")) == ["FIELD"])
    expect("a release of zero runs is refused", kinds(dict(good, release={"stress_runs": 0})) == ["FIELD"])
    expect("two entries of one lane and digest are refused",
           "DUPLICATE" in " ".join(check({"entries": [good, good]}, lanes, today)))

    # Red when a quarantine reaches a digest, a lane or a date it does not name.
    expect("an entry quarantines its lane at its digest", active([good], "Z8:shard-1-of-6", d1, today) is good)
    expect("not at another digest", active([good], "Z8:shard-1-of-6", d2, today) is None)
    expect("not another part of the lane", active([good], "Z8:shard-2-of-6", d1, today) is None)
    expect("not after its date", active([good], "Z8:shard-1-of-6", d1, date(2027, 3, 2)) is None)
    whole_z8 = dict(whole, lane="Z8")
    expect("a whole lane's entry reaches each of its parts at every digest",
           active([whole_z8], "Z8:shard-4-of-6", d2, today) is whole_z8)
    entries, problems = load(None)
    expect("no file is no entry", entries == [] and problems == [])
    entries, problems = load("{")
    expect("a file that is not JSON says so", entries == [] and problems != [])

    print(f"quarantine gate selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return run_check(date.today())
    if len(argv) == 3 and argv[:2] == ["--check", "--today"] and _date(argv[2]):
        return run_check(_date(argv[2]))
    print("usage: quarantine_gate.py --check [--today YYYY-MM-DD] | --selftest", file=sys.stderr)
    return EXIT_USAGE


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
