#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a derive action's `outputs` are what its code writes.

THE DEFECT THIS CLOSES. The landing queue's integrator merges an item onto main, and where the
merge leaves a path unmerged that one of the `[land] derive` actions of bx.toml names among its
`outputs`, it takes main's side of the path and derives it again (bx RFC 0024, 4.5a): a conflict
confined to what the derive writes is not the item's. `file-round` declared `scripts/lib/**`
because its filing writes the round into the gate headers, so a conflict on any file under
scripts/lib (a row table, a module of a subdirectory, a gate the filing never touches) was read
as the derive's to settle, main's side was kept and the item's put aside, and only the queue's
comparison of the two sides' derived trees (4.5b) stood between that and a landing without the
item's change. `docs/.atomic/**`, `docs/abi/**` and `deploy/test-sets/**` were wider than their
actions in the same way. The `outputs` of an action are a claim about its code, and nothing held
the claim to the code.

WHAT EACH ACTION WRITES, read here from the code that writes it and never typed a second time:

  bash scripts/file-round.sh
      the store `append-round.sh` appends to through mnemosyne-cli (atomic_ledger.STORE) and the
      ledger segments mnemosyne seals beside it (SEGMENT); the descriptors it files and deletes
      (its `pending_dir`, `*.toml`); and, through `gate_provenance_lint.py --fill`, every gate
      whose header waits for the round (gate_provenance_lint.LIB, one pattern for each of its
      GATE_SUFFIXES).
  bash scripts/abi-file.sh, which runs `abi_register.py file`
      the pending records it files and deletes (abi_register.PENDING), each family's register,
      the files generated from it (abi_register.generated), the pico baselines
      `capi_abi_baseline_gate.py --write` writes (baseline_path), and every file of a family's
      token directories with one of abi_register.TOKEN_SUFFIXES, where the token becomes the
      revision.
  python3 -I scripts/lib/test_sets.py --file-pending <dir>
      each layer's record and its timing rows (test_sets.RECORD_DIR, test_sets.TIMES_DIR) and
      the pending files it folds in and deletes (<dir>, its GONE_DIR and its times).

--check reads `[land] derive` and each action it names and holds the action's `outputs` EQUAL, as
a set of patterns, to what its code writes. A written path no pattern names is a finding (bx
refuses a run that writes outside its outputs, so the queue would return every item that files
one). A pattern the code does not write is a finding, so a pattern wider than the code
(`scripts/lib/**` where the filing writes `scripts/lib/*.py`) is refused by name. An action whose `run`
this file has no reader for is a finding: its outputs would be a claim nobody holds. The
segments the tree's store lists are held to SEGMENT, since mnemosyne and not this repository
names them.

What the declaration cannot narrow further: the gate headers and the C ABIs' token files are a
population and not a list. The filing writes into whichever gate holds the placeholder and
whichever source holds the token, so the action may write any of them, and bx refuses a write
its outputs do not cover. A conflict on such a file is still settled with main's side and the
4.5b comparison. Every other path under scripts/lib, docs/.atomic, docs/abi and deploy/test-sets
is out of that rule: a conflict there is the item's.

  python3 scripts/lib/derive_outputs_gate.py --check
  python3 scripts/lib/derive_outputs_gate.py --selftest
"""

from __future__ import annotations

import re
import sys
from pathlib import Path
from typing import Callable

sys.path.insert(0, str(Path(__file__).resolve().parent))
import abi_register  # noqa: E402
import atomic_ledger  # noqa: E402
import capi_abi_baseline_gate  # noqa: E402
import gate_provenance_lint  # noqa: E402
import test_sets  # noqa: E402
from wz_config import read_decl_toml  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
BX_TOML = Path("bx.toml")

#: The ledger segments mnemosyne seals the store's entries into, relative to the store's directory
#: (atomic_ledger's docstring): a filing that seals one writes it there.
SEGMENT = "ledger/segment-*.json"

FILE_ROUND_RUN = "bash scripts/file-round.sh"
ABI_FILE_RUN = "bash scripts/abi-file.sh"
TEST_SETS_RUN = re.compile(r"python3 -I scripts/lib/test_sets\.py --file-pending (\S+)")

Read = Callable[[Path], str]


class Unreadable(Exception):
    """What an action writes cannot be read from its code; the message says where it stopped."""


def rel(path: Path) -> str:
    """'path' from the repository's root, as a pattern names it."""
    return (path.relative_to(ROOT) if path.is_absolute() else path).as_posix()


# The patterns, as bx reads them (bx_agent::glob): a component is a literal, has `*` (any run of
# characters but `/`) or `?` (one character), or is `**` (any number of whole components,
# none included); a pattern covers a path it matches or a path under one it matches.

