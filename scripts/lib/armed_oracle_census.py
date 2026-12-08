#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The gate is its port, run as scripts/wz-verify.sh armed_oracle_census by
# every caller of the gate. This file stays for the modules that import it
# until they are ported: lib/runci_plan.py.

"""R2208 (no register item) — WHAT A MACHINE MUST ALREADY HAVE for the lanes
`run-ci.sh` arms, and a way to ASK a machine whether it has them.

Closes item 562 of the unregistered register, which lives outside this
repository -- which is why the citation above reads "no register item", the
same way `feature_public_surface_census.py` does for 532 and
`cdylib_soname_gate.py` for 521. The item is named in full below, which is what
a reader grepping for it will find.

## The failure this ends

`run-ci.sh` arms three adjudicators with a `WZ_*_REQUIRE=1` prefix. Each of
those tests SKIPS when its oracle is absent and the flag turns that skip into a
failure, which is right: a skip prints `ok`, and "the oracle was absent" must
not read as "the subject was right". The arming is a statement that the runner
HAS the oracle -- and the only runner anybody checked was the hosted one.
`ci.yml` installs `libpcap-dev`, `tcpdump` and `netbase` for exactly this, with
a comment beside the leg saying "this job installs libpcap's headers so the
flag is a statement rather than a gamble".

The remote build fleet is a different runner and nothing carried the statement
to it. MEASURED on 2026-08-31: `/usr/include/pcap/dlt.h` was absent on all
three build hosts, so `run-ci.sh --layer C1bn` could not complete ANYWHERE off
the hosted runner -- and because the adjudicator sits early in that lane, the
legs after it never ran at all. R2207 had to judge its own new gate by running
it OUTSIDE the lane, which is the shape this file exists to stop being
necessary.

## What it checks, and what it can ASK

Two different questions, deliberately two modes:

  * `--check`  -- CLASSIFICATION, and it is machine-independent, so a lane can
                  run it anywhere. Every arming in `run-ci.sh` is accounted
                  for; every row names a test that really reads its flag; and
                  every oracle a row declares OCCURS IN THAT TEST'S SOURCE, so
                  a row cannot drift from the default it claims to describe.
  * `--probe`  -- PRESENCE, here or on another machine (`--host <alias>`, over
                  ssh). This is the question a person has before spending
                  minutes sending a lane somewhere, and before this file there
                  was no way to ask it except by running the lane and reading
                  the failure.

## The population is DERIVED, and what it cannot see is REFUSED

An arming is `WZ_..._REQUIRE=1` immediately followed by `cargo` -- an
environment prefix on a `cargo test`, which is the shape run-ci.sh uses and the
only one that arms on EVERY runner rather than being set by a hosted job's
`env:`. That pattern is narrow on purpose, so the gate does not have to guess
at shell context.

Narrow leaves a hole, and the hole is closed rather than stated: every OTHER
`WZ_..._REQUIRE=1` in the file has to be prose ABOUT an arming, and
`unclassifiable()` decides that POSITIONALLY -- the line is a `#` comment, or
the occurrence sits inside something being echoed. Anything else is a FINDING.
So an arming written some other way (an `env WZ_..._REQUIRE=1 bash …` prefix,
say) does not slip past unnoticed; it fails until somebody teaches this file
the shape or moves it into a comment.

Positional, and not a list of the English words a sentence about a flag tends
to use, which is what stood here first. A word list is an exemption table:
an arming phrased unfamiliarly would have to be added to it, and adding to it
is indistinguishable from excusing a real arming. WHERE the text sits is a
fact about the script instead of a judgement about English. That reasoning is
recorded on `unclassifiable()` itself; this paragraph described the discarded
design for long enough that R2250 built a gate to stop prose naming machinery
the code does not have.

## Why the oracle kinds are a CLOSED set of three

`file`, `program` and `python-module` (a module `python3` can import, which a
`program` row for `python3` alone would let a machine pass without), and each is
exactly testable with one command on any machine -- which is what makes
`--probe --host` possible at all. A kind whose
presence could not be decided by a shell one-liner would be a row nobody could
check remotely, and this file would be back to prose.
"""

from __future__ import annotations

