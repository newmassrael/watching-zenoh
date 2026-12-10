#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- Wald's sequential probability ratio test (1945) on how often
something fails, read after every sample: one failure rate between two bounds (`RateTest`), and two failure rates sampled in
alternate pairs against each other (`PairTest`).

Usage:
    python3 scripts/lib/sequential_rates.py --selftest

## The tests

Each sample adds the log of its likelihood ratio, H1 over H0, to a sum `L`. The verdict is H1 once
`L >= ln((1 - BETA) / ALPHA)`, H0 once `L <= ln(BETA / (1 - ALPHA))`, and none in between; the
sampling stops at the first verdict, a stopping time, which is the case Wald's bounds are for.
`ALPHA = BETA = 0.01`, the error rates of the classification of a failing lane
(docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md, section 8.2, step 3).

- `RateTest`: one failure rate p, H0 `p = p0` against H1 `p = p1 > p0`. A failure adds
  `ln(p1 / p0)`, a pass `ln((1 - p1) / (1 - p0))`.
- `PairTest`: two failure rates, of a subject and of a control, played in alternate pairs. A pair
  where both fail or both pass says nothing about which fails more often, so only a pair where
  exactly one fails is a sample (the conditional test of two Bernoulli rates). With `theta` the
  chance that, in such a pair, the subject is the one that failed: H0 `theta = 1/2` (the two
  rates are equal), H1 `theta = theta1` (the subject's odds of failing are `theta1 / (1 - theta1)`
  times the control's). A pair the subject alone fails adds `ln(2 theta1)`, one the control alone
  fails `ln(2 (1 - theta1))`. A subject that fails LESS often than the control drives the sum down,
  so H0 reads "the subject fails no more often than the control".

## What this does not claim

- A test that reached no verdict when its caller stopped sampling says nothing; the caller reports
  the samples it took.
- The bounds hold for the hypotheses as stated; a true rate between p0 and p1 (or a theta between
  1/2 and theta1) may take longer and may end on either side.
"""

from __future__ import annotations

import argparse
import math
import sys
from dataclasses import dataclass

ALPHA = 0.01
BETA = 0.01
UPPER = math.log((1.0 - BETA) / ALPHA)
LOWER = math.log(BETA / (1.0 - ALPHA))
H0 = "H0"
H1 = "H1"


@dataclass
class Sprt:
    """The running sum of one test and its two steps: `toward` is what a sample for H1 adds,
    `away` what a sample for H0 adds (negative)."""

    toward: float
    away: float
    llr: float = 0.0
    samples: int = 0

    def add(self, for_h1: bool) -> None:
        if self.verdict() is not None:
            return
        self.llr += self.toward if for_h1 else self.away
        self.samples += 1

    def verdict(self) -> str | None:
        """H1, H0, or None while the sum is between the bounds."""
        if self.llr >= UPPER:
            return H1
        if self.llr <= LOWER:
            return H0
        return None


class RateTest:
    """One failure rate, H0 `p = p0` against H1 `p = p1`."""

    def __init__(self, p0: float, p1: float):
        if not 0.0 < p0 < p1 < 1.0:
            raise ValueError(f"the rates are to be 0 < p0 < p1 < 1, not p0={p0} p1={p1}")
        self.p0, self.p1 = p0, p1
        self.failed = 0
        self.passed = 0
        self.sprt = Sprt(math.log(p1 / p0), math.log((1.0 - p1) / (1.0 - p0)))

    def add(self, failed: bool) -> None:
        if self.sprt.verdict() is None:
            self.failed += failed
            self.passed += not failed
        self.sprt.add(failed)

    def verdict(self) -> str | None:
        return self.sprt.verdict()


class PairTest:
    """Two failure rates in alternate pairs, H0 equal against H1 the subject's odds `theta1 / (1 -
    theta1)` times the control's."""

    def __init__(self, theta1: float):
        if not 0.5 < theta1 < 1.0:
            raise ValueError(f"theta1 is to be between 1/2 and 1, not {theta1}")
        self.theta1 = theta1
        self.pairs = 0
        self.subject_failed = 0
        self.control_failed = 0
        self.sprt = Sprt(math.log(2.0 * theta1), math.log(2.0 * (1.0 - theta1)))

    def add(self, subject_failed: bool, control_failed: bool) -> None:
        if self.sprt.verdict() is not None:
            return
        self.pairs += 1
        self.subject_failed += subject_failed
        self.control_failed += control_failed
        if subject_failed != control_failed:
            self.sprt.add(subject_failed)

    def verdict(self) -> str | None:
        return self.sprt.verdict()


def selftest() -> int:
    ok = bad = 0

    def expect(what: str, cond: bool, detail: object = "") -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  sequential-rates selftest FAIL: {what} {detail}", file=sys.stderr)

    expect("the bounds are Wald's for alpha = beta = 0.01", abs(UPPER - math.log(99.0)) < 1e-12
           and abs(LOWER + math.log(99.0)) < 1e-12, (UPPER, LOWER))

    rate = RateTest(0.05, 0.25)
    for _ in range(2):
        rate.add(True)
    expect("two failures of a rate tested between 5 % and 25 % decide nothing", rate.verdict() is None, rate.sprt)
    rate.add(True)
    expect("a third failure decides the higher rate", rate.verdict() == H1 and rate.failed == 3, rate.sprt)
    rate.add(False)
    expect("a sample after the verdict is not counted", rate.passed == 0 and rate.sprt.samples == 3, rate.sprt)

    clean = RateTest(0.05, 0.25)
    passes = 0
    while clean.verdict() is None:
        clean.add(False)
        passes += 1
    expect("passes alone decide the lower rate after ceil(ln 99 / ln(0.95 / 0.75)) of them",
           clean.verdict() == H0 and passes == math.ceil(math.log(99.0) / math.log(0.95 / 0.75)), passes)

    mixed = RateTest(0.05, 0.25)
    for failed in (True, False) * 30:
        mixed.add(failed)
    expect("a rate of 1/2 is decided the higher, never the lower", mixed.verdict() == H1, mixed.sprt)

    worse = PairTest(0.9)
    for _ in range(40):
        worse.add(True, True)
    expect("pairs both sides fail decide nothing", worse.verdict() is None and worse.sprt.samples == 0
           and worse.pairs == 40, worse.sprt)
    lone = 0
    while worse.verdict() is None:
        worse.add(True, False)
        lone += 1
    expect("pairs the subject alone fails decide that it fails more often, after ceil(ln 99 / ln 1.8)",
           worse.verdict() == H1 and lone == math.ceil(math.log(99.0) / math.log(1.8)), lone)

    better = PairTest(0.9)
    lone = 0
    while better.verdict() is None:
        better.add(False, True)
        lone += 1
    expect("pairs the control alone fails decide that the subject fails no more often, after "
           "ceil(ln 99 / ln 5)", better.verdict() == H0 and lone == math.ceil(math.log(99.0) / math.log(5.0)), lone)

    even = PairTest(0.9)
    for subject_failed in (True, False) * 10:
        even.add(subject_failed, not subject_failed)
    expect("as many pairs each side alone fails decide the rates equal", even.verdict() == H0, even.sprt)

    for bad_args in ((0.25, 0.05), (0.0, 0.5), (0.1, 1.0)):
        try:
            RateTest(*bad_args)
            expect(f"rates {bad_args} are refused", False)
        except ValueError:
            expect(f"rates {bad_args} are refused", True)
    for bad_theta in (0.5, 1.0, 0.3):
        try:
            PairTest(bad_theta)
            expect(f"theta1 {bad_theta} is refused", False)
        except ValueError:
            expect(f"theta1 {bad_theta} is refused", True)

    print(f"  sequential-rates selftest: {ok}/{ok + bad} arm(s) pass")
    return 1 if bad else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Wald's sequential test on failure rates")
    parser.add_argument("--selftest", action="store_true")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    parser.print_usage(sys.stderr)
    return 2


if __name__ == "__main__":
    import pathlib
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