def problem(pattern: str) -> str | None:
    """Why 'pattern' is not a pattern bx takes, or None."""
    if not pattern or pattern.startswith("/") or any(c in pattern for c in "\n\\[]{}"):
        return "is empty, absolute or holds a character a pattern does not"
    for c in pattern.split("/"):
        if c in ("", ".", ".."):
            return "has an empty, `.` or `..` component"
        if "**" in c and c != "**":
            return f"has `{c}`: `**` stands for whole components and is written alone"
    return None


def _component(pattern: str) -> re.Pattern[str]:
    return re.compile("".join("[^/]*" if c == "*" else "[^/]" if c == "?" else re.escape(c) for c in pattern))


def _matches(pattern: list[str], path: list[str]) -> bool:
    if not pattern:
        return not path
    head, rest = pattern[0], pattern[1:]
    if head == "**":
        return any(_matches(rest, path[n:]) for n in range(len(path) + 1))
    return bool(path) and bool(_component(head).fullmatch(path[0])) and _matches(rest, path[1:])


def covers(pattern: str, path: str) -> bool:
    """Whether 'pattern' covers the concrete 'path': matches it or a directory above it."""
    parts, comps = pattern.split("/"), path.split("/")
    return any(_matches(parts, comps[:n]) for n in range(1, len(comps) + 1))


def is_wild(pattern: str) -> bool:
    return "*" in pattern or "?" in pattern


def minimal(patterns: list[str]) -> list[str]:
    """'patterns' without repeats and without a literal path another of them covers."""
    unique = sorted(set(patterns))
    return [p for p in unique if is_wild(p) or not any(q != p and covers(q, p) for q in unique)]


# What each action's code writes.

def file_round_writes(script: str) -> list[str]:
    """What scripts/file-round.sh, whose text is 'script', writes."""
    out: list[str] = []
    m = re.search(r'^pending_dir="([^"$]+)"$', script, re.M)
    if m is None or '"$pending_dir"/*.toml' not in script or 'rm -- "$descriptor"' not in script:
        raise Unreadable("scripts/file-round.sh: its `pending_dir`, the descriptors it takes there "
                         '(`"$pending_dir"/*.toml`) or their deletion cannot be read')
    out.append(f"{m.group(1)}/*.toml")
    if "scripts/append-round.sh" in script:
        out += [atomic_ledger.STORE.as_posix(), (atomic_ledger.STORE.parent / SEGMENT).as_posix()]
    if re.search(r'gate_provenance_lint\.py"?\s+--fill\b', script):
        lib = gate_provenance_lint.LIB.as_posix()
        out += [f"{lib}/*{suffix}" for suffix in gate_provenance_lint.GATE_SUFFIXES]
    return minimal(out)


def abi_file_writes(script: str, read: Read) -> list[str]:
    """What scripts/abi-file.sh, whose text is 'script', writes, the registers read with 'read'."""
    if not re.search(r"scripts/lib/abi_register\.py file$", script, re.M):
        raise Unreadable("scripts/abi-file.sh: runs no `abi_register.py file`, so what it writes cannot "
                         "be read")
    out = [f"{abi_register.PENDING.as_posix()}/*.toml"]
    for family in abi_register.FAMILIES:
        out.append(family.register.as_posix())
        try:
            register = abi_register.read_register(read(family.register), family)
        except (OSError, abi_register.Refusal) as err:
            raise Unreadable(f"{family.register}: {err}") from err
        out += [path.as_posix() for path in abi_register.generated(register, family)]
        if family.baselines is not None:
            if rel(capi_abi_baseline_gate.BASELINES) != family.baselines.as_posix():
                raise Unreadable(f"{family.name}: its baselines are {family.baselines}, and "
                                 f"capi_abi_baseline_gate.py writes {rel(capi_abi_baseline_gate.BASELINES)}")
            out.append(rel(capi_abi_baseline_gate.baseline_path("*", "*")))
        out += [f"{directory.as_posix()}/**/*{suffix}" for directory in family.token_dirs
                for suffix in abi_register.TOKEN_SUFFIXES]
    return minimal(out)


def test_sets_writes(run: str) -> list[str]:
    """What the test-sets action, whose command is 'run', writes."""
    m = TEST_SETS_RUN.fullmatch(run.strip())
    if m is None:
        raise Unreadable(f"{run!r} is not `python3 -I scripts/lib/test_sets.py --file-pending <dir>`")
    pending = m.group(1).rstrip("/")
    return minimal([f"{rel(test_sets.RECORD_DIR)}/*.txt", f"{rel(test_sets.TIMES_DIR)}/*.txt",
                    f"{pending}/*.txt", f"{pending}/{test_sets.GONE_DIR}/*.txt",
                    f"{pending}/{test_sets.TIMES_DIR.name}/*.txt"])


