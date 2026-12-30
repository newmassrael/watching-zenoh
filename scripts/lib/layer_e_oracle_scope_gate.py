#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R2358 (no register item) -- Layer E must not SELECT a test whose oracle it
does not PROVISION.

THE DEFECT, and why it went six hosted runs without being caught.

Layer E sweeps `cargo test -p wz-integration-tests -- --ignored` minus a
hand-written list of name tokens. The sweep therefore ADOPTS every ignored test
added to that crate, automatically and silently. The job itself builds two
things: the zenoh-pico CLI binaries and `wz-ap-demo`. It does NOT build zenohd
or the core zenoh examples -- that is the zenohd-provisioning lane's job.

R2350 added three tests that drive the zenoh CORE EXAMPLE `z_get`. Their names
match no token, so the sweep took them, and the helper that resolves that binary
asserts rather than skipping -- deliberately, because "a missing oracle must not
degrade into a green run". So the lane panicked on a binary it was never going
to have, and it did so on every push until this gate existed.

The lane's own comment already recorded the shape: the token list "has been
extended twice already", then a third time, and -- in its own words -- "the
sweep is not count-guarded, so there is no number to follow it". Three
extensions and a stated blind spot is a class, not an accident. A memo is not a
mechanism.

THE POPULATION IS DERIVED FROM BOTH SIDES, which is the whole design.

  SELECTED   = the ignored test fns in that crate MINUS the tokens actually
               written in `run-ci.sh`. The token list is PARSED OUT of the sweep
               line, never copied here -- a second copy would drift the day
               either moves, and drift is this gate's own subject.
  NEEDS_ORACLE = a test whose FILE reaches a binary family this job does not
               build. Derived from the helper NAME the test calls, not from a
               list of test names.
  OFFENDER   = the intersection. It must be empty.

