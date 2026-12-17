#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- an instruction count a lane of main read below its row lowers the row at the
next landing, with no person in between.

    opcount_lowered.py --pend --base REV [FILE...]   put the receipts that lower a row of REV into the pending
                                                     directory: the files given, or with none the hosted runs'
    opcount_lowered.py --file-pending                file the pending receipts (the landing's derive alone)
    opcount_lowered.py --selftest

opcount_ratchet.py ("The rows that went down") says what a receipt is, when one lowers a row and what stands after it;
this is the road it takes, the one a test record takes (bx.toml, [actions.test-sets]):

1. A lane of main (scripts/opcount-ratchet.sh) leaves a receipt of each cell below its row, and the hosted job keeps
   it as the artifact ARTIFACT.
2. scripts/land.sh, for every landing that carries a round, runs --pend: the receipts of main's runs that lower a row
   of main's tip go into deploy/opcount-ratchet/pending/ and land in the commit of the round.
3. The queue's integrator runs --file-pending on the candidate: it writes deploy/opcount-ratchet/lowered.json and
   deletes the pending receipts.

A filing is a function of the candidate's tree, so it cannot ask the hosted runs itself (docs/design/red-lifecycle.md,
section 5, says what came of one that did), and a landing is the only thing that is sure to run often: no timer does.

## What --pend takes

The runs are read only when REV holds a row, from the newest LISTED artifacts of that name that a run of this
repository's main left. One is fetched once a clone (the directory STORE of its common git directory). A receipt counts
when it reads whole and the commit it was read at is an ancestor of REV: a lane run on a branch says nothing of main.
Of those only the ones that lower a cell are written, named by their commit and content, so a landing whose rows are
already lowered carries nothing. Two open items may carry one receipt: the second to land finds the row lowered, and its
filing deletes the receipt.

It holds no landing back. What cannot be read in HOSTED_SECS is said and the next landing reads it again. It prints the
files it wrote, one a line, and says the rest on stderr.

Nor does the filing: a pending receipt that does not read, one written before the form of a receipt changed for
instance, is named and deleted, since the run's artifact stands and a lane judges the cell again. Only a table that does
not read stops it, and then nothing is written.

Exit status: 0; 1 --file-pending where a table does not read; 2 a call that does not read, or of --pend a table.
"""

from __future__ import annotations

import argparse
import hashlib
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
from typing import Callable

sys.path.insert(0, str(Path(__file__).resolve().parent))

import opcount_ratchet as ratchet  # noqa: E402
from opcount_ratchet import EMPTY, LOWERED, Refused  # noqa: E402
from wz_config import read_decl_toml  # noqa: E402

PENDING = "deploy/opcount-ratchet/pending"
#: The landing's derive that files the receipts, its command, and what bx names the action it runs in (`BX_ACTION`).
FILE_ACTION = "opcount-file"
FILE_RUN = "python3 -I scripts/lib/opcount_lowered.py --file-pending"
#: The artifact the hosted job keeps its receipts as (.github/workflows/nightly.yml, pico-opcount).
ARTIFACT = "opcount-lowered"
#: The kept artifacts of a clone, in its common git directory.
STORE = "wz-opcount-lowered"
LISTED = 20
HOSTED_SECS = 20.0
#: What one artifact may hold: the receipts of a run are three files of a few kilobytes.
MOST_FILES, MOST_BYTES = 8, 1 << 20

Ask = Callable[[str, float], bytes]


# -- the hosted runs -----------------------------------------------------------------------------------------


def gh(path: str, secs: float) -> bytes:
    """What GitHub answers, or Refused with why not."""
    try:
        done = subprocess.run(["gh", "api", path], cwd=ratchet.ROOT, capture_output=True, check=False, timeout=secs)
    except (OSError, subprocess.TimeoutExpired) as why:
        raise Refused(f"gh api {path}: {why}") from why
    if done.returncode != 0:
        said = done.stderr.decode(errors="replace").strip().splitlines()
        raise Refused(f"gh api {path} ended {done.returncode}: {said[-1] if said else 'no words'}")
    return done.stdout


def of_main(listed: object) -> list[int]:
    """The artifacts of a listing that a run of this repository's main left and that are still kept, newest first. A
    fork's branch may be called main too, so the run's two repositories are held equal."""
    if not isinstance(listed, dict) or not isinstance(listed.get("artifacts"), list):
        raise Refused("the listing of the artifacts has none")
    out = []
    for one in listed["artifacts"]:
        run = one.get("workflow_run") if isinstance(one, dict) else None
        if not isinstance(run, dict) or not isinstance(one.get("id"), int) or one.get("expired") is not False \
                or one.get("name") != ARTIFACT or one.get("size_in_bytes", MOST_BYTES + 1) > MOST_BYTES:
            continue
        if run.get("head_branch") == "main" and run.get("repository_id") is not None \
                and run["repository_id"] == run.get("head_repository_id"):
            out.append(one["id"])
    return sorted(out, reverse=True)


def unpack(blob: bytes) -> dict[str, str]:
    """The receipts an artifact's archive holds, by name; nothing is written to disk."""
    try:
        with zipfile.ZipFile(io.BytesIO(blob)) as archive:
            inside = [one for one in archive.infolist() if one.filename.endswith(".json")]
            if len(inside) > MOST_FILES or sum(one.file_size for one in inside) > MOST_BYTES:
                raise Refused("it holds more than a run's receipts")
            return {one.filename: archive.read(one).decode("utf-8") for one in inside}
    except (zipfile.BadZipFile, UnicodeDecodeError, RuntimeError, NotImplementedError) as why:
        raise Refused(f"its archive does not read: {why}") from why