import argparse
import pathlib
import re
import shlex
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import test_sources  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
RUN_CI = ROOT / "scripts" / "run-ci.sh"
TESTS = ROOT / "crates" / "wz-integration-tests" / "tests"

#: An ARMING: the env prefix on a `cargo test`, which is how `run-ci.sh` turns
#: an adjudicator's skip into a failure on every runner.
ARMING = re.compile(r"\b(WZ_[A-Z0-9_]*REQUIRE[A-Z0-9_]*)=1\s+cargo\b")

#: Every occurrence of the same assignment, armings included. The difference
#: between this and the one above is what the prose test has to account for.
ANY_ASSIGN = re.compile(r"\b(WZ_[A-Z0-9_]*REQUIRE[A-Z0-9_]*)=1\s+(\S+)")

#: R4401 (no register item) -- a NESTED-LANE arming: the flag prefixed on a run of
#: another layer of this script, as Layer Ero's
#: `WZ_PICO_REQUIRE=1 bash scripts/run-ci.sh --layer Ewire`.
#: It states for one inner run what a hosted job's `env:` states for a whole job
#: (Layer Ero runs Layer Ewire under WZ_PICO_REQUIRE in a read-only checkout), so it
#: is held to that statement and not to a row: `check()` accepts it only when
#: `ci.yml` arms the same flag in an `env:` block, when the flag has no row here
#: (a row's oracles are machine packages the fleet plan reads from the cargo shape
#: only, so a nested arming of such a flag would place the lane blind), and when
#: `run-ci.sh` registers layer L.
NESTED = re.compile(
    r"\b(WZ_[A-Z0-9_]*REQUIRE[A-Z0-9_]*)=1\s+bash\s+scripts/run-ci\.sh\s+--layer\s+([A-Za-z0-9_]+)"
)
CI_YML = ROOT / ".github" / "workflows" / "ci.yml"

#: `flag -> (test file, oracles)`. An oracle is `("file", path)`,
#: `("program", name)` or `("python-module", name)`. The test file is a name
#: under `wz-integration-tests/tests`, or, when it holds a `/`, a path under
#: `crates/` (a test of another crate that needs a host capability).
#:
#: The rows are declared and NOT believed: `--check` requires each oracle's
#: string to occur in the named test's own source, so a default that moves in
#: the test takes this row red with it. That is the same shape
#: `feature_public_surface_census.py` uses on the diagnostic axis's reason
#: tables, and for the same reason -- a table beside the code it describes ages
#: silently otherwise.
ROWS: dict[str, tuple[str, tuple[tuple[str, str], ...]]] = {
    "WZ_TCPDUMP_REQUIRE": (
        "bsd_af_tcpdump_adjudicator.rs",
        (("program", "tcpdump"),),
    ),
    "WZ_DLT_HEADER_REQUIRE": (
        "pcap_dlt_header_adjudicator.rs",
        (("file", "/usr/include/pcap/dlt.h"),),
    ),
    "WZ_PROTO_REGISTRY_REQUIRE": (
        "ip_protocol_opinion_split.rs",
        (("file", "/etc/protocols"), ("program", "tcpdump")),
    ),
    # The `.proto` door judged by `protoc`. Two oracles because Debian splits
    # them: the compiler is `protobuf-compiler` and the `descriptor.proto` it
    # needs to print a descriptor is in `libprotobuf-dev`.
    "WZ_PROTOC_REQUIRE": (
        "proto_door_protoc_oracle.rs",
        (
            ("program", "protoc"),
            ("file", "/usr/include/google/protobuf/descriptor.proto"),
        ),
    ),
    # The generated session-slot table compared with the deploy file through the
    # deploy validator, which is a python3 program that imports PyYAML. Two
    # oracles because `python3` can be present without the module (the hosted
    # macOS and Windows legs are exactly that), and the module is the one a
    # `python3` row alone would let a machine pass without.
    "WZ_DEPLOY_REPORT_REQUIRE": (
        "wz-session-core/tests/it/files/session_slot_pool_deploy.rs",
        (("program", "python3"), ("python-module", "yaml")),
    ),
    # The nanopb size arithmetic held to nanopb's own generator
    # (`scripts/nanopb-reference-sizes.sh --generate`, then the test armed). Three
    # oracles: `python3`, the module `ensurepip` (Debian ships `venv` without it
    # unless `python3-venv` is installed, and `import venv` alone passes without it,
    # which is why the module named is the one `python3 -m venv` actually needs), and
    # the `descriptor.proto` the test reads. The two pinned PyPI packages need the
    # network, and the census has no oracle kind for a network.
    "WZ_NANOPB_REFERENCE_REQUIRE": (
        "wz-capture/src/proto_nanopb_tests.rs",
        (
            ("program", "python3"),
            ("python-module", "ensurepip"),
            ("file", "/usr/include/google/protobuf/descriptor.proto"),
        ),
    ),
    # The two forms of the pico library (one, and the core with its additional library) compiled
    # by `scripts/pico-additional-forms.sh` and driven by one C scenario each: the test builds the
    # scenario with the host's C compiler (`CC`, `cc` by default) against each form's headers.
    "WZ_PICO_FORMS_REQUIRE": (
        "wz-integration-tests/tests/it/files/pico_additional_split_wire.rs",
        (("program", "cc"),),
    ),
}

