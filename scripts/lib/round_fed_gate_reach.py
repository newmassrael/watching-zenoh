#!/usr/bin/env python3
"""A gate fed by what a ROUND changes must run where the round happens.

R2576 (no register item) — the citation is `no register item` for the reason
`bump_sweep.py` gives for its own: the class this gate closes is recorded in the
operator's agent-memory register, which has no store `debt-` id for
`gate_provenance_lint` to resolve. Naming it in prose here and `no register
item` in the citation is the honest pair.

## The defect, measured three times in six rounds

A round in this workspace changes the tracked tree, and the gates of this
workspace read the tracked tree. When such a gate runs ONLY in hosted CI, the
commit that moves its subject cannot see what it moved -- and there is nothing
for a careful reader to notice either, because the file holding the pin is not
the file the commit touched.

* R2572 took `switchboard` PARTIAL -> COMPLETE. `depth_axis_census.py` grades
  the PARTIAL corpus against pinned counts; two of them moved and neither pin
  did. Hosted Layer C0 is fail-fast and had already died at 14s on an unrelated
  python-floor lint, so the census did not run there either. The red surfaced
  two rounds later.
* R2575 added `netns-topology.sh` with no provenance citation in its header.
  `gate_provenance_lint.py` says so in one line and costs 0.13s, and it too ran
  only hosted. R2576 found it by running that lint by hand while building THIS
  gate -- which is the argument for the gate, not against it.
* R2576 added an interop witness whose header states a dependency in prose.
  `prose_dep_graph_gate.py` costs 0.73s and could not fix the sentence's
  subject, so it refused the site. THIS GATE WAS ALREADY STANDING AND SAID
  NOTHING: its seed rules named two corpora, and the corpus that red was the
  third. Two hosted runs died on it before R2578 read them.

## The population is DERIVED, by two seed rules and a closure

The third instance is the argument for the rule below. R2576 wrote the seeds
as "the store, and the gate corpus under `scripts/`", which is a list of the
two subjects the two instances it had in hand happened to share -- not the
class.

⚠ R2653 — THE CLASS SENTENCE WAS STILL A NARROWING, and a FOURTH instance is
what says so. R2578 wrote it as A GATE IS ROUND-FED WHEN IT ENUMERATES TRACKED
FILES, and rule 1 below already contradicted that sentence: the store is ONE
file, not an enumeration, and it got a rule of its own. The general form was
sitting in that exception the whole time. What a round changes is tracked
files, so the class is: A GATE IS ROUND-FED WHEN IT READS TRACKED FILES,
whether it finds them by enumerating a corpus or by naming one.

The fourth instance, R2652: `hook_gate_boundary_gate.py` reads exactly one
tracked file, `.githooks/pre-push`, and every round that adds a gate changes
it. It enumerates nothing, so it sat outside the class, ran only in hosted CI,
and refused the gate R2652 had just added -- for a NAME its own grammar could
not express, which is a diagnosis that points at the section rather than at the
grammar. Two hosted jobs died on that one line before anyone read them.

A module is a SEED when its AST shows it doing one of:

1. naming a TRACKED FILE in a string constant -- the repository's own
   `git ls-files` decides what that means, re-read on every run, so no path is
   written down here and nothing rots when the tree grows one;
2. enumerating the tracked corpus -- either by invoking `git ls-files`, which
   IS the repository's own enumerator of exactly that set, or by a
   `glob`/`rglob` under a string constant whose first path segment is a
   TRACKED TOP-LEVEL DIRECTORY;
3. naming the atomic store file as a SUBSTRING of a string constant. Rule 1
   subsumes the store for a constant that IS the path; this survives for one
   that embeds it, which is how several modules build a sidecar argument.

## Why rule 1 is not simply "names a corpus directory"

MEASURED at R2653 over the 142 modules under `scripts/lib`, because the looser
rule is the obvious first draft and it is wrong:

* as it stood (a corpus-dir string AND a glob call): 92 modules;
* dropping the glob conjunction: 133, or +41 -- it captures every module that
  mentions `crates/` in any string at all, including help text and error
  messages, which is not a claim about what the module READS;
* rule 1 as written (the constant IS a tracked file): 103, or +11.

The +11 is the discriminator that settles it rather than the size: the pre-push
hook ALREADY RUNS SIX of them. A rule whose additions were mostly noise would
not have the hook agreeing with two thirds of them in advance.

That directory set is read from `git ls-files` on every run and never written
down here. A hand-written list would need re-typing the first time the tree
grows a directory, and the round that grew it is precisely the round with no
reason to look -- which is this gate's own subject pointed at itself.

The population is then the transitive closure of the seeds under `imports a
sibling module`. The closure is load-bearing, not decoration:
`upstream_release_distance.py` names the store nowhere and reaches it by
importing `gate_reason_claims`, so a seeds-only rule would have reported a
clean surface over a gate it never looked at.

Reading the AST rather than the text is what keeps a mention in a comment out
of the population. On the store rule the two readings agree on all nine seeds
today, which is the control that the AST reading is not the narrower one.

## What the widening cost, MEASURED rather than feared

The rule takes the population from 30 modules to 91 of the 136 under
`scripts/lib`, and that ratio is the finding rather than an alarm: most gates
here read this tree, so most gates here are round-fed. 43 of them already ran
in the hook. 42 more were added to its gate 2z block, which as ONE BLOCK now
costs 68.4-74.8s over six runs against 21.8-28.1s for the twenty R2576 left
it with. Two of the three newly DEFERRED rows below are not deferred for cost
at all -- one needs a BUILT artifact, one answers about the debt queue rather
than about this tree -- and saying so is the point of writing a reason down.

That total is inside the hook's policy rather than a step away from it:
`CLAUDE.md` reserves hosted CI for the feature-subset matrix, C2 clippy,
Layers B/B2 codegen, F/G/Q/Z footprint / cross-compile / interop and every
non-default combination. Not one of those is a static read of files the push
has already written, which is all this block does.

## Execution policy, owner decision 2026-09-23

The hook's corpus sweep is now opt-in with WZ_PREPUSH_EXTENDED=1. This gate
checks reachability in that EXTENDED sweep, not execution on an ordinary push.
Its invocation inventory includes conditional commands; it is not evidence
that default pre-push ran them. Hosted lanes keep the full checks. The default
hook reports the entire sweep as deferred after its mandatory integrity gates.

## What DEFERRED costs, and why it is not an exemption list

A row must carry a MEASURED reason, and every row is PRINTED on every run, so a
deferral can never read as coverage -- the rule `nondefault-tests-gate.sh`
already applies to its own legs. A row whose module has left the population is
a finding, and so is a row the hook turns out to run: a deferral that has
quietly become false claims a cost nobody is paying.
"""

from __future__ import annotations

import argparse
import ast
import re
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
LIB_REL = "scripts/lib"
HOOK_REL = ".githooks/pre-push"

#: Seed rule 3 -- the SSOT, as a SUBSTRING. Rule 1 covers a constant that is
#: exactly this path; this covers one that embeds it.
STORE_PATH = "docs/.atomic/workspace.atomic.json"

