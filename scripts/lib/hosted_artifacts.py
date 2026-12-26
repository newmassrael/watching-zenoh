#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the small text files main's hosted runs kept as artifacts, read by a landing in a
bounded time.

A landing's filing is a function of the candidate's tree, so it cannot ask the hosted runs itself
(docs/design/red-lifecycle.md, section 5), and a landing is the only thing that is sure to run often. So what a hosted
run of main has for the tree it keeps as an artifact, and `scripts/land.sh` carries it in the commit of a round:
the instruction counts read below their rows (opcount_lowered.py) and the tests the layers ran (test_sets.py --carry).
This is the one reader of both.

`kept_by_main` reads every artifact of a kind's name that a run of this repository's main left since the time main's
record says they were read up to, the oldest first, each fetched once a clone (the kind's directory of the common git
directory).

## What has been read is main's to say, and not a number of artifacts

GitHub keeps an artifact for days and then lists it no more, and a landing that read the newest twenty lost the rest with
no word. So READ, a row table of main's tree, holds for each kind the time up to which its artifacts were read
(`20261224T041853Z`, UTC), and a landing asks page after page of the listing until it is back there. The item that
carries what it read carries a mark with it, `<kind>.<since>-<through>.txt` in PENDING, and the landing's filing
(`--file-pending`) moves the row to `through` only where it already stands at `since` or later: a mark made on that of an
item ahead which never landed moves nothing, and the next landing reads the same artifacts again. A landing that carried
nothing marks only when the row is a day old, so the row of a quiet kind moves too.

An artifact is LOST when its days ended before a landing read it, when it holds more than a run keeps, or when its archive
does not read. Then nothing is carried and the call refuses (EXIT_LOST), naming the runs of main of the days no landing read,
or the artifact, and `scripts/land.sh` does not submit. What repairs it is an item's own change: take again what
those runs had where it still counts (`Kind.again`), and set the row to the time the refusal names. An item that carries
that row lands with it.

What merely cannot be read now (no network, no time left of SECS) is said, holds no landing back and moves no mark past
it: the oldest are read first, so each landing leaves fewer.

    hosted_artifacts.py --file-pending      the landing's derive (bx.toml, [actions.hosted-read])
    hosted_artifacts.py --selftest
"""

from __future__ import annotations

import datetime as dt
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path
from typing import Callable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import row_table  # noqa: E402
from decl_toml import read_decl_toml  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
READ = "deploy/hosted-read/read.toml"
PENDING = "deploy/hosted-read/pending"
FILE_ACTION = "hosted-read"
FILE_RUN = "python3 -I scripts/lib/hosted_artifacts.py --file-pending"
PAGE = 100
SECS = 20.0
#: An artifact is listed some seconds after the time it bears, so no mark says the last hour was read.
LAG = dt.timedelta(hours=1)
#: How old a row may be before a landing that carried nothing marks what it read.
QUIET = dt.timedelta(days=1)
EXIT_LOST = 3
_STAMP = "%Y%m%dT%H%M%SZ"
_MARK = re.compile(r"([a-z0-9-]+)\.(\d{8}T\d{6}Z)-(\d{8}T\d{6}Z)\.txt")

Ask = Callable[[str, float], bytes]


class Kind(NamedTuple):
    """An artifact a hosted job keeps: its name, the files of it that are read, the most it may hold, the days it is
    kept, the workflows of the runs whose reading it holds, and how to take again what a lost one had."""

    name: str
    suffix: str
    most_files: int
    most_bytes: int
    days: int
    workflows: tuple[str, ...]
    again: str


class Since(NamedTuple):
    """Where a landing starts to read: the time up to which main and the items it lands after have read, and the commits
    whose pending files that time counts on, this item's own among them."""

    at: str
    counted: tuple[str, ...]