KINDS = ("file", "program", "python-module")

#: The Debian package that provides each `file` and `python-module` oracle, so a machine can be
#: ASKED for it by package: `runci_plan.py` puts these on a unit's plan line and bx gives the unit
#: only to a machine whose dpkg lists them. A `program` oracle is asked for by its name on PATH
#: and needs no entry. `--check` refuses a `file` or `python-module` oracle with no provider here
#: (a lane could then be placed on a machine that lacks it) and a provider no row's oracle names.
PROVIDED_BY: dict[tuple[str, str], str] = {
    ("file", "/usr/include/pcap/dlt.h"): "libpcap-dev",
    ("file", "/etc/protocols"): "netbase",
    ("file", "/usr/include/google/protobuf/descriptor.proto"): "libprotobuf-dev",
    ("python-module", "yaml"): "python3-yaml",
    ("python-module", "ensurepip"): "python3-venv",
}


def requirements(flag: str) -> tuple[list[str], list[str]]:
    """What a machine is asked for so a lane arming `flag` can run there: the commands its
    `program` oracles name, and the packages that provide its `file` and `python-module` ones."""
    _test, oracles = ROWS[flag]
    commands = [name for kind, name in oracles if kind == "program"]
    packages = [PROVIDED_BY[(kind, name)] for kind, name in oracles if kind != "program"]
    return commands, packages


def test_path(test: str) -> pathlib.Path:
    """A row's test file: a bare name is in `wz-integration-tests/tests`."""
    if "/" in test:
        return ROOT / "crates" / test
    # A bare name, wherever the crate keeps the file (`tests/<name>.rs`, or a merged module).
    return test_sources.locate(TESTS, pathlib.PurePosixPath(test).stem) or TESTS / test


def armings(text: str) -> set[str]:
    return set(ARMING.findall(text))


def unclassifiable(text: str) -> list[tuple[int, str, str]]:
    """Assignments that are neither an arming nor prose ABOUT one.

    Prose is decided POSITIONALLY -- the line is a `#` comment, or the
    occurrence sits inside something being `echo`ed -- and not by the English
    word that follows. A word list was the first shape here and it is the wrong
    one: it is an exemption table, so an arming written in an unfamiliar phrase
    would have to be added to it, and adding to it is indistinguishable from
    excusing a real arming. Where the text SITS is a fact about the script.
    """
    out: list[tuple[int, str, str]] = []
    for number, line in enumerate(text.split("\n"), 1):
        nested = {n.start() for n in NESTED.finditer(line)}
        for m in ANY_ASSIGN.finditer(line):
            if m.group(2).startswith("cargo") or m.start() in nested:
                continue
            if line.lstrip().startswith("#") or "echo " in line[: m.start()]:
                continue
            out.append((number, m.group(1), m.group(2)))
    return out


def nested_armings(text: str) -> list[tuple[int, str, str]]:
    """`(line, flag, layer)` for every nested-lane arming (`NESTED`) outside a comment."""
    out: list[tuple[int, str, str]] = []
    for number, line in enumerate(text.split("\n"), 1):
        if line.lstrip().startswith("#"):
            continue
        for m in NESTED.finditer(line):
            if "echo " in line[: m.start()]:
                continue
            out.append((number, m.group(1), m.group(2)))
    return out