#: Seed rule 2a -- the repository's own enumerator of the tracked set. A module
#: that shells to it is asking exactly the question "what does this tree hold".
LS_FILES = "ls-files"

#: R2686 -- the call spellings `module_invocations` accepts as RUNNING another
#: gate. `subprocess.run`/`check_call`/`check_output`/`call`/`Popen`, by the
#: attribute or bare name, which is every form this tree's gates use to shell
#: out. A spelling absent here reports the callee UNREACHED, which is a finding
#: someone answers rather than a silence.
SUBPROCESS_CALLS = frozenset(
    {"run", "call", "check_call", "check_output", "Popen"}
)

#: module -> why the fast local hook does not run it. MEASURED on this tree at
#: R2576 and R2578, warm, each figure the gate's own wall clock rather than an
#: estimate. A row is not an exemption: every one is PRINTED on every run, a
#: row whose module has left the population is a finding, and so is a row the
#: hook turns out to run.
DEFERRED: dict[str, str] = {
    "preflight_shapes.py": (
        "R4954 -- its subject is every cargo build shape of every lane of "
        "scripts/run-ci.sh, read and compiled before the lanes by "
        "scripts/preflight-shapes.sh, which verify-once.sh runs; it joined this "
        "population by importing runci_plan.py. Its `check` reads the whole "
        "lane set: 129.2s on this tree, measured, which is the cost a push "
        "would pay. Layer C0 runs its --selftest (0.4s), and the plan it "
        "derives is graded where it is used, before the lanes run."
    ),
    "unit_times.py": (
        "R3353 -- the expected time of a unit of `bx --checks`, read from "
        "bx's own timings file, which is machine-local and never in the tree, "
        "so nothing it prints is a verdict; it joined this population by "
        "importing lane_digest.py for its `tiers`. verify-once.sh calls its "
        "plan on the machine that has the timings, and Layer C0 runs its "
        "--selftest (0.2s), so a round that moves the lane set loses no "
        "verdict here."
    ),
    "debt_plane_census.py": (
        "R311y919 -- its input is the open-debt register, which lives in the "
        "agent memory outside this repository (item 454, the debt the script "
        "itself names), so a clone without that memory cannot grade it, and "
        "its exit code 3 is the normal state of a standing claim, which a hook "
        "would have to read as a pass. 3.9s in its default mode. It is an "
        "instrument a repayment loop measures itself with, run by hand before "
        "a debt is chosen; Layer C0 runs its --selftest."
    ),
    "zephyr_cargo_lines.py": (
        "R3439 -- configures every Zephyr image of the board table and the "
        "stacks its overlays document with `west build --cmake-only`: "
        "75.96s for fourteen images, and it needs the Zephyr SDK and "
        "workspace, which the hook's machines are not given. It is the "
        "instrument of moving the images onto the one declaration and its "
        "generated Kconfig, run around a "
        "change to the images' Kconfig or CMake with --capture before and "
        "--compare after; the build that change is pushed with is Layer "
        "Qzb's, which builds every row."
    ),
    "image_top_report.py": (
        "R3951 -- its subject is one BUILT ELF named on the command line, "
        "and a push has none: the hook builds no Zephyr image. It reaches the "
        "round only through its import of `stack_frame_gate.py`, whose frame "
        "reader it runs over the disassembly. It is an instrument, run by hand "
        "on the images of the tree before a change and the tree after "
        "(`diff` or a join on the symbol name), and it grades nothing, so a "
        "round that moves its subject loses no verdict by not running it."
    ),
    "sce_autoroll.py": (
        "R4167 -- an instrument that plans the next landing of the vendor/sce "
        "pin and changes nothing. It is round-fed only because it names wz's "
        "compile lock file and the submodule, which tell it which SCE packages "
        "wz builds; its subject is SCE's history AFTER the pin, read in the SCE "
        "checkout, and a push carries no plan to grade: a round that edits the "
        "lock file changes the answer to a question nobody has asked yet, and "
        "the plan is asked again when a pin move starts. Its refusals (a pin "
        "off the target's first-parent line) are about SCE's history, not this "
        "tree. Cost is not the reason (unmeasured: a git log and ls-tree over "
        "the landings after the pin, no build). Run by hand before a pin move; "
        "hosted Layer C0 runs its --selftest, over a history it makes in a "
        "scratch directory."
    ),
    "rocksdb_engine.py": (
        "R2806 -- verifies a provisioned native Linux engine. Measured "
        "--verify at 2.79s warm; an absent cache fails, while provisioning "
        "downloads checksum-pinned source and builds C++ with system codec "
        "libraries (minutes cold). The normal hook requires neither that "
        "Linux artifact nor its CMake/codec packages. The rocksdb-engine "
        "composite action owns it: every use checks the digest, version and "
        "five-codec flush/reopen probe before exporting the link path, even "
        "on a cache hit."
    ),
    "round_descriptor.py": (
        "R4392 -- its subject is a round descriptor (docs/rounds/pending), and "
        "a descriptor never reaches main: land.sh writes it through this "
        "module and refuses one that is no round before the item is "
        "submitted, and the queue's file-round action files it and deletes "
        "it on the candidate before the push to main, so the hook would find "
        "nothing to read. `file-round.sh --check` is the author's run before "
        "submitting, and hosted Layer C0i runs the selftest."
    ),
    "verdict_leg_mutation.py": (
        "565.63s, more than SEVEN TIMES what the hook's whole 62-member block "
        "costs (68.4-74.8s over six runs), and it MUTATES the working tree -- "
        "it damages "
        "each verdict leg in place to prove the leg reds. A gate that edits "
        "tracked files cannot run inside a push, where what is being sent has "
        "already been resolved and an interrupt would leave the damage "
        "behind. Hosted Layer C0 owns it."
    ),
    "capi_abi_pin.py": (
        "R2775 -- it JOINED this population in that round, which is why it "
        "has a row now: it used to read only the BUILT "
        "`libwz_capi_dissect.so`, and R2775 made it read the tracked header "
        "too, for the `WZ_DISSECT_ABI_REVISION` define it holds equal to the "
        "library. Its subject is still the pair, and one half of the pair is "
        "the release cdylib, which it refuses to grade without. The hook "
        "builds no cdylib, so wiring it here would either red every push or "
        "grade whatever stale artifact `crates/target` happened to hold -- "
        "the reason its sibling `capi_c_abi_pin.py` is deferred below, and "
        "the failure `binary_freshness_lint.py` exists to count. Hosted Layer "
        "C1bo owns it, and builds the cdylib immediately before calling it."
    ),
    "capi_replay_abi_pin.py": (
        "Round 3078 -- it JOINED this population in that round, the way "
        "`capi_abi_pin.py` did in R2775: it used to read only the BUILT "
        "`libwz_capi_replay.so`, and Round 3078 made it read the tracked header "
        "too, for the `WZ_REPLAY_ABI_REVISION` define it holds equal to the "
        "library. Its subject is the pair, and one half of the pair is the "
        "release cdylib, which it refuses to grade without. The hook builds no "
        "cdylib, so wiring it here would either red every push or grade "
        "whatever stale artifact `crates/target` happened to hold. What the "
        "hook DOES run is the half that needs no artifact: "
        "`capi_replay_vocabulary.py`, gate 2v, demands the macro's presence "
        "and that it is the only define without a constant of its own, so a "
        "push cannot drop the define. The number it holds equal to the "
        "library is graded by hosted Layer C1cj, which builds the cdylib "
        "immediately before calling this and also compiles a C consumer that "
        "compares the two."
    ),
    "capability_cost_gate.py": (
        "it JOINED this population when it began reading `deploy/wz-config.toml` "
        "to derive zenoh-pico's same-build reference for each pico case. It "
        "BUILDS its subject: eight release builds of two cdylibs and a CMake "
        "build of zenoh-pico per pico case, 201s on the build host with the "
        "pico builds cached. The hook builds no cdylib. Hosted Layer C1cs owns "
        "the builds, and Layer C0 runs its --selftest, which holds the "
        "derivation to the declaration without building anything."
    ),
    "size_ledger_gate.py": (
        "it JOINED this population by importing the cost gate, whose builds "
        "it reads. Its subject is BUILT: the release case of "
        "`scripts/lib/capability_cost_gate.py` and its zenoh-pico reference, "
        "whose bytes it reads by area, by the source file the build's own "
        "line tables say each came from, and holds to "
        "`deploy/size_ledger.json`. The hook builds no cdylib, so wiring it "
        "here would either red every push or grade whatever stale artifact "
        "the target directory happened to hold. Cost is not the reason "
        "(unmeasured): the reason is the build. Hosted Layer C1cs runs it as "
        "the leg after the cost gate, which built the same case, and Layer "
        "C0 runs its --selftest, which holds the readers, the rules and the "
        "ratchet on synthetic input and the committed ledger to its own "
        "rules without building anything."
    ),
    "inline_copies_gate.py": (
        "it JOINED this population by importing the cost gate and the size "
        "ledger, whose builds it reads through the frames record the size "
        "ledger writes of each case. Its subject is BUILT: the cases of "
        "`scripts/lib/capability_cost_gate.py` it names, read from the build "
        "that keeps its debug sections, per inlined function, and held to "
        "`deploy/inline_copies.json`. The hook builds no cdylib, so wiring it "
        "here would either red every push or grade whatever stale artifact "
        "the target directory happened to hold. Cost is not the reason "
        "(unmeasured): the reason is the build. Hosted Layer C1cs runs it as "
        "a leg beside the size ledger, after the cost gate built the same "
        "cases, and Layer C0 runs its --selftest, which holds the family "
        "names, the copy reader, the threshold and the ratchet on synthetic "
        "frames and the committed table to its own rules without building "
        "anything."
    ),
    "capacity_text_gate.py": (
        "it JOINED this population by importing the cost gate, whose cases and "
        "build plan it reads. Its subject is BUILT: each case of "
        "`deploy/capacity_text.json`, built twice with every bound limit at the "
        "build's defaults and at an MCU image's values, read by its text "
        "symbols. The hook builds no cdylib, so wiring it here would "
        "either red every push or grade whatever stale artifact the target "
        "directory happened to hold. Cost is not the reason (unmeasured): the "
        "reason is the build. Hosted Layer C1cs runs it as a leg beside the "
        "cost gate, and Layer C0 runs its --selftest, which holds the symbol "
        "keys, the difference and the ratchet on synthetic input and the "
        "committed table to its own rules without building anything."
    ),
    "capi_c_abi_pin.py": (
        "its subject is the BUILT `libwz_capi_c.so`, one per cargo profile, "
        "and it refuses to grade without them (0.04s to say so). The hook "
        "builds neither, so wiring it here would either red every push or "
        "grade whatever stale artifact `crates/target` happened to hold -- the "
        "exact failure `binary_freshness_lint.py` exists to count."
    ),
    "abi_stamp_gate.py": (
        "Round 4479 -- it JOINED this population in that round, when its "
        "capi-c pin became an import of `capi_c_abi_pin.EXPECTED_REVISION` "
        "instead of a second literal; the import, not its own subject, is "
        "what makes it round-fed. Its subject is the ELF note of BUILT "
        "artifacts -- the pico and zenoh-c C libraries, the ap-demo and "
        "declared-node executables, each in debug and release, plus a "
        "stripped copy -- and it loads the capi-c library to call its doors. "
        "The hook builds none of them, so wiring it here would either red "
        "every push or grade whatever stale artifact `crates/target` held, "
        "the reason `capi_c_abi_pin.py` is deferred above. Hosted Layer C1st "
        "owns it: it runs the --selftest, builds every artifact alone in both "
        "profiles, then calls this with --call-doors."
    ),
    "prose_named_identifier_gate.py": (
        "16.49s in --check mode. R2576 recorded that as twice the whole rest "
        "of this population; R2578's widening retired that comparison rather "
        "than leaving it to rot, and the figure it is now worth is that one "
        "member would add more than a fifth to a 62-member block costing "
        "68.4-74.8s. Hosted Layer C0 runs it; the hook's budget is why this "
        "does not."
    ),
    "upstream_release_distance.py": (
        "reads the releases snapshot the tree carries, not the network (1.7s, "
        "2026-11-07, mostly `git describe` on each submodule). It refuses only "
        "a pin moved without refreshing the snapshot, which seldom happens. "
        "Hosted Layer U owns it; the network half (`--watch`) runs on a "
        "schedule and grades no push."
    ),
    "cdylib_soname_gate.py": (
        "R2653 -- it BUILDS its subject. The gate asks cargo which targets are "
        "cdylibs, builds them, and reads the SONAME out of the linked `.so` "
        "with `readelf -d`, so it cannot grade a tree it has not compiled. "
        "MEASURED at 18.55s WARM, which is already more than the 16.49s that "
        "keeps `prose_named_identifier_gate.py` out of a 68.4-74.8s block -- "
        "and warm is the figure that flatters it, because a cold or "
        "differently-featured target directory makes the build unbounded. "
        "Hosted Layer C1cf owns it."
    ),
    "session_slot_bytes.py": (
        "R3312 -- it BUILDS its subject. The gate cross-builds each image that "
        "names its slot type with the `slot-bytes-probe` feature and reads the "
        "size of one symbol out of the linked ELF with `nm -S`, so it cannot "
        "grade a tree it has not compiled. MEASURED at 51.1s for the first "
        "`--check` after a source change (two cross builds, the thumbv7m and "
        "thumbv7em-hf images, with the build host's dependency cache warm) and "
        "0.46s when nothing changed: the first figure is the one a push pays, "
        "and it would add about seven tenths to a 62-member block costing "
        "68.4-74.8s. Hosted Layer Q.0s owns it, in the job that already "
        "holds the cross toolchains."
    ),
    "bump_sweep.py": (
        "18.47s in --check mode, and it is an AGGREGATE: it sweeps a pin "
        "bump's whole re-measurement surface, most of whose members this hook "
        "already grades one by one. Running it here would pay that population "
        "twice and report it in a shape nobody reads at push time."
    ),
    "reduced_docs_gate.py": (
        "R3802 -- it BUILDS its subject. Layer C1bzr documents every crate "
        "in each reduced configuration: 531 `cargo doc` runs, MEASURED at "
        "3552s on the build host with one free core, against a 62-member "
        "block costing 68.4-74.8s. Hosted CI owns it as six shards and a "
        "settle job; it reads the source only at the place rustc points to, "
        "to tell a `compile_error!` guard from a defect."
    ),
    "python_selftest_determinism.py": (
        "runs each of the 222 Python selftests twice, under two hash seeds "
        "and two temporary directories: 549s measured on 2026-11-28 at "
        "load 34-40, eight times the whole round-fed block, so it would "
        "make every push wait on the slowest selftest twice. What a round "
        "can make false without running the selftests, the population's "
        "arms and the table's rows, is its --selftest. Hosted Layer C0 runs "
        "both legs (run-ci.sh, python_selftest_determinism)."
    ),
    "z8_upstream_suite.py": (
        "R3866 -- it provisions the pinned upstream tree with a network "
        "clone and then compiles and runs each of upstream's integration "
        "test files, on its own, against the patched graph: a build of the "
        "whole family, which the hook does not do, and a clone, which a "
        "gate on a developer's machine cannot depend on. No hosted layer "
        "runs it today (docs/zenoh-api-on-the-engine.md, Z8a): it is run "
        "by hand with `measure` after a change to the session surface, "
        "and its table is read there. The cost of the row is that the "
        "commit that moves a test file's outcome cannot see it; its "
        "--selftest, the parsers on text, is the part a layer could carry."
    ),
}