class Kept(NamedTuple):
    """The files read, by artifact and name, the oldest artifact first; what is left to a later landing; and the time up
    to which every artifact was read."""

    files: dict[tuple[int, str], str]
    left: list[str]
    through: str


class Refused(Exception):
    """Something of the hosted runs that does not read, and why."""


class Lost(Refused):
    """What main's runs kept and no landing can read any more, by name."""


def stamp(at: dt.datetime) -> str:
    return at.strftime(_STAMP)


def timed(text: str) -> dt.datetime:
    """The time a stamp or a time as GitHub writes one says; Refused for another text."""
    try:
        return dt.datetime.strptime(re.sub(r"[-:]", "", text), _STAMP).replace(tzinfo=dt.timezone.utc)
    except (TypeError, ValueError) as why:
        raise Refused(f"{text!r} is no time") from why


# -- what has been read --------------------------------------------------------------------------------------


def marks_of(names: list[str]) -> dict[str, list[tuple[str, str]]]:
    """The marks the names of pending files say, by kind: (since, through)."""
    out: dict[str, list[tuple[str, str]]] = {}
    for name in names:
        one = _MARK.fullmatch(Path(name).name)
        if one:
            out.setdefault(one.group(1), []).append((one.group(2), one.group(3)))
    return out


def moved(at: str, marks: list[tuple[str, str]]) -> str:
    """The time `marks` move a row at `at` to: each moves it that starts where the row already is. The order they
    are given in says nothing."""
    while True:
        on = max((through for since, through in marks if since <= at), default=at)
        if on <= at:
            return at
        at = on


def since_of(at: str, own: list[tuple[str, str]], ahead: list[tuple[str, list[tuple[str, str]]]]) -> Since:
    """Where to start for a row at `at`, the marks this item carries already and those of each item ahead."""
    counted = ["HEAD"]
    at = moved(at, own)
    while True:
        for commit, marks in ahead:
            on = moved(at, marks)
            if on > at:
                at = on
                counted.append(commit)
                break
        else:
            return Since(at, tuple(counted))


def git_text(*args: str) -> str | None:
    done = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=False)
    return done.stdout if done.returncode == 0 else None


def read_since(kind: Kind, base: str, ahead: list[str]) -> Since:
    """`since_of` for a landing of this checkout on `base` after the items `ahead`. The row is the later of
    `base`'s and the checkout's: an item that repairs a loss carries the row it set."""
    here = ROOT / READ
    texts = (git_text("show", f"{base}:{READ}"), here.read_text(encoding="utf-8") if here.is_file() else None)
    try:
        rows = [row_table.parse(text).values()[kind.name] for text in texts if text is not None
                and kind.name in row_table.parse(text).values()]
    except row_table.Malformed as why:
        raise Refused(f"{READ} does not read: {why}") from why
    if not rows:
        raise Refused(f"{READ} has no row {kind.name!r}, so up to when its artifacts were read is not known")
    pended = {}
    for commit in ("HEAD", *ahead):
        listed = git_text("ls-tree", "-r", "--name-only", commit, "--", PENDING)
        if listed is None:
            raise Refused(f"{commit} names no commit of this clone")
        pended[commit] = marks_of(listed.splitlines()).get(kind.name, [])
    return since_of(max(stamp(timed(row)) for row in rows), pended["HEAD"], [(one, pended[one]) for one in ahead])


def write_mark(root: Path, kind: Kind, since: str, through: str, carried: bool) -> list[str]:
    """The mark of a landing that read `kind` from `since` up to `through`, written, as the paths to commit."""
    if through <= since or not (carried or timed(through) - timed(since) >= QUIET):
        return []
    path = root / PENDING / f"{kind.name}.{since}-{through}.txt"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f"what main's runs kept as {kind.name} was read from {since} up to {through}\n", encoding="utf-8")
    return [path.relative_to(root).as_posix()]


