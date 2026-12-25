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
      the store `round_descriptor.py append --first` has `append-round.sh` append to through
      mnemosyne-cli (atomic_ledger.STORE) and the
      ledger segments mnemosyne seals beside it (SEGMENT); the descriptors it files and deletes
      (its `pending_dir`, `*.toml`); and, through `gate_provenance_lint.py --fill`, the table of
      the round each gate's landing filed (gate_provenance_lint.LANDINGS).
  bash scripts/abi-file.sh, which runs `abi_register.py file`
      the pending records it files and deletes (abi_register.PENDING), each family's register,
      the files generated from it (abi_register.generated) and the pico baselines
      `capi_abi_baseline_gate.py --write` writes (baseline_path). It writes no source: a note's
      token names its record, and the revision is written into a package copy alone
      (capi_headers.py).
  python3 -I scripts/lib/test_sets.py --file-pending <dir>
      each layer's record and its timing rows (test_sets.RECORD_DIR, test_sets.TIMES_DIR), the
      census's count of jobs those timings derive (test_sets.SHARDS_DIR) and the pending files it
      folds in and deletes (<dir>, its GONE_DIR and its times).
  python3 -I scripts/lib/size_register_gate.py --file-landed
      the rows of the size steps that landed (size_register_gate.LANDED), whole, and the pending
      records it files and deletes (size_register_gate.PENDING, `*.toml`).
  python3 -I scripts/lib/opcount_lowered.py --file-pending
      the instruction counts a lane read below their rows (opcount_ratchet.LOWERED), whole, and the
      pending receipts it files and deletes (opcount_lowered.PENDING, `*.json`).
  python3 -I scripts/lib/held_counts.py --file-pending
      the counts the landing may raise (held_counts.TABLE), whole, and the pending rows it files and
      deletes (held_counts.PENDING, `*.toml`).
  python3 -I scripts/lib/hosted_artifacts.py --file-pending
      up to when main's hosted runs were read (hosted_artifacts.READ), whole, and the marks it
      files and deletes (hosted_artifacts.PENDING, `*.txt`).
  python3 -I scripts/lib/size_register_gate.py --write-view
      the size register's view (size_register_gate.VIEW), whole: the register rendered, which
      no item commits.
  python3 -I scripts/lib/crossimpl_links.py --file
      the record of the foreign witnesses (crossimpl_links.RECORD), in place: it adds the rows the
      tests give and an item takes out those of a test it retires.
  python3 -I scripts/lib/cargo_locks.py --write [LOCK ...] [--but LOCK ...]
      each lock that a manifest outside its workspace's directory moves (cargo_locks.locks), in place:
      an item that chooses a version writes it there.
  bash scripts/regen-codegen.sh, which runs the xtask's `regen`
      the generated Rust, whole: every file under the directory the xtask writes under (its
      `OUT`).
  python3 -I scripts/lib/wz_config.py --write
      every file the declaration generates and every package fixture, each whole, one path each:
      what derived_merge.generated_paths reads off the generators of the tree.

--check reads `[land] derive` and each action it names and holds the action's `outputs` EQUAL, as
a set of patterns, to what its code writes. A written path no pattern names is a finding (bx
refuses a run that writes outside its outputs, so the queue would return every item that files
one). A pattern the code does not write is a finding, so a pattern wider than the code
(`scripts/lib/**` where the filing writes `scripts/lib/*.py`) is refused by name. An action whose `run`
this file has no reader for is a finding: its outputs would be a claim nobody holds. The
segments the tree's store lists are held to SEGMENT, since mnemosyne and not this repository
names them.