def nested_findings(text: str, ci_text: str) -> list[str]:
    """What a nested-lane arming owes: the hosted statement, no row, a real layer."""
    findings: list[str] = []
    for number, flag, layer in nested_armings(text):
        if flag in ROWS:
            findings.append(
                f"run-ci.sh:{number}: `{flag}=1` arms a nested run of Layer {layer}, and "
                f"`{flag}` has a row of machine oracles here. The fleet plan reads those "
                f"only from the `cargo` shape, so this lane would be placed on a machine "
                f"nobody asked for them; arm it on the `cargo` call instead."
            )
        if not re.search(rf"^\s*{flag}:\s*[\"']?1[\"']?\s*$", ci_text, re.M):
            findings.append(
                f"run-ci.sh:{number}: `{flag}=1` arms a nested run of Layer {layer}, and no "
                f"`env:` block of ci.yml arms `{flag}`. A nested arming is accepted as the "
                f"statement a hosted job already makes for the whole job; with no such job "
                f"it is a new demand on the machine that no row states."
            )
        if not re.search(rf"^\s*run_layer\s+{re.escape(layer)}\s", text, re.M):
            findings.append(
                f"run-ci.sh:{number}: `{flag}=1` arms a nested run of Layer {layer}, which "
                f"run-ci.sh does not register with `run_layer`; the inner run selects nothing."
            )
    return findings


def probe_command(kind: str, name: str) -> str:
    if kind == "file":
        return f"test -r {shlex.quote(name)}"
    if kind == "python-module":
        return f"python3 -c {shlex.quote('import ' + name)} >/dev/null 2>&1"
    return f"command -v {shlex.quote(name)} >/dev/null 2>&1"


def check() -> int:
    findings: list[str] = []
    try:
        text = RUN_CI.read_text(encoding="utf-8")
    except OSError as err:
        print(f"armed-oracle: FAIL -- {RUN_CI} is unreadable ({err})")
        return 1

    found = armings(text)
    if not found:
        print(
            "armed-oracle: FAIL -- `run-ci.sh` arms no adjudicator at all. "
            "Every assertion below is about a population, and an empty one "
            "agrees with everything; if the last arming has genuinely gone, "
            "this floor comes down in the same commit that removed it."
        )
        return 1

    for flag in sorted(found - set(ROWS)):
        findings.append(
            f"`run-ci.sh` arms `{flag}` on every runner and no row here says "
            f"what that runner must already have. An armed flag is a statement "
            f"about the MACHINE, and item 562 is what an unstated one cost: a "
            f"whole lane that could not complete anywhere off the hosted job."
        )
    for flag in sorted(set(ROWS) - found):
        findings.append(
            f"`{flag}` has a row here and `run-ci.sh` no longer arms it with a "
            f"`cargo` invocation. Delete the row: a requirement nothing "
            f"imposes is a demand on every machine for no reason."
        )
    for number, flag, nxt in unclassifiable(text):
        findings.append(
            f"run-ci.sh:{number}: `{flag}=1` is followed by `{nxt}` on a line "
            f"that is neither a comment nor an `echo`, so it is not prose "
            f"about the flag -- and it does not prefix `cargo`, so this gate "
            f"cannot read it as an arming either. It will not guess: teach it "
            f"the shape, or the population it walks is smaller than the "
            f"file's, which is item 562 arriving again."
        )
    try:
        ci_text = CI_YML.read_text(encoding="utf-8")
    except OSError as err:
        ci_text = ""
        if nested_armings(text):
            findings.append(f"{CI_YML} is unreadable ({err}), so no nested arming can be held to it")
    findings.extend(nested_findings(text, ci_text))

    for flag, (test, oracles) in sorted(ROWS.items()):
        path = test_path(test)
        if not path.is_file():
            findings.append(f"`{flag}`'s row names `{test}`, which is not a file")
            continue
        body = path.read_text(encoding="utf-8")
        if flag not in body:
            findings.append(
                f"`{flag}`'s row names `{test}` and that source never mentions "
                f"the flag. The row would then describe a test that does not "
                f"consult it."
            )
        if not oracles:
            findings.append(
                f"`{flag}` is armed and its row names no oracle. There is no "
                f"'needs nothing' here: a flag that turns a skip into a "
                f"failure does so because something has to be present."
            )
        for kind, name in oracles:
            if kind not in KINDS:
                findings.append(f"`{flag}` declares oracle kind `{kind}`, not in {KINDS}")
                continue
            if name not in body:
                findings.append(
                    f"`{flag}` declares the {kind} `{name}` and `{test}` does "
                    f"not name it. The row has drifted from the default the "
                    f"test actually reaches for, which is the direction that "
                    f"sends somebody to provision the wrong thing."
                )
            if kind != "program" and (kind, name) not in PROVIDED_BY:
                findings.append(
                    f"`{flag}` declares the {kind} `{name}` and PROVIDED_BY names no Debian "
                    f"package for it, so a fleet unit arming the flag cannot ask a machine "
                    f"for it and may be placed where it is absent."
                )

    named = {(kind, name) for _t, oracles in ROWS.values() for kind, name in oracles}
    for kind, name in sorted(set(PROVIDED_BY) - named):
        findings.append(
            f"PROVIDED_BY names a package for the {kind} `{name}` and no row's oracle is "
            f"that {kind}. Delete the entry: it asks every machine for a package nothing needs."
        )

    if findings:
        print(f"armed-oracle: FAIL -- {len(findings)} finding(s)")
        for f in findings:
            print(f"  {f}")
        return 1

    total = sum(len(o) for _t, o in ROWS.values())
    print(
        f"  armed-oracle: {len(found)} adjudicator(s) armed on every runner by "
        f"`run-ci.sh`, each naming the test that reads it and the {total} "
        f"oracle(s) that machine must already have -- every one of them found "
        f"in that test's own source; {len(nested_armings(text))} nested-lane arming(s), "
        f"each a flag a hosted job arms. `--probe [--host H]` asks a machine."
    )
    return 0