def file_pending(root: Path) -> list[str]:
    """Moves the rows of a tree by its pending marks and deletes those, and says what it did."""
    table = row_table.parse((root / READ).read_text(encoding="utf-8"))
    marks = marks_of([path.name for path in (root / PENDING).glob("*.txt")])
    rows, said = [], []
    for row in table.rows:
        at = moved(row.value, marks.get(row.key, []))
        rows.append(row_table.Row(row.key, at, row.comments))
        said.append(f"{row.key}: read up to {at}" + ("" if at != row.value else ", as before"))
    (root / READ).write_text(row_table.render(row_table.Table(table.header, tuple(rows))), encoding="utf-8")
    for path in (root / PENDING).glob("*.txt"):
        path.unlink()
    return said


# -- reading -------------------------------------------------------------------------------------------------


def gh(path: str, secs: float) -> bytes:
    """What GitHub answers, or Refused with why not. A newer `gh` refuses an answer that holds
    escape bytes, as an archive may, unless asked for it (`commit_verdict.gh_api_flags`)."""
    import commit_verdict  # noqa: PLC0415 -- a filing, which asks nothing, runs without it

    try:
        done = subprocess.run(["gh", "api", *commit_verdict.gh_api_flags(), path], cwd=ROOT, capture_output=True, check=False, timeout=secs)
    except (OSError, subprocess.TimeoutExpired) as why:
        raise Refused(f"gh api {path}: {why}") from why
    if done.returncode != 0:
        said = done.stderr.decode(errors="replace").strip().splitlines()
        raise Refused(f"gh api {path} ended {done.returncode}: {said[-1] if said else 'no words'}")
    return done.stdout


def of_main(listed: object, kind: Kind) -> list[dict]:
    """The artifacts of a listing that a run of this repository's main left. A fork's branch may be called main too, so
    the run's two repositories are held equal."""
    if not isinstance(listed, dict) or not isinstance(listed.get("artifacts"), list):
        raise Refused("the listing of the artifacts has none")
    out = []
    for one in listed["artifacts"]:
        run = one.get("workflow_run") if isinstance(one, dict) else None
        if isinstance(run, dict) and isinstance(one.get("id"), int) and one.get("name") == kind.name \
                and run.get("head_branch") == "main" and run.get("repository_id") is not None \
                and run["repository_id"] == run.get("head_repository_id"):
            out.append(one)
    return out


def made(one: dict) -> str:
    return stamp(timed(one.get("created_at")))


def listed_since(kind: Kind, since: str, ask: Callable[[str], bytes]) -> list[dict]:
    """The artifacts main's runs left from `since` on, the oldest first: page after page, the newest first as GitHub
    lists them, until one from before it or the end."""
    out: dict[int, dict] = {}
    page = 1
    while True:
        listed = json.loads(ask(f"repos/{{owner}}/{{repo}}/actions/artifacts?name={kind.name}&per_page={PAGE}&page={page}"))
        out.update({one["id"]: one for one in of_main(listed, kind) if made(one) >= since})
        every = listed["artifacts"]
        if len(every) < PAGE or made(every[-1]) < since:
            return sorted(out.values(), key=lambda one: (made(one), one["id"]))
        page += 1


def lost_runs(kind: Kind, since: str, kept_from: str, ask: Callable[[str], bytes]) -> str:
    """The runs of main whose reading ended its days with no landing to read it, named; empty where there was none. The
    listing takes days, so a run of the two days at its ends may be named that was read."""
    first, last = (timed(at).strftime("%Y-%m-%d") for at in (since, kept_from))
    listed = json.loads(ask("repos/{owner}/{repo}/actions/runs?branch=main&status=completed"
                            f"&created={first}..{last}&per_page={PAGE}"))
    if not isinstance(listed, dict) or not isinstance(listed.get("workflow_runs"), list):
        raise Refused("the listing of the runs has none")
    every = listed["workflow_runs"]
    named = [f"{one.get('id')} ({flow}, {one.get('created_at')})" for one in every
             if (flow := str(one.get("path") or "").partition("@")[0].rpartition("/")[2]) in kind.workflows]
    beyond = int(listed.get("total_count") or 0) - len(every)
    return ", ".join(named) + (f", and those among {beyond} older runs" if beyond > 0 else "")


