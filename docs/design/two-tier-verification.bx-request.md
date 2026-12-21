# Request to bx for readable estimates and timings with an outcome

Status: design, 2026-12-22.

Design: `two-tier-verification.md` (this directory). Nothing in this repository changes bx; each
item below is a request, and bx decides whether and how. Item 3 is superseded by
`verdicts-as-content-addressed-actions.md` (principles 5 and 7, section 6 B1 to B3): a verdict is
kept under the record bx observes the run read, not under a digest the caller predicts.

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
3. Superseded (see above).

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

## How wz verifies it

- Item 1: `unit_times.py`'s selftest is bx's own cases of `speed::fit` (`speed.rs`). When
  `--estimate` lands, `verify-once.sh --plan` prints bx's lines, the two are compared on one
  landing's units, and `unit_times.py` keeps only `tiers`, reading `--estimate --json`.
- Item 2: a lane whose last runs failed early (a compile error) is read before and after: its
  estimate stays its full run's, and `unit_times.py tiers` stops reading it as presubmit.
