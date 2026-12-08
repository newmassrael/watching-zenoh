#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- every configuration a manifest of docs/formal declares is run
with TLC, and answers as declared.

    formal_models_gate.py --check [--workers N] [--shard K/N] [--timeout S]
    formal_models_gate.py --selftest

The models of docs/formal are wz's promises and the protocols that keep them (docs/formal/
README.md, section 1). Each manifest (`docs/formal/models.json` and the `models.json` of each
directory below it, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`) declares
every configuration of its models and what TLC must answer of it: `holds`, no violation, or
`violates`, the invariant or the property the run names violated. Until this gate, the runs
were made by hand and a change of a module was run by nobody (the README's status line said
which had not been run since). This gate runs each one and fails, by the configuration's name,
on every run whose answer is not the declared one.

What TLC answers, and how each declaration is read (TLC 1.7.4, `tlc2.output.EC.ExitStatus`):

| Declared | Answered |
|---|---|
| `holds` | exit 0 and "Model checking completed. No error has been found." |
| `violates`, `invariant` I | exit 12 and "Invariant I is violated" |
| `violates`, `property` P | exit 12 or 13, P among the properties the configuration checks, and "Temporal properties were violated.", "Action property ... is violated" or "Property P is violated by the initial state" |

TLC names a violated action property (a property's `[][A]_v` part, as a refinement's) by its
place in a module, not by its name, so a run declared to violate P is held to violate a property
of a configuration that checks P, and no invariant.

Any other exit (a parse or a configuration error, 150 and 151, a failure to evaluate, 75 to 77,
a deadlock, 11, where the configuration did not turn its check off) is a FAIL with TLC's own
lines. What SCE's judge (`sce-codegen formal models`, docs/formal/README.md, sections 3 and 6)
also checks is left to it, and named, not judged, here: the count of distinct states a holding
run records, a model's `possible` predicates (AG EF p) and the runs that violate one, the runs
of an `incomplete` mutant, the inductive and symbolic runs of Apalache, and whether the
manifest declares every module and configuration. When wz pins a revision of SCE whose judge
runs these manifests, the layer FM calls the judge in place of this gate and this file is
deleted (docs/formal/README.md, section 6).

The tools come from `formal_tools.py`, the supply path `api_trace_check.py` takes: the TLC
release SCE pins, and the standard modules of the Apalache release it pins (`Apalache`, which the
modules of `docs/formal/conn-events/` extend, and `Variants`, which SCE's `Values` reads). Each run reads the modules beside its manifest, then
docs/formal, then SCE's standard modules of a generated model (`vendor/sce/docs/formal`:
`DocumentTables`, `Effects`), then Apalache's. Each run is made in a scratch directory under
the system's temporary directory, removed afterwards.

`--shard K/N` runs the runs whose position in the order of the manifests is K modulo N (from 0),
so N jobs share them. Exit status: 0 every run answered as declared, 1 a run did not (each is
printed as FAIL with its configuration), 2 no verdict (no java, no TLC of the pinned release, no
Apalache module, an unreadable manifest).

`--selftest` checks the reading of TLC's answer against each declaration on literal outputs,
and the reading of every manifest of this tree, without running TLC.
"""

import argparse
import glob
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import formal_tools  # noqa: E402  (a sibling: the pinned TLA+ tools)

REPO = formal_tools.REPO
FORMAL = os.path.join(REPO, "docs", "formal")
SCE_MODULES = os.path.join(REPO, "vendor", "sce", "docs", "formal")

EXIT_SUCCESS = 0
EXIT_SAFETY = 12
EXIT_LIVENESS = 13
FINISHED = "Model checking completed. No error has been found."
TEMPORAL = "Temporal properties were violated."


class Unreadable(Exception):
    """A manifest this gate cannot read: no verdict."""


class Run:
    """One declared run: its manifest's directory, its model, and the run's declaration."""

    def __init__(self, manifest, module, decl):
        self.manifest = manifest
        self.module = module
        self.decl = decl

    @property
    def directory(self):
        return os.path.dirname(self.manifest)

    @property
    def config(self):
        return self.decl["config"]

    @property
    def name(self):
        return os.path.relpath(os.path.join(self.directory, self.config), REPO)

    def left_to_the_judge(self):
        """Why this run is the judge's alone, or None when this gate judges it."""
        expect = self.decl.get("expect")
        if expect == "incomplete":
            return "an incomplete run of a mutant, which the judge stages"
        if expect == "violates" and not self.decl.get("invariant") \
                and not self.decl.get("property"):
            if self.decl.get("possible"):
                return "a run that violates the possibility %s (AG EF p)" % self.decl["possible"]
            return "a violating run that names neither an invariant nor a property"
        return None


def manifests(root=FORMAL):
    """Every manifest of docs/formal, the top one first, then each directory's in name order."""
    top = os.path.join(root, "models.json")
    found = [top] if os.path.isfile(top) else []
    return found + sorted(glob.glob(os.path.join(root, "*", "models.json")))


def read_runs(paths):
    """The declared runs of each manifest, in order."""
    runs = []
    for path in paths:
        try:
            with open(path, "r", encoding="utf-8") as f:
                doc = json.load(f)
        except (OSError, ValueError) as e:
            raise Unreadable("%s: %s" % (os.path.relpath(path, REPO), e))
        if not isinstance(doc, dict) or doc.get("v") != 1 or not isinstance(doc.get("models"), list):
            raise Unreadable("%s is not a version 1 manifest of models" % os.path.relpath(path, REPO))
        for model in doc["models"]:
            module = model.get("module") if isinstance(model, dict) else None
            if not isinstance(module, str):
                raise Unreadable("%s holds a model with no module" % os.path.relpath(path, REPO))
            for decl in model.get("runs", []):
                if not isinstance(decl, dict) or not isinstance(decl.get("config"), str) \
                        or decl.get("expect") not in ("holds", "violates", "incomplete"):
                    raise Unreadable("%s: a run of %s declares no configuration and answer"
                                     % (os.path.relpath(path, REPO), module))
                runs.append(Run(path, module, decl))
    return runs


def config_properties(text):
    """The names a configuration checks as properties (PROPERTY and PROPERTIES sections)."""
    names, inside = [], False
    for raw in text.splitlines():
        line = raw.split("\\*")[0].strip()
        if not line:
            continue
        head = line.split()[0]
        if head in ("PROPERTY", "PROPERTIES"):
            inside = True
            names += line.split()[1:]
        elif re.fullmatch(r"[A-Z][A-Z_]+", head) and head not in ("TRUE", "FALSE"):
            inside = False
        elif inside:
            names += line.split()
    return names


def judge(decl, code, out, properties=()):
    """None when TLC's answer (its exit status and its output) is the one `decl` declares, else
    what it answered instead; `properties` are those the run's configuration checks."""
    expect = decl["expect"]
    if expect == "holds":
        if code == EXIT_SUCCESS and FINISHED in out:
            return None
        return "declared to hold, and TLC answered exit %s: %s" % (code, tlc_lines(out))
    inv, prop = decl.get("invariant"), decl.get("property")
    if inv:
        if code == EXIT_SAFETY and re.search(r"\bInvariant %s is violated" % re.escape(inv), out):
            return None
        return "declared to violate %s, and TLC answered exit %s: %s" % (inv, code, tlc_lines(out))
    if prop not in properties:
        return "declared to violate %s, which the configuration does not check" % prop
    if code in (EXIT_SAFETY, EXIT_LIVENESS) and not re.search(r"\bInvariant \S+ is violated", out) \
            and (TEMPORAL in out or re.search(r"\bAction property .* is violated", out)
                 or "Property %s is violated by the initial state" % prop in out):
        return None
    return "declared to violate %s, and TLC answered exit %s: %s" % (prop, code, tlc_lines(out))


def tlc_lines(out):
    """The lines of TLC's output that say what it found or why it stopped."""
    lines = [line.rstrip() for line in out.splitlines()]
    if "Parsing or semantic analysis failed" in out:
        # SANY says why before TLC says that it stopped.
        why = [x.strip() for x in lines
               if re.search(r"rror|Unknown|Cannot|cannot|not found|Lexical|Encountered|line \d+", x)]
        return " | ".join(why[:10])
    for i, line in enumerate(lines):
        if line.startswith("Error:") or "Semantic error" in line or "Parse Error" in line \
                or line.startswith(FINISHED):
            return " | ".join(x for x in lines[i:i + 6] if x)
    return " | ".join(x for x in lines[-6:] if x) or "no output"


def run_tlc(run, java, jar, library, workers, timeout):
    """TLC's exit status and output for one run; the status is None when the timer stopped it."""
    scratch = tempfile.mkdtemp(prefix="wz-formal-models-")
    try:
        cmd = [java, "-XX:+UseParallelGC", "-Djava.io.tmpdir=" + scratch,
               "-DTLA-Library=" + os.pathsep.join(library),
               "-cp", jar, "tlc2.TLC", "-workers", str(workers),
               "-metadir", os.path.join(scratch, "meta"),
               "-config", os.path.join(run.directory, run.config),
               os.path.join(run.directory, run.module + ".tla")]
        try:
            proc = subprocess.Popen(cmd, cwd=run.directory, stdout=subprocess.PIPE,
                                    stderr=subprocess.STDOUT)
        except OSError as e:
            raise formal_tools.Missing("cannot run java: %s" % e)
        timer = threading.Timer(timeout, proc.kill)
        timer.start()
        try:
            out = proc.communicate()[0].decode("utf-8", errors="replace")
        finally:
            expired = not timer.is_alive()
            timer.cancel()
        return (None if expired else proc.returncode), out
    finally:
        shutil.rmtree(scratch, ignore_errors=True)


def shard_of(text):
    m = re.fullmatch(r"(\d+)/(\d+)", text or "0/1")
    if not m or int(m.group(2)) < 1 or int(m.group(1)) >= int(m.group(2)):
        raise argparse.ArgumentTypeError("a shard is K/N with 0 <= K < N")
    return int(m.group(1)), int(m.group(2))


def check(args):
    try:
        runs = read_runs(manifests())
        java = formal_tools.find_java(args.java)
        jar = formal_tools.find_tlc_jar(args.tla2tools)
        apalache = formal_tools.find_apalache_modules(args.apalache_modules)
    except (Unreadable, formal_tools.Missing) as e:
        print("formal_models_gate: no verdict: %s" % e)
        return 2
    k, n = args.shard
    mine = [r for i, r in enumerate(runs) if i % n == k]
    fails, judged, left = [], 0, []
    for run in mine:
        why = run.left_to_the_judge()
        if why is not None:
            left.append((run, why))
            continue
        for path in (os.path.join(run.directory, run.config),
                     os.path.join(run.directory, run.module + ".tla")):
            if not os.path.isfile(path):
                fails.append("%s: %s does not exist" % (run.name, os.path.relpath(path, REPO)))
                print("FAIL %s" % fails[-1], flush=True)
                break
        else:
            library = [run.directory, FORMAL, SCE_MODULES, apalache]
            began = time.monotonic()
            try:
                code, out = run_tlc(run, java, jar, library, args.workers, args.timeout)
            except formal_tools.Missing as e:
                print("formal_models_gate: no verdict: %s" % e)
                return 2
            took = time.monotonic() - began
            judged += 1
            if code is None:
                fails.append("%s: TLC ran past %d s" % (run.name, args.timeout))
            else:
                with open(os.path.join(run.directory, run.config), "r", encoding="utf-8") as f:
                    properties = config_properties(f.read())
                wrong = judge(run.decl, code, out, properties)
                if wrong is None:
                    print("pass %s (%s, %.0f s)" % (run.name, describe(run.decl), took), flush=True)
                    continue
                fails.append("%s: %s" % (run.name, wrong))
            print("FAIL %s" % fails[-1], flush=True)
    for run, why in left:
        print("not judged here %s: %s, SCE's judge's" % (run.name, why))
    print("formal_models_gate: %d run(s) of %d manifest(s) in shard %d/%d, %d judged, %d left to "
          "SCE's judge, %d failure(s)" % (len(mine), len(manifests()), k, n, judged, len(left),
                                          len(fails)))
    return 1 if fails else 0


def describe(decl):
    if decl["expect"] == "holds":
        return "holds"
    return "violates %s" % (decl.get("invariant") or decl.get("property"))


def selftest():
    fails = []
    holds = {"config": "M.cfg", "expect": "holds"}
    inv = {"config": "M.cfg", "expect": "violates", "invariant": "InOrder"}
    prop = {"config": "M.cfg", "expect": "violates", "property": "Refines"}
    done = "Finished computing initial states: 1 distinct state generated.\n" + FINISHED + "\n"
    broke_inv = "Error: Invariant InOrder is violated.\nError: The behavior up to this point is:\n"
    broke_other = "Error: Invariant AtMostOnce is violated.\n"
    broke_action = ("Error: Action property line 372, col 17 to line 372, col 29 of module "
                    "AppTransportService is violated.\n")
    broke_init = "Error: Property Refines is violated by the initial state:\n"
    broke_live = "Error: Temporal properties were violated.\n"
    parse = "***Parse Error***\nFatal errors while parsing TLA+ spec in file M\n"
    deadlock = "Error: Deadlock reached.\n"
    for decl, code, out, want in (
            (holds, 0, done, True),
            (holds, 0, "", False),
            (holds, 12, broke_inv, False),
            (holds, 150, parse, False),
            (holds, 11, deadlock, False),
            (inv, 12, broke_inv, True),
            (inv, 12, broke_other, False),
            (inv, 0, done, False),
            (inv, 13, broke_live, False),
            (inv, 150, parse, False),
            (prop, 13, broke_live, True),
            (prop, 12, broke_action, True),
            (prop, 13, broke_action, True),
            (prop, 12, broke_init, True),
            (prop, 12, broke_inv, False),
            (prop, 0, done, False),
            (prop, 11, deadlock, False),
            (prop, 12, broke_inv + broke_action, False)):
        got = judge(decl, code, out, ("Refines",)) is None
        if got != want:
            fails.append("%s answered exit %d %r is read as %s" % (
                describe(decl), code, out.splitlines()[0] if out else "", "as declared" if got
                else "not as declared"))
    if judge(prop, 13, broke_live, ("Ends",)) is None:
        fails.append("a property the configuration does not check is read as violated")
    cfg = ("\\* a comment PROPERTIES\nSPECIFICATION Spec\nCONSTANTS\n    N = 2\nINVARIANTS\n    Inv\n"
           "PROPERTIES\n    Refines\n    Ends \\* why\nCHECK_DEADLOCK FALSE\nPROPERTY Live\n")
    if config_properties(cfg) != ["Refines", "Ends", "Live"]:
        fails.append("the configuration's properties are read as %r" % config_properties(cfg))
    for decl, want in (({"config": "M.cfg", "expect": "violates", "possible": "Quiet"}, True),
                       ({"config": "M.cfg", "expect": "incomplete"}, True),
                       ({"config": "M.cfg", "expect": "violates"}, True),
                       (inv, False), (prop, False), (holds, False)):
        if (Run("m.json", "M", decl).left_to_the_judge() is not None) != want:
            fails.append("%r is %s" % (decl, "judged here" if want else "left to the judge"))
    try:
        runs = read_runs(manifests())
        if not runs:
            fails.append("no manifest of docs/formal declares a run")
        names = [r.name for r in runs]
        if len(set(names)) != len(names):
            fails.append("a configuration is declared twice")
        for run in runs:
            for path in (os.path.join(run.directory, run.config),
                         os.path.join(run.directory, run.module + ".tla")):
                if not os.path.isfile(path):
                    fails.append("%s names %s, which does not exist"
                                 % (run.name, os.path.relpath(path, REPO)))
    except Unreadable as e:
        fails.append(str(e))
    for text, want in (("0/1", (0, 1)), ("2/3", (2, 3)), ("3/3", None), ("0/0", None),
                       ("1", None)):
        try:
            got = shard_of(text)
        except argparse.ArgumentTypeError:
            got = None
        if got != want:
            fails.append("the shard %r is read as %r" % (text, got))
    for f in fails:
        print("FAIL %s" % f)
    print("formal_models_gate selftest: %d failure(s)" % len(fails))
    return 1 if fails else 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--java")
    ap.add_argument("--tla2tools")
    ap.add_argument("--apalache-modules")
    ap.add_argument("--workers", default="auto")
    ap.add_argument("--shard", type=shard_of, default=(0, 1))
    ap.add_argument("--timeout", type=int, default=3600, help="seconds a run may take")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    return check(args)


if __name__ == "__main__":
    sys.exit(main())
