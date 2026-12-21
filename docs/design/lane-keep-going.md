# A lane runs every leg it can and reports every red

Status: reference, 2026-12-11.

The rule that a lane runs every independent leg, where the stop came from, and what the gate
refuses; `scripts/run-ci.sh`'s leg ledger and `runci_leg_ledger_gate` own it.

## 1. The finding

The hosted Layer M of run 48197397628 (main 74b76f7324) read "reached 7 of 71
guarded leg(s); 64 did not run". One test of the seventh leg failed (a moved
scouting socket, both ends), and the 64 legs after it, most of which do not
depend on it, were never judged. A red there hid every red after it.

## 2. Where the stop was

- Not `set -e`: `scripts/run-ci.sh` runs under `set -uo pipefail`, with no
  errexit.
- Not a time budget: run-ci has no per-lane time budget. The only clock is a
  hosted job's `timeout-minutes`, which ends the whole job, not a lane.
- Not a dependency between the legs: the 64 legs did not need the seventh.
- It was the lane's own shape. A lane off the leg ledger guarded each leg with
  `|| return 1` (the convention the R2255 reader `_runci_unreached_report`
  counts from the trace, hence the words "reached N of M guarded leg(s)"), so the
  first red returned from the lane function. Layer M has been on the ledger since
  849db8bbf8, which is in the base of this work.

The same stop survived in two shapes the ledger gate did not see:

1. A ledger lane that closed its ledger and returned when something it needs was
   missing (`_runci_legs_close; return`), twelve sites in nine lanes (M, Z, C1cj,
   C1br, C1bs, C1bp, C1cc, C1bz, C1bzr). Every leg after that return, including
   the ones that did not need the missing thing, went unrun.
2. A lane off the ledger that ran its checks in a loop holding `return 1`
   (C4c, C4d, C4e, C1h, C3): the first red subset hid every subset after it.

## 3. The rule

As `make -k` and `cargo test --no-fail-fast`: a lane runs every independent leg
and reports every red. A leg that depends on another (`--after`) is the only leg
that does not run when that one did not pass, and it says so, by name, with the
reason; the verdict counts it unmeasured, never passed.

- A red dependency: the dependent is "skipped because a predecessor did not pass"
  and the lane is red.
- A need that is absent (a tool, a sibling checkout, a provisioned binary) is a
  leg of its own. Where the need is not required, the leg declines with
  `_runci_leg_absent`: it is marked declined, and each leg that leans on it,
  directly or through another leg, reads "not run: needs X, which is absent
  here" and is counted a decline. Legs that do not lean on it run.
- Where the need is required, its leg is red and the legs that lean on it are
  skipped as above.
- A red dependency outweighs an absent one: a leg leaning on both is skipped red.
- Held legs (`_runci_legs_at_once` > 1) read the same marks, so the outcome does
  not depend on the width.
- A time budget, where one exists, ends the work that overran it as red and
  unmeasured; an earlier red never ends the work after it.

There is one implementation: the ledger in `scripts/run-ci.sh` (`_runci_leg`,
`_runci_leg_absent`, `_runci_legs_run_held`, `_runci_legs_close`, settled by
`run_layer`). Every lane that runs two or more checks goes through it.

## 4. What holds the rule

- `_runci_legs_selftest` (red first): a fake layer whose second leg is red runs
  every leg after it and names every red leg in the verdict, directly and
  through `run_layer`; the absent-need, required-need and red-over-absent arms
  run at width 1 and 2.
- `runci_leg_ledger_gate` (wz-verify) refuses, besides what it refused before:
  a `_runci_legs_close` that is not the lane's last command (an early close),
  and an off-ledger loop whose passes run a check (`cargo`, a cargo wrapper, a
  guarded test) and that holds `return 1`.

## 5. Why Layer M ran once in 120 main runs

- The `interop` job, which holds Layer M, runs only on a nightly
  `workflow_dispatch`. Of the 120 most recent main runs, 114 were pushes, which
  do not run it by design; six were dispatches.
- The 12-08 dispatches: a red Epico step ended the job, and every later step,
  Layer M among them, was skipped (steps ran on `success()`). Fixed by
  6bc9bba672.
- Run 48262762392: the plan job exited 2 because the dispatched `ci.yml` passed
  `--workflow ci.yml` to a `lane_verdicts.py` at the checked-out sha that did not
  take it, and the `interop` job's `if:` had no status function, so a failed
  `needs` skipped it. Fixed by 59db06e958 (batch 33): the job runs whatever the
  plan job's outcome.
- Open: the dispatched workflow file and the checked-out scripts can come from
  different shas; the plan job's arguments are not checked against the script
  they call.