def modules(root: Path) -> dict[str, str]:
    """`{filename: source}` for every python gate under scripts/lib."""
    return {p.name: p.read_text() for p in sorted((root / LIB_REL).glob("*.py"))}


def tracked_paths(root: Path) -> set[str]:
    """Every path `git ls-files` reports, derived on every run.

    Seed rule 1's corpus. Written down nowhere, for the reason the directory
    set below is not: a list here would rot in exactly the round that had no
    reason to read it.
    """
    out = subprocess.run(
        ["git", LS_FILES],
        cwd=root,
        capture_output=True,
        text=True,
        check=False,
    )
    return {p for p in out.stdout.split("\n") if p}


def tracked_dirs(root: Path) -> set[str]:
    """Top-level directories `git ls-files` reports, derived on every run.

    Seed rule 2b's corpus. Written down nowhere: see the module doc for why a
    list of these would rot in exactly the round that had no reason to read it.
    """
    out = subprocess.run(
        ["git", LS_FILES],
        cwd=root,
        capture_output=True,
        text=True,
        check=False,
    )
    return {p.split("/")[0] for p in out.stdout.split("\n") if "/" in p}


def round_fed(
    sources: dict[str, str],
    corpus_dirs: set[str],
    corpus_files: set[str] | None = None,
) -> set[str]:
    """Modules a round's own changes feed: the seeds, plus whatever imports them.

    Pure over `sources`, `corpus_dirs` and `corpus_files`, so the selftest
    drives both the rule and the closure -- the two halves most able to narrow
    silently.

    `corpus_files` defaults to EMPTY rather than to the real tree, and that is
    the safe direction for a default nobody passes: seed rule 1 then finds
    nothing and the population can only be too small, which this gate's own
    accounting reports as an unwired module. A default that read the tree would
    make a caller's omission invisible.
    """
    corpus_files = corpus_files or set()
    seeds: set[str] = set()
    imports: dict[str, set[str]] = {}
    stems = {name[:-3]: name for name in sources if name.endswith(".py")}

    for name, src in sources.items():
        try:
            tree = ast.parse(src)
        except SyntaxError:
            # A module that does not parse is not silently dropped: it cannot
            # be read, so it is reported as a seed and the operator looks.
            seeds.add(name)
            imports[name] = set()
            continue
        named: set[str] = set()
        names_corpus = False
        globs = False
        for node in ast.walk(tree):
            if isinstance(node, ast.Constant) and isinstance(node.value, str):
                if STORE_PATH in node.value:
                    # Seed rule 3, the substring form.
                    seeds.add(name)
                if node.value.strip("/") in corpus_files:
                    # Seed rule 1. One named tracked file is enough: the round
                    # that changes it is exactly the round with no reason to
                    # look at the gate reading it.
                    seeds.add(name)
                if node.value == LS_FILES:
                    # Seed rule 2a. The enumerator itself, so no glob is wanted.
                    seeds.add(name)
                if node.value.strip("/").split("/")[0] in corpus_dirs:
                    names_corpus = True
            elif isinstance(node, ast.Import):
                for alias in node.names:
                    named.add(alias.name.split(".")[0])
            elif isinstance(node, ast.ImportFrom):
                if node.level == 0 and node.module:
                    named.add(node.module.split(".")[0])
            elif isinstance(node, ast.Call):
                fn = node.func
                if isinstance(fn, ast.Attribute) and fn.attr in ("glob", "rglob"):
                    globs = True
        if names_corpus and globs:
            seeds.add(name)
        imports[name] = {stems[s] for s in named if s in stems}

    population = set(seeds)
    changed = True
    while changed:
        changed = False
        for name, deps in imports.items():
            if name not in population and deps & population:
                population.add(name)
                changed = True
    return population