⚠ THE FIRST DRAFT OF THIS SCAN REPORTED ZERO OFFENDERS while three tests were
red on hosted CI, and the reason is worth keeping: it looked for the literal
`#[tokio::test]`, and this tree writes
`#[tokio::test(flavor = "multi_thread", worker_threads = 2)]`. The bracketed
form never matched, so the scan read an imagined tree and agreed with nothing.
The selftest fixtures below therefore use the PARAMETERISED attribute, because a
fixture tidier than the tree measures the fixture.
"""

from __future__ import annotations

import argparse
import bisect
import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import crossimpl_corpus as corpus  # noqa: E402
import retarget_test_refs  # noqa: E402
import test_sources  # noqa: E402

#: What `--check` reads of the tree (changed_gate_selftests.py).
ARM_READS = {"--check": ("crates/wz-integration-tests/tests/**", "scripts/run-ci.sh", ".github/workflows/nightly.yml")}

ROOT = pathlib.Path(__file__).resolve().parents[2]
TEST_DIR = pathlib.Path("crates/wz-integration-tests/tests")
RUN_CI = pathlib.Path("scripts/run-ci.sh")
NIGHTLY = pathlib.Path(".github/workflows/nightly.yml")

#: Helpers that resolve a binary Layer E does NOT build. Each names a FAMILY,
#: not a file: the zenohd-provisioning lane builds these from the pinned
#: checkout, and this job builds only the pico CLI and wz-ap-demo.
#:
#: R2804 — `wz_zenoh_oracle_binary` joins: a wz-AUTHORED oracle under `oracles/`,
#: linking upstream, which this job builds no more than it builds zenohd. It was
#: absent because the list was written from the two families that had bitten,
#: and E8t's `future-stamp` legs stayed out of the sweep only because their
#: names happen to carry `wz_router`. A third file reaching an oracle this job
#: lacks would have been adopted in silence.
#:
#: `wz_held_listener_binary` joins: the `hold_a_listener` example of a build that
#: listens, which Layer C1co builds for each engine and names in
#: `WZ_PICO_LISTENER_BIN`. Layer E's sweep adopted the three tests that drive it
#: (L4 of docs/capi-pico-on-coop-engine.md) and they panicked on the unset
#: variable on the hosted run of round 3809, the same class as the families above.
#:
#: `wz_dialer_binary` joins: the `dial_a_listener` example of the build under test, which Layer
#: C1co builds for each engine and names in `WZ_PICO_DIALER_BIN`, for the tests in which it dials
#: upstream's CLI run as a listener. Its tests carry `wz_dialer` and are skipped by the sweep.
#:
#: The three `wz_capi_c_*` resolvers join: they return the zenoh-c ABI library
#: `cargo build -p wz-capi-c` writes, which this job never builds (the lane
#: builds `wz-capi-pico` and `wz-ap-demo`, and wz-capi-c is no dependency of the
#: test crate). Their tests are the lanes' that build that library (C1cc, C1ce,
#: P). The sweep adopted them, and they stayed quiet on hosted CI only because
#: they first ask for a zenoh-c oracle a hosted E runner does not have. On a
#: machine that has the oracle they ran and refused whatever library an earlier
#: lane had left in the checkout ("OLDER than the wz-capi-c sources it
#: links"): 56 tests on the 2026-11-08 fleet run.
#:
#: The two `zenoh_c_*` resolvers of the real zenoh-c join: its recipe fetches, the lane asks for no
#: such fixture, and a test of the sweep runs in the isolated network, where it cannot be made. Layer
#: C1cc provisions it and runs the tests that link it.
UNPROVISIONED_HELPERS = (
    "zenoh_core_example_binary",
    "zenoh_ext_example_binary",
    "wz_zenoh_oracle_binary",
    "wz_held_listener_binary",
    "wz_dialer_binary",
    "wz_capi_c_cdylib",
    "wz_capi_c_release_cdylib",
    "wz_capi_c_staticlib",
    "zenoh_c_oracle",
    "zenoh_c_shared_library",
)

#: What a test names to run a program on wz's build of the pico C library: the resolvers of
#: `crates/wz-integration-tests/src/lib.rs` that return that library, a form or an arm of it, or
#: compile a program against it, and the module of the conformance suite's upper testers, one of which is
#: linked to it. Such a test reads fixtures no other test of the sweep does, so the lane's two halves
#: (`HALVES`) each build what their own tests read.
LIBRARY_NAMES = re.compile(
    r"\b(?:wz_capi_pico_\w+|PicoLibraryForm|PicoHeaderArm|compile_pico_example_against_wz_capi\w*|pico_cdylib_\w+|upper_tester)\b"
)
#: The halves of the sweep: the tests whose module runs a program on wz's pico library, by itself or
#: through a module beside it it takes from, and every other one.
DEMO, LIBRARY = "demo", "library"
HALVES = (DEMO, LIBRARY)
#: The half a hosted job runs, as its `env` states it.
HALF_RUN = re.compile(r"^\s+WZ_E_PART:\s*(\S+)\s*$", re.M)
#: A module beside this one a test's code takes from (`super::coop_peer_to_pico::...`).
SIBLING = re.compile(r"\b(?:super|crate::files)::(\w+)")

#: The sweep line is found by the crate it runs, so a rename of the lane
#: function cannot hide it.
#:
#: ⚠ CANDIDATES ARE FILTERED, NOT TAKEN FIRST. `run-ci.sh` mentions this exact
#: command as a STRING LITERAL in the lane's own selfcheck, and the first draft
#: of this gate matched that mention and reported "0 skip token(s)" -- which
#: would have made every selected test an offender for a reason that had nothing
#: to do with the tree. The real invocation is the one that carries `--skip`
#: tokens; exactly one must, and both zero and several are a FAIL rather than a
#: guess.
SWEEP = re.compile(
    r"cargo test -p wz-integration-tests[^\n]*--ignored((?:[^\n)]|\n\s*)*)", re.M
)
TOKEN = re.compile(r"--skip\s+(\S+)")
#: A form of the pico C library a test names in its own body (`PicoLibraryForm::Default`): it
#: reads that build whatever form its lane states, and a lane builds the form it states, by
#: `local -x WZ_PICO_LIBRARY_FORM=<word>` in the function that runs the sweep (`pico_library_dir`
#: in run-ci.sh); a form's word is its variant in lower case (`PicoLibraryForm::word`). The
#: default-form symbol census was adopted so, read a directory Layer E never builds, and panicked
#: on every nightly run until this scan knew the shape.
FORM_NAMED = re.compile(r"\bPicoLibraryForm::([A-Z]\w*)")
FORM_STATED = re.compile(r"^\s*local\s+-x\s+WZ_PICO_LIBRARY_FORM=(\w+)", re.M)
SHELL_FN = re.compile(r"^\w+\(\)\s*\{", re.M)
#: From its own line on: a match that begins at the blank lines above is tried from each of them.
FN = re.compile(r"^[^\S\n]*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)\s*\(", re.M)
#: A test's own `#[ignore = "reason"]` text. A test that reaches zenohd through a
#: re-run of other tests (a network-namespace leg) calls no helper from
#: `UNPROVISIONED_HELPERS` itself, so the file-level scan cannot see it; its reason
#: is where it says what it needs. Hosted run 37992839539: Layer E selected the
#: no-default-route scout leg (reason: "needs a network namespace and zenohd"),
#: whose name carried no `zenohd` token, and its inner leg panicked on the missing
#: binary.
IGNORE_REASON = re.compile(r'#\[ignore\s*=\s*"((?:[^"\\]|\\.)*)"', re.S)
#: An attribute of a stack (`attributes_of`) that makes its fn a test, and one that ignores it.
TEST_ATTR = re.compile(r"\s*#\[\s*(?:tokio::)?test\b")
IGNORE_ATTR = re.compile(r"\s*#\[\s*ignore\b")

#: Below this the scan stopped matching the tree rather than the tree becoming
#: clean. Layer E selects over a hundred ignored tests.
MIN_SELECTED = 60


class SweepUnreadable(Exception):
    """The sweep's `--skip` list cannot be read: no sweep, or more than one."""


