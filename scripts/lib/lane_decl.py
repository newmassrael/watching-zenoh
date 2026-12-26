#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4654 (no register item) -- the lane declaration, `scripts/lib/lanes.toml`: one entry per lane of
`scripts/run-ci.sh`, saying how far the lane's verdict can be trusted and what it reads that its
commands do not say.

RFC 0001 (`docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md`)
keys a verdict by the digest of what a lane reads (section 4.2) and lets only some lanes' verdicts
be reused (section 5.5). Both need a fact no command line states: whether the verdict is a function
of the tree (class D), of the tree and a machine (E) or a statistic (S), and which files the lane
reads besides the packages it builds. This module is the one reader of that file; `lanes_gate.py`
holds it to the dispatch table, `lane_digest.py` puts each entry into its lane's key.

## Schema `wz-lanes/7` (stable; a change of shape is a new schema word)

    schema = "wz-lanes/7"

    [[lane]]
    id       = "C1"                       the dispatch id of `run_layer <id> <fn>`, once per file
    fn       = "layer_c1_cargo_test"      the function that dispatch line names
    class    = "D"                        "D", "E" or "S" (RFC 0001 section 5.5)
    tier     = "presubmit"                "presubmit" (the lane gates a landing when the branch
                                          moves it) or "postsubmit" (it is judged on main after
                                          the landing); never "presubmit" on class S. Read as ""
                                          when absent; `runci_plan.py --check` refuses a dispatch
                                          lane that declares none
                                          (docs/design/two-tier-verification.md, section 4)
    cadence  = "change"                   which hosted run judges the lane on main: "push" (the
                                          push run, on every push), "change" (a change run the
                                          night dispatcher asks at each commit of main, the
                                          newest first, which judges what moved there and
                                          reuses the rest) or "nightly" (the night alone, once a
                                          day). A presubmit lane may be either: the fleet still
                                          judges it at the landing of each branch that moves
                                          it. Read as "push" when absent; `lanes_gate.py` holds
                                          it to the jobs that run the lane and to their
                                          workflows' triggers (docs/design/commit-verdicts.md)
    cadence_reason = "..."                required when cadence is "nightly", and only then: why
                                          no change run can judge the lane, with the hosted
                                          time that says so
    reason   = "..."                      E and S only, and required there: what the verdict
                                          depends on that the key does not hold
    nondet   = ["wall-clock"]             S only, and required there: words of NONDET
    sample   = { runs = 5, passes = 5 }   S only: one sample of the lane is `runs` runs at one
                                          tree, and it passes when at least `passes` of them do
                                          (RFC 0001 section 5.5: an S lane is judged by a declared
                                          sample after the merge). 1 <= passes <= runs <=
                                          MAX_SAMPLE_RUNS. Read as DEFAULT_SAMPLE when absent, as
                                          a tree from before the key holds it; `lanes_gate.py`
                                          asks every S lane of the tree to write it out
    sample_reason = "..."                 required when passes < runs, and only then: why the
                                          lane's verdict tolerates a failing run
    decl     = ["docs/.atomic/**"]        optional: globs of tracked files the lane reads that
                                          neither its packages nor its scripts name
    packages = [".:*"]                    optional: the cargo packages the lane builds when its
                                          commands do not say. "<name>" (a local package of any
                                          workspace), "<ws>:<name>", or "<ws>:*" (every member
                                          of the workspace whose root directory is <ws>,
                                          "." the tree's root)
    legs     = "scripts/lib/x.toml"       optional: a tracked row table of legs
                                          (`row_table.legs`) whose legs are what the lane runs;
                                          the lane's function runs them through
                                          `_runci_table_legs` (scripts/run-ci.sh), which reads
                                          a run that reached none of them as red
    resources = { parallelism = 8, mem_gb = 8 }
                                          optional: what one unit of the lane asks of the machine
                                          bx places it on, the processes it runs at once and the
                                          GiB it holds (bx's plan line, `runci_plan.unit`), for a
                                          lane that sizes itself to what it is granted. Both keys,
                                          each a count from 1 to MAX_PARALLELISM / MAX_MEM_GB.
                                          Absent, bx's defaults and what it learned

Every value is on one line (the floor interpreter's reader, `decl_toml.read_decl_toml`).
`wz-lanes/2` added `tier` to `wz-lanes/1`, `wz-lanes/3` added `sample` and `sample_reason`,
`wz-lanes/4` added `cadence`, `wz-lanes/5` the cadence "change" and `cadence_reason`,
`wz-lanes/6` `resources` and `shards`, and `wz-lanes/7` took `shards` back: how many
units a lane runs as is what its lister prints (`runci_plan.PARTED_LANES`), which can follow
what the lane judges, and a count fixed here could not. A `wz-lanes/6` file's `shards` is held
to its own rule and read as nothing.

A tree keeps the declaration it was written in, and a reader comparing an older tree reads it:
a file of an older word of SCHEMAS is read by that word's rules (its keys, its cadences, and a
nightly lane's reason only from `wz-lanes/5`), with the one finding that its word is not
SCHEMA, so `lanes_gate.py` still refuses it in the tree it holds. A word this reader does not
know is read by the newest rules. The legs a tree from before the row tables names are a shell
`LEGS=( ... )` table of `package|scope|features|...` rows; `leg_packages` reads both.

## Interface

    DECL_PATH, SCHEMA, SCHEMAS, CLASSES, NONDET, TIERS, CADENCES, DEFAULT_SAMPLE, MAX_SAMPLE_RUNS
    LaneDecl(id, fn, cls, reason, nondet, decl, packages, legs, tier, sample, sample_reason,
             cadence, cadence_reason, resources)
    sample_rule(entry) -> (runs, passes)         an S lane's sample, DEFAULT_SAMPLE when it
                                                 declares none; None for a D or E lane
    parse(text) -> (list[LaneDecl], list[str])   the entries that read, and one finding per
                                                 breach, each naming the entry and the field
    ids(text) -> list[str]                       every entry's id, read or not
    canonical(entry) -> dict                     the entry as a lane's key holds it (no tier,
                                                 no sample, no cadence nor its reason, no
                                                 resources)
    leg_packages(text) -> list[str]              the package of every leg of a table of legs
    unresolved(entry, tree, is_package) -> list[str]
                                                 what the entry names that the tree does not hold

  python3 scripts/lib/lane_decl.py --selftest
"""

from __future__ import annotations

import re
import sys
from pathlib import Path
from typing import Callable, NamedTuple

# The floor interpreter's TOML reader is a sibling; the callers may run this isolated (`-I`).
sys.path.insert(0, str(Path(__file__).resolve().parent))
from git_tree import MemoryTree, glob_regex  # noqa: E402
from decl_toml import read_decl_toml  # noqa: E402
import row_table  # noqa: E402

DECL_PATH = "scripts/lib/lanes.toml"
#: Every schema word of the declaration, oldest first, and the keys each one added.
_ADDED = {
    "wz-lanes/1": ("id", "fn", "class", "reason", "nondet", "decl", "packages", "legs"),
    "wz-lanes/2": ("tier",),
    "wz-lanes/3": ("sample", "sample_reason"),
    "wz-lanes/4": ("cadence",),
    "wz-lanes/5": ("cadence_reason",),
    "wz-lanes/6": ("resources", "shards"),
    "wz-lanes/7": (),
}
#: The keys a schema word took back from the words before it.
_REMOVED = {
    "wz-lanes/7": ("shards",),
}
SCHEMAS = tuple(_ADDED)
SCHEMA = SCHEMAS[-1]
CLASSES = ("D", "E", "S")
#: When a lane is judged: at the landing of a branch that moves it, or on main after it.
TIERS = ("presubmit", "postsubmit")
#: Which hosted run judges a lane on main: the push run, the change run asked at each commit, or
#: the night alone.
CADENCES = ("push", "change", "nightly")
#: The cadences of `wz-lanes/4`, before the change runs.
_CADENCES_4 = ("push", "nightly")
#: What an S lane's verdict reads that no key can hold (RFC 0001 section 5.5).
NONDET = ("wall-clock", "host-buffers", "scheduler", "interfaces", "cores")
#: An S lane's sample when its entry declares none: (runs, passes), every run must pass.
DEFAULT_SAMPLE = (5, 5)
#: The most runs one sample may ask: the stress sample of a quarantine release (RFC 0001 8.3).
MAX_SAMPLE_RUNS = 60
#: The most processes and GiB one unit may ask: a whole machine of the fleet's largest.
MAX_PARALLELISM = 64
MAX_MEM_GB = 128
#: The most shards a `wz-lanes/6` lane could be cut into.
MAX_SHARDS = 32
_ID = re.compile(r"^[A-Za-z0-9]+$")
_FN = re.compile(r"^layer_[a-z0-9_]+$")
_PACKAGE = re.compile(r"^(?:(?P<ws>[A-Za-z0-9_./-]+):)?(?P<name>\*|[A-Za-z0-9_-]+)$")


class LaneDecl(NamedTuple):
    id: str
    fn: str
    cls: str
    reason: str
    nondet: tuple[str, ...]
    decl: tuple[str, ...]
    packages: tuple[str, ...]
    legs: str
    tier: str
    #: (runs, passes) as the entry declares it; None when it declares none.
    sample: tuple[int, int] | None = None
    sample_reason: str = ""
    cadence: str = "push"
    cadence_reason: str = ""
    #: (parallelism, mem_gb) as the entry declares them; None when it declares none.
    resources: tuple[int, int] | None = None


def _strings(value: object) -> bool:
    return isinstance(value, list) and all(isinstance(x, str) and x for x in value)


def _sample(value: object, cls: object, reason: object) -> tuple[tuple[int, int] | None, list[str]]:
    """An entry's `sample` and `sample_reason` read together: the pair, and what breaks them."""
    bad: list[str] = []
    if not isinstance(reason, str):
        return None, ["`sample_reason` must be a string"]
    if value is None:
        if reason:
            bad.append("`sample_reason` without a `sample` that lets a run fail")
        return None, bad
    if cls != "S":
        return None, ["only class S carries `sample`: a D or E verdict is one run"]
    ints = isinstance(value, dict) and set(value) == {"runs", "passes"} and all(
        isinstance(value[k], int) and not isinstance(value[k], bool) for k in value)
    if not ints:
        return None, ["`sample` must be { runs = <n>, passes = <k> }"]
    runs, passes = value["runs"], value["passes"]
    if not 1 <= passes <= runs <= MAX_SAMPLE_RUNS:
        return None, [f"`sample` needs 1 <= passes <= runs <= {MAX_SAMPLE_RUNS}, got {passes} of {runs}"]
    if passes < runs and not reason.strip():
        bad.append(f"`sample` lets {runs - passes} of {runs} runs fail, and no `sample_reason` says why")
    if passes == runs and reason:
        bad.append("`sample_reason` on a sample whose every run must pass")
    return (runs, passes), bad


def _resources(value: object) -> tuple[tuple[int, int] | None, list[str]]:
    """An entry's `resources`: the pair (parallelism, mem_gb), and what breaks it."""
    if value is None:
        return None, []
    if not isinstance(value, dict) or set(value) != {"parallelism", "mem_gb"}:
        return None, ["`resources` must be { parallelism = <n>, mem_gb = <n> }"]
    parallelism, mem_gb = value["parallelism"], value["mem_gb"]
    if not all(isinstance(v, int) and not isinstance(v, bool) for v in (parallelism, mem_gb)):
        return None, ["`resources` must be { parallelism = <n>, mem_gb = <n> }"]
    if not (1 <= parallelism <= MAX_PARALLELISM and 1 <= mem_gb <= MAX_MEM_GB):
        return None, [f"`resources` needs 1 <= parallelism <= {MAX_PARALLELISM} and 1 <= mem_gb <= "
                      f"{MAX_MEM_GB}, got {parallelism} and {mem_gb}"]
    return (parallelism, mem_gb), []


def _shards(value: object) -> list[str]:
    """What breaks a `wz-lanes/6` entry's `shards`: one shard is the lane run whole."""
    if value is None:
        return []
    if not isinstance(value, int) or isinstance(value, bool) or not 2 <= value <= MAX_SHARDS:
        return [f"`shards` must be a count from 2 to {MAX_SHARDS}, got {value!r}"]
    return []


def sample_rule(entry: LaneDecl) -> tuple[int, int] | None:
    """The sample an S lane is judged by: what it declares, else DEFAULT_SAMPLE. None for a D or
    E lane, whose verdict is one run."""
    if entry.cls != "S":
        return None
    return entry.sample if entry.sample is not None else DEFAULT_SAMPLE


def _rules(schema: object) -> tuple[tuple[str, ...], tuple[str, ...], bool]:
    """The keys, the cadences and whether a nightly lane must say why, of the schema word
    `schema`; the newest word's for a word this reader does not know."""
    at = SCHEMAS.index(schema) if schema in SCHEMAS else len(SCHEMAS) - 1
    taken = {k for word in SCHEMAS[:at + 1] for k in _REMOVED.get(word, ())}
    keys = tuple(k for word in SCHEMAS[:at + 1] for k in _ADDED[word] if k not in taken)
    newest = at == len(SCHEMAS) - 1
    return keys, CADENCES if newest else _CADENCES_4, newest


def parse(text: str) -> tuple[list[LaneDecl], list[str]]:
    """The entries of a declaration and the schema findings (see the docstring), each entry read
    by the rules of the schema word the file states. An entry with a finding is left out of the
    list, so a reader never acts on a half-read entry."""
    try:
        doc = read_decl_toml(text)
    except ValueError as err:
        return [], [f"FIELD {DECL_PATH}: not a declaration this reader knows: {err}"]
    findings: list[str] = []
    if doc.get("schema") != SCHEMA:
        findings.append(f"FIELD {DECL_PATH}: schema is {doc.get('schema')!r}, want {SCHEMA!r}")
    keys, cadences, reasoned = _rules(doc.get("schema"))
    extra = sorted(set(doc) - {"schema", "lane"})
    if extra:
        findings.append(f"FIELD {DECL_PATH}: unknown top-level key(s) {', '.join(extra)}")
    raw = doc.get("lane", [])
    if not isinstance(raw, list) or not raw:
        findings.append(f"FIELD {DECL_PATH}: no [[lane]] entry")
        return [], findings
    out: list[LaneDecl] = []
    seen: dict[str, int] = {}
    for n, entry in enumerate(raw, 1):
        lane = entry.get("id") if isinstance(entry.get("id"), str) else f"#{n}"
        bad: list[str] = []
        unknown = sorted(set(entry) - set(keys))
        if unknown:
            bad.append(f"unknown key(s) {', '.join(unknown)}")
        if not isinstance(entry.get("id"), str) or not _ID.match(entry["id"]):
            bad.append("`id` must be a dispatch id (letters and digits)")
        if not isinstance(entry.get("fn"), str) or not _FN.match(entry["fn"]):
            bad.append("`fn` must name a `layer_...` function")
        cls = entry.get("class")
        if cls not in CLASSES:
            bad.append(f"`class` is {cls!r}, want one of {', '.join(CLASSES)}")
        reason = entry.get("reason", "")
        if not isinstance(reason, str):
            bad.append("`reason` must be a string")
            reason = ""
        if cls in ("E", "S") and not reason.strip():
            bad.append(f"class {cls} needs a `reason`: what the verdict depends on that the key lacks")
        if cls == "D" and reason:
            bad.append("class D carries no `reason`: a D verdict depends on the key alone")
        nondet = entry.get("nondet", [])
        if not _strings(nondet) and nondet != []:
            bad.append("`nondet` must be a list of words")
            nondet = []
        if cls == "S" and not nondet:
            bad.append(f"class S needs `nondet`: one or more of {', '.join(NONDET)}")
        if cls != "S" and nondet:
            bad.append("only class S carries `nondet`")
        strange = [w for w in nondet if w not in NONDET]
        if strange:
            bad.append(f"`nondet` word(s) {', '.join(strange)} not in {', '.join(NONDET)}")
        decl = entry.get("decl", [])
        if not _strings(decl) and decl != []:
            bad.append("`decl` must be a list of globs")
            decl = []
        for pattern in decl:
            try:
                glob_regex(pattern)
            except ValueError as err:
                bad.append(str(err))
        packages = entry.get("packages", [])
        if not _strings(packages) and packages != []:
            bad.append("`packages` must be a list of package names")
            packages = []
        for p in packages:
            if not _PACKAGE.match(p) or p == "*":
                bad.append(f"`packages` entry {p!r} is not <name>, <ws>:<name> or <ws>:*")
        legs = entry.get("legs", "")
        if not isinstance(legs, str):
            bad.append("`legs` must be one path")
            legs = ""
        tier = entry.get("tier", "")
        if tier != "" and tier not in TIERS:
            bad.append(f"`tier` is {tier!r}, want one of {', '.join(TIERS)}")
            tier = ""
        if cls == "S" and tier == "presubmit":
            bad.append("class S is never presubmit: a sample does not gate a landing")
        cadence = entry.get("cadence", "push")
        if cadence not in cadences:
            bad.append(f"`cadence` is {cadence!r}, want one of {', '.join(cadences)}")
            cadence = "push"
        cadence_reason = entry.get("cadence_reason", "")
        if not isinstance(cadence_reason, str):
            bad.append("`cadence_reason` must be one string")
            cadence_reason = ""
        elif reasoned and cadence == "nightly" and not cadence_reason.strip():
            bad.append("a nightly lane says why no change run can judge it: `cadence_reason`")
        elif cadence != "nightly" and cadence_reason:
            bad.append(f"`cadence_reason` on a {cadence} lane, which every run of its cadence judges")
        sample_reason = entry.get("sample_reason", "")
        sample, sample_bad = _sample(entry.get("sample"), cls, sample_reason)
        bad.extend(sample_bad)
        resources, resources_bad = _resources(entry.get("resources"))
        bad.extend(resources_bad)
        if "shards" in keys:
            bad.extend(_shards(entry.get("shards")))
        if lane in seen:
            findings.append(f"DUPLICATE {DECL_PATH}: lane {lane} is declared by entries {seen[lane]} and {n}")
            continue
        seen[lane] = n
        if bad:
            findings.extend(f"FIELD {DECL_PATH}: lane {lane}: {b}" for b in bad)
            continue
        out.append(LaneDecl(entry["id"], entry["fn"], cls, reason, tuple(nondet), tuple(decl),
                            tuple(packages), legs, tier, sample, sample_reason, cadence, cadence_reason,
                            resources))
    return out, findings


def ids(text: str) -> list[str]:
    """The `id` of every `[[lane]]` table, read or not, in order: what an entry claims to declare
    even when a field of it is refused. Empty when the file does not read at all."""
    try:
        doc = read_decl_toml(text)
    except ValueError:
        return []
    raw = doc.get("lane", [])
    if not isinstance(raw, list):
        return []
    return [e["id"] for e in raw if isinstance(e.get("id"), str)]


def canonical(entry: LaneDecl) -> dict:
    """The entry as a lane's key holds it: every field, defaults written out, but the tier, the
    cadence and the sample. The tier and the cadence say when a lane runs, not what it judges, so moving a lane between tiers
    keeps its key and the receipts filed under it. The sample says how many runs make an S lane's
    verdict; an S lane's receipts are never reused (RFC 0001 section 5.5), so the key holds
    nothing a change of it could make stale. The resources say where a unit runs and how wide,
    which its unit holds (`runci_plan.unit`)."""
    return {
        "id": entry.id,
        "fn": entry.fn,
        "class": entry.cls,
        "reason": entry.reason,
        "nondet": list(entry.nondet),
        "decl": list(entry.decl),
        "packages": list(entry.packages),
        "legs": entry.legs,
    }


def split_package(spec: str) -> tuple[str | None, str]:
    """`<ws>:<name>` as (ws, name); a bare name as (None, name)."""
    m = _PACKAGE.match(spec)
    if m is None:
        raise ValueError(f"{spec!r} is not <name>, <ws>:<name> or <ws>:*")
    return m.group("ws"), m.group("name")


#: The legs table of a tree from before the row tables.
_SHELL_LEGS = re.compile(r"(?m)^LEGS=\($(.*?)^\)$", re.S)


def leg_packages(text: str) -> list[str]:
    """The package of every leg of a table of legs, in key order, as `row_table.legs` reads it;
    of a shell `LEGS=( ... )` table, in its order, its rows joined across backslash-newlines as
    bash joins them. ValueError when the text is neither, or a shell row has fewer than three
    fields."""
    m = _SHELL_LEGS.search(text)
    if m is None:
        return [leg.package for leg in row_table.legs(row_table.parse(text))]
    out: list[str] = []
    for line in re.sub(r"\\\n", "", m.group(1)).splitlines():
        row = line.strip()
        if not row.startswith('"'):
            continue
        fields = row[1:row.rindex('"')].split("|")
        if len(fields) < 3 or not fields[0]:
            raise ValueError(f"a LEGS row of fewer than three fields: {row}")
        out.append(fields[0])
    return out


def unresolved(entry: LaneDecl, tree, is_package: Callable[[str], bool]) -> list[str]:
    """What the entry names that the tree does not hold, a line each: a `decl` glob no path matches,
    a `packages` spec or a leg's package `is_package` refuses (`lane_graph.resolve` finds none), a
    `legs` that is no table of legs. The lane's key cannot hold what such a name stood for."""
    out = [f"decl glob `{pattern}` matches no tracked path" for pattern in entry.decl if not tree.glob(pattern)]
    out += [f"package `{spec}` is a local package of no workspace" for spec in entry.packages if not is_package(spec)]
    if not entry.legs:
        return out
    text = tree.text(entry.legs)
    if text is None:
        return [*out, f"legs {entry.legs} is not a tracked file"]
    try:
        names = sorted(set(leg_packages(text)))
    except ValueError as err:
        return [*out, f"legs {entry.legs}: {err}"]
    return out + [f"a row of {entry.legs} runs `{name}`, a local package of no workspace"
                  for name in names if not is_package(name)]


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"lane_decl selftest: {name} FAILED {detail}")
        cases += 1

    good = (
        'schema = "wz-lanes/7"\n\n'
        '[[lane]]\nid = "C1"\nfn = "layer_c1_x"\nclass = "D"\ntier = "presubmit"\npackages = ["crates:*"]\n\n'
        '[[lane]]\nid = "E"\nfn = "layer_e_y"\nclass = "E"\nreason = "zenohd of the machine"\n'
        'decl = ["deploy/**"]\nlegs = "scripts/lib/t.sh"\nresources = { parallelism = 8, mem_gb = 8 }\n\n'
        '[[lane]]\nid = "M"\nfn = "layer_m_z"\nclass = "S"\ntier = "postsubmit"\nreason = "multicast"\nnondet = ["interfaces"]\n'
        'sample = { runs = 5, passes = 5 }\ncadence = "nightly"\ncadence_reason = "one run is 5 h (run 1)"\n'
    )
    entries, findings = parse(good)
    expect("a well-formed declaration reads whole", findings == [] and [e.id for e in entries] == ["C1", "E", "M"], findings)
    expect("defaults are written out", canonical(entries[0])["decl"] == [] and canonical(entries[2])["nondet"] == ["interfaces"])
    # Red if the tier is dropped by the reader, or an absent one is read as a tier.
    expect("a declared tier is read, an absent one is empty", [e.tier for e in entries] == ["presubmit", "", "postsubmit"], entries)
    # Red if `canonical` puts the tier in the key: moving a lane between tiers would move its digest.
    expect("the tier is not part of the key", "tier" not in canonical(entries[0])
           and canonical(entries[0]) == canonical(entries[0]._replace(tier="postsubmit")))
    # Each case names the change that turns it red: the rule in `parse` it exercises.
    for broken, word, what in (
        (good.replace('class = "D"', 'class = "X"'), "FIELD", "the class vocabulary check"),
        (good.replace('reason = "zenohd of the machine"\n', ''), "FIELD", "E requires a reason"),
        (good.replace('class = "D"\n', 'class = "D"\nreason = "r"\n'), "FIELD", "D refuses a reason"),
        (good.replace('nondet = ["interfaces"]\n', ''), "FIELD", "S requires nondet"),
        (good.replace('"interfaces"', '"weather"'), "FIELD", "the nondet vocabulary check"),
        (good.replace('class = "D"\n', 'class = "D"\nnondet = ["cores"]\n'), "FIELD", "only S carries nondet"),
        (good.replace('packages = ["crates:*"]', 'packages = ["*"]'), "FIELD", "a bare * names no workspace"),
        (good.replace('decl = ["deploy/**"]', 'decl = ["/abs/**"]'), "FIELD", "a glob must be relative"),
        (good.replace('fn = "layer_c1_x"\n', 'fn = "layer_c1_x"\nowner = "me"\n'), "FIELD", "unknown keys are refused"),
        (good.replace('id = "E"', 'id = "C1"'), "DUPLICATE", "an id declared twice"),
        (good.replace('"wz-lanes/7"', '"wz-lanes/4"'), "FIELD", "the schema word"),
        (good.replace("mem_gb = 8 }", "mem_gb = 8, disk_gb = 1 }"), "FIELD", "a resources key bx is not asked by"),
        (good.replace("parallelism = 8, ", ""), "FIELD", "resources without parallelism"),
        (good.replace("parallelism = 8", "parallelism = 0"), "FIELD", "no process at all"),
        (good.replace("mem_gb = 8", f"mem_gb = {MAX_MEM_GB + 1}"), "FIELD", "memory above MAX_MEM_GB"),
        (good.replace("parallelism = 8", f"parallelism = {MAX_PARALLELISM + 1}"), "FIELD",
         "processes above MAX_PARALLELISM"),
        (good.replace("resources = { parallelism = 8, mem_gb = 8 }", "resources = 8"), "FIELD",
         "resources that are no table"),
        (good.replace("mem_gb = 8 }\n", "mem_gb = 8 }\nshards = 3\n"), "FIELD", "shards, which wz-lanes/7 took back"),
        (good.replace('cadence_reason = "one run is 5 h (run 1)"\n', ''), "FIELD", "a nightly lane says why"),
        (good.replace('cadence = "nightly"', 'cadence = "change"'), "FIELD", "a reason on a lane a change run judges"),
        (good.replace('cadence_reason = "one run is 5 h (run 1)"', 'cadence_reason = 5'), "FIELD",
         "a reason that is no string"),
        (good.replace('cadence = "nightly"', 'cadence = "weekly"'), "FIELD", "the cadence vocabulary check"),
        (good.replace('tier = "presubmit"', 'tier = "nightly"'), "FIELD", "the tier vocabulary check"),
        (good.replace('tier = "postsubmit"', 'tier = "presubmit"'), "FIELD", "S is never presubmit"),
        (good.replace('class = "D"\n', 'class = "D"\nsample = { runs = 5, passes = 5 }\n'), "FIELD",
         "only S carries a sample"),
        (good.replace("passes = 5 }", "passes = 6 }"), "FIELD", "passes above runs"),
        (good.replace("runs = 5, passes = 5", "runs = 61, passes = 61"), "FIELD", "runs above MAX_SAMPLE_RUNS"),
        (good.replace("runs = 5, passes = 5", "runs = 0, passes = 0"), "FIELD", "an empty sample"),
        (good.replace("passes = 5 }", "passes = 4 }"), "FIELD", "a fail tolerated with no sample_reason"),
        (good.replace("passes = 5 }\n", 'passes = 5 }\nsample_reason = "r"\n'), "FIELD",
         "a sample_reason on a sample every run must pass"),
        (good.replace("sample = { runs = 5, passes = 5 }\n", 'sample_reason = "r"\n'), "FIELD",
         "a sample_reason with no sample"),
        (good.replace("sample = { runs = 5, passes = 5 }", "sample = 5"), "FIELD", "a sample that is no table"),
        (good.replace("passes = 5 }", "passes = 5, seed = 1 }"), "FIELD", "a sample key that is not runs or passes"),
    ):
        got, found = parse(broken)
        expect(f"refused: {what}", any(f.startswith(word) for f in found), found)
    # Red if the declared sample is dropped, a widened one is refused with its reason, or an S lane
    # that declares none is not given DEFAULT_SAMPLE.
    expect("a declared sample is read", sample_rule(entries[2]) == (5, 5) and entries[2].sample == (5, 5), entries[2])
    widened, found = parse(good.replace("passes = 5 }\n", 'passes = 4 }\nsample_reason = "one host in five drops multicast"\n'))
    expect("a sample that lets a run fail reads with its reason",
           found == [] and widened[2].sample == (5, 4) and widened[2].sample_reason.startswith("one host"), found)
    bare, found = parse(good.replace("sample = { runs = 5, passes = 5 }\n", ""))
    expect("an S lane with no sample is judged by the default",
           found == [] and bare[2].sample is None and sample_rule(bare[2]) == DEFAULT_SAMPLE, found)
    expect("a D or E lane has no sample", sample_rule(entries[0]) is None and sample_rule(entries[1]) is None)
    # Red if `canonical` puts the sample in the key: S receipts are never reused, so it keeps nothing.
    expect("the sample is not part of the key", canonical(entries[2]) == canonical(widened[2]))
    # Red if the declared cadence is dropped, or an absent one is read as anything but "push".
    expect("a declared cadence is read, an absent one is push", [e.cadence for e in entries] == ["push", "push", "nightly"], entries)
    # Red if `canonical` puts the cadence in the key: a lane moved to the nightly run keeps its receipts.
    expect("the cadence is not part of the key", canonical(entries[2]) == canonical(entries[2]._replace(cadence="push")))
    # Red if a nightly lane that gates a landing is refused: the fleet judges it at the landing
    # whatever the hosted cadence, and a push holds only six runners (ci.yml, PUSH TIER).
    gating, found = parse(good.replace('tier = "presubmit"', 'tier = "presubmit"\ncadence = "change"'))
    expect("a presubmit lane may be judged by the change runs",
           found == [] and (gating[0].tier, gating[0].cadence) == ("presubmit", "change"), found)
    expect("a nightly lane's reason is read, and is not part of the key",
           entries[2].cadence_reason.startswith("one run is")
           and canonical(entries[2]) == canonical(entries[2]._replace(cadence_reason="")), entries[2])
    # Red if the declared resources are dropped, or an entry that declares none is given any: an
    # absent one leaves bx its defaults.
    expect("declared resources are read, absent ones are None",
           [e.resources for e in entries] == [None, (8, 8), None], entries)
    # Red if `canonical` puts them in the key: the unit holds the resources.
    expect("the resources are not part of the key", canonical(entries[1]) == canonical(entries[1]._replace(resources=None)))
    expect("an entry with a finding is left out", [e.id for e in parse(good.replace('class = "D"', 'class = "X"'))[0]] == ["E", "M"])
    legs = row_table.legs_text(["wz-b|lane|f|", "wz-a|hook|f1,f2|filt"])
    expect("a table's legs are read in key order", leg_packages(legs) == ["wz-a", "wz-b"], leg_packages(legs))
    held = MemoryTree({"docs/a.md": "a\n", "legs.toml": legs}, {})
    entry = entries[0]._replace(decl=("docs/**",), packages=(".:wz-a",), legs="legs.toml")
    known = {".:wz-a", "wz-a", "wz-b"}.__contains__
    expect("an entry whose names the tree holds has nothing unresolved", unresolved(entry, held, known) == [],
           unresolved(entry, held, known))
    # Red if a glob, a package, a leg table or a leg's package that names nothing is passed over.
    for stale, knows, word in ((entry._replace(decl=("docs/**", "gone/**")), known, "decl glob `gone/**`"),
                               (entry._replace(packages=(".:wz-a", "crates:wz-a")), known, "package `crates:wz-a`"),
                               (entry._replace(legs="gone.toml"), known, "legs gone.toml is not"),
                               (entry._replace(legs="docs/a.md"), known, "legs docs/a.md: "),
                               (entry, {".:wz-a", "wz-a"}.__contains__, "runs `wz-b`")):
        got = unresolved(stale, held, knows)
        expect(f"what the tree does not hold is said: {word}", len(got) == 1 and word in got[0], got)
    for bad in ('# h\n\n"wz-a:*:0" = "wz-a|hook"\n', "no table\n"):
        try:
            leg_packages(bad)
        except ValueError:
            cases += 1
        else:
            raise AssertionError(f"lane_decl selftest: legs text {bad!r} was read")
    # A tree keeps the declaration it was written in; a reader that compares it reads each
    # entry by the rules of the schema word the file states. Red if an older word is read by the
    # newest rules, which leave out every nightly lane of a wz-lanes/4 tree for want of a reason.
    old4 = (good.replace('"wz-lanes/7"', '"wz-lanes/4"').replace('cadence_reason = "one run is 5 h (run 1)"\n', '')
            .replace("resources = { parallelism = 8, mem_gb = 8 }\n", ""))
    past, found = parse(old4)
    expect("a wz-lanes/4 declaration reads by its own rules",
           [e.id for e in past] == ["C1", "E", "M"] and past[2].cadence == "nightly"
           and found == ["FIELD scripts/lib/lanes.toml: schema is 'wz-lanes/4', want 'wz-lanes/7'"], found)
    # Red if a wz-lanes/5 tree is read by the newest rules: its lanes would be given keys it
    # never declared, or an entry naming them would read.
    old6 = good.replace('"wz-lanes/7"', '"wz-lanes/6"').replace("mem_gb = 8 }\n", "mem_gb = 8 }\nshards = 3\n")
    # Red if a wz-lanes/6 tree's shards are refused, or read as anything a reader acts on: the
    # key took them back, and a tree before that still plans and keys as the newest reads it.
    got, found = parse(old6)
    expect("a wz-lanes/6 declaration reads its shards as nothing",
           [e.id for e in got] == ["C1", "E", "M"] and len(found) == 1 and not hasattr(got[1], "shards")
           and [canonical(e) for e in got] == [canonical(e) for e in entries], found)
    # Red if a wz-lanes/6 file's shards are not held to the rule they were written under.
    for value, what in (("1", "one shard, which is the lane whole"), (str(MAX_SHARDS + 1), "shards above MAX_SHARDS"),
                        ('"3"', "shards that are no count"), ("true", "shards that are a boolean")):
        got, found = parse(old6.replace("shards = 3", f"shards = {value}"))
        expect(f"refused by wz-lanes/6: {what}", "E" not in [e.id for e in got]
               and any(f.startswith("FIELD scripts/lib/lanes.toml: lane E: `shards`") for f in found), found)
    old5 = old6.replace('"wz-lanes/6"', '"wz-lanes/5"')
    got, found = parse(old5)
    expect("a wz-lanes/5 declaration refuses the resources and shards it did not know",
           [e.id for e in got] == ["C1", "M"] and any(f.startswith("FIELD scripts/lib/lanes.toml: lane E: unknown key(s) "
                                                                     "resources, shards") for f in found), found)
    got, found = parse(old5.replace("resources = { parallelism = 8, mem_gb = 8 }\nshards = 3\n", ""))
    expect("a wz-lanes/5 declaration without them reads whole",
           [e.id for e in got] == ["C1", "E", "M"] and len(found) == 1, found)
    expect("an entry read by an older word keys as the newest reads it",
           [canonical(e) for e in past] == [canonical(e) for e in entries])
    for broken, what in (
        (old4.replace('cadence = "nightly"', 'cadence = "change"'), "a cadence wz-lanes/4 did not know"),
        (old4.replace('cadence = "nightly"', 'cadence = "nightly"\ncadence_reason = "r"'), "a key wz-lanes/4 did not know"),
        (old4.replace('"wz-lanes/4"', '"wz-lanes/3"'), "a cadence in wz-lanes/3"),
        (old4.replace('"wz-lanes/4"', '"wz-lanes/2"').replace('cadence = "nightly"\n', ''), "a sample in wz-lanes/2"),
        (old4.replace('"wz-lanes/4"', '"wz-lanes/1"').replace('cadence = "nightly"\n', '')
         .replace('sample = { runs = 5, passes = 5 }\n', ''), "a tier in wz-lanes/1"),
    ):
        got, found = parse(broken)
        expect(f"refused by its own word: {what}", "M" not in [e.id for e in got]
               and any(f.startswith("FIELD scripts/lib/lanes.toml: lane M:") for f in found), found)
    first = ('schema = "wz-lanes/1"\n\n[[lane]]\nid = "C1"\nfn = "layer_c1_x"\nclass = "D"\npackages = ["crates:*"]\n\n'
             '[[lane]]\nid = "M"\nfn = "layer_m_z"\nclass = "S"\nreason = "multicast"\nnondet = ["interfaces"]\n')
    got, found = parse(first)
    expect("a wz-lanes/1 declaration reads by its own rules",
           [(e.id, e.tier, e.cadence) for e in got] == [("C1", "", "push"), ("M", "", "push")] and len(found) == 1, found)
    got, found = parse(good.replace('"wz-lanes/7"', '"wz-lanes/9"'))
    expect("a word this reader does not know is read by the newest rules, and refused",
           [e.id for e in got] == ["C1", "E", "M"] and found[0].endswith("want 'wz-lanes/7'"), found)
    # The legs a tree from before the row tables names are a shell `LEGS=( ... )` table. Red if
    # that table is no longer read, which leaves its lane without the packages its legs build.
    shell = 'x\nLEGS=(\n    # a comment\n    "wz-a|hook|f1,\\\n        f2|filt"\n    "wz-b|lane||"\n)\n'
    expect("a shell table's rows are read across continuations, in order",
           leg_packages(shell) == ["wz-a", "wz-b"], leg_packages(shell))
    try:
        leg_packages('LEGS=(\n    "wz-a|hook"\n)\n')
    except ValueError:
        cases += 1
    else:
        raise AssertionError("lane_decl selftest: a shell row of two fields was read")
    try:
        leg_packages('LEGS=(\n    "\n)\n')
    except ValueError:
        cases += 1
    else:
        raise AssertionError("lane_decl selftest: a shell row of one quote was read")
    expect("ids lists an entry a finding left out", ids(good.replace('class = "D"', 'class = "X"')) == ["C1", "E", "M"])
    expect("a package spec splits at its workspace", split_package("deploy/x:wz-y") == ("deploy/x", "wz-y") and split_package("wz-y") == (None, "wz-y"))
    print(f"lane_decl selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    print("usage: lane_decl.py --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