#: A bash array whose name ends `_gates`, opened on its own line. The ONLY
#: place a bare filename counts as an invocation -- see `hook_invocations`.
GATE_LIST_OPEN = re.compile(r"[A-Za-z_][A-Za-z0-9_]*_gates=\(\s*$")
#: One quoted member of such a list: a bare module name, optional arguments.
GATE_LIST_MEMBER = re.compile(r'"([A-Za-z0-9_.-]+\.py)(?:\s[^"]*)?"\s*$')
#: A gate run as its wz-verify port (`tools/wz-verify`), by the one entry point that builds and
#: runs it: `bash scripts/wz-verify.sh <gate> ...`. The port is that gate, so a hook running it
#: runs the module of the same name; once a gate is ported, its module is left to the importers
#: of what it still holds, and the hook names the port and never the file.
WZ_VERIFY_CALL = re.compile(r"\bscripts/wz-verify\.sh\s+([A-Za-z0-9_]+)\b")


def hook_invocations(hook_src: str) -> set[str]:
    """Which scripts/lib modules the pre-push hook names.

    TWO forms, because the hook legitimately uses both and forcing one shape on
    it would be this gate dictating rather than reading.

    Most gates spell the path on their own invocation line
    (`python3 scripts/lib/x.py`). Gate 2z runs a LIST, and that list holds BARE
    names with the prefix on the invocation instead -- which is not cosmetic:
    `hook_gate_boundary_gate.py` grades a section by matching
    `(python3|bash)\\s+scripts/` against its code, so a loop expanding a full
    path out of an array reads to that gate as a section that runs NOTHING.
    MEASURED rather than supposed: R2576 shipped the array form and hosted
    Layer C0 refused the next push, naming `gate 2z`.

    The bare form is read ONLY from inside a `*_gates=( ... )` array, so a
    quoted filename anywhere else in the hook cannot pass for an invocation.
    """
    out: set[str] = set()
    marker = LIB_REL + "/"
    in_list = False
    for line in hook_src.split("\n"):
        stripped = line.lstrip()
        if stripped.startswith("#"):
            continue
        if GATE_LIST_OPEN.match(stripped):
            in_list = True
            continue
        if in_list:
            if stripped.startswith(")"):
                in_list = False
            else:
                member = GATE_LIST_MEMBER.match(stripped)
                if member:
                    out.add(member.group(1))
                continue
        start = 0
        while True:
            at = line.find(marker, start)
            if at < 0:
                break
            token = ""
            for ch in line[at + len(marker) :]:
                if ch.isalnum() or ch in "_.-":
                    token += ch
                else:
                    break
            if token.endswith(".py"):
                out.add(token)
            start = at + len(marker)
        out |= {f"{name}.py" for name in WZ_VERIFY_CALL.findall(line)}
    return out