def narrowed_to_one_target(invocation: str) -> bool:
    """An invocation that names `--test <file>` before `--ignored` selects one file, not the
    sweep. The cooperative engine's drop-in leg runs one file against another library and skips
    what that library does not have, so its tokens are its own and grade nothing here."""
    return re.search(r"\s--test\s", invocation.split("--ignored", 1)[0]) is not None


def sweep_in(text: str) -> re.Match:
    """The one sweep invocation `text` (run-ci.sh, expanded) runs: the one that carries `--skip`
    tokens and is not narrowed to one target."""
    with_tokens = [
        m
        for m in SWEEP.finditer(text)
        if TOKEN.findall(m.group(0)) and not narrowed_to_one_target(m.group(0))
    ]
    if len(with_tokens) != 1:
        raise SweepUnreadable(
            "expected exactly ONE `cargo test -p wz-integration-tests -- "
            "--ignored` invocation carrying `--skip` tokens in %s, found %d. Zero "
            "means the lane was renamed or restructured and this gate grades a "
            "sweep that no longer exists -- repoint it, do not delete it. Several "
            "means the scope is split and picking one would be a guess."
            % (RUN_CI, len(with_tokens))
        )
    return with_tokens[0]


def tokens_in(text: str) -> list[str]:
    """The `--skip` tokens of the one sweep `text` (run-ci.sh, expanded) runs: the one reader
    of that list, which `lane_reach_gate` and the sweep's own count of a family read through."""
    return TOKEN.findall(sweep_in(text).group(0))


def stated_form(text: str) -> str | None:
    """The form of the pico C library the function running the sweep states it built, by the last
    `WZ_PICO_LIBRARY_FORM` it sets before the sweep; None where it states none, and then every
    form a test names is one the lane does not build."""
    at = sweep_in(text).start()
    start = max((m.start() for m in SHELL_FN.finditer(text, 0, at)), default=0)
    forms = FORM_STATED.findall(text, start, at)
    return forms[-1] if forms else None


def sweep_text(root: pathlib.Path) -> str:
    return retarget_test_refs.expand((root / RUN_CI).read_text(errors="replace"))


def sweep_tokens(root: pathlib.Path) -> list[str]:
    return tokens_in(sweep_text(root))