def run_probe(kind: str, name: str, host: str | None) -> bool:
    """Is this oracle present, here or on `host`? One shell command either way."""
    cmd = probe_command(kind, name)
    argv = (
        ["ssh", "-o", "ConnectTimeout=10", host, cmd] if host else ["bash", "-c", cmd]
    )
    return subprocess.run(argv, capture_output=True).returncode == 0


def probe(host: str | None) -> int:
    # The anti-vacuity floor, and `--probe` needs its own: `--check` has one
    # over the ARMINGS and this walks the ROWS, so an emptied table would print
    # "has every oracle" over nothing at all -- a green that means the opposite
    # of what a reader takes from it.
    if not ROWS:
        print(
            "armed-oracle: FAIL -- no row to probe. This mode answers 'can "
            "this machine run the armed lanes', and over an empty table the "
            "answer is always yes and always worthless."
        )
        return 1
    missing: list[str] = []
    seen: set[tuple[str, str]] = set()
    for flag, (_test, oracles) in sorted(ROWS.items()):
        for kind, name in oracles:
            if (kind, name) in seen:
                continue
            seen.add((kind, name))
            ok = run_probe(kind, name, host)
            print(f"  {'present' if ok else 'ABSENT ':8s} {kind:13s} {name}")
            if not ok:
                missing.append(f"{kind} {name} (armed by {flag})")
    where = host or "this machine"
    if missing:
        print(
            f"armed-oracle: {where} is MISSING {len(missing)} oracle(s), so "
            f"any lane arming them fails there rather than skipping:"
        )
        for m in missing:
            print(f"  {m}")
        print(
            "  On a Debian-family host: `sudo apt-get install -y libpcap-dev "
            "tcpdump netbase python3-yaml` covers the pcap, tcpdump and "
            "PyYAML rows this file declares."
        )
        return 1
    print(f"  armed-oracle: {where} has every oracle the armed lanes demand")
    return 0