HOOK_SOURCE = re.compile(r"^\s*(?:if\s+!\s+)?source\s+\"?(" + LIB_REL + r"/[A-Za-z0-9_.-]+\.sh)\"?")


def hook_sourced(hook_src: str) -> list[str]:
    """The `scripts/lib` shell libraries the hook SOURCES, in order.

    A sourced library is the hook's own text by another file: what it runs, every push runs.
    Gate 2c sources `previous-run-gate.sh`, which calls `hosted_red_ack.py` on the range being
    pushed, and a reader of the hook's text alone reported that gate unreached while every push
    ran it -- the R2686 shape one level over, in shell instead of python. Only a `source` of a
    constant `scripts/lib/*.sh` path is followed; a commented one is not a source.
    """
    out: list[str] = []
    for line in hook_src.split("\n"):
        if line.lstrip().startswith("#"):
            continue
        m = HOOK_SOURCE.match(line)
        if m and m.group(1) not in out:
            out.append(m.group(1))
    return out


#: A `scripts/lib` shell library RUN with bash rather than sourced: gate 6 runs
#: `reduced-features-gate.sh`, which runs `reduced_points_gate.py`.
HOOK_RUN = re.compile(r"\bbash\s+\"?(" + LIB_REL + r"/[A-Za-z0-9_.-]+\.sh)\b")

#: A shell variable bound to the library's OWN directory, the spelling a library
#: that may be run from any directory reaches its siblings by
#: (`lib_dir="$(cd "$(dirname "$0")" && pwd)"`). A binding that walks out of the
#: directory (`.../../..`) is not one: its `/` stands between `dirname` and `)"`.
OWN_DIR_BINDING = re.compile(
    r"^\s*(?:local\s+|readonly\s+)?([A-Za-z_][A-Za-z0-9_]*)="
    r"\"\$\((?:cd\s+\"\$\(dirname\s+\"\$(?:0|\{BASH_SOURCE\[0\]\})\"\)\"\s*&&\s*pwd"
    r"|dirname\s+\"\$(?:0|\{BASH_SOURCE\[0\]\})\")\)\"",
    re.M,
)


def hook_libraries(hook_src: str) -> list[str]:
    """The `scripts/lib` shell libraries a text sources or runs with bash, in order.

    A library the hook RUNS is the hook's own text by another file as much as one
    it sources: what it runs, every push that reaches it runs. Gate 6 runs
    `reduced-features-gate.sh`, which runs `reduced_points_gate.py`, and a reader
    following `source` alone reported that gate unreached while gate 6 ran it.
    """
    out = hook_sourced(hook_src)
    for line in hook_src.split("\n"):
        if line.lstrip().startswith("#"):
            continue
        for m in HOOK_RUN.finditer(line):
            if m.group(1) not in out:
                out.append(m.group(1))
    return out


def own_dir_resolved(lib_src: str) -> str:
    """`lib_src` with each use of its own-directory variable spelled `scripts/lib/`.

    The library lives in `scripts/lib`, so `"$lib_dir/x.py"` IS `scripts/lib/x.py`;
    written that way, `hook_invocations` and `hook_sourced` read it as they read
    the hook's own lines.
    """
    for name in dict.fromkeys(OWN_DIR_BINDING.findall(lib_src)):
        lib_src = re.sub(
            r"\"?\$(?:" + name + r"|\{" + name + r"\})/", LIB_REL + "/", lib_src
        )
    return lib_src


def library_closure(hook_src: str, read) -> str:
    """The text of every library the hook reaches, and every library those reach.

    `read(rel)` is the library's text, or None when it is not there: a library
    the hook names and the tree lacks is the hook's own failure to report, not a
    reach this gate can grade. Each text is `own_dir_resolved` before it is read
    for the libraries IT reaches, so a library that sources a sibling through
    its own-directory variable is followed too.
    """
    parts: list[str] = []
    seen: set[str] = set()
    frontier = hook_libraries(hook_src)
    while frontier:
        rel = frontier.pop(0)
        if rel in seen:
            continue
        seen.add(rel)
        src = read(rel)
        if src is None:
            continue
        src = own_dir_resolved(src)
        parts.append(src)
        frontier.extend(hook_libraries(src))
    return "\n".join(parts)