def test_path(path: pathlib.Path, name: str) -> str:
    """The name libtest matches a `--skip` token against: the fn's module path.

    A file of a merged target (`tests/<target>/files/<stem>.rs`) is the module
    `files::<stem>` of that target's binary, so its test is
    `files::<stem>::<fn>`; a target of its own is its bare fn. Matching a token
    against the fn alone would call a test selected that the token removes by
    its module, and the other way round."""
    if path.parent.name == "files":
        return "files::%s::%s" % (path.stem, name)
    return name


def attributes_of(raw: str, code: str) -> dict[int, list[str]]:
    """Every fn of a file, by the offset of its name in `code`, with the attributes stacked on it.

    `code` is the file with comments and literals blanked (`crossimpl_corpus.strip_code`), so a
    fn or an attribute written in a comment is none. The stack is the run of attributes directly
    above the fn, read upward through the comment lines between them and stopped by any other
    line, each attribute whole from the raw text however many lines it spans: a window of text
    before the fn would read the attributes of the test above a helper as the helper's own.
    """
    code_lines = code.splitlines()
    raw_lines = raw.splitlines()
    starts = corpus.line_starts_of(code)
    first_of_last = {last: first for first, last in corpus.attribute_spans(code).items()}
    stacks: dict[int, list[str]] = {}
    for m in FN.finditer(code):
        line = bisect.bisect_right(starts, m.start(1)) - 1
        attrs: list[str] = []
        i = line - 1
        while i >= 0:
            if i in first_of_last:
                first = first_of_last[i]
                attrs.append("\n".join(raw_lines[first:i + 1]))
                i = first - 1
            elif not code_lines[i].strip() and raw_lines[i].strip().startswith("//"):
                i -= 1
            else:
                break
        stacks[m.start(1)] = attrs
    return stacks


def library_modules(root: pathlib.Path) -> set[pathlib.Path]:
    """The test sources whose tests run a program on wz's pico library (`LIBRARY_NAMES`), each by
    its own code or by a module beside it that does, however far."""
    codes = {path: corpus.strip_code(path.read_text(errors="replace")) for path in test_sources.files(root / TEST_DIR)}
    takes = {path: {path.with_name(stem + ".rs") for stem in SIBLING.findall(code)} for path, code in codes.items()}
    found = {path for path, code in codes.items() if LIBRARY_NAMES.search(code)}
    while grown := {path for path, beside in takes.items() if beside & found} - found:
        found |= grown
    return found


def half_modules(root: pathlib.Path) -> dict[str, set[str]]:
    """The modules of the sweep's selected tests, as libtest's filters name them, by half. ValueError
    where one name is in both: a filter would take a half's tests into the other."""
    selected, _, _ = scan(root)
    library = library_modules(root)
    halves: dict[str, set[str]] = {half: set() for half in HALVES}
    for name, path, spelled in selected:
        halves[LIBRARY if path in library else DEMO].add(spelled.removesuffix(name))
    both = sorted(halves[DEMO] & halves[LIBRARY])
    if both:
        raise ValueError(f"module(s) of both halves of the sweep: {', '.join(both)}")
    return halves


def halves_unrun(workflow: str) -> str | None:
    """What is wrong with the halves the jobs of `workflow` (nightly.yml) run: each is run by one job,
    since a half no job runs is tests that stay green by never running."""
    run = HALF_RUN.findall(workflow)
    if sorted(run) == sorted(HALVES):
        return None
    return "%s runs the half(s) %s of Layer E, not each of %s once" % (NIGHTLY, run or "none", ", ".join(HALVES))