def unpack(blob: bytes, kind: Kind) -> dict[str, str]:
    """The files of a kind an artifact's archive holds, by name; nothing is written to disk."""
    try:
        with zipfile.ZipFile(io.BytesIO(blob)) as archive:
            inside = [one for one in archive.infolist() if one.filename.endswith(kind.suffix)]
            if len(inside) > kind.most_files or sum(one.file_size for one in inside) > kind.most_bytes:
                raise Refused("it holds more than a run keeps")
            return {one.filename: archive.read(one).decode("utf-8") for one in inside}
    except (zipfile.BadZipFile, UnicodeDecodeError, RuntimeError, NotImplementedError) as why:
        raise Refused(f"its archive does not read: {why}") from why


def store_of(kind: Kind) -> Path:
    """Where this clone keeps the artifacts of a kind; Refused where its git directory is not known."""
    done = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=ROOT,
                          capture_output=True, text=True, check=False)
    if done.returncode != 0:
        raise Refused("this clone's git directory is not known")
    return Path(done.stdout.strip()) / f"wz-{kind.name}"


def kept_by_main(kind: Kind, since: str) -> Kept:
    """`fetched` from GitHub into this clone's store, in `SECS`."""
    return fetched(kind, since, store_of(kind), gh, SECS, time.monotonic, dt.datetime.now(dt.timezone.utc))


def fetched(kind: Kind, since: str, store: Path, ask: Ask, secs: float, now: Callable[[], float],
            today: dt.datetime) -> Kept:
    """What main's runs kept from `since` on, the time left of `secs` read off `now`. Lost where something of it can be
    read no more; Refused where the listing cannot be read."""
    end = now() + secs

    def asked(path: str) -> bytes:
        left = end - now()
        if left <= 0:
            raise Refused(f"no time left of {secs:g} s")
        return ask(path, left)

    def lost(what: str, through: str) -> Lost:
        return Lost(f"LOST {what}. {kind.again}; then set the row \"{kind.name}\" of {READ} to \"{through}\" in the "
                    "item that lands")

    kept_from = stamp(today - dt.timedelta(days=kind.days))
    try:
        gone = lost_runs(kind, since, kept_from, asked) if since < kept_from else ""
        if gone:
            raise lost(f"what main's runs kept as {kind.name} from {since} to {kept_from}: GitHub keeps it {kind.days} days "
                       f"and no landing read it. The runs of main of those days: {gone}", kept_from)
        found = listed_since(kind, since, asked)
    except ValueError as why:
        raise Refused(f"what GitHub answered does not read: {why}") from why
    store.mkdir(parents=True, exist_ok=True)
    for held in store.iterdir():
        if held.name not in {f"{one['id']}.zip" for one in found}:
            held.unlink(missing_ok=True)
    out: dict[tuple[int, str], str] = {}
    through = since
    for done, artifact in enumerate(found):
        one, at = artifact["id"], made(artifact)
        named = f"artifact {one} ({kind.name}, run {artifact['workflow_run'].get('id')}, {at})"
        after = stamp(timed(at) + dt.timedelta(seconds=1))
        if artifact.get("expired") is not False or artifact.get("size_in_bytes", kind.most_bytes + 1) > kind.most_bytes:
            raise lost(f"{named}: " + ("its days have ended" if artifact.get("expired") is not False
                                       else "it holds more than a run keeps"), after)
        kept = store / f"{one}.zip"
        try:
            if not kept.is_file():
                blob = asked(f"repos/{{owner}}/{{repo}}/actions/artifacts/{one}/zip")
                # Two landings of one clone may fetch it at once, and neither reads the other's half.
                with tempfile.NamedTemporaryFile(dir=store, delete=False) as half:
                    half.write(blob)
                os.replace(half.name, kept)
            blob = kept.read_bytes()
        except (Refused, OSError) as why:
            return Kept(out, [f"{named} and the {len(found) - done - 1} after it are left to a later landing: {why}"],
                        min(through, stamp(today - LAG)))
        try:
            out.update({(one, name): text for name, text in unpack(blob, kind).items()})
        except Refused as why:
            # A fetch cut short reads so too, and the next landing fetches it anew.
            kept.unlink(missing_ok=True)
            raise lost(f"{named}: {why}", after) from why
        through = at
    return Kept(out, [], stamp(today - LAG))