def module_invocations(src: str, population: set[str]) -> set[str]:
    """Which population modules THIS module names as a string constant in code.

    R2686 — the reach question is "does a push RUN this gate", and until now it
    was answered by reading the hook's text alone. A gate the hook runs may run
    another: `changed_crate_packages.py` shells out to `doclink_dependents.py`,
    which is how gate 4 gets its Layer C1bz population. Textually the hook
    stopped naming `doclink_dependents.py` the moment that call moved one level
    down, and this gate reported it unreached while every push still ran it.

    The alternatives were both worse than widening the reader. A DEFERRED row
    would have been FALSE -- the gate is not deferred, it runs on every push --
    and re-adding a direct hook call would run the same expansion twice per
    push to satisfy a text match. Neither is a measurement.

    ⛔ A MENTION IS NOT A CALL, and the first cut of this got that wrong in the
    loud direction -- worth recording because the tree has the same error filed
    as a search defect ("counting NAMES and calling it counting CALLS"). Reading
    any code-position string constant made the hook appear to run `bump_sweep`,
    `capi_c_abi_pin`, `cdylib_soname_gate`, `debt_plane_census` and
    `prose_named_identifier_gate` -- every one a module that some corpus-wide
    gate ENUMERATES by name. Five false reaches, each contradicting a DEFERRED
    row that was correct.

    So the rule is a CALL: a string naming a population module that reaches the
    argument list of a `subprocess` invocation, either written there or bound to
    a name first (`DOCLINK = ... / "doclink_dependents.py"`, then
    `subprocess.run([sys.executable, str(DOCLINK), ...])`, which is the shape
    that prompted this). Docstrings fall out for free: nothing in one reaches a
    call's arguments.

    ⚠ THE ERROR DIRECTION IS CHOSEN. An invocation spelled in a way this cannot
    see is reported UNREACHED -- a false finding someone must answer, which is
    loud. The opposite, a mention read as a call, is silent under-reporting, and
    under-reporting is the one defect this gate must not have. A file that does
    not parse contributes nothing, for the same reason.
    """
    try:
        tree = ast.parse(src)
    except SyntaxError:
        return set()

    def py_names(node) -> set[str]:
        found: set[str] = set()
        for sub in ast.walk(node):
            if isinstance(sub, ast.Constant) and isinstance(sub.value, str):
                name = sub.value.strip().rsplit("/", 1)[-1]
                if name in population:
                    found.add(name)
        return found

    # A name bound to a module path anywhere in the file, so the common
    # module-level-constant spelling is followed rather than missed.
    bindings: dict[str, set[str]] = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Assign) and node.value is not None:
            found = py_names(node.value)
            if found:
                for target in node.targets:
                    if isinstance(target, ast.Name):
                        bindings.setdefault(target.id, set()).update(found)
        elif isinstance(node, ast.AnnAssign) and node.value is not None:
            found = py_names(node.value)
            if found and isinstance(node.target, ast.Name):
                bindings.setdefault(node.target.id, set()).update(found)

    out: set[str] = set()
    for node in ast.walk(tree):
        if not isinstance(node, ast.Call):
            continue
        func = node.func
        callee = (
            func.attr
            if isinstance(func, ast.Attribute)
            else func.id if isinstance(func, ast.Name) else ""
        )
        if callee not in SUBPROCESS_CALLS:
            continue
        for arg in list(node.args) + [kw.value for kw in node.keywords if kw.value]:
            out |= py_names(arg)
            for sub in ast.walk(arg):
                if isinstance(sub, ast.Name) and sub.id in bindings:
                    out |= bindings[sub.id]
    return out


def reachable_from_hook(
    hook_src: str, sources: dict[str, str], population: set[str]
) -> tuple[set[str], set[str]]:
    """Every population gate a push RUNS: the hook's own calls, then theirs.

    Returns (all reachable, reached only indirectly) so the report can say
    which is which. A gate reached only through another is still run by every
    push -- that is the whole claim -- but hiding the distinction would turn
    this widening into a way for the direct set to rot unnoticed.
    """
    direct = hook_invocations(hook_src)
    reachable = set(direct)
    frontier = [n for n in direct]
    seen: set[str] = set()
    while frontier:
        name = frontier.pop()
        if name in seen:
            continue
        seen.add(name)
        src = sources.get(name)
        if src is None:
            continue
        for dep in module_invocations(src, population):
            if dep not in reachable:
                reachable.add(dep)
            if dep not in seen:
                frontier.append(dep)
    return reachable, reachable - direct


def findings_from(
    population: set[str], invoked: set[str], deferred: dict[str, str]
) -> tuple[list[str], int]:
    """(findings, population size). Pure: the rule sees three sets, no tree."""
    out: list[str] = []
    if not population:
        out.append(
            "no module under scripts/lib reads the atomic store or enumerates "
            "the tracked corpus. The derivation found nothing to grade, which "
            "reads exactly like a clean surface and is not one -- a round in "
            "this workspace changes those subjects nearly every time."
        )
        return out, 0

    for name in sorted(population):
        if name in invoked or name in deferred:
            continue
        out.append(
            f"`{name}` is fed by what a round changes -- the atomic store or "
            f"the tracked corpus -- and the pre-push hook does not run it, so "
            f"the commit that moves its subject cannot see what it moved. Run "
            f"it in the hook, or add a DEFERRED row saying what that costs."
        )
    for name in sorted(deferred):
        if name not in population:
            out.append(
                f"DEFERRED names `{name}`, which no longer reads either "
                f"subject. A deferral for a gate that has left the population "
                f"is a row nobody will ever re-read: drop it."
            )
        elif name in invoked:
            out.append(
                f"DEFERRED says the hook does not run `{name}` and the hook "
                f"runs it. One of the two is stale, and a false deferral is "
                f"worse than none: it claims a cost that is not being paid."
            )
    return out, len(population)


def report(
    population: set[str],
    invoked: set[str],
    deferred: dict[str, str],
    indirect: set[str] | None = None,
) -> None:
    ran = sorted(n for n in population if n in invoked)
    print(
        f"round-fed-gate-reach: {len(population)} gate(s) are fed by what a "
        f"round changes, {len(ran)} run in {HOOK_REL}, {len(deferred)} deferred"
    )
    # R2686 — named, not folded into the count. A gate the hook reaches only
    # THROUGH another is still run by every push, but printing which ones lets
    # a reader see the indirection rather than infer a flat list that is no
    # longer true.
    via = sorted(n for n in (indirect or set()) if n in population)
    if via:
        print(
            f"  reached INDIRECTLY, by a gate the hook runs: {', '.join(via)}"
        )
    for name in sorted(deferred):
        print(f"  deferred: {name} -- {deferred[name]}")


def run(root: Path) -> int:
    sources = modules(root)
    corpus_dirs = tracked_dirs(root)
    corpus_files = tracked_paths(root)
    if not corpus_dirs:
        # Seed rule 2b's input, and an empty one silently narrows the rule to
        # 2a. A derivation whose own input went missing does not report green.
        print(
            "round-fed-gate-reach: FAIL -- `git ls-files` named no tracked "
            "directory, so seed rule 2b graded nothing and the population "
            "below is narrower than the rule by an amount nobody measured.",
            file=sys.stderr,
        )
        return 1
    if not corpus_files:
        # R2653 — seed rule 1's input, guarded the same way and for the same
        # reason: an empty file set narrows that rule to nothing, and a
        # derivation whose input went missing must not report a clean surface.
        print(
            "round-fed-gate-reach: FAIL -- `git ls-files` named no tracked "
            "file, so seed rule 1 graded nothing and the population below is "
            "narrower than the rule by an amount nobody measured.",
            file=sys.stderr,
        )
        return 1
    population = round_fed(sources, corpus_dirs, corpus_files)
    hook_src = (root / HOOK_REL).read_text()
    # What the hook sources or runs is read as the hook's own text, and so is what THAT sources
    # or runs (`library_closure`).
    def read(rel: str) -> str | None:
        path = root / rel
        return path.read_text() if path.is_file() else None

    hook_src += "\n" + library_closure(hook_src, read)
    invoked, indirect = reachable_from_hook(hook_src, sources, population)
    findings, size = findings_from(population, invoked, DEFERRED)
    report(population, invoked, DEFERRED, indirect)
    if findings:
        print("round-fed-gate-reach: FAIL", file=sys.stderr)
        for finding in findings:
            print(f"  - {finding}", file=sys.stderr)
        return 1
    print(f"round-fed-gate-reach: OK -- {size} gate(s) accounted for")
    return 0