def hosted(ask: Ask, store: Path, secs: float, now: Callable[[], float]) -> tuple[dict[str, str], list[str]]:
    """The receipts main's runs kept, and what could not be read of them, the time left read off `now`."""
    end = now() + secs
    said: list[str] = []
    out: dict[str, str] = {}
    try:
        listed = json.loads(ask(f"repos/{{owner}}/{{repo}}/actions/artifacts?name={ARTIFACT}&per_page={LISTED}", secs))
        found = of_main(listed)
    except (Refused, ValueError) as why:
        return {}, [f"main's runs could not be read: {why}"]
    store.mkdir(parents=True, exist_ok=True)
    for held in store.iterdir():
        if held.name not in {f"{one}.zip" for one in found}:
            held.unlink(missing_ok=True)
    for one in found:
        kept = store / f"{one}.zip"
        try:
            if not kept.is_file():
                left = end - now()
                if left <= 0:
                    raise Refused(f"no time left of {secs:g} s")
                blob = ask(f"repos/{{owner}}/{{repo}}/actions/artifacts/{one}/zip", left)
                # Two landings of one clone may fetch it at once, and neither reads the other's half.
                with tempfile.NamedTemporaryFile(dir=store, delete=False) as half:
                    half.write(blob)
                os.replace(half.name, kept)
            out.update({f"run artifact {one}, {name}": text for name, text in unpack(kept.read_bytes()).items()})
        except (Refused, OSError) as why:
            said.append(f"artifact {one} is not read: {why}")
    return out, said


# -- pending and filing --------------------------------------------------------------------------------------


def readable(texts: dict[str, str]) -> tuple[dict[str, dict], list[str]]:
    """The receipts that read, and why each other does not."""
    out, faults = {}, []
    for name, text in sorted(texts.items()):
        one, found = ratchet.parse(text, lowered=True)
        if one is None:
            faults.append(f"{name}: {found[0]}")
        else:
            out[name] = one
    return out, faults


def pending_name(text: str, one: dict) -> str:
    commit = min(row["commit"] for row in one["cells"].values())
    return f"{commit[:12]}-{hashlib.sha256(text.encode()).hexdigest()[:12]}.json"


def pend(texts: dict[str, str], held: dict, on_main: Callable[[str], bool]) -> tuple[dict[str, str], list[str]]:
    """The receipts that lower a row of `held`, as the pending files to write, and what is said of the others."""
    receipts, said = readable(texts)
    for name, one in list(receipts.items()):
        stray = sorted({row["commit"][:10] for row in one["cells"].values() if not on_main(row["commit"])})
        if stray or not one["cells"]:
            said.append(f"{name}: " + (f"it was read at {', '.join(stray)}, which is not of main" if stray else "no row"))
            del receipts[name]
    chosen, left = ratchet.choose(held, receipts)
    return {pending_name(texts[name], receipts[name]): texts[name] for name in sorted(set(chosen.values()))}, said + left