def writes_of(run: str, read: Read) -> list[str]:
    """What the action whose command is 'run' writes, its scripts read with 'read'."""
    if run.strip() == FILE_ROUND_RUN:
        return file_round_writes(read(Path("scripts/file-round.sh")))
    if run.strip() == ABI_FILE_RUN:
        return abi_file_writes(read(Path("scripts/abi-file.sh")), read)
    if TEST_SETS_RUN.fullmatch(run.strip()):
        return test_sets_writes(run)
    raise Unreadable(f"no reader of what {run!r} writes: add one here, so its outputs are held to it")


def check(bx_text: str, read: Read, segments: list[str]) -> list[str]:
    """The findings of a bx.toml text, the scripts and registers read with 'read'; 'segments' are
    the ledger segments the store lists, from the repository's root."""
    try:
        decl = read_decl_toml(bx_text)
    except ValueError as err:
        return [f"bx.toml cannot be read: {err}"]
    derive = (decl.get("land") or {}).get("derive") or []
    if not derive:
        return ["bx.toml: [land] derives nothing, so there are no outputs to hold to any code"]
    actions = decl.get("actions") or {}
    findings: list[str] = []
    for name in derive:
        action = actions.get(name)
        if action is None:
            findings.append(f"[land] derive names {name}, and there is no [actions.{name}]")
            continue
        declared = action.get("outputs") or []
        try:
            want = writes_of(str(action.get("run") or ""), read)
        except Unreadable as err:
            findings.append(f"[actions.{name}]: {err}")
            continue
        for pattern in declared:
            why = problem(pattern)
            if why:
                findings.append(f"[actions.{name}] outputs: {pattern!r} {why}")
        for pattern in sorted(set(want) - set(declared)):
            findings.append(f"[actions.{name}] outputs: its code writes {pattern!r} and no output names it")
        for pattern in sorted(set(declared) - set(want)):
            findings.append(f"[actions.{name}] outputs: {pattern!r} is not a pattern its code writes; a "
                            "conflict on a path it covers would be settled with main's side")
        if action.get("run", "").strip() == FILE_ROUND_RUN:
            pattern = (atomic_ledger.STORE.parent / SEGMENT).as_posix()
            findings += [f"{seg}: a ledger segment the store lists and {pattern!r} does not cover"
                         for seg in segments if not covers(pattern, seg)]
    return findings


def tree_read(root: Path) -> Read:
    def read(path: Path) -> str:
        return (root / path).read_text(encoding="utf-8")
    return read


