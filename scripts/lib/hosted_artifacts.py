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

`kept_by_main` reads the newest `LISTED` artifacts of a kind's name that a run of this repository's main left, each once a
clone (the kind's directory of the common git directory). It holds no landing back: what cannot be read in the seconds
given is said, and the next landing reads it again.

    hosted_artifacts.py --selftest
"""

from __future__ import annotations

import io
import json
import os
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path
from typing import Callable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

ROOT = Path(__file__).resolve().parents[2]
LISTED = 20
SECS = 20.0

Ask = Callable[[str, float], bytes]


class Kind(NamedTuple):
    """An artifact a hosted job keeps: its name, the files of it that are read, and the most it may hold."""

    name: str
    suffix: str
    most_files: int
    most_bytes: int


class Refused(Exception):
    """Something of the hosted runs that does not read, and why."""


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


def of_main(listed: object, kind: Kind) -> list[int]:
    """The artifacts of a listing that a run of this repository's main left and that are still kept, newest first. A
    fork's branch may be called main too, so the run's two repositories are held equal."""
    if not isinstance(listed, dict) or not isinstance(listed.get("artifacts"), list):
        raise Refused("the listing of the artifacts has none")
    out = []
    for one in listed["artifacts"]:
        run = one.get("workflow_run") if isinstance(one, dict) else None
        if not isinstance(run, dict) or not isinstance(one.get("id"), int) or one.get("expired") is not False \
                or one.get("name") != kind.name or one.get("size_in_bytes", kind.most_bytes + 1) > kind.most_bytes:
            continue
        if run.get("head_branch") == "main" and run.get("repository_id") is not None \
                and run["repository_id"] == run.get("head_repository_id"):
            out.append(one["id"])
    return sorted(out, reverse=True)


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


def kept_by_main(kind: Kind) -> tuple[dict[tuple[int, str], str], list[str]]:
    """`fetched` from GitHub into this clone's store, in `SECS`."""
    return fetched(kind, store_of(kind), gh, SECS, time.monotonic)


def fetched(kind: Kind, store: Path, ask: Ask, secs: float, now: Callable[[], float],
            ) -> tuple[dict[tuple[int, str], str], list[str]]:
    """The files main's runs kept, by artifact and name, the newest artifact first, and what could not be read of
    them, the time left read off `now`."""
    end = now() + secs
    said: list[str] = []
    out: dict[tuple[int, str], str] = {}
    try:
        listed = json.loads(ask(f"repos/{{owner}}/{{repo}}/actions/artifacts?name={kind.name}&per_page={LISTED}", secs))
        found = of_main(listed, kind)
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
            out.update({(one, name): text for name, text in unpack(kept.read_bytes(), kind).items()})
        except (Refused, OSError) as why:
            said.append(f"artifact {one} is not read: {why}")
    return out, said


def selftest() -> int:
    ok = bad = 0

    def expect(name: str, got: object, want: object) -> None:
        nonlocal ok, bad
        if got == want:
            ok += 1
        else:
            bad += 1
            print(f"  hosted-artifacts selftest FAIL: {name}: {got!r}, not {want!r}", file=sys.stderr)

    kind = Kind("receipts", ".json", 8, 1 << 20)

    def artifact(number: int, **change: object) -> dict:
        run = {"head_branch": "main", "repository_id": 1, "head_repository_id": 1}
        run.update({key: change.pop(key) for key in list(change) if key in run})
        return {"id": number, "name": kind.name, "expired": False, "size_in_bytes": 900, "workflow_run": run, **change}

    expect("main's kept artifacts are read, the newest first",
           of_main({"artifacts": [artifact(1), artifact(3), artifact(2, expired=True), artifact(4, head_branch="work"),
                                  artifact(5, head_repository_id=2), artifact(6, size_in_bytes=kind.most_bytes + 1),
                                  artifact(7, name="other")]}, kind), [3, 1])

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

    with tempfile.TemporaryDirectory(prefix="hosted-artifacts-") as scratch:
        store = Path(scratch) / "store"
        asked: list[str] = []

        def answer(path: str, secs: float) -> bytes:
            asked.append(path.rpartition("artifacts")[2])
            if "name=" in path:
                return json.dumps({"artifacts": [artifact(1), artifact(2)]}).encode()
            if "/2/" in path:
                raise Refused("gone")
            return archive({"get.json": "one"})

        got, said = fetched(kind, store, answer, 5.0, still)
        expect("what can be read is, and the rest is said", (got, len(said)), ({(1, "get.json"): "one"}, 1))
        (store / "9.zip").write_bytes(b"")
        asked.clear()
        fetched(kind, store, answer, 5.0, still)
        expect("an artifact is fetched once, and one no longer listed is dropped",
               (asked[1:], sorted(path.name for path in store.iterdir())), (["/2/zip"], ["1.zip"]))
        asked.clear()
        got, said = fetched(kind, Path(scratch) / "late", answer, 0.0, still)
        expect("with no time left nothing is fetched", (got, len(said), len(asked)), ({}, 2, 1))

    def offline(path: str, secs: float) -> bytes:
        raise Refused("no network")

    expect("with no answer at all it says so and holds nothing",
           fetched(kind, Path("/nonexistent"), offline, 5.0, still),
           ({}, ["main's runs could not be read: no network"]))
    print(f"hosted-artifacts selftest: {ok} passed, {bad} failed")
    return 1 if bad else 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    if sys.argv[1:] != ["--selftest"]:
        print("usage: hosted_artifacts.py --selftest", file=sys.stderr)
        sys.exit(2)
    sys.exit(selftest())
