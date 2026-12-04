# Request to bx: readable estimates, timings with an outcome, verdicts under a caller's key

From watching-zenoh, 2026-12-05. Design: `two-tier-verification.md` (this directory). Nothing in
this repository changes bx; each item below is a request, and bx decides whether and how.

## What

1. **An estimate a caller can read.** `bx --checks <set> --estimate [<unit>,...]` prints, without
   running anything, each unit's expected time (the reference time of `speed::fit`, or the
   `unit_secs` fallback, and which of the two it is), each machine's factor, and the time the
   scheduler's own placement (RFC 0046 section 9, LPT on machines of different speeds) gives the
   set on the machines it would use now.
2. **Timings that say how a run ended.** A row of the timings file carries the unit's status, and
   the estimate is read from the runs that ran to their end (status 0, or every status the set
   does not read as an early stop), so a lane that fails in its first minute does not teach the
   scheduler that it takes a minute.
3. **A verdict kept under a key the caller computes.** A plan line may carry `key`, a digest the
   caller computed of everything the unit's verdict depends on. bx keeps each measured verdict of
   the unit (pass and fail, with its host, its seconds and whether it was retried) under the
   repository's identity and that key in the result cache of the verdicts machine (RFC 0020
   section 6), answers a later plan line with the same key from it, and holds one run a key at a
   time with the leases of RFC 0020 section 7.

## What bx already gives, which this design uses as it is

- Scheduling by measured duration: a unit goes to the machine where it is expected to end
  first, long units first (RFC 0046 section 9, RFC 0090). The design asked for it and found it
  built; nothing is asked of it here.
- A results row that tells a lane's own status from the envelope's: `state`, `exit`, `stopped`.
  `gate_ledger.run_verdict` reads them to record a run bx ended, or did not measure, as
  `unmeasured` and not as the lane's failure.
- The result cache and its leases (RFC 0020, RFC 0084). `[checks.ci]` does not set `cache`:
  most lanes read oracles their machine provisions (compilers, zenohd, the Zephyr SDK), which
  are not in bx's key until the image of `docs/verdicts-in-the-fleet.md` stage 2 holds them.

## Why

- **The estimate is copied.** `verify-once.sh --plan` prints the time the selected lanes are
  expected to take, and `unit_times.py tiers` holds each lane's declared tier to its measured
  time (a presubmit unit is expected in 300 s). Both need bx's estimate. bx prints none, so
  `scripts/lib/unit_times.py` reads bx's timings file and computes `speed::fit` and
  `unit_secs` again, which drifts the day bx changes either. The wall time it prints is a lower
  bound, max(max r / max f, sum r / sum f); the scheduler knows the placement it would make.
- **A fast failure is read as the lane's time.** `record_timings` (`fanout_cmd.rs`) writes a
  row for every unit whose finding is a verdict, and a verdict may be status 1. When a lane of
  fifteen minutes fails to compile in its first minute three runs in a row, the median of its
  last five runs says a minute: the scheduler places it last on a slow machine, and the tier
  rule reads it as a presubmit lane.
- **The receipts are one clone's.** This repository keeps each lane's verdict under the digest
  of what the lane read, D(L, t) (`scripts/lib/lane_digest.py`), in a store in the clone's git
  directory (`scripts/lib/gate_ledger.py`). The postsubmit run on main judges every lane, on the
  integrator's clone; an author's presubmit run on another clone or another workstation sees
  none of it and runs again a lane main already judged at the same digest. D(L, t) holds what bx
  cannot yet key, the machine's tool versions among them (`lane_digest.py`, its environment
  reader). In the shape of the Remote Execution API, the client computes the action's digest and
  the server keeps `ActionResult` by it (`GetActionResult`, `UpdateActionResult`): item 3 is
  that, on the cache bx already runs.

## Interface

Item 1:

    bx --checks ci --estimate C1nh,C1co
    C1nh       74.2 s   model
    C1co      812.0 s   median of the last 5
    Z8            -     unmeasured
    m1        factor 1.31
    ...
    placed: 14.1 min on 4 machine(s) (the units above, the fleet as it is now)

- When: any time; it runs no unit and takes no slot.
- Where: the caller's machine, reading the timings the installation keeps (or the fleet's
  record, if RFC 0094's record holds them).
- Result: one line a unit, one a machine, one for the placement; `--json` for a reader. Exit 0,
  or 2 for a set the declaration does not have.
- Account: none; it reads only.

Item 2:

    remote  812.0  check ci/C1co  m1  status=0
    remote  41.3   check ci/C1co  m2  status=1

- When: every row bx writes once this lands, its fields tab-separated as today; an older row
  (`-` in the fifth field) is read as every row is read today.
- Where: the timings file and whatever reads it (`speed::fit`, `unit_secs`).
- Result: the estimate is read from the rows that ran to their end; a unit with none such keeps
  today's reading of every row, so nothing loses its estimate.
- Account: none.

Item 3, a plan line:

    {"name": "C1nh", "argv": ["python3", "scripts/lib/runci_plan.py", "--layer", "C1nh"],
     "key": "sha256:6f1c...", "exclusive": ["run-ci-lane"]}

- When: a plan line with `key` and no `cache`; a line with both is refused (two keys for one
  verdict).
- Where: the result cache of the verdicts machine, under the repository's identity (`--repo`),
  so one repository's key never answers another's.
- Result: a key with a kept pass and no kept failure is answered as RFC 0020 6.2 answers a hit; a
  key with both is answered `flaky` and the unit is not run; a key with only failures, or none,
  runs. The results row carries `key` and, for an answered unit, the verdicts it was answered
  from.
- Account: the caller's key is the caller's claim. bx keeps under it what it measured and says
  which run measured it; it does not check that the key holds what the verdict read.

## How wz verifies it

- Item 1: `unit_times.py`'s selftest is bx's own cases of `speed::fit` (`speed.rs`). When
  `--estimate` lands, `verify-once.sh --plan` prints bx's lines, the two are compared on one
  landing's units, and `unit_times.py` keeps only `tiers`, reading `--estimate --json`.
- Item 2: a lane whose last runs failed early (a compile error) is read before and after: its
  estimate stays its full run's, and `unit_times.py tiers` stops reading it as presubmit.
- Item 3: `gate_ledger.py` writes the D(L, t) of each unit as its `key` and reads the answered
  verdicts as receipts (`verdicts_of`, `standing`). Check: a postsubmit run on the integrator's
  clone, then `verify-once.sh --plan` on a clone of another workstation prints the lane
  `inherited` from the fleet; a lane given a pass and a failure at one key prints `flaky` on
  both clones; the per-clone store is then read only for what was recorded before.