def scan(root: pathlib.Path):
    """`(selected, offenders)` -- both derived, neither listed."""
    text_ci = sweep_text(root)
    tokens = tokens_in(text_ci)
    form = stated_form(text_ci)
    selected: list[tuple[str, pathlib.Path, str]] = []
    offenders: list[tuple[str, str, str]] = []
    for path in test_sources.files(root / TEST_DIR):
        text = path.read_text(errors="replace")
        if "ignore" not in text:
            continue  # the sweep runs ignored tests alone
        code = corpus.strip_code(text)
        needs = [h for h in UNPROVISIONED_HELPERS if h in text]
        stacks = attributes_of(text, code)
        fns = list(FN.finditer(code))
        for at, m in enumerate(fns):
            name = m.group(1)
            attrs = stacks[m.start(1)]
            # NOT the bracketed literal -- see the module docstring.
            if not any(TEST_ATTR.match(attr) for attr in attrs):
                continue
            if not any(IGNORE_ATTR.match(attr) for attr in attrs):
                continue
            if any(tok in test_path(path, name) for tok in tokens):
                continue
            selected.append((name, path, test_path(path, name)))
            reasons = [r for attr in attrs for r in IGNORE_REASON.findall(attr)]
            body = code[m.end():fns[at + 1].start() if at + 1 < len(fns) else len(code)]
            other_forms = sorted({w.lower() for w in FORM_NAMED.findall(body)} - {form})
            if needs:
                offenders.append((name, path.name, needs[0]))
            elif reasons and "zenohd" in reasons[0].lower():
                offenders.append((name, path.name, "an ignore reason naming zenohd"))
            elif other_forms:
                offenders.append((name, path.name, "the %s form of the pico C library, and the lane "
                                  "states %s" % (other_forms[0], form or "none")))
    return selected, offenders, tokens


def selected_of(root: pathlib.Path, family: str) -> dict[str, int]:
    """How many of the tests the sweep selects carry `family` in the name libtest runs them by, in
    each half: the count a half checks its own run of that family against."""
    selected, _, _ = scan(root)
    library = library_modules(root)
    counts = dict.fromkeys(HALVES, 0)
    for _, path, spelled in selected:
        counts[LIBRARY if path in library else DEMO] += family in spelled
    return counts


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root", default=str(ROOT))
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--check", action="store_true", help="what it does where it is asked nothing else")
    ap.add_argument(
        "--selected",
        metavar="FAMILY",
        help="print how many selected tests of --half carry FAMILY in their name; none in either half is a failure",
    )
    ap.add_argument("--half", choices=HALVES)
    ap.add_argument(
        "--library-modules",
        action="store_true",
        help="print the modules whose selected tests run a program on wz's pico library, one a line",
    )
    args = ap.parse_args()
    if args.selftest:
        return selftest()

    root = pathlib.Path(args.root)
    try:
        if args.library_modules:
            modules = half_modules(root)
            if not modules[LIBRARY] or not modules[DEMO]:
                print("FAIL: a half of Layer E's sweep selects no test", file=sys.stderr)
                return 1
            print("\n".join(sorted(modules[LIBRARY])))
            return 0
        if args.selected is not None:
            if args.half is None:
                ap.error("--selected takes --half")
            counts = selected_of(root, args.selected)
            if not any(counts.values()):
                print(
                    "FAIL: Layer E's sweep selects no test carrying %r: a family the sweep is "
                    "asked to count has stopped being selected, or stopped being named so"
                    % args.selected,
                    file=sys.stderr,
                )
                return 1
            print(counts[args.half])
            return 0
        print("layer-e-oracle-scope: %s" % ", ".join(
            "%d module(s) of the %s half" % (len(modules), half) for half, modules in half_modules(root).items()))
        unrun = halves_unrun((root / NIGHTLY).read_text(encoding="utf-8"))
        if unrun:
            raise ValueError(unrun)
        selected, offenders, tokens = scan(root)
    except (SweepUnreadable, ValueError) as exc:
        print("FAIL: %s" % exc, file=sys.stderr if args.library_modules or args.selected else sys.stdout)
        return 1
    print(
        "layer-e-oracle-scope: %d ignored test(s) selected after %d skip token(s); "
        "%d need a binary this lane does not build"
        % (len(selected), len(tokens), len(offenders))
    )
    if len(selected) < MIN_SELECTED:
        print(
            "FAIL: only %d selected test(s), expected at least %d. A population "
            "that collapsed means this scan stopped matching the tree, not that "
            "the lane stopped sweeping." % (len(selected), MIN_SELECTED)
        )
        return 1
    if offenders:
        print("FAIL: Layer E SELECTS %d test(s) whose oracle it does not "
              "PROVISION:" % len(offenders))
        for name, f, helper in offenders:
            print("    - %s  (%s, calls %s)" % (name, f, helper))
        print(
            "      This job builds the zenoh-pico CLI, wz-ap-demo and the pico C\n"
            "      library in the form it states. A test that reaches a zenohd-family\n"
            "      binary, or another form of the library, belongs to the lane that\n"
            "      builds it. Add a `--skip` token to the sweep that covers it, and\n"
            "      CHECK THE TOKEN BOTH WAYS -- it must remove every offender and\n"
            "      no other selected test."
        )
        return 1
    print("layer-e-oracle-scope OK")
    return 0


