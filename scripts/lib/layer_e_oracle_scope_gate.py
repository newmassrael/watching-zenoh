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
import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import retarget_test_refs  # noqa: E402
import test_sources  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
TEST_DIR = pathlib.Path("crates/wz-integration-tests/tests")
RUN_CI = pathlib.Path("scripts/run-ci.sh")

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
UNPROVISIONED_HELPERS = (
    "zenoh_core_example_binary",
    "zenoh_ext_example_binary",
    "wz_zenoh_oracle_binary",
    "wz_held_listener_binary",
    "wz_dialer_binary",
    "wz_capi_c_cdylib",
    "wz_capi_c_release_cdylib",
    "wz_capi_c_staticlib",
)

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
FN = re.compile(r"^\s*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)\s*\(", re.M)
#: A test's own `#[ignore = "reason"]` text. A test that reaches zenohd through a
#: re-run of other tests (a network-namespace leg) calls no helper from
#: `UNPROVISIONED_HELPERS` itself, so the file-level scan cannot see it; its reason
#: is where it says what it needs. Hosted run 37992839539: Layer E selected the
#: no-default-route scout leg (reason: "needs a network namespace and zenohd"),
#: whose name carried no `zenohd` token, and its inner leg panicked on the missing
#: binary.
IGNORE_REASON = re.compile(r'#\[ignore\s*=\s*"((?:[^"\\]|\\.)*)"', re.S)

#: Below this the scan stopped matching the tree rather than the tree becoming
#: clean. Layer E selects over a hundred ignored tests.
MIN_SELECTED = 60


def narrowed_to_one_target(invocation: str) -> bool:
    """An invocation that names `--test <file>` before `--ignored` selects one file, not the
    sweep. The cooperative engine's drop-in leg runs one file against another library and skips
    what that library does not have, so its tokens are its own and grade nothing here."""
    return re.search(r"\s--test\s", invocation.split("--ignored", 1)[0]) is not None


def sweep_tokens(root: pathlib.Path) -> list[str]:
    text = retarget_test_refs.expand((root / RUN_CI).read_text(errors="replace"))
    with_tokens = [
        m
        for m in SWEEP.finditer(text)
        if TOKEN.findall(m.group(0)) and not narrowed_to_one_target(m.group(0))
    ]
    if len(with_tokens) != 1:
        raise SystemExit(
            "FAIL: expected exactly ONE `cargo test -p wz-integration-tests -- "
            "--ignored` invocation carrying `--skip` tokens in %s, found %d. Zero "
            "means the lane was renamed or restructured and this gate grades a "
            "sweep that no longer exists -- repoint it, do not delete it. Several "
            "means the scope is split and picking one would be a guess."
            % (RUN_CI, len(with_tokens))
        )
    return TOKEN.findall(with_tokens[0].group(0))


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


def scan(root: pathlib.Path):
    """`(selected, offenders)` -- both derived, neither listed."""
    tokens = sweep_tokens(root)
    selected: list[tuple[str, str]] = []
    offenders: list[tuple[str, str, str]] = []
    for path in test_sources.files(root / TEST_DIR):
        text = path.read_text(errors="replace")
        needs = [h for h in UNPROVISIONED_HELPERS if h in text]
        for m in FN.finditer(text):
            name = m.group(1)
            head = text[max(0, m.start() - 400):m.start()]
            # NOT the bracketed literal -- see the module docstring.
            if "#[test]" not in head and "tokio::test" not in head:
                continue
            if "ignore" not in head:
                continue
            if any(tok in test_path(path, name) for tok in tokens):
                continue
            selected.append((name, path.name))
            reasons = IGNORE_REASON.findall(head)
            if needs:
                offenders.append((name, path.name, needs[0]))
            elif reasons and "zenohd" in reasons[-1].lower():
                offenders.append((name, path.name, "an ignore reason naming zenohd"))
    return selected, offenders, tokens


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root", default=str(ROOT))
    ap.add_argument("--selftest", action="store_true")
    args = ap.parse_args()
    if args.selftest:
        return selftest()

    root = pathlib.Path(args.root)
    selected, offenders, tokens = scan(root)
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
            "      This job builds the zenoh-pico CLI and wz-ap-demo. A test that\n"
            "      reaches a zenohd-family binary belongs to the lane that builds\n"
            "      one. Add a `--skip` token to the sweep that covers it, and\n"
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
        except SystemExit:
            print("  selftest FAIL  a narrowed leg made the sweep ambiguous")
            failures += 1

        # A sweep this gate cannot find must FAIL, never pass silently.
        (tmp / RUN_CI).write_text("layer_e() { echo nothing; }\n", encoding="utf-8")
        try:
            scan(tmp)
            print("  selftest FAIL  a missing sweep must not be a silent pass")
            failures += 1
        except SystemExit:
            print("  selftest ok    a sweep this gate cannot find FAILs")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)

    if failures:
        print("layer-e-oracle-scope selftest: %d failure(s)" % failures)
        return 1
    print("layer-e-oracle-scope selftest OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