def selftest() -> int:
    failed = 0
    store_seed = f'STORE = "{STORE_PATH}"\n'
    corpus_seed = 'D = "scripts/lib"\nfor p in D.glob("*.py"):\n    pass\n'
    # The fixture's tracked-directory set, standing in for `git ls-files`. It
    # deliberately does NOT hold every directory this tree has: an arm below
    # asks what happens to a glob under a name the set does not carry.
    dirs = {"scripts", "crates", "docs"}

    closure_cases: list[tuple[str, dict[str, str], set[str]]] = [
        ("a module naming the store is a seed", {"a.py": store_seed}, {"a.py"}),
        (
            "a module naming the store in a COMMENT is not",
            {"a.py": f"# {STORE_PATH}\nX = 1\n"},
            set(),
        ),
        ("a module enumerating the gate corpus is a seed", {"a.py": corpus_seed}, {"a.py"}),
        (
            "naming the corpus WITHOUT globbing is not -- it opens one file",
            {"a.py": 'D = "scripts/lib"\nopen(D)\n'},
            set(),
        ),
        (
            "globbing WITHOUT naming the corpus is not -- it globs elsewhere",
            {"a.py": 'P.glob("*.py")\n'},
            set(),
        ),
        (
            "`git ls-files` alone is a seed -- it IS the enumerator",
            {"a.py": 'subprocess.run(["git", "ls-files"])\n'},
            {"a.py"},
        ),
        (
            "`ls-files` in a COMMENT is not, same as the store rule",
            {"a.py": "# git ls-files\nX = 1\n"},
            set(),
        ),
        (
            "a glob under ANOTHER tracked tree is a seed -- R2578's miss",
            {"a.py": 'D = "crates"\nfor p in D.rglob("*.rs"):\n    pass\n'},
            {"a.py"},
        ),
        (
            "a glob under a tracked SUBTREE is a seed -- its subject is narrower, not absent",
            {"a.py": 'D = "crates/wz-capture/src"\nfor p in D.glob("*.rs"):\n    pass\n'},
            {"a.py"},
        ),
        (
            "a glob under a name the tree does not track is NOT",
            {"a.py": 'D = "target/debug"\nfor p in D.glob("*.rs"):\n    pass\n'},
            set(),
        ),
        (
            "an importer of a seed is in the population",
            {"a.py": store_seed, "b.py": "import a\n"},
            {"a.py", "b.py"},
        ),
        (
            "the closure is transitive, not one hop",
            {"a.py": store_seed, "b.py": "import a\n", "c.py": "from b import x\n"},
            {"a.py", "b.py", "c.py"},
        ),
        ("an unrelated module stays out", {"a.py": store_seed, "z.py": "import json\n"}, {"a.py"}),
        ("a module that does not parse is reported, never dropped", {"a.py": "def (\n"}, {"a.py"}),
        # R2653 — seed rule 1. The first of these is the shape that cost two
        # hosted jobs: ONE named tracked file, no glob, no enumeration.
        (
            "naming ONE tracked file is a seed -- R2652's miss",
            {"a.py": 'HOOK = ".githooks/pre-push"\nopen(HOOK)\n'},
            {"a.py"},
        ),
        (
            "and naming it in a COMMENT is not, as for every other rule",
            {"a.py": "# .githooks/pre-push\nX = 1\n"},
            set(),
        ),
        (
            "a path the tree does not track is NOT a seed, however file-shaped",
            {"a.py": 'P = "crates/target/debug/build.log"\nopen(P)\n'},
            set(),
        ),
    ]
    # Seed rule 1's corpus for the fixture: two tracked files, one of which no
    # arm names, so an arm cannot pass by the set being a wildcard.
    files = {".githooks/pre-push", "scripts/run-ci.sh"}
    for name, sources, want in closure_cases:
        got = round_fed(sources, dirs, files)
        ok = got == want
        print(f"  [{'ok' if ok else 'FAIL'}] closure -- {name}: {sorted(got)}")
        if not ok:
            failed += 1

    # ── R2686 — reach through a gate the hook runs ──────────────────
    #
    # The population here is fixed so each arm is about the READER, not about
    # which modules happen to be round-fed in this tree.
    reach_pop = {"dep.py", "other.py"}
    reach_cases: list[tuple[str, str, set[str]]] = [
        (
            "a bare subprocess call naming a module is a CALL",
            'subprocess.run([sys.executable, "scripts/lib/dep.py"])\n',
            {"dep.py"},
        ),
        (
            "bound to a constant first, then called -- the real shape",
            'D = P / "dep.py"\nsubprocess.run([sys.executable, str(D), *a])\n',
            {"dep.py"},
        ),
        (
            "a MENTION is not a call -- the five false reaches this cost",
            'NAMES = ["dep.py", "other.py"]\nfor n in NAMES:\n    print(n)\n',
            set(),
        ),
        (
            "naming it in a DOCSTRING is not a call either",
            '"""This gate is what dep.py exists beside."""\nX = 1\n',
            set(),
        ),
        (
            "a comment naming it is not, as for every other rule here",
            '# dep.py\nX = 1\n',
            set(),
        ),
        (
            "check_output counts -- the spelling, not just `run`",
            'subprocess.check_output(["python3", "scripts/lib/other.py"])\n',
            {"other.py"},
        ),
        (
            "a module outside the population is not reported, however called",
            'subprocess.run([sys.executable, "scripts/lib/stranger.py"])\n',
            set(),
        ),
        (
            "a file that does not parse contributes nothing, never a guess",
            "def (\n",
            set(),
        ),
    ]
    for name, src, want in reach_cases:
        got = module_invocations(src, reach_pop)
        ok = got == want
        print(f"  [{'ok' if ok else 'FAIL'}] reach -- {name}: {sorted(got)}")
        if not ok:
            failed += 1

    # The closure itself: the hook names `a.py`, `a.py` calls `dep.py`, and
    # `dep.py` must come back REACHED and marked indirect. The second arm is
    # the anti-vacuity one -- with the call gone, `dep.py` must come back
    # unreached, or this whole widening could never fail.
    hook_src = "python3 scripts/lib/a.py --check\n"
    wired = {
        "a.py": 'D = P / "dep.py"\nsubprocess.run([sys.executable, str(D)])\n',
        "dep.py": "X = 1\n",
    }
    reach, indirect = reachable_from_hook(hook_src, wired, {"a.py", "dep.py"})
    ok = reach == {"a.py", "dep.py"} and indirect == {"dep.py"}
    print(f"  [{'ok' if ok else 'FAIL'}] reach -- closure marks the callee indirect: {sorted(reach)}")
    failed += 0 if ok else 1

    cut = {"a.py": 'D = P / "dep.py"\nprint(D)\n', "dep.py": "X = 1\n"}
    reach2, _ = reachable_from_hook(hook_src, cut, {"a.py", "dep.py"})
    ok = reach2 == {"a.py"}
    print(f"  [{'ok' if ok else 'FAIL'}] reach -- ANTI-VACUITY, no call means unreached: {sorted(reach2)}")
    failed += 0 if ok else 1

    # R2653 — rule 1's input starved, the twin of the directory arm below: an
    # empty file set drops a named-file seed in silence, which is why `run`
    # refuses to grade with one.
    starved_files = round_fed({"a.py": 'HOOK = ".githooks/pre-push"\nopen(HOOK)\n'}, dirs, set())
    ok = starved_files == set()
    print(
        f"  [{'ok' if ok else 'FAIL'}] closure -- an EMPTY tracked-file set "
        f"silently drops a named-file seed, which is why `run` refuses it: "
        f"{sorted(starved_files)}"
    )
    if not ok:
        failed += 1

    # The corpus rule with an EMPTY directory set narrows to rule 2a in
    # silence, which is why `run` refuses to grade with one. Pinned here so the
    # refusal cannot be deleted as redundant.
    starved = round_fed({"a.py": corpus_seed}, set())
    ok = starved == set()
    print(
        f"  [{'ok' if ok else 'FAIL'}] closure -- an EMPTY tracked-dir set "
        f"silently drops a corpus seed, which is why `run` refuses it: {sorted(starved)}"
    )
    if not ok:
        failed += 1

    hook_cases: list[tuple[str, str, set[str]]] = [
        ("an invocation is read", "if ! python3 scripts/lib/a_gate.py; then\n", {"a_gate.py"}),
        ("arguments do not hide the name", "python3 scripts/lib/a_gate.py --check\n", {"a_gate.py"}),
        ("a COMMENTED invocation does not count", "# python3 scripts/lib/a_gate.py\n", set()),
        ("two on one line are both read", "x=scripts/lib/a.py; y=scripts/lib/b.py\n", {"a.py", "b.py"}),
        (
            "a BARE name inside a `*_gates=(` list is an invocation",
            'round_fed_gates=(\n    "a.py"\n    "b.py --check"\n)\n',
            {"a.py", "b.py"},
        ),
        ("the same bare name OUTSIDE such a list is not", 'echo "a.py"\n', set()),
        (
            "the list ends at its closing paren",
            'x_gates=(\n    "a.py"\n)\necho "b.py"\n',
            {"a.py"},
        ),
        ("an array that is not a gate list opens nothing", 'other=(\n    "a.py"\n)\n', set()),
        (
            "a gate run as its wz-verify port is that gate",
            "if ! bash scripts/wz-verify.sh a_gate --check; then\n",
            {"a_gate.py"},
        ),
        ("a commented port run does not count", "# bash scripts/wz-verify.sh a_gate\n", set()),
    ]
    for name, src, want in hook_cases:
        got = hook_invocations(src)
        ok = got == want
        print(f"  [{'ok' if ok else 'FAIL'}] hook -- {name}: {sorted(got)}")
        if not ok:
            failed += 1

    source_cases: list[tuple[str, str, list[str]]] = [
        (
            "a sourced library is followed, in either spelling",
            "if ! source scripts/lib/a.sh; then\nsource \"scripts/lib/b.sh\"\n",
            ["scripts/lib/a.sh", "scripts/lib/b.sh"],
        ),
        ("a commented source is not", "# source scripts/lib/a.sh\n", []),
        ("a source outside scripts/lib is not", "source ~/.bashrc\n", []),
    ]
    for name, src, want in source_cases:
        got = hook_sourced(src)
        ok = got == want
        print(f"  [{'ok' if ok else 'FAIL'}] source -- {name}: {got}")
        if not ok:
            failed += 1

    # Gate 6's shape: the hook RUNS a library, which reaches its sibling module
    # through a variable bound to its own directory.
    run_lib = (
        'lib_dir="$(cd "$(dirname "$0")" && pwd)" || exit 1\n'
        'python3 "$lib_dir/r.py" check\n'
    )
    sourcing_lib = (
        'here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"\n'
        'source "$here/s.sh"\n'
        'm="$(bash "$here/t.sh" --list)"\n'
    )
    libs = {
        "scripts/lib/g.sh": run_lib,
        "scripts/lib/n.sh": sourcing_lib,
        "scripts/lib/s.sh": "python3 scripts/lib/u.py\n",
        "scripts/lib/t.sh": "python3 scripts/lib/v.py\n",
        "scripts/lib/w.sh": (
            'root="$(cd "$(dirname "$0")/../.." && pwd)"\npython3 "$root/x.py"\n'
        ),
    }
    library_cases: list[tuple[str, str, set[str]]] = [
        (
            "a library the hook RUNS is followed, and its own-directory variable read",
            "if ! bash scripts/lib/g.sh \"$range\"; then\n",
            {"r.py"},
        ),
        (
            "a library a library sources or runs is followed too",
            "nd=(bash scripts/lib/n.sh)\n",
            {"u.py", "v.py"},
        ),
        ("a COMMENTED run is not", "# bash scripts/lib/g.sh\n", set()),
        (
            "a variable that walks out of the directory is not the directory",
            "bash scripts/lib/w.sh\n",
            set(),
        ),
        ("a library the tree lacks reaches nothing", "bash scripts/lib/gone.sh\n", set()),
    ]
    for name, src, want in library_cases:
        got = hook_invocations(src + "\n" + library_closure(src, libs.get))
        ok = got == want
        print(f"  [{'ok' if ok else 'FAIL'}] library -- {name}: {sorted(got)}")
        if not ok:
            failed += 1

    rule_cases: list[tuple[str, set[str], set[str], dict[str, str], int]] = [
        ("every member runs -> clean", {"a.py"}, {"a.py"}, {}, 0),
        ("a member the hook does not run -> the R2572 shape", {"a.py"}, set(), {}, 1),
        ("a member with a deferral -> silent", {"a.py"}, set(), {"a.py": "slow"}, 0),
        ("a deferral outside the population -> stale row", {"a.py"}, {"a.py"}, {"b.py": "slow"}, 1),
        ("a deferral the hook actually runs -> false deferral", {"a.py"}, {"a.py"}, {"a.py": "slow"}, 1),
        ("an EMPTY population FAILS rather than passing", set(), set(), {}, 1),
    ]
    for name, population, invoked, deferred, want in rule_cases:
        got, _size = findings_from(population, invoked, deferred)
        ok = len(got) == want
        print(f"  [{'ok' if ok else 'FAIL'}] rule -- {name}: {len(got)}, want {want}")
        if not ok:
            failed += 1
            for g in got:
                print(f"        {g}")

    # +1 for the starved-directory-set arm, which is not in a case table
    # because its input is the one the tables hold fixed.
    total = (
        len(closure_cases) + len(hook_cases) + len(source_cases) + len(library_cases)
        + len(rule_cases) + 1
    )
    if failed:
        print(f"round-fed-gate-reach selftest: {failed} of {total} arm(s) FAILED")
        return 1
    print(f"round-fed-gate-reach selftest: {total}/{total} arm(s) pass")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description="a gate fed by what a round changes must run where the round happens"
    )
    parser.add_argument("--selftest", action="store_true", help="drive the rule")
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    return run(REPO_ROOT)


if __name__ == "__main__":
    raise SystemExit(main())