def selftest() -> int:
    """Fixtures in the shapes this tree writes, not tidier ones."""
    import shutil
    import tempfile

    SWEEP_LINE = (
        "layer_e() {\n"
        "    (cd crates && cargo test -p wz-integration-tests --quiet -- --ignored \\\n"
        "        --skip wz_e2e_ --skip zenoh_zget)\n}\n"
    )
    # The PARAMETERISED attribute, deliberately: the bracketed literal is what
    # the first draft looked for and it never matches this tree.
    TOK = '#[tokio::test(flavor = "multi_thread", worker_threads = 2)]\n'
    IGN = '#[ignore = "binary-dep e2e"]\n'
    CALL = "let p = zenoh_core_example_binary(\"z_get\");\n"

    cases = [
        ("a selected test needing an unprovisioned oracle is an OFFENDER",
         TOK + IGN + "async fn wz_history_replies(x: u8) {\n" + CALL + "}\n", 1),
        ("a selected test that links the real zenoh-c is an OFFENDER",
         TOK + IGN + "async fn a_peer_dials(x: u8) {\n let l = zenoh_c_shared_library();\n}\n", 1),
        ("the same test, covered by a skip token, is not",
         TOK + IGN + "async fn a_zenoh_zget_case(x: u8) {\n" + CALL + "}\n", 0),
        ("a selected test that needs NO such oracle is not",
         TOK + IGN + "async fn wz_plain_case(x: u8) {\n let y = 1;\n}\n", 0),
        ("a NON-ignored test is outside the sweep entirely",
         TOK + "async fn wz_not_ignored(x: u8) {\n" + CALL + "}\n", 0),
        ("a selected test whose ignore reason names zenohd is an OFFENDER",
         TOK + '#[ignore = "needs a network namespace and zenohd"]\n'
         + "async fn wz_netns_leg(x: u8) {\n let y = 1;\n}\n", 1),
        ("the parameterised tokio attribute is recognised (the first draft's bug)",
         TOK + IGN + "async fn wz_param_attr(x: u8) {\n" + CALL + "}\n", 1),
    ]
    failures = 0
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="wz-layere-selftest-"))
    try:
        (tmp / RUN_CI.parent).mkdir(parents=True, exist_ok=True)
        (tmp / RUN_CI).write_text(SWEEP_LINE, encoding="utf-8")
        (tmp / TEST_DIR).mkdir(parents=True, exist_ok=True)
        for name, body, want in cases:
            for stale in (tmp / TEST_DIR).glob("*.rs"):
                stale.unlink()
            (tmp / TEST_DIR / "case.rs").write_text(body, encoding="utf-8")
            _, offenders, _ = scan(tmp)
            if len(offenders) != want:
                print("  selftest FAIL  %s: offenders=%d want %d"
                      % (name, len(offenders), want))
                failures += 1
            else:
                print("  selftest ok    %s" % name)

        # The token list must be READ, not assumed: emptying it turns the
        # covered case back into an offender.
        (tmp / RUN_CI).write_text(
            SWEEP_LINE.replace(" --skip zenoh_zget", ""), encoding="utf-8")
        (tmp / TEST_DIR / "case.rs").write_text(
            TOK + IGN + "async fn a_zenoh_zget_case(x: u8) {\n" + CALL + "}\n",
            encoding="utf-8")
        _, offenders, _ = scan(tmp)
        if len(offenders) != 1:
            print("  selftest FAIL  removing the token must re-offend the case")
            failures += 1
        else:
            print("  selftest ok    the skip list is READ from run-ci.sh, not assumed")

        # A token matches the test's MODULE PATH, as libtest's `--skip` does: a file of a
        # merged target whose STEM carries the token is skipped though no fn name does, and
        # the same file under another stem is selected and offends. The zenoh-c family
        # (`files::zenoh_c_*`, fns like `..._on_wz_and_libzenohc`) is that shape.
        (tmp / RUN_CI).write_text(SWEEP_LINE, encoding="utf-8")
        (tmp / TEST_DIR / "case.rs").unlink()
        merged = tmp / TEST_DIR / "it"
        (merged / "files").mkdir(parents=True, exist_ok=True)
        (merged / "main.rs").write_text("mod files;\n", encoding="utf-8")
        CAPI = "let lib = wz_capi_c_cdylib();\n"
        body = "#[test]\n" + IGN + "fn opens_identically_on_wz_and_libzenohc() {\n" + CAPI + "}\n"
        for stem, want, what in (
            ("zenoh_zget_family", 0, "a module whose stem carries the token is skipped"),
            ("other_family", 1, "the same file under another stem is selected and offends"),
        ):
            for stale in (merged / "files").glob("*.rs"):
                stale.unlink()
            (merged / "files" / (stem + ".rs")).write_text(body, encoding="utf-8")
            _, offenders, _ = scan(tmp)
            if len(offenders) != want:
                print("  selftest FAIL  %s: offenders=%d want %d" % (what, len(offenders), want))
                failures += 1
            else:
                print("  selftest ok    %s" % what)
        shutil.rmtree(merged)

        # An invocation narrowed to ONE file is a leg of its own, not a second sweep: its
        # tokens are not the sweep's, and it must not make the sweep ambiguous.
        (tmp / RUN_CI).write_text(
            SWEEP_LINE.replace(")\n}\n", ") || return 1\n")
            + "    cargo test -p wz-integration-tests --test one_file -- --ignored \\\n"
            "        --skip tls --skip other\n}\n",
            encoding="utf-8")
        try:
            tokens = scan(tmp)[2]
            if tokens != ["wz_e2e_", "zenoh_zget"]:
                print("  selftest FAIL  a narrowed leg changed the sweep's tokens: %r" % tokens)
                failures += 1
            else:
                print("  selftest ok    a leg narrowed to one --test is not a second sweep")
        except SweepUnreadable:
            print("  selftest FAIL  a narrowed leg made the sweep ambiguous")
            failures += 1

        # A test that names a form of the pico C library reads that build: one the sweep's function
        # does not state offends, the stated one does not, and a helper after the test that names
        # another form is no part of the test.
        (tmp / RUN_CI).write_text(
            SWEEP_LINE.replace("layer_e() {\n", "layer_e() {\n    local -x WZ_PICO_LIBRARY_FORM=reference\n"),
            encoding="utf-8")
        for stale in (tmp / TEST_DIR).glob("*.rs"):
            stale.unlink()
        for variant, after, want, what in (
            ("Default", "", 1, "a test naming a form its lane does not build offends"),
            ("Reference", "", 0, "a test naming the form its lane states does not"),
            ("Reference", "fn helper() { let _ = PicoLibraryForm::Default; }\n", 0,
             "a fn after the test is no part of its body"),
        ):
            (tmp / TEST_DIR / "case.rs").write_text(
                "#[test]\n" + IGN + "fn a_census_of_one_form() {\n"
                "    let lib = wz_capi_pico_cdylib_of(PicoLibraryForm::%s);\n}\n" % variant + after,
                encoding="utf-8")
            _, offenders, _ = scan(tmp)
            if len(offenders) != want:
                print("  selftest FAIL  %s: offenders=%d want %d" % (what, len(offenders), want))
                failures += 1
            else:
                print("  selftest ok    %s" % what)
        (tmp / RUN_CI).write_text(SWEEP_LINE, encoding="utf-8")
        _, offenders, _ = scan(tmp)
        if len(offenders) != 1:
            print("  selftest FAIL  a sweep that states no form must make every named form offend")
            failures += 1
        else:
            print("  selftest ok    a sweep that states no form builds none a test names")

        # A family is counted among the tests the sweep selects, by the name libtest runs each by:
        # a form the tokens remove is not counted, and a family none of whose tests is selected
        # counts none, which the command line refuses.
        (tmp / RUN_CI).write_text(SWEEP_LINE, encoding="utf-8")
        for stale in (tmp / TEST_DIR).glob("*.rs"):
            stale.unlink()
        (tmp / TEST_DIR / "case.rs").write_text(
            "#[test]\n" + IGN + "fn a_leg_on_the_coop_engine() {}\n"
            + "#[test]\n" + IGN + "fn a_leg() {}\n"
            + "#[test]\n" + IGN + "fn a_zenoh_zget_leg_on_the_coop_engine() {}\n"
            + "#[test]\nfn a_unit_test_of_the_coop_engine() {}\n",
            encoding="utf-8")
        for family, want in (("coop_engine", 1), ("no_such_family", 0)):
            got = sum(selected_of(tmp, family).values())
            if got != want:
                print("  selftest FAIL  %s counted %d selected, want %d" % (family, got, want))
                failures += 1
            else:
                print("  selftest ok    %s: %d selected, the skipped and unignored ones not"
                      % (family, got))

        # The halves: a test is the library's where its module, or a module it takes from however
        # far, names a build of wz's pico library in its code. Red if a name in a comment decides, if
        # what a module takes from another is missed, or if one module's name stands for two halves.
        files = tmp / TEST_DIR / "it" / "files"
        files.mkdir(parents=True)
        (tmp / TEST_DIR / "it" / "main.rs").write_text("mod files;\n", encoding="utf-8")
        (tmp / TEST_DIR / "case.rs").unlink()
        leg = "#[test]\n" + IGN + "fn a_leg() {\n%s}\n"
        for stem, body in (("harness", "pub fn library() { wz_capi_pico_cdylib(); }\n"),
                           ("middle", "use super::harness::library;\n"),
                           ("runs_it", leg % "    super::middle::go();\n"),
                           ("names_it", leg % "    let arm = PicoHeaderArm::Local;\n"),
                           ("says_it", leg % "    // unlike wz_capi_pico_cdylib\n")):
            (files / (stem + ".rs")).write_text(body, encoding="utf-8")
        got_halves = half_modules(tmp)
        if got_halves != {DEMO: {"files::says_it::"}, LIBRARY: {"files::names_it::", "files::runs_it::"}}:
            print("  selftest FAIL  the halves of the sweep: %r" % got_halves)
            failures += 1
        else:
            print("  selftest ok    a half holds the tests that run a program on wz's pico library")
        if selected_of(tmp, "names") != {DEMO: 0, LIBRARY: 1}:
            print("  selftest FAIL  a family counted in the half it is not in")
            failures += 1
        # Red if a half no job runs, or two do, is passed.
        jobs = ["  a:\n    env:\n      WZ_E_PART: demo\n", "  b:\n    env:\n      WZ_E_PART: library\n"]
        if halves_unrun("".join(jobs)) is not None or not all(map(halves_unrun, (jobs[0], jobs[0] * 2, ""))):
            print("  selftest FAIL  the halves the hosted jobs run")
            failures += 1
        else:
            print("  selftest ok    each half is run by one hosted job")
        twin = tmp / TEST_DIR / "system" / "files"
        twin.mkdir(parents=True)
        (twin.parent / "main.rs").write_text("mod files;\n", encoding="utf-8")
        (twin / "names_it.rs").write_text(leg % "", encoding="utf-8")
        try:
            half_modules(tmp)
            print("  selftest FAIL  one module name in both halves passed")
            failures += 1
        except ValueError:
            print("  selftest ok    one module name in both halves is refused")

        # A sweep this gate cannot find must FAIL, never pass silently.
        (tmp / RUN_CI).write_text("layer_e() { echo nothing; }\n", encoding="utf-8")
        try:
            scan(tmp)
            print("  selftest FAIL  a missing sweep must not be a silent pass")
            failures += 1
        except SweepUnreadable:
            print("  selftest ok    a sweep this gate cannot find FAILs")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)

    if failures:
        print("layer-e-oracle-scope selftest: %d failure(s)" % failures)
        return 1
    print("layer-e-oracle-scope selftest OK")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