def selftest() -> int:
    ok = bad = 0

    def expect(name: str, got: object, want: object) -> None:
        nonlocal ok, bad
        if got == want:
            ok += 1
        else:
            bad += 1
            print(f"  hosted-artifacts selftest FAIL: {name}: {got!r}, not {want!r}", file=sys.stderr)

    kind = Kind("receipts", ".json", 8, 1 << 20, 30, ("nightly.yml",), "Run the lane again")
    today = dt.datetime(2026, 12, 24, 12, tzinfo=dt.timezone.utc)

    def hour(number: int) -> str:
        return f"2026-12-24T{number:02}:00:00Z"

    def artifact(number: int, **change: object) -> dict:
        run = {"head_branch": "main", "repository_id": 1, "head_repository_id": 1}
        run.update({key: change.pop(key) for key in list(change) if key in run})
        return {"id": number, "name": kind.name, "expired": False, "size_in_bytes": 900, "workflow_run": {
            "id": 100 + number, **run}, **({} if "created_at" in change else {"created_at": hour(number)}), **change}

    expect("the artifacts main's runs left are read",
           [one["id"] for one in of_main({"artifacts": [
               artifact(1), artifact(3), artifact(4, head_branch="work"), artifact(5, head_repository_id=2),
               artifact(7, name="other")]}, kind)], [1, 3])

    # The marks.
    expect("a mark moves the row it starts at, one it starts beyond nothing, in either order",
           (moved("1", [("2", "3"), ("1", "2")]), moved("1", [("1", "2"), ("2", "3")]), moved("1", [("2", "3")]),
            moved("5", [("1", "2")])), ("3", "3", "1", "5"))
    expect("a landing starts where the items ahead have read, and counts on those alone",
           since_of("1", [], [("b", [("2", "3")]), ("a", [("1", "2")]), ("c", [("7", "8")]), ("d", [])]),
           Since("3", ("HEAD", "a", "b")))
    with tempfile.TemporaryDirectory(prefix="hosted-artifacts-") as scratch:
        root = Path(scratch)
        first, then, later = "20261224T000000Z", "20261224T060000Z", "20261225T060000Z"
        expect("a landing that carried nothing marks a row a day old and no younger one",
               (write_mark(root, kind, first, then, False), write_mark(root, kind, first, first, True),
                len(write_mark(root, kind, first, later, False))), ([], [], 1))
        head = "# What was read.\n\n"
        (root / READ).write_text(f'{head}"other" = "{first}"\n"{kind.name}" = "{then}"\n', encoding="utf-8")
        write_mark(root, kind, then, later, True)
        write_mark(root, kind._replace(name="other"), then, later, True)
        # Red when a mark on that of an item that never landed moves the row past what was read.
        file_pending(root)
        expect("the filing moves each row by the marks that start at it, keeps the rest and deletes every mark",
               ((root / READ).read_text(encoding="utf-8"), list((root / PENDING).iterdir())),
               (f'{head}"other" = "{first}"\n"{kind.name}" = "{later}"\n', []))

    def archive(files: dict[str, str]) -> bytes:
        out = io.BytesIO()
        with zipfile.ZipFile(out, "w") as into:
            for name, text in files.items():
                into.writestr(name, text)
        return out.getvalue()

    expect("an archive's files of the kind", unpack(archive({"get.json": "{}", "notes.txt": "x"}), kind),
           {"get.json": "{}"})
    for name, blob in (("no archive", b"no"), ("too many files", archive({f"{n}.json": "" for n in range(9)})),
                       ("too large a file", archive({"a.json": " " * (kind.most_bytes + 1)}))):
        try:
            unpack(blob, kind)
            expect(f"{name} is refused", "read", "refused")
        except Refused:
            expect(f"{name} is refused", "refused", "refused")

    def still() -> float:
        return 0.0

    def hub(artifacts: list[dict], runs: list[dict], asked: list[str], refuse: str = " ", blob: bytes = b"") -> Ask:
        """GitHub: `artifacts` listed the newest first, `runs`, and a path that holds `refuse` not answered."""
        def answer(path: str, secs: float) -> bytes:
            asked.append(path.rpartition("actions/")[2])
            if refuse in path:
                raise Refused("no answer")
            if "/runs?" in path:
                return json.dumps({"total_count": len(runs), "workflow_runs": runs}).encode()
            if "name=" in path:
                at = (int(path.rpartition("&page=")[2]) - 1) * PAGE
                return json.dumps({"artifacts": artifacts[at:at + PAGE]}).encode()
            return blob or archive({"get.json": path.split("/")[-2]})
        return answer

    def refusal(call: Callable[[], object]) -> tuple[str, str]:
        try:
            return "read", repr(call())
        except Refused as why:
            return type(why).__name__, str(why)

    with tempfile.TemporaryDirectory(prefix="hosted-artifacts-") as scratch:
        store = Path(scratch) / "store"
        asked: list[str] = []
        midnight, lagged = "20261224T000000Z", stamp(today - LAG)
        three = [artifact(3), artifact(2), artifact(1)]
        got = fetched(kind, midnight, store, hub(three, [], asked), 5.0, still, today)
        expect("every artifact since the mark is read, the oldest first, and the last hour is marked unread",
               got, Kept({(1, "get.json"): "1", (2, "get.json"): "2", (3, "get.json"): "3"}, [], lagged))
        (store / "9.zip").write_bytes(b"")
        asked.clear()
        got = fetched(kind, stamp(timed(hour(2))), store, hub(three, [], asked), 5.0, still, today)
        expect("one from before the mark is not read, one is fetched once, and one no longer wanted is dropped",
               ([one for one, _ in got.files], len(asked), sorted(path.name for path in store.iterdir())),
               ([2, 3], 1, ["2.zip", "3.zip"]))
        got = fetched(kind, midnight, Path(scratch) / "cut", hub(three, [], asked, "/2/zip"), 5.0, still, today)
        expect("a fetch with no answer ends the reading there: the mark stays below it, and it is said",
               ([one for one, _ in got.files], got.through, len(got.left), "artifact 2" in got.left[0]),
               ([1], stamp(timed(hour(1))), 1, True))

        # Red when a landing reads a number of artifacts and not up to the mark: what is beyond it is lost unsaid.
        many = [artifact(n, created_at=(today - dt.timedelta(minutes=300 - n)).strftime("%Y-%m-%dT%H:%M:%SZ"))
                for n in range(250, 0, -1)]
        asked.clear()
        got = fetched(kind, midnight, Path(scratch) / "many", hub(many, [], asked), 5.0, still, today)
        expect("the listing is read to its end", (len(got.files), sum("name=" in one for one in asked)), (250, 3))
        asked.clear()
        got = fetched(kind, made(many[119]), Path(scratch) / "many", hub(many, [], asked), 5.0, still, today)
        expect("and to the page that reaches the mark, no further",
               (len(got.files), sum("name=" in one for one in asked)), (120, 2))

        # What can be read no more.
        old = "20261101T000000Z"
        runs = [{"id": 71, "path": ".github/workflows/nightly.yml", "created_at": "2026-11-03T01:00:00Z"},
                {"id": 72, "path": ".github/workflows/other.yml@refs/heads/main", "created_at": "2026-11-03T02:00:00Z"}]
        how, why = refusal(lambda: fetched(kind, old, store, hub(three, runs, asked), 5.0, still, today))
        expect("a mark older than the days an artifact is kept is refused, by the runs no landing read",
               (how, "71 (nightly.yml" in why, "72" in why, kind.again in why, '"20261124T120000Z"' in why),
               ("Lost", True, False, True, True))
        got = fetched(kind, old, store, hub(three, runs[1:], asked), 5.0, still, today)
        expect("where no run of the kind ended in those days nothing was lost", (len(got.files), got.through), (3, lagged))
        for name, one, blob in (("one whose days ended", artifact(2, expired=True), b""),
                                ("one too large", artifact(2, size_in_bytes=kind.most_bytes + 1), b""),
                                ("one whose archive does not read", artifact(2), b"no")):
            how, why = refusal(lambda one=one, blob=blob: fetched(
                kind, midnight, Path(scratch) / "bad", hub([one], [], asked, blob=blob), 5.0, still, today))
            expect(f"{name} is lost, by its name and its run",
                   (how, "artifact 2 (receipts, run 102" in why, '"20261224T020001Z"' in why), ("Lost", True, True))
            expect(f"{name} is not kept in the store", list((Path(scratch) / "bad").iterdir()), [])
        expect("with no time left nothing is asked, which is no loss",
               refusal(lambda: fetched(kind, midnight, store, hub(three, [], asked), 0.0, still, today))[0], "Refused")
        expect("nor is no answer at all",
               refusal(lambda: fetched(kind, midnight, store, hub(three, [], asked, "name="), 5.0, still, today)),
               ("Refused", "no answer"))

    # The landing's derive, as bx.toml declares it.
    declared = read_decl_toml((ROOT / "bx.toml").read_text(encoding="utf-8"))
    action = (declared.get("actions") or {}).get(FILE_ACTION) or {}
    expect("the landing files the marks", FILE_ACTION in ((declared.get("land") or {}).get("derive") or []), True)
    expect("and only where a candidate carries one", (action.get("run"), action.get("when"), action.get("outputs")),
           (FILE_RUN, [f"{PENDING}/*.txt"], [READ, f"{PENDING}/*.txt"]))
    with tempfile.TemporaryDirectory(prefix="hosted-artifacts-") as scratch:
        root = Path(scratch)
        for name in (one for one in action.get("inputs") or [] if one.startswith("scripts/")):
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_bytes((ROOT / name).read_bytes())
        (root / PENDING).mkdir(parents=True)
        (root / READ).write_text('# Read.\n\n"receipts" = "20261224T000000Z"\n', encoding="utf-8")
        write_mark(root, kind, "20261224T000000Z", "20261224T060000Z", True)
        done = subprocess.run([sys.executable, *FILE_RUN.split()[1:]], cwd=root, capture_output=True, text=True, check=False)
        expect("and files them on its declared inputs alone",
               (done.returncode, (root / READ).read_text(encoding="utf-8").endswith('"20261224T060000Z"\n'),
                list((root / PENDING).iterdir())), (0, True, []))
    print(f"hosted-artifacts selftest: {ok} passed, {bad} failed")
    return 1 if bad else 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    if sys.argv[1:] == ["--file-pending"]:
        for line in file_pending(ROOT):
            print(f"hosted-artifacts: {line}")
        sys.exit(0)
    if sys.argv[1:] != ["--selftest"]:
        print("usage: hosted_artifacts.py --file-pending | --selftest", file=sys.stderr)
        sys.exit(2)
    sys.exit(selftest())