def file_pending(root: Path) -> tuple[list[str], list[str]]:
    """Files the pending receipts of a tree: what it did, and the faults of its tables, with which nothing is written."""
    pending = sorted((root / PENDING).glob("*.json"))
    receipts, unread = readable({path.name: path.read_text(encoding="utf-8", errors="replace") for path in pending})
    out, faults = [], []
    for name, lowered in ((ratchet.TABLE, False), (LOWERED, True)):
        table, found = ratchet.parse((root / name).read_text(encoding="utf-8"), lowered)
        faults += [f"{name}: {fault}" for fault in found]
        out.append(table)
    if faults:
        return [], faults
    now, said = ratchet.fold(out[0], out[1], receipts)
    (root / LOWERED).write_text(ratchet.render(now, lowered=True), encoding="utf-8")
    for path in pending:
        path.unlink()
    return [f"{line}; it is deleted" for line in unread] + said, []


# -- modes ---------------------------------------------------------------------------------------------------


def say(line: str) -> None:
    print(f"opcount-lowered: {line}", file=sys.stderr)


def cmd_pend(base: str, files: list[Path]) -> int:
    commit = ratchet.git("rev-parse", "--verify", "--quiet", f"{base}^{{commit}}")
    if commit is None:
        raise Refused(f"{base} names no commit of this clone")
    own, lowered, found = ratchet.tables_at(commit.strip())
    if found:
        raise Refused(f"at {commit[:10]} {found[0]}")
    if own is None or not own["cells"]:
        return 0
    said: list[str] = []
    if files:
        texts = {str(path): path.read_text(encoding="utf-8") for path in files}
    else:
        common = ratchet.git("rev-parse", "--path-format=absolute", "--git-common-dir")
        if common is None:
            raise Refused("this clone's git directory is not known")
        texts, said = hosted(gh, Path(common.strip()) / STORE, HOSTED_SECS, time.monotonic)
    wrote, more = pend(texts, ratchet.standing(own, lowered),
                       lambda one: ratchet.git("merge-base", "--is-ancestor", one, commit.strip()) is not None)
    # Of the hosted runs most receipts were filed by an earlier landing, which is no news.
    for line in said + (more if files else []):
        say(line)
    for name, text in wrote.items():
        path = ratchet.ROOT / PENDING / name
        if path.exists():
            continue
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        print(f"{PENDING}/{name}", flush=True)
    return 0


def cmd_file() -> int:
    if os.environ.get("BX_ACTION") != FILE_ACTION:
        say(f"--file-pending is the landing's derive `{FILE_ACTION}` alone (bx.toml): a row goes down when the queue "
            "lands it, not when a command says so")
        return 2
    said, faults = file_pending(ratchet.ROOT)
    for line in said:
        print(f"opcount-lowered: {line}")
    for line in faults:
        say(f"FAIL {line}")
    return 1 if faults else 0


# -- selftest ------------------------------------------------------------------------------------------------