def selftest() -> int:
    """Drive each refusal, past controls that must NOT be refused."""
    global ROWS, PROVIDED_BY
    real_rows = dict(ROWS)
    cases: list[tuple[str, str, dict, str]] = [
        (
            "an arming with no row",
            "WZ_NEW_REQUIRE=1 cargo test\nWZ_TCPDUMP_REQUIRE=1 cargo test\n",
            {"WZ_TCPDUMP_REQUIRE": real_rows["WZ_TCPDUMP_REQUIRE"]},
            "no row here says",
        ),
        (
            "a row nothing arms",
            "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
            real_rows,
            "no longer arms it",
        ),
        (
            "an assignment in neither shape",
            "WZ_TCPDUMP_REQUIRE=1 cargo test\nWZ_TCPDUMP_REQUIRE=1 bash foo\n",
            {"WZ_TCPDUMP_REQUIRE": real_rows["WZ_TCPDUMP_REQUIRE"]},
            "cannot read it as an arming",
        ),
        (
            "an oracle the test does not name",
            "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
            {
                "WZ_TCPDUMP_REQUIRE": (
                    "bsd_af_tcpdump_adjudicator.rs",
                    (("program", "wireshark"),),
                )
            },
            "does not name it",
        ),
        (
            "a row naming no oracle",
            "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
            {"WZ_TCPDUMP_REQUIRE": ("bsd_af_tcpdump_adjudicator.rs", ())},
            "names no oracle",
        ),
        (
            "a file oracle with no package",
            "WZ_TCPDUMP_REQUIRE=1 cargo test\n",
            {
                "WZ_TCPDUMP_REQUIRE": (
                    "bsd_af_tcpdump_adjudicator.rs",
                    (("program", "tcpdump"), ("file", "/nonexistent/armed-oracle/x.h")),
                )
            },
            "names no Debian package",
        ),
        (
            "a nested arming no hosted job states",
            # Each nested fixture shares one source line with a `run_layer` statement:
            # `decline_arming_gate.py` reads a source line that OPENS with a run of
            # run-ci.sh as a caller, and a fixture string is not one.
            "WZ_TCPDUMP_REQUIRE=1 cargo test\n"
            "run_layer Ewire layer_e\nWZ_NOWHERE_REQUIRE=1 bash scripts/run-ci.sh --layer Ewire\n",
            {"WZ_TCPDUMP_REQUIRE": real_rows["WZ_TCPDUMP_REQUIRE"]},
            "no `env:` block of ci.yml",
        ),
        (
            "a nested arming of a flag with a row",
            "WZ_TCPDUMP_REQUIRE=1 cargo test\n"
            "run_layer Ewire layer_e\nWZ_TCPDUMP_REQUIRE=1 bash scripts/run-ci.sh --layer Ewire\n",
            {"WZ_TCPDUMP_REQUIRE": real_rows["WZ_TCPDUMP_REQUIRE"]},
            "has a row of machine oracles",
        ),
        (
            "a nested arming of an unregistered layer",
            "WZ_TCPDUMP_REQUIRE=1 cargo test\n"
            "run_layer Ewire layer_e\nWZ_PICO_REQUIRE=1 bash scripts/run-ci.sh --layer Nowhere\n",
            {"WZ_TCPDUMP_REQUIRE": real_rows["WZ_TCPDUMP_REQUIRE"]},
            "does not register with `run_layer`",
        ),
    ]
    real_provided = dict(PROVIDED_BY)

    def providers_for(rows: dict) -> dict[tuple[str, str], str]:
        named = {(k, n) for _t, oracles in rows.values() for k, n in oracles}
        return {key: pkg for key, pkg in real_provided.items() if key in named}
    # Two shapes of prose in one control -- a comment line and an `echo` -- so
    # a gate that started refusing either would be caught here rather than by
    # somebody reading a lane log.
    control = (
        "WZ_TCPDUMP_REQUIRE=1 cargo test\n"
        "# WZ_TCPDUMP_REQUIRE=1 turns the skip into a failure\n"
        '    echo "  SKIP (set WZ_TCPDUMP_REQUIRE=1 — makes it fail)"\n'
        # A nested-lane arming the hosted ci.yml states for its job, of a registered layer.
        "run_layer Ewire layer_e\nWZ_PICO_REQUIRE=1 bash scripts/run-ci.sh --layer Ewire\n"
    )
    import io
    import contextlib

    failures: list[str] = []
    for label, script, rows, needle in cases:
        ROWS = rows
        PROVIDED_BY = providers_for(rows)
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            rc = _check_text(script)
        if rc == 0 or needle not in buf.getvalue():
            failures.append(f"{label}: rc={rc}, output did not carry {needle!r}")
    # A package entry for an oracle no row names, against the one-row table.
    ROWS = {"WZ_TCPDUMP_REQUIRE": real_rows["WZ_TCPDUMP_REQUIRE"]}
    PROVIDED_BY = {("file", "/usr/include/pcap/dlt.h"): "libpcap-dev"}
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf):
        rc = _check_text("WZ_TCPDUMP_REQUIRE=1 cargo test\n")
    if rc == 0 or "no row's oracle is" not in buf.getvalue():
        failures.append(f"a package for an oracle no row names: rc={rc}, not refused for that reason")
    # THE CONTROLS. Without them every refusal above is satisfied by a gate
    # that refuses everything, which is the shape this workspace keeps paying
    # for.
    ROWS = {"WZ_TCPDUMP_REQUIRE": real_rows["WZ_TCPDUMP_REQUIRE"]}
    PROVIDED_BY = providers_for(ROWS)
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf):
        rc = _check_text(control)
    if rc != 0:
        failures.append(f"the clean control was refused: {buf.getvalue()}")
    ROWS = real_rows
    PROVIDED_BY = real_provided
    # What a lane arming a flag asks of a machine: a program by name, a file by its package.
    commands, packages = requirements("WZ_PROTOC_REQUIRE")
    if commands != ["protoc"] or packages != ["libprotobuf-dev"]:
        failures.append(
            f"WZ_PROTOC_REQUIRE asks commands {commands} and packages {packages}; "
            f"want ['protoc'] and ['libprotobuf-dev']"
        )

    # THE PRESENCE TEST ITSELF, driven both ways. `--probe` is the mode that
    # answers "can this machine run the armed lanes", and a presence test that
    # said yes to everything would answer it with a constant -- which is
    # exactly the failure item 562 is about, one level down.
    presence = [
        ("file", "/etc/protocols", True),
        ("file", "/nonexistent/armed-oracle-probe/dlt.h", False),
        ("program", "sh", True),
        ("program", "armed-oracle-no-such-program", False),
        ("python-module", "sys", True),
        ("python-module", "armed_oracle_no_such_module", False),
    ]
    for kind, name, want in presence:
        got = run_probe(kind, name, None)
        if got != want:
            failures.append(
                f"the presence test for {kind} `{name}` answered {got} and "
                f"must answer {want}; a probe that cannot tell present from "
                f"absent reports every machine as provisioned"
            )
    # An emptied table must not report a machine as ready.
    ROWS = {}
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf):
        rc = probe(None)
    if rc == 0:
        failures.append("an empty ROWS table reported the machine as ready")
    ROWS = real_rows

    if failures:
        print("armed-oracle: SELFTEST FAIL")
        for f in failures:
            print(f"  {f}")
        return 1
    print(
        f"  armed-oracle selftest OK -- {len(cases)} damage probe(s) refused "
        f"for their own stated reason (an arming with no row, a row nothing "
        f"arms, an assignment in neither shape, an oracle the test does not "
        f"name, a row naming none, a file oracle with no package, and a nested-lane "
        f"arming with no hosted statement, with a row, or of no layer) and a package "
        f"for an oracle no row names is refused; a clean script carrying an arming AND both "
        f"shapes of prose about it passes; the presence test tells a present "
        f"file, program and python module from an absent one in all six "
        f"directions; and an "
        f"emptied table refuses to call a machine ready"
    )
    return 0


def _check_text(script: str) -> int:
    """`check` against a script held in memory, for the selftest."""
    global RUN_CI
    real = RUN_CI
    import tempfile

    with tempfile.TemporaryDirectory() as tmp:
        p = pathlib.Path(tmp) / "run-ci.sh"
        p.write_text(script, encoding="utf-8")
        RUN_CI = p
        try:
            return check()
        finally:
            RUN_CI = real


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(add_help=True)
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--probe", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--host", default=None, help="probe this ssh alias instead")
    args = ap.parse_args(argv)
    if args.host and not args.probe:
        ap.error("--host only means anything with --probe")
    if args.selftest:
        return selftest()
    return probe(args.host) if args.probe else check()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