def run_check(root: Path) -> int:
    try:
        bx_text = (root / BX_TOML).read_text(encoding="utf-8")
        segments = [rel(p) for p in atomic_ledger.store_files(root)[1:]]
    except (OSError, ValueError, atomic_ledger.LedgerRefused) as err:
        print(f"derive-outputs: FAIL its input cannot be read: {err}", file=sys.stderr)
        return 1
    findings = check(bx_text, tree_read(root), segments)
    if findings:
        print("derive-outputs: FAIL", file=sys.stderr)
        for f in findings:
            print(f"  - {f}", file=sys.stderr)
        return 1
    derive = (read_decl_toml(bx_text).get("land") or {}).get("derive") or []
    print(f"derive-outputs: the outputs of {len(derive)} derive action(s) ({', '.join(derive)}) are "
          "what their code writes")
    return 0


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + repr(detail)}")
        if not ok:
            failures.append(name)

    script = ('pending_dir="docs/rounds/pending"\nfiles=("$pending_dir"/*.toml)\n'
              'bash scripts/append-round.sh --entry-id x\nrm -- "$descriptor"\n'
              'python3 -I "$repo_root/scripts/lib/gate_provenance_lint.py" --fill "$first_round"\n')
    written = file_round_writes(script)
    store = atomic_ledger.STORE.as_posix()
    expect("the filing writes the store, its segments, the descriptors and the gates",
           written == sorted([store, "docs/.atomic/ledger/segment-*.json", "docs/rounds/pending/*.toml",
                              "scripts/lib/*.py", "scripts/lib/*.sh"]), written)
    # Red if a script that no longer fills the gates still claims them.
    unfilled = file_round_writes(script.replace("--fill", "--check"))
    expect("a filing that fills no gate writes no gate", not any(p.startswith("scripts/lib/") for p in unfilled),
           unfilled)
    try:
        file_round_writes("echo nothing\n")
        expect("a script whose descriptors cannot be read is refused", False)
    except Unreadable:
        expect("a script whose descriptors cannot be read is refused", True)

    files = {Path("scripts/file-round.sh"): script}

    def read(path: Path) -> str:
        if path not in files:
            raise OSError(f"{path}: not in the fixture")
        return files[path]

    def bx(outputs: list[str], run: str = FILE_ROUND_RUN, derive: str = "file-round") -> str:
        listed = ", ".join(f'"{p}"' for p in outputs)
        return (f'[actions.file-round]\nrun = "{run}"\noutputs = [{listed}]\n\n'
                f'[land]\nderive = ["{derive}"]\n')

    exact = sorted(written)
    expect("outputs equal to what the code writes pass", check(bx(exact), read, []) == [],
           check(bx(exact), read, []))
    # Red if a broad pattern the code does not write passes because it covers what it does.
    broad = check(bx([store, "docs/.atomic/ledger/segment-*.json", "docs/rounds/pending/*.toml",
                      "scripts/lib/**"]), read, [])
    expect("a pattern wider than the code is named, and so is each pattern it stood for",
           any("'scripts/lib/**' is not a pattern its code writes" in f for f in broad)
           and any("writes 'scripts/lib/*.py' and no output names it" in f for f in broad)
           and any("writes 'scripts/lib/*.sh' and no output names it" in f for f in broad), broad)
    # Red if a path the code writes and no output names passes.
    short = check(bx([p for p in exact if p != "scripts/lib/*.sh"]), read, [])
    expect("a written path no output names is named",
           len(short) == 1 and "writes 'scripts/lib/*.sh'" in short[0], short)
    expect("today's wide declaration is refused by each of its wide patterns",
           len([f for f in check(bx(["docs/.atomic/**", "docs/rounds/pending/**", "scripts/lib/**"]), read, [])
                if "is not a pattern its code writes" in f]) == 3)
    unknown = check(bx(exact, run="bash scripts/other.sh"), read, [])
    expect("an action with no reader of what it writes is a finding",
           len(unknown) == 1 and "no reader" in unknown[0], unknown)
    expect("a derive naming no action is a finding",
           any("no [actions.gone]" in f for f in check(bx(exact, derive="gone"), read, [])))
    expect("a bx.toml that derives nothing is a finding",
           check('[land]\nref = "main"\n', read, []) != [])
    stray = check(bx(exact), read, ["docs/.atomic/ledger/segment-0001.json", "docs/.atomic/other.json"])
    expect("a store segment outside the segment pattern is named",
           len(stray) == 1 and stray[0].startswith("docs/.atomic/other.json"), stray)
    expect("a pattern bx would refuse is named",
           any("stands for whole components" in f
               for f in check(bx(exact + ["scripts/lib/x**"]), read, [])))

    # The pattern reader, as bx reads one.
    expect("`*` stays in one component", covers("scripts/lib/*.py", "scripts/lib/a.py")
           and not covers("scripts/lib/*.py", "scripts/lib/sub/a.py"))
    expect("`**` takes any number of components, none included",
           covers("a/**/*.h", "a/b.h") and covers("a/**/*.h", "a/x/y/b.h") and not covers("a/**/*.h", "a/b.rs"))
    expect("a pattern covers what is under a path it matches", covers("docs/abi", "docs/abi/x/y.toml"))
    expect("a literal another pattern covers is left out",
           minimal(["d/*.json", "d/r.toml", "d/a.json"]) == ["d/*.json", "d/r.toml"])

    run = "python3 -I scripts/lib/test_sets.py --file-pending deploy/test-sets/pending"
    expect("the test records' filing writes the records, their timings and the pending files",
           test_sets_writes(run) == sorted(["deploy/test-sets/*.txt", "deploy/test-sets/times/*.txt",
                                            "deploy/test-sets/pending/*.txt",
                                            "deploy/test-sets/pending/gone/*.txt",
                                            "deploy/test-sets/pending/times/*.txt"]), test_sets_writes(run))
    abi = abi_file_writes("scripts/lib/abi_register.py file\n", tree_read(ROOT))
    expect("the ABI filing writes the records, the registers, the baselines and the token files",
           {"docs/abi/pending/*.toml", "docs/abi/capi-c/register.toml", "docs/abi/capi-pico/register.toml",
            "docs/abi/capi-pico/*--*.json", "crates/wz-capi-pico/src/**/*.rs",
            "crates/wz-capi-c/include/**/*.h"} <= set(abi), abi)
    # Red if a generated file outside the token directories is left out instead of named.
    expect("each generated file is named or covered by a token pattern",
           all(any(covers(p, path.as_posix()) for p in abi)
               for family in abi_register.FAMILIES
               for path in abi_register.generated(abi_register.read_register(
                   tree_read(ROOT)(family.register), family), family)), abi)

    print(f"derive-outputs selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main() -> int:
    argv = sys.argv[1:]
    if argv == ["--selftest"]:
        return selftest()
    if argv in ([], ["--check"]):
        return run_check(ROOT)
    print("usage: derive_outputs_gate.py [--check | --selftest]", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