def selftest() -> int:
    ok = bad = 0

    def expect(name: str, got: object, want: object) -> None:
        nonlocal ok, bad
        if got == want:
            ok += 1
        else:
            bad += 1
            print(f"  opcount-lowered selftest FAIL: {name}: {got!r}, not {want!r}", file=sys.stderr)

    tool = {"valgrind": "3.22"}
    named = ratchet.digest(tool)

    def row(ir: float, commit: str, **more: object) -> dict:
        return {"ir": ir, "waits": 1.0, "commit": commit * 40, "date": "2026-12-13", "counts": "400 1200",
                "instrument": named, **more}

    def down(ir: float, commit: str, of: tuple[float, str] = (15164.0, "a")) -> str:
        return ratchet.render({"cells": {"get/op": row(ir, commit, of={"ir": of[0], "commit": of[1] * 40})},
                               "instruments": {named: tool}}, lowered=True)

    table = {"cells": {"get/op": row(15164.0, "a"), "put/op": row(2944.9, "a")}, "instruments": {named: tool}}

    # --pend.
    everywhere = lambda commit: True  # noqa: E731
    texts = {"one": down(14584.0, "b"), "two": down(14700.0, "c")}
    wrote, said = pend(texts, table, everywhere)
    expect("the receipt that lowers a row the most is pended, and no other", list(wrote.values()), [texts["one"]])
    expect("under its commit and its content", list(wrote)[0].startswith("b" * 12 + "-"), True)
    wrote, said = pend(texts, table, lambda commit: commit != "b" * 40)
    expect("one read at a commit that is not main's is not", (list(wrote.values()), "not of main" in said[0]),
           ([texts["two"]], True))
    filed, _ = ratchet.fold(table, EMPTY, {"one": ratchet.parse(texts["one"], lowered=True)[0]})
    expect("a row lowered already takes none", pend(texts, ratchet.standing(table, filed), everywhere)[0], {})
    expect("nor does a receipt that does not read", pend({"x": "{}"}, table, everywhere)[0], {})
    expect("nor one of no cell", pend({"x": ratchet.render(EMPTY, lowered=True)}, table, everywhere)[0], {})

    # --file-pending.
    with tempfile.TemporaryDirectory(prefix="opcount-lowered-") as scratch:
        root = Path(scratch)
        (root / PENDING).mkdir(parents=True)
        (root / ratchet.TABLE).write_text(ratchet.render(table), encoding="utf-8")
        (root / LOWERED).write_text(ratchet.render(EMPTY, lowered=True), encoding="utf-8")

        def carry(*several: str) -> None:
            for n, text in enumerate(several):
                (root / PENDING / f"{n}.json").write_text(text, encoding="utf-8")

        def rows_now() -> dict:
            return ratchet.parse((root / LOWERED).read_text(encoding="utf-8"), lowered=True)[0]["cells"]

        carry(texts["one"], texts["two"])
        said, faults = file_pending(root)
        expect("the filing writes the lowest and takes every receipt", (
            rows_now()["get/op"]["ir"], faults, list((root / PENDING).iterdir())), (14584.0, [], []))
        held = (root / LOWERED).read_text(encoding="utf-8")
        carry(texts["two"])
        file_pending(root)
        expect("a receipt an earlier landing overtook is taken and changes nothing",
               ((root / LOWERED).read_text(encoding="utf-8"), list((root / PENDING).iterdir())), (held, []))
        carry(down(14000.0, "d", (14584.0, "b")), "not a receipt")
        said, faults = file_pending(root)
        expect("one that does not read is named and deleted, and the other is filed", (
            len(said), faults, rows_now()["get/op"]["ir"], list((root / PENDING).iterdir())), (2, [], 14000.0, []))
        carry(down(13000.0, "e", (14000.0, "d")))
        held = (root / LOWERED).read_text(encoding="utf-8")
        (root / LOWERED).write_text(held + " ", encoding="utf-8")
        said, faults = file_pending(root)
        expect("a table that does not read files nothing", (len(faults), (root / LOWERED).read_text(encoding="utf-8"),
               len(list((root / PENDING).iterdir()))), (1, held + " ", 1))
        (root / LOWERED).write_text(held, encoding="utf-8")
        raised = {**table, "cells": {**table["cells"], "get/op": row(15500.0, "e")}}
        (root / ratchet.TABLE).write_text(ratchet.render(raised), encoding="utf-8")
        file_pending(root)
        expect("a raise takes its lowered row off the file, and a receipt from before it does not come back", rows_now(), {})

    # The landing's derive, as bx.toml declares it, in a copy that holds only its declared inputs.
    declared = read_decl_toml((ratchet.ROOT / "bx.toml").read_text(encoding="utf-8"))
    action = (declared.get("actions") or {}).get(FILE_ACTION) or {}
    expect("the landing files the receipts", FILE_ACTION in ((declared.get("land") or {}).get("derive") or []), True)
    expect("and only where a candidate carries one", (action.get("run"), action.get("when"), action.get("outputs")),
           (FILE_RUN, [f"{PENDING}/*.json"], [LOWERED, f"{PENDING}/*.json"]))
    with tempfile.TemporaryDirectory(prefix="opcount-lowered-") as scratch:
        root = Path(scratch)
        for path in (path for pattern in action.get("inputs") or [] for path in ratchet.ROOT.glob(pattern)):
            if not path.is_file():
                continue
            into = root / path.relative_to(ratchet.ROOT)
            into.parent.mkdir(parents=True, exist_ok=True)
            into.write_bytes(path.read_bytes())
        (root / PENDING).mkdir(parents=True, exist_ok=True)
        for name, text in ((ratchet.TABLE, ratchet.render(table)), (LOWERED, ratchet.render(EMPTY, lowered=True)),
                           (f"{PENDING}/one.json", texts["one"])):
            (root / name).write_text(text, encoding="utf-8")
        env = {key: value for key, value in os.environ.items() if key != "BX_ACTION"}

        def filing(**more: str) -> tuple[int, bool, bool]:
            done = subprocess.run([sys.executable, *FILE_RUN.split()[1:]], cwd=root, env={**env, **more},
                                  capture_output=True, text=True, check=False)
            if done.returncode not in (0, 2):
                print(done.stderr, file=sys.stderr)
            return (done.returncode, (root / PENDING / "one.json").exists(),
                    "14584" in (root / LOWERED).read_text(encoding="utf-8"))

        expect("run by hand it files nothing", filing(), (2, True, False))
        expect("the derive files the receipt on its declared inputs alone", filing(BX_ACTION=FILE_ACTION),
               (0, False, True))

    # The hosted runs.
    def artifact(number: int, **change: object) -> dict:
        run = {"head_branch": "main", "repository_id": 1, "head_repository_id": 1}
        run.update({key: change.pop(key) for key in list(change) if key in run})
        return {"id": number, "name": ARTIFACT, "expired": False, "size_in_bytes": 900, "workflow_run": run, **change}

    expect("main's kept artifacts are read, the newest first",
           of_main({"artifacts": [artifact(1), artifact(3), artifact(2, expired=True), artifact(4, head_branch="work"),
                                  artifact(5, head_repository_id=2), artifact(6, size_in_bytes=MOST_BYTES + 1),
                                  artifact(7, name="other")]}), [3, 1])

    def archive(files: dict[str, str]) -> bytes:
        out = io.BytesIO()
        with zipfile.ZipFile(out, "w") as into:
            for name, text in files.items():
                into.writestr(name, text)
        return out.getvalue()

    expect("an archive's receipts", unpack(archive({"get.json": "{}", "notes.txt": "x"})), {"get.json": "{}"})
    for name, blob in (("no archive", b"no"), ("too many files", archive({f"{n}.json": "" for n in range(9)})),
                       ("too large a file", archive({"a.json": " " * (MOST_BYTES + 1)}))):
        try:
            unpack(blob)
            expect(f"{name} is refused", "read", "refused")
        except Refused:
            expect(f"{name} is refused", "refused", "refused")
    def still() -> float:
        return 0.0

    with tempfile.TemporaryDirectory(prefix="opcount-lowered-") as scratch:
        store = Path(scratch) / "store"
        asked: list[str] = []

        def answer(path: str, secs: float) -> bytes:
            asked.append(path.rpartition("artifacts")[2])
            if "name=" in path:
                return json.dumps({"artifacts": [artifact(1), artifact(2)]}).encode()
            if "/2/" in path:
                raise Refused("gone")
            return archive({"get.json": texts["one"]})

        got, said = hosted(answer, store, 5.0, still)
        expect("what can be read is, and the rest is said", (list(got.values()), len(said)), ([texts["one"]], 1))
        (store / "9.zip").write_bytes(b"")
        asked.clear()
        hosted(answer, store, 5.0, still)
        expect("an artifact is fetched once, and one no longer listed is dropped",
               (asked[1:], sorted(path.name for path in store.iterdir())), (["/2/zip"], ["1.zip"]))
        asked.clear()
        got, said = hosted(answer, Path(scratch) / "late", 0.0, still)
        expect("with no time left nothing is fetched", (got, len(said), len(asked)), ({}, 2, 1))

    def offline(path: str, secs: float) -> bytes:
        raise Refused("no network")

    expect("with no answer at all it says so and holds nothing", hosted(offline, Path("/nonexistent"), 5.0, still),
           ({}, ["main's runs could not be read: no network"]))
    workflow = (ratchet.ROOT / ".github/workflows/nightly.yml").read_text(encoding="utf-8")
    expect("the hosted job keeps the receipts under the name asked for",
           len(re.findall(rf"^ +name: {ARTIFACT}\n +path: target/opcount-ratchet/lowered/\n", workflow, re.M)), 1)
    print(f"opcount-lowered selftest: {ok} passed, {bad} failed")
    return 1 if bad else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--pend", action="store_true")
    mode.add_argument("--file-pending", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    parser.add_argument("--base", default="", metavar="REV")
    parser.add_argument("files", nargs="*", type=Path, metavar="FILE")
    args = parser.parse_args(argv)
    if bool(args.base) != args.pend or (args.files and not args.pend):
        parser.error("--pend takes --base REV and the receipts, and no other mode takes them")
    if args.selftest:
        return selftest()
    try:
        return cmd_pend(args.base, args.files) if args.pend else cmd_file()
    except (Refused, OSError, UnicodeDecodeError) as why:
        say(f"refused: {why}")
        return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