And every output is one the integrator may settle with main's side: a file the action writes
whole (WHOLE), or a pending input it consumes (CONSUMED), which main never holds. A file it writes
part of, an item editing the rest (IN_PLACE: the store, whose sections are the items' and whose
ledger is the filing's), is refused unless a `[land.merge]` driver takes the path, as one takes
the store; a driver's merge comes before the derive rule. A derived value has its own file
(docs/design/derived-values-in-derived-files.md).

And no action of the tree sits keyless in another's chain (`chain_findings`). bx runs, before an
action, every action whose outputs its inputs can meet, and serves one it did not run only from a
result kept under its key, so an uncached action there either runs inside every run of the later
one or has the run refused. The landed red sheriff was such an action: `deploy/**` of
regen-codegen met its `deploy/red-lanes.json`, so a regeneration ran a reading of GitHub, and one
whose tree took the sheriff's declaration while it ran was refused ("did not run, and has no
key"). A derive passes there when its `when` names only the pending inputs it consumes: main never
holds one, so on main's trees it is a recorded no-op.

And no input goes below a file a derive writes (`below_file_findings`). bx reads two patterns as
meeting once one of them is used up, so `deploy/*/Cargo.toml` of `cargo-locks` met the file
`deploy/gate-landings.toml` of `file-round`, and the filing of a round stood before the locks and,
through one of them, before `regen-codegen`: from 2026-12-25 every landing that carried a round
generated the code again, 122 to 521 s each.

And an action declares each manifest it is run by. The locks' actions resolve each lock by some
(`cargo_locks.undeclared_findings`), and cargo, building the generators in the tree, opens those of every
package the xtask leads to, the ones its crates' tests link among them (`cargo_findings`). bx refuses a run
that looks at a file its inputs do not declare, so a crate that comes to depend on another one returned its
item from the landing after the wait for it, on 2026-12-25. `--order` asks this too, so the item is told
where it is submitted.

No action writes a source an item edits: a round and a revision are written as rows of files
the actions write whole (docs/design/derived-values-in-derived-files.md), so every path under
scripts/lib and the C ABIs' source directories is out of the 4.5a rule: a conflict there is the
item's.

  python3 scripts/lib/derive_outputs_gate.py --check
  python3 scripts/lib/derive_outputs_gate.py --order      what is read of bx.toml and the manifests alone:
      the order of the actions, and the manifests each declares
  python3 scripts/lib/derive_outputs_gate.py --selftest
"""

from __future__ import annotations

import posixpath
import re
import sys
import tempfile
from pathlib import Path
from typing import Callable, Iterable

sys.path.insert(0, str(Path(__file__).resolve().parent))
import abi_register  # noqa: E402
import atomic_ledger  # noqa: E402
import capi_abi_baseline_gate  # noqa: E402
import cargo_locks  # noqa: E402
import crossimpl_links  # noqa: E402
import derived_merge  # noqa: E402
import gate_provenance_lint  # noqa: E402
import held_counts  # noqa: E402
import hosted_artifacts  # noqa: E402
import opcount_lowered  # noqa: E402
import sce_feature_model  # noqa: E402
import size_register_gate  # noqa: E402
import test_sets  # noqa: E402
from wz_config import read_decl_toml  # noqa: E402

#: What the arm that builds nothing reads (changed_gate_selftests.py), so a submission that moves the
#: declaration is told before it lands: bx.toml, and a module its imports read out of scripts/lib.
ARM_READS = {"--order": ("bx.toml", "scripts/host-bench/opcount_agree.py", "**/Cargo.toml", "**/Cargo.lock",
                         "vendor/sce")}

ROOT = Path(__file__).resolve().parents[2]
BX_TOML = Path("bx.toml")

#: The ledger segments mnemosyne seals the store's entries into, relative to the store's directory
#: (atomic_ledger's docstring): a filing that seals one writes it there.
SEGMENT = "ledger/segment-*.json"

FILE_ROUND_RUN = "bash scripts/file-round.sh"
ABI_FILE_RUN = "bash scripts/abi-file.sh"
TEST_SETS_RUN = re.compile(r"python3 -I scripts/lib/test_sets\.py --file-pending (\S+)")
CENSUS_COUNT_RUN = test_sets.COUNT_RUN
FEATURE_MODELS_RUN = sce_feature_model.WRITE_RUN
SIZE_VIEW_RUN = size_register_gate.WRITE_VIEW_RUN
SIZE_FILE_RUN = size_register_gate.FILE_LANDED_RUN
CROSSIMPL_RUN = crossimpl_links.FILE_RUN
LOCKS_RUN = cargo_locks.WRITE_RUN
OPCOUNT_FILE_RUN = opcount_lowered.FILE_RUN
COUNTS_FILE_RUN = held_counts.FILE_RUN
HOSTED_READ_RUN = hosted_artifacts.FILE_RUN
REGEN_RUN = "bash scripts/regen-codegen.sh"
CODEC_GEN_RUN = "bash scripts/build-codec-gen.sh --product products/codec-gen"
GENERATE_RUN = derived_merge.GENERATE_RUN
TRANSPORT_MODELS = "scripts/formal/regen-transport-models.sh"
TRANSPORT_MODELS_RUN = f"bash {TRANSPORT_MODELS}"

#: The runs that have cargo build a workspace of the tree where it stands, and that workspace.
CARGO_RUNS = {REGEN_RUN: "xtask", CODEC_GEN_RUN: "xtask"}

Read = Callable[[Path], str]
#: The files the generators of a tree write, from its root (derived_merge.generated_paths).
Generated = Callable[[], Iterable[str]]
#: The locks the landing makes again of a tree, from its root (cargo_locks.locks).
Locks = Callable[[], Iterable[str]]

#: How an action writes a path its code names. WHOLE: the file is the action's product, a
#: function of the tree, which no item edits. CONSUMED: a pending input an item writes and the
#: action deletes, which main never holds. IN_PLACE: the action writes part of a file an item
#: edits the rest of.
WHOLE, CONSUMED, IN_PLACE = "whole", "consumed", "in place"
#: What an action writes: each pattern, and how.
Writes = dict[str, str]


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


def may_overlap(a: str, b: str) -> bool:
    """Whether some path could be covered by both patterns, as bx reads two (bx_agent::glob::may_overlap):
    component by component, two literals meet when equal, a literal and a wildcard when the wildcard
    matches it, two wildcards always, and `**` meets anything; once one pattern is used up the two
    meet, since it covers what is under it. It errs toward saying two meet."""
    for x, y in zip(a.split("/"), b.split("/")):
        if x == "**" or y == "**":
            return True
        if is_wild(x) and is_wild(y):
            continue
        if is_wild(x) or is_wild(y):
            wild, literal = (x, y) if is_wild(x) else (y, x)
            if not _component(wild).fullmatch(literal):
                return False
        elif x != y:
            return False
    return True


def minimal(patterns: list[str]) -> list[str]:
    """'patterns' without repeats and without a literal path another of them covers."""
    unique = sorted(set(patterns))
    return [p for p in unique if is_wild(p) or not any(q != p and covers(q, p) for q in unique)]


def writes(pairs: list[tuple[str, str]]) -> Writes:
    """The patterns of 'pairs' (pattern, how), minimal, each with how it is written."""
    how = dict(pairs)
    return {pattern: how[pattern] for pattern in minimal(list(how))}


# What each action's code writes.

def file_round_writes(script: str) -> Writes:
    """What scripts/file-round.sh, whose text is 'script', writes, and how."""
    out: list[tuple[str, str]] = []
    m = re.search(r'^pending_dir="([^"$]+)"$', script, re.M)
    if m is None or '"$pending_dir"/*.toml' not in script or 'rm -- "$descriptor"' not in script:
        raise Unreadable("scripts/file-round.sh: its `pending_dir`, the descriptors it takes there "
                         '(`"$pending_dir"/*.toml`) or their deletion cannot be read')
    out.append((f"{m.group(1)}/*.toml", CONSUMED))
    if re.search(r'round_descriptor\.py"?\s+append\s+--first\b', script):
        # The store's sections are the items' and its ledger the filing's: one file of both.
        out += [(atomic_ledger.STORE.as_posix(), IN_PLACE),
                ((atomic_ledger.STORE.parent / SEGMENT).as_posix(), WHOLE)]
    if re.search(r'gate_provenance_lint\.py"?\s+--fill\b', script):
        out.append((gate_provenance_lint.LANDINGS.as_posix(), WHOLE))
    return writes(out)


def abi_file_writes(script: str, read: Read) -> Writes:
    """What scripts/abi-file.sh, whose text is 'script', writes, and how, the registers read with
    'read'."""
    if not re.search(r"scripts/lib/abi_register\.py file$", script, re.M):
        raise Unreadable("scripts/abi-file.sh: runs no `abi_register.py file`, so what it writes cannot "
                         "be read")
    out = [(f"{abi_register.PENDING.as_posix()}/*.toml", CONSUMED)]
    for family in abi_register.FAMILIES:
        out.append((family.register.as_posix(), WHOLE))
        try:
            register = abi_register.read_register(read(family.register), family)
        except (OSError, abi_register.Refusal) as err:
            raise Unreadable(f"{family.register}: {err}") from err
        out += [(path.as_posix(), WHOLE) for path in abi_register.generated(register, family)]
        if family.baselines is not None:
            if rel(capi_abi_baseline_gate.BASELINES) != family.baselines.as_posix():
                raise Unreadable(f"{family.name}: its baselines are {family.baselines}, and "
                                 f"capi_abi_baseline_gate.py writes {rel(capi_abi_baseline_gate.BASELINES)}")
            out.append((rel(capi_abi_baseline_gate.baseline_path("*", "*")), WHOLE))
    return writes(out)


def test_sets_writes(run: str) -> Writes:
    """What the test-sets action, whose command is 'run', writes, and how."""
    m = TEST_SETS_RUN.fullmatch(run.strip())
    if m is None:
        raise Unreadable(f"{run!r} is not `python3 -I scripts/lib/test_sets.py --file-pending <dir>`")
    pending = m.group(1).rstrip("/")
    return writes([(f"{rel(test_sets.RECORD_DIR)}/*.txt", WHOLE), (f"{rel(test_sets.TIMES_DIR)}/*.txt", WHOLE),
                   (f"{pending}/*.txt", CONSUMED), (f"{pending}/{test_sets.GONE_DIR}/*.txt", CONSUMED),
                   (f"{pending}/{test_sets.TIMES_DIR.name}/*.txt", CONSUMED)])


def regen_writes(script: str, xtask: str) -> Writes:
    """What scripts/regen-codegen.sh, whose text is 'script', writes through the xtask's 'xtask'."""
    if not re.search(r"^cargo run .*--manifest-path xtask/Cargo\.toml -- regen$", script, re.M):
        raise Unreadable("scripts/regen-codegen.sh: runs no `regen` of xtask, so what it writes cannot be read")
    m = re.search(r'^const OUT: &str = "([^"]+)";$', xtask, re.M)
    if m is None:
        raise Unreadable("xtask/src/main.rs: the directory it writes under (`const OUT`) cannot be read")
    return writes([(f"{m.group(1)}/**", WHOLE)])


def _set_in(script: str, name: str) -> str:
    """What 'script', the text of TRANSPORT_MODELS, sets 'name' to."""
    m = re.search(rf'^{name}="([^"$]+)"$', script, re.M)
    if m is None:
        raise Unreadable(f"{TRANSPORT_MODELS}: its `{name}` cannot be read")
    return m.group(1)


def transport_models_writes(script: str) -> Writes:
    """What TRANSPORT_MODELS, whose text is 'script', writes: the modules `write_variant` makes of each
    variant the script names."""
    made = re.findall(r'^    write_module "\$tmp/\$\{?module\}?(\w*)\.tla"', script, re.M)
    variants = re.findall(r"^write_variant (\w+) ", script, re.M)
    if not made or not variants:
        raise Unreadable(f"{TRANSPORT_MODELS}: the modules `write_variant` makes, or its calls, cannot be read")
    out = _set_in(script, "out")
    return writes([(f"{out}/{variant}{part}.tla", WHOLE) for variant in variants for part in made])


def transport_document_reads(script: str, read: Read) -> list[str]:
    """The documents a run of TRANSPORT_MODELS reads: the chart, and what it and its imports import."""
    pending, found = [_set_in(script, "doc")], []
    while pending:
        document = pending.pop()
        if document in found:
            continue
        found.append(document)
        pending += [posixpath.normpath(posixpath.join(posixpath.dirname(document), src))
                    for src in re.findall(r'<sce:import\b[^>]*\bsrc="([^"]+)"', read(Path(document)))]
    return found


def writes_of(run: str, read: Read, generated: Generated | None = None, locks: Locks | None = None) -> Writes:
    """What the action whose command is 'run' writes, and how, its scripts read with 'read', the
    generated files given by 'generated' and the locks by 'locks'."""
    if run.strip() == FILE_ROUND_RUN:
        return file_round_writes(read(Path("scripts/file-round.sh")))
    if run.strip() == ABI_FILE_RUN:
        return abi_file_writes(read(Path("scripts/abi-file.sh")), read)
    if TEST_SETS_RUN.fullmatch(run.strip()):
        return test_sets_writes(run)
    if run.strip() == CENSUS_COUNT_RUN:
        return writes([(f"{rel(test_sets.SHARDS_DIR)}/{test_sets.CENSUS_LAYER}.txt", WHOLE)])
    if run.strip() == FEATURE_MODELS_RUN:
        return writes([(path, WHOLE) for path in sce_feature_model.MODELS.values()])
    if run.strip() == SIZE_VIEW_RUN:
        return writes([(size_register_gate.VIEW.as_posix(), WHOLE)])
    if run.strip() == SIZE_FILE_RUN:
        return writes([(size_register_gate.LANDED.as_posix(), WHOLE),
                       (f"{size_register_gate.PENDING.as_posix()}/*.toml", CONSUMED)])
    if run.strip() == CROSSIMPL_RUN:
        return writes([(crossimpl_links.RECORD.as_posix(), IN_PLACE)])
    if run.strip() == OPCOUNT_FILE_RUN:
        return writes([(opcount_lowered.LOWERED, WHOLE), (f"{opcount_lowered.PENDING}/*.json", CONSUMED)])
    if run.strip() == COUNTS_FILE_RUN:
        return writes([(held_counts.TABLE, WHOLE), (f"{held_counts.PENDING}/*.toml", CONSUMED)])
    if run.strip() == HOSTED_READ_RUN:
        return writes([(hosted_artifacts.READ, WHOLE), (f"{hosted_artifacts.PENDING}/*.txt", CONSUMED)])
    if run.strip() == TRANSPORT_MODELS_RUN:
        return transport_models_writes(read(Path(TRANSPORT_MODELS)))
    if run.strip() == REGEN_RUN:
        return regen_writes(read(Path("scripts/regen-codegen.sh")), read(Path("xtask/src/main.rs")))
    asked = cargo_locks.parts(run)
    if asked is not None:
        if locks is None:
            raise Unreadable("the locks of the tree were not read, so which of them the landing writes cannot be")
        return writes([(path, IN_PLACE) for path in cargo_locks.chosen(locks(), *asked)])
    if run.strip() == GENERATE_RUN:
        if generated is None:
            raise Unreadable("the generated files of the tree were not read, so what the generator writes cannot be")
        return writes([(path, WHOLE) for path in generated()])
    raise Unreadable(f"no reader of what {run!r} writes: add one here, so its outputs are held to it")


def check(bx_text: str, read: Read, segments: list[str], generated: Generated | None = None,
          locks: Locks | None = None) -> list[str]:
    """The findings of a bx.toml text, the scripts and registers read with 'read'; 'segments' are
    the ledger segments the store lists, from the repository's root, 'generated' gives the files
    the tree's generators write and 'locks' the locks the landing makes again."""
    try:
        decl = read_decl_toml(bx_text)
    except ValueError as err:
        return [f"bx.toml cannot be read: {err}"]
    derive = (decl.get("land") or {}).get("derive") or []
    if not derive:
        return ["bx.toml: [land] derives nothing, so there are no outputs to hold to any code"]
    actions = decl.get("actions") or {}
    merged = [path for merge in ((decl.get("land") or {}).get("merge") or {}).values()
              if isinstance(merge, dict) for path in merge.get("paths") or []]
    findings: list[str] = []
    consumed: dict[str, set[str]] = {}
    for name in derive:
        action = actions.get(name)
        if action is None:
            findings.append(f"[land] derive names {name}, and there is no [actions.{name}]")
            continue
        declared = action.get("outputs") or []
        try:
            want = writes_of(str(action.get("run") or ""), read, generated, locks)
        except Unreadable as err:
            findings.append(f"[actions.{name}]: {err}")
            continue
        consumed[name] = {p for p, how in want.items() if how == CONSUMED}
        for pattern in declared:
            why = problem(pattern)
            if why:
                findings.append(f"[actions.{name}] outputs: {pattern!r} {why}")
        for pattern in sorted(set(want) - set(declared)):
            findings.append(f"[actions.{name}] outputs: its code writes {pattern!r} and no output names it")
        for pattern in sorted(set(declared) - set(want)):
            findings.append(f"[actions.{name}] outputs: {pattern!r} is not a pattern its code writes; a "
                            "conflict on a path it covers would be settled with main's side")
        for pattern in sorted(p for p, how in want.items() if how == IN_PLACE):
            if not any(covers(path, pattern) for path in merged):
                findings.append(f"[actions.{name}] outputs: {pattern!r} is a file its code writes in place, "
                                "and no [land.merge] driver takes it: a conflict there would be settled with "
                                "main's side, the item's part of the file dropped. Write the derived value into "
                                "a file the action writes whole (docs/design/derived-values-in-derived-files.md)")
        if action.get("run", "").strip() == FILE_ROUND_RUN:
            pattern = (atomic_ledger.STORE.parent / SEGMENT).as_posix()
            findings += [f"{seg}: a ledger segment the store lists and {pattern!r} does not cover"
                         for seg in segments if not covers(pattern, seg)]
    return findings + chain_findings(actions, consumed) + order_findings(actions, derive)


def order_findings(actions: dict, derive: list[str]) -> list[str]:
    """What the order bx puts the actions in has wrong, read of the declaration alone."""
    return below_file_findings(actions, derive) + cycle_findings(actions)


def below_file_findings(actions: dict, derive: list[str]) -> list[str]:
    """Each input pattern that meets a file a derive action writes only by going below it. Nothing is below a
    file, so the pattern reads nothing of that action, and bx still puts the one before the other: what calls
    the first calls the second and all that read it. An output of a derive with no `**` is a file, or a
    pattern of files (`check` holds it to what the code writes)."""
    files = {name: [o for o in actions[name].get("outputs") or [] if "**" not in o.split("/")]
             for name in derive if isinstance(actions.get(name), dict)}
    findings: list[str] = []
    for later, a in sorted(actions.items()):
        for i in (a.get("inputs") or []) if isinstance(a, dict) else []:
            for earlier, written in sorted(files.items()):
                deep = [o for o in written if earlier != later and "**" not in i.split("/")[:o.count("/") + 2]
                        and i.count("/") > o.count("/") and may_overlap(i, o)]
                if deep:
                    findings.append(f"[actions.{later}] inputs: {i!r} goes below {deep[0]!r}, a file "
                                    f"[actions.{earlier}] writes: it reads nothing there, and bx runs {earlier} before "
                                    f"{later} for it and calls {later} for what calls {earlier}. Name the directories "
                                    "it reads more narrowly")
    return findings


def chain_findings(actions: dict, consumed: dict[str, set[str]]) -> list[str]:
    """Each action that runs before another and has no key (bx RFC 0029, 4.8). bx puts an action
    before every action whose inputs can meet its outputs or products, or that names it in `deps`,
    and runs it there: the later action's run is a chain of them. An action of a chain that is not
    cached has no key, so no kept result serves it, and a run that did not run it is refused; one
    that runs it runs whatever it runs inside the later action, a reading of the network among them.
    Such an action passes only when a `when` keeps it idle off main: every `when` pattern a pending
    input it consumes (`consumed`, of a derive action), which main never holds, so on any tree of
    main it is a recorded no-op."""
    findings: list[str] = []
    for later, a in sorted(actions.items()):
        if not isinstance(a, dict):
            continue
        for earlier, p in sorted(actions.items()):
            if earlier == later or not isinstance(p, dict) or not str(p.get("run") or "").strip():
                continue
            met = [(o, i) for i in a.get("inputs") or []
                   for o in (p.get("outputs") or []) + (p.get("products") or []) if may_overlap(i, o)]
            if not met and earlier not in (a.get("deps") or []):
                continue
            when = p.get("when") or []
            if p.get("cache") is True or (when and all(w in consumed.get(earlier, set()) for w in when)):
                continue
            edge = (f"its output {met[0][0]!r} meets input {met[0][1]!r}" if met
                    else "it is named in `deps`")
            findings.append(f"[actions.{earlier}] runs before [actions.{later}] ({edge}) and has no key: it "
                            "is not cached, and no `when` of pending inputs main never holds keeps it idle, "
                            f"so every run of {later} runs it and bx serves no keyless action of a chain")
    return findings


def cargo_findings(actions: dict, root: Path) -> list[str]:
    """What cargo looks at of the packages an action's run builds and the action does not declare: the
    manifests, the files cargo reads beside them, and each package's library."""
    out = []
    for name, action in actions.items():
        workspace = CARGO_RUNS.get(str(action.get("run") or "").strip()) if isinstance(action, dict) else None
        if workspace is None:
            continue
        inputs = action.get("inputs") or []
        looked = cargo_locks.reached(root, workspace, looked=True)
        libraries = [f"{at}/src/lib.rs" for at in sorted(looked) if (root / at / "src/lib.rs").is_file()]
        out += [f"[actions.{name}] inputs: {path!r} is not among them, and cargo looks at it to build {workspace}: "
                "bx refuses the run, and the landing returns the item"
                for path in [*cargo_locks.undeclared(root, inputs, looked),
                             *(lib for lib in libraries if not any(covers(i, lib) for i in inputs))]]
    return out


def manifest_findings(actions: dict, root: Path) -> list[str]:
    """The manifests the actions are run by and do not declare."""
    return cargo_locks.undeclared_findings(root, actions, cargo_locks.locks(root)) + cargo_findings(actions, root)


def cycle_findings(actions: dict) -> list[str]:
    """The first cycle of the order bx puts the actions in (its `action_graph::edges`): one runs after
    each it names in `deps` and each whose outputs or products its inputs can meet, its own left out. bx
    reads no declaration that has one, so one on main stops every landing."""
    named = {name: a for name, a in sorted(actions.items()) if isinstance(a, dict)}
    before = {name: [other for other, b in named.items() if other in (a.get("deps") or []) or other != name and any(
        may_overlap(i, o) for i in a.get("inputs") or [] for o in (b.get("outputs") or []) + (b.get("products") or []))]
        for name, a in named.items()}
    done: set[str] = set()

    def walk(name: str, path: list[str]) -> list[str]:
        if name in path:
            return [*path[path.index(name):], name]
        if name in done:
            return []
        found = next((c for other in before[name] if (c := walk(other, [*path, name]))), [])
        done.add(name)
        return found

    found = next((c for name in named if (c := walk(name, []))), [])
    return [f"bx.toml: the actions {' -> '.join(found)} each read what the next writes, or name it in `deps`: bx "
            "reads no declaration with such a cycle. Name in each action's inputs only what its run reads"] if found else []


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
    findings = check(bx_text, tree_read(root), segments, lambda: derived_merge.generated_paths(root),
                     lambda: cargo_locks.locks(root))
    findings += manifest_findings(read_decl_toml(bx_text).get("actions") or {}, root)
    if findings:
        print("derive-outputs: FAIL", file=sys.stderr)
        for f in findings:
            print(f"  - {f}", file=sys.stderr)
        return 1
    derive = (read_decl_toml(bx_text).get("land") or {}).get("derive") or []
    print(f"derive-outputs: the outputs of {len(derive)} derive action(s) ({', '.join(derive)}) are "
          "what their code writes")
    return 0


def run_order(root: Path) -> int:
    """`--order`: what bx.toml and the manifests alone say, in a moment, for a submission that moves one."""
    try:
        decl = read_decl_toml((root / BX_TOML).read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        print(f"derive-outputs: FAIL bx.toml cannot be read: {err}", file=sys.stderr)
        return 1
    actions = decl.get("actions") or {}
    findings = order_findings(actions, (decl.get("land") or {}).get("derive") or []) + manifest_findings(actions, root)
    if findings:
        print("derive-outputs: FAIL\n" + "\n".join(f"  - {f}" for f in findings), file=sys.stderr)
        return 1
    print("derive-outputs: each action runs after those that write what it reads, and after no other, and "
          "declares the manifests it is run by")
    return 0


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + repr(detail)}")
        if not ok:
            failures.append(name)

    script = ('pending_dir="docs/rounds/pending"\nfiles=("$pending_dir"/*.toml)\n'
              'python3 -I "$repo_root/scripts/lib/round_descriptor.py" append --first "$first_round" x\n'
              'rm -- "$descriptor"\n'
              'python3 -I "$repo_root/scripts/lib/gate_provenance_lint.py" --fill "$first_round"\n')
    written = file_round_writes(script)
    store = atomic_ledger.STORE.as_posix()
    expect("the filing writes the store, its segments, the descriptors and the landings table",
           sorted(written) == sorted([store, "docs/.atomic/ledger/segment-*.json", "docs/rounds/pending/*.toml",
                              "deploy/gate-landings.toml"]), written)
    # Red if a script that no longer writes the landings table still claims it, or the filing is
    # read as writing a gate.
    checked = file_round_writes(script.replace("append --first", "append --check"))
    expect("a script that only checks its descriptors writes no store", store not in checked, checked)
    unfilled = file_round_writes(script.replace("--fill", "--check"))
    expect("a filing that runs no --fill writes no landings table",
           "deploy/gate-landings.toml" not in unfilled, unfilled)
    expect("the filing writes no gate", not any(p.startswith("scripts/lib/") for p in written), written)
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

    def bx(outputs: list[str], run: str = FILE_ROUND_RUN, derive: str = "file-round",
           merged: str | None = store) -> str:
        listed = ", ".join(f'"{p}"' for p in outputs)
        merge = f'\n[land.merge.store]\npaths = ["{merged}"]\ndriver = "merge %O %A %B %P"\n' if merged else ""
        return (f'[actions.file-round]\nrun = "{run}"\noutputs = [{listed}]\n\n'
                f'[land]\nderive = ["{derive}"]\n' + merge)

    exact = sorted(written)
    expect("outputs equal to what the code writes pass", check(bx(exact), read, []) == [],
           check(bx(exact), read, []))
    # Red if a path the action writes part of passes where no merge driver takes it: a conflict
    # there is settled with main's side, and the item's part of the file is dropped.
    expect("the filing writes the store in place, the segments and the table whole, and consumes "
           "the descriptors",
           written == {store: IN_PLACE, "docs/.atomic/ledger/segment-*.json": WHOLE,
                       "docs/rounds/pending/*.toml": CONSUMED, "deploy/gate-landings.toml": WHOLE}, written)
    loose = check(bx(exact, merged=None), read, [])
    expect("a path written in place that no merge driver takes is refused",
           len(loose) == 1 and loose[0].startswith(f"[actions.file-round] outputs: {store!r} is a file "
                                                  "its code writes in place"), loose)
    expect("a merge driver of another path does not take it",
           len(check(bx(exact, merged="docs/other.json"), read, [])) == 1)
    # Red if a broad pattern the code does not write passes because it covers what it does.
    broad = check(bx([store, "docs/.atomic/ledger/segment-*.json", "docs/rounds/pending/*.toml",
                      "deploy/**"]), read, [])
    expect("a pattern wider than the code is named, and so is each pattern it stood for",
           any("'deploy/**' is not a pattern its code writes" in f for f in broad)
           and any("writes 'deploy/gate-landings.toml' and no output names it" in f for f in broad), broad)
    # Red if a path the code writes and no output names passes.
    short = check(bx([p for p in exact if p != "deploy/gate-landings.toml"]), read, [])
    expect("a written path no output names is named",
           len(short) == 1 and "writes 'deploy/gate-landings.toml'" in short[0], short)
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

    # Red when an action that reads the network and has no key sits in another action's chain: the
    # landed red sheriff's shape, which every run of regen-codegen ran, or refused to serve.
    regen = '[actions.regen]\nrun = "bash gen.sh"\ninputs = ["deploy/**", "scripts/**"]\noutputs = ["out/**"]\n'
    sheriff = ('[actions.sheriff]\nrun = "python3 sheriff.py"\ninputs = ["scripts/lib/**"]\n'
               'outputs = ["deploy/red-lanes.json"]\n')
    filed = bx(exact).replace('outputs = [', 'when = ["docs/rounds/pending/*.toml"]\noutputs = [', 1)
    chained = check(filed + regen + sheriff, read, [])
    expect("a keyless action in another action's chain is named, with the edge that put it there",
           chained == ["[actions.sheriff] runs before [actions.regen] (its output 'deploy/red-lanes.json' "
                       "meets input 'deploy/**') and has no key: it is not cached, and no `when` of pending "
                       "inputs main never holds keeps it idle, so every run of regen runs it and bx serves no "
                       "keyless action of a chain"], chained)
    expect("a cached action in a chain passes",
           check(filed + regen + sheriff + "cache = true\n", read, []) == [])
    # Red when a derive whose `when` names only the pending inputs it consumes is refused in a chain:
    # it is idle on every tree of main.
    reader = '[actions.reader]\nrun = "x"\ninputs = ["deploy/**"]\n'
    expect("a derive held idle off main by its pending inputs passes in a chain",
           check(filed + reader, read, []) == [], check(filed + reader, read, []))
    wide = bx(exact).replace('outputs = [', 'when = ["deploy/**"]\noutputs = [', 1)
    expect("a `when` wider than the pending inputs keeps nothing idle",
           len(check(wide + reader, read, [])) == 1, check(wide + reader, read, []))
    named = '[actions.after]\nrun = "y"\ndeps = ["sheriff"]\n'
    expect("an action named in `deps` is in the chain as well",
           any("[actions.sheriff] runs before [actions.after] (it is named in `deps`)" in f
               for f in check(bx(exact) + sheriff + named, read, [])))
    # Red when an input that can only be read below a file of the filing passes: every round then calls what
    # reads it. Red too when an input that can be the file itself, or is beside it, is refused.
    after = '[actions.after]\nrun = "y"\ninputs = ["{}"]\noutputs = ["z"]\n'
    deep = check(bx(exact).replace("outputs = [", "cache = true\noutputs = [", 1) + after.format("deploy/*/x.toml"),
                 read, [])
    expect("an input that goes below a file a derive writes is named", len(deep) == 1 and deep[0].startswith(
        "[actions.after] inputs: 'deploy/*/x.toml' goes below 'deploy/gate-landings.toml', a file "
        "[actions.file-round] writes"), deep)
    for pattern in ("deploy/**", "deploy/*", "deploy/*/**", "deploy/a-*/x.toml"):
        found = check(bx(exact).replace("outputs = [", "cache = true\noutputs = [", 1) + after.format(pattern), read, [])
        expect(f"the input {pattern} goes below no file", found == [], found)
    # Red when the overlap reads two patterns as bx does not.
    expect("two patterns meet as bx reads them",
           may_overlap("backends/rust/*/Cargo.toml", "backends/rust/tests/Cargo.toml")
           and not may_overlap("backends/rust/*/Cargo.toml", "backends/rust/tests/src/x/**")
           and may_overlap("gen/*", "gen/a/b") and not may_overlap("gen/*.rs", "gen/a.go")
           and may_overlap("gen", "gen/a/b") and not may_overlap("a/*/c", "a/b/d")
           and may_overlap("deploy/**", "deploy/red-lanes.json"))

    # The pattern reader, as bx reads one.
    expect("`*` stays in one component", covers("scripts/lib/*.py", "scripts/lib/a.py")
           and not covers("scripts/lib/*.py", "scripts/lib/sub/a.py"))
    expect("`**` takes any number of components, none included",
           covers("a/**/*.h", "a/b.h") and covers("a/**/*.h", "a/x/y/b.h") and not covers("a/**/*.h", "a/b.rs"))
    expect("a pattern covers what is under a path it matches", covers("docs/abi", "docs/abi/x/y.toml"))
    expect("a literal another pattern covers is left out",
           minimal(["d/*.json", "d/r.toml", "d/a.json"]) == ["d/*.json", "d/r.toml"])

    run = "python3 -I scripts/lib/test_sets.py --file-pending deploy/test-sets/pending"
    expect("the test records' filing writes the records, their timings, the census's count and the "
           "pending files",
           sorted(test_sets_writes(run)) == sorted(["deploy/test-sets/*.txt", "deploy/test-sets/times/*.txt",
                                            "deploy/test-sets/pending/*.txt",
                                            "deploy/test-sets/pending/gone/*.txt",
                                            "deploy/test-sets/pending/times/*.txt"]), test_sets_writes(run))
    # Red if two actions that read each other are taken: on main bx reads none of the file, and no item lands.
    records = {"inputs": ["t/**"], "outputs": ["t/*.txt"]}
    count_of = {"inputs": ["t/a.txt", "t/n/c.txt"], "outputs": ["t/n/c.txt"]}
    round_trip = cycle_findings({"count": count_of, "records": records})
    expect("two actions that read what each other writes are a cycle, and named",
           len(round_trip) == 1 and "count -> records -> count" in round_trip[0], round_trip)
    expect("an action that reads its own output, after one that reads none of it, is no cycle",
           cycle_findings({"count": count_of, "records": {**records, "inputs": ["t/*.txt"]}}) == [])
    expect("a cycle through deps is one",
           len(cycle_findings({"a": {"deps": ["b"]}, "b": {"deps": ["c"]}, "c": {"deps": ["a"]}})) == 1)
    tree_decl = read_decl_toml(tree_read(ROOT)(BX_TOML))
    # Red if a crate of the workspace an action builds is not asked for, one its crates' tests alone link
    # among them, or the action that generates the code is not read as one that runs cargo.
    with tempfile.TemporaryDirectory(prefix="wz-derive-outputs-") as made:
        for at, deps in (("xtask", '[dependencies]\nlib = { path = "../crates/lib" }\n[workspace]\n'),
                         ("crates/lib", '[dev-dependencies]\nhook = { path = "../hook" }\n'), ("crates/hook", "")):
            (Path(made) / at / "src").mkdir(parents=True)
            (Path(made) / at / "src/lib.rs").touch()
            (Path(made) / at / "Cargo.toml").write_text(f'[package]\nname = "{posixpath.basename(at)}"\n{deps}', "utf-8")
        builds = {"g": {"run": REGEN_RUN, "inputs": ["xtask/**", "crates/lib/**"]}, "o": {"run": "bash x.sh"}}
        found = cargo_findings(builds, Path(made))
        expect("a crate the tests of a built package link is one its action declares, whole",
               [f.partition("'")[2].partition("'")[0] for f in found]
               == ["crates/hook/Cargo.toml", "crates/hook/src/lib.rs"] and all(f.startswith("[actions.g]") for f in found),
               found)
        builds["g"]["inputs"].append("crates/hook/**")
        expect("an action that declares each passes", cargo_findings(builds, Path(made)) == [],
               cargo_findings(builds, Path(made)))
    built = sorted(name for name, action in tree_decl["actions"].items() if action.get("run") in CARGO_RUNS)
    expect("the tree's actions that build the xtask are read as such", len(built) == len(CARGO_RUNS), built)
    count = [tree_decl["actions"][name] for name in tree_decl["land"]["derive"]
             if tree_decl["actions"][name].get("run", "").strip() == CENSUS_COUNT_RUN]
    # Red if a landing that adds a leg and nothing pending leaves the census's count behind: bx calls a
    # derive for a candidate that moves one of its inputs, and `when` would leave it out again.
    expect("the landing derives the census's count from the legs, a pending file or none",
           len(count) == 1 and "when" not in count[0] and {test_sets.LEGS_TABLE, test_sets.CENSUS_WEIGHTS}
           <= set(count[0]["inputs"]), count)
    modelled = [tree_decl["actions"][name] for name in tree_decl["land"]["derive"]
                if tree_decl["actions"][name].get("run", "").strip() == FEATURE_MODELS_RUN]
    # Red if a crate joins MODELS and the action, which then ends for want of its manifest, is not told.
    expect("the landing writes every feature model from its crate's own manifest",
           len(modelled) == 1 and {f"crates/{crate}/Cargo.toml" for crate in sce_feature_model.MODELS}
           == {i for i in modelled[0]["inputs"] if i.startswith("crates/")}, modelled)
    chart = tree_read(ROOT)(Path(TRANSPORT_MODELS))
    variants = transport_models_writes(chart)
    # Red if a module the script writes has no output, or a file beside them written by hand is one.
    expect("the transport chart's action writes three modules of each variant, by their paths",
           variants == {f"docs/formal/transport/TransportChart{v}{part}.tla": WHOLE
                        for v in ("", "LeaseClose") for part in ("", "Flat", "Assumptions")}, variants)
    try:
        transport_models_writes(chart.replace("write_variant ", "write_other "))
        expect("a script whose variants cannot be read is refused", False)
    except Unreadable:
        expect("a script whose variants cannot be read is refused", True)
    texts = {Path("s/a.scxml"): '<sce:import kind="k"\n src="../f/b.scxml"/>', Path("f/b.scxml"): "<scxml/>"}
    documents = transport_document_reads('doc="s/a.scxml"\n', texts.__getitem__)
    expect("a document is read with what it imports", documents == ["s/a.scxml", "f/b.scxml"], documents)
    inputs = [tree_decl["actions"][name]["inputs"] for name in tree_decl["land"]["derive"]
              if tree_decl["actions"][name].get("run", "").strip() == TRANSPORT_MODELS_RUN]
    # Red if the landing leaves the chart's modules behind its source, or a document the chart comes to
    # import is no input: the action would then end for want of it.
    expect("the landing writes the chart's modules from the chart and what it imports", len(inputs) == 1 and all(
        any(covers(i, d) for i in inputs[0]) for d in transport_document_reads(chart, tree_read(ROOT))), inputs)
    view = writes_of(SIZE_VIEW_RUN, read)
    # Red if the view is read as a file an item edits the rest of: it is the register rendered,
    # written whole, so a conflict there is settled by deriving it again.
    expect("the size view's derive writes the view whole", view == {"docs/size/README.md": WHOLE}, view)
    view_bx = ('[actions.size-view]\nrun = "' + SIZE_VIEW_RUN + '"\noutputs = ["docs/size/README.md"]\n\n'
               '[land]\nderive = ["size-view"]\n')
    expect("the size view's declaration passes with no merge driver", check(view_bx, read, []) == [],
           check(view_bx, read, []))
    wide = check(view_bx.replace('"docs/size/README.md"', '"docs/size/**"'), read, [])
    expect("a size view output wider than the view is named",
           any("'docs/size/**' is not a pattern its code writes" in f for f in wide), wide)
    filing = writes_of(SIZE_FILE_RUN, read)
    # Red if the landed rows are read as a file an item edits the rest of: only the filing writes
    # them, so a conflict there is settled by filing again.
    expect("the size steps' filing writes the landed rows whole and consumes the records",
           filing == {"deploy/size-steps/landed.toml": WHOLE, "deploy/size-steps/pending/*.toml": CONSUMED},
           filing)
    links = writes_of(CROSSIMPL_RUN, read)
    # Red if the record is read as written whole: an item takes a row out of it, and a conflict
    # settled with main's side would put the row back.
    expect("the foreign witnesses' filing writes its record in place",
           links == {"docs/crossimpl/links.toml": IN_PLACE}, links)
    lock_bx = ('[actions.l]\nrun = "' + LOCKS_RUN + '"\noutputs = ["a/Cargo.lock"]\ncache = true\n\n'
               '[land]\nderive = ["l"]\n\n[land.merge.d]\npaths = ["a/Cargo.lock", "b/Cargo.lock"]\ndriver = "m"\n')
    # Red if a workspace that comes to build a crate of another is not one whose lock the landing writes.
    found = check(lock_bx, read, [], locks=lambda: ["a/Cargo.lock", "b/Cargo.lock"])
    expect("a lock the landing writes and no output names is a finding",
           found == ["[actions.l] outputs: its code writes 'b/Cargo.lock' and no output names it"], found)
    # Red if an action that writes one lock is held to all of them: xtask's is an action's of its own.
    found = check(lock_bx.replace(LOCKS_RUN, LOCKS_RUN + " a/Cargo.lock"), read, [],
                  locks=lambda: ["a/Cargo.lock", "b/Cargo.lock"])
    expect("an action that names the lock it writes is held to that one", found == [], found)
    # Red if a lock is read as the landing's whole: an item writes the version it chooses in it.
    found = check(lock_bx.partition("[land.merge.d]")[0], read, [], locks=lambda: ["a/Cargo.lock"])
    expect("a lock no merge driver takes is refused", len(found) == 1 and "in place" in found[0], found)
    lowering = writes_of(OPCOUNT_FILE_RUN, read)
    # Red if the table a person raises a row in is read as the filing's: a conflict there would be
    # settled with main's side and the raise put aside.
    expect("the instruction counts' filing writes the lowered rows whole, not the table, and consumes the receipts",
           lowering == {"deploy/opcount-ratchet/lowered.json": WHOLE, "deploy/opcount-ratchet/pending/*.json": CONSUMED},
           lowering)
    raising = writes_of(COUNTS_FILE_RUN, read)
    # Red if the table is read as written in place: the rows of the landing before it would stay and allow again.
    expect("the raised counts' filing writes its table whole and consumes the rows pended",
           raising == {"deploy/counts/raised.toml": WHOLE, "deploy/counts/pending/*.toml": CONSUMED}, raising)
    read_up = writes_of(HOSTED_READ_RUN, read)
    # Red if a mark is read as a file that stays: every later landing would move the row by it again.
    expect("the hosted runs' filing writes up to when they were read whole and consumes the marks",
           read_up == {"deploy/hosted-read/read.toml": WHOLE, "deploy/hosted-read/pending/*.txt": CONSUMED}, read_up)
    regen = "cargo run --release --manifest-path xtask/Cargo.toml -- regen\n"
    expect("the regeneration writes what is under the xtask's directory, whole",
           regen_writes(regen, 'const OUT: &str = "gen";\n') == {"gen/**": WHOLE},
           regen_writes(regen, 'const OUT: &str = "gen";\n'))
    for what, script, xtask in (("of one leg", regen.replace("regen\n", "codecs\n"), 'const OUT: &str = "gen";\n'),
                                ("with no directory", regen, "fn main() {}\n")):
        # Red if a run that writes part of the tree is read as writing all of it: bx deletes a file
        # under the outputs the run did not make.
        try:
            regen_writes(script, xtask)
            expect(f"a regeneration {what} is refused", False)
        except Unreadable:
            expect(f"a regeneration {what} is refused", True)
    abi = abi_file_writes("scripts/lib/abi_register.py file\n", tree_read(ROOT))
    generated = sorted(path.as_posix() for family in abi_register.FAMILIES
                       for path in abi_register.generated(abi_register.read_register(
                           tree_read(ROOT)(family.register), family), family))
    # Red if the filing is read as writing a source of the token directories, or a generated file
    # is left out.
    expect("the ABI filing writes the records, the registers, the baselines and each generated file, "
           "named, and no source",
           sorted(abi) == sorted(["docs/abi/pending/*.toml", "docs/abi/capi-c/register.toml",
                          "docs/abi/capi-pico/register.toml", "docs/abi/capi-pico/*--*.json", *generated]),
           abi)
    made = writes_of(GENERATE_RUN, read, lambda: ["deploy/Kconfig", "crates/x/src/a_generated.rs"])
    # Red if a generated file is read as one an item edits the rest of, or a pattern stands for the
    # paths: each is written whole by the generator, one path each.
    expect("the generator's derive writes each generated file whole, by its path",
           made == {"deploy/Kconfig": WHOLE, "crates/x/src/a_generated.rs": WHOLE}, made)
    try:
        writes_of(GENERATE_RUN, read)
        expect("the generator's derive with no generated files read is refused", False)
    except Unreadable:
        expect("the generator's derive with no generated files read is refused", True)
    gen_bx = ('[actions.gen]\nrun = "' + GENERATE_RUN + '"\noutputs = ["deploy/Kconfig"]\ncache = true\n\n'
              '[land]\nderive = ["gen"]\n')
    found = check(gen_bx, read, [], lambda: ["deploy/Kconfig", "deploy/Kconfig.limits"])
    expect("a generated file the generator's derive does not name is a finding",
           found == ["[actions.gen] outputs: its code writes 'deploy/Kconfig.limits' and no output names it"], found)

    print(f"derive-outputs selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main() -> int:
    argv = sys.argv[1:]
    if argv == ["--selftest"]:
        return selftest()
    if argv in ([], ["--check"]):
        return run_check(ROOT)
    if argv == ["--order"]:
        return run_order(ROOT)
    print("usage: derive_outputs_gate.py [--check | --order | --selftest]", file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
