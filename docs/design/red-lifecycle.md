# The life of a red: from the run that saw it to the run that saw it go

Status: design, 2026-12-10, branch `redverify-1210`. Owner ruling (2026-12-10): "ignore cost, the
most long-term correct, textbook, ultimate structure" for the infrastructure that tells whether a
repaired red is repaired. Two standing rules bound it: no lane runs before a landing (hosted CI
judges main after it, docs/design/two-tier-verification.md 11), and a pass after a fail is a fail
(a retry never makes a red green). Section 11 is the order of the work.

This note is the SSOT of a red's life, of the confirmation run and of the plan's soundness check.
What a hosted verdict is, and how it is keyed and reused, stays in docs/design/commit-verdicts.md.
What a lane's key reads stays in docs/design/verify-incremental.md. This note builds on both and
restates neither.

## 0. What is there, and what is missing (read from main at 66025eb6bf)

- **Observations.** Every hosted run's units, judged at a commit, are read from the runs by
  `commit_verdict.py` (one commit) and `hosted_ranges.py` (push ranges and change-run culprits).
  The manifest of `lane-verdicts.yml` keeps the newest verdict at each key for 30 days.
- **A ledger of reds that nothing feeds.** `deploy/red-lanes.json` holds a row per unit red on main
  (`red_lanes.py`). A commit names the unit it repays with the trailer `Repays: <unit>`
  (COMMIT_FORMAT.md 3a), and pre-push gate 0t refuses a landing that moves a red unit without one.
  The rows are written only by the fleet's postsubmit sheriff (`git config wz.postsubmit-sheriff`),
  and no clone holds that setting since hosted CI took the postsubmit tier
  (two-tier-verification.md 11). So the file has no row while hosted runs show reds every day.
  Gate 0t then refuses every `Repays:` (STALE), and no hosted red has a record of its owner, its
  fix or its end.
- **Defect a, a retry turns a key green.** `lane_verdicts.record` replaces the entry at a key with
  the newest verdict. A key that failed is run again by the next plan ("a red is judged again"), and
  if that run passes, its pass replaces the fail and the plan after it reuses the pass. The same
  happens with a re-run of a failed job (attempt 2). A pass after a fail at the same inputs is a
  flake, and the manifest keeps it as a pass.
- **Defect b, a flaky commit reads green.** `commit_verdict.fold` gives a unit the newest of its
  observations at a commit and marks it `flaky` when they disagree. So a fail then a pass reads as
  `pass`.

What is missing is what the brief names: (1) the life of each red, readable in one command; (2) a
run that is sure to judge a repaired unit again; (3) a check, at every run, that the plan skipped
only what its rule lets it skip; (4) all three per test case, not only per lane step.

## 1. The textbook pieces

- **Safe regression test selection.** A selection is safe when it selects every test whose outcome
  can differ from its last run (Rothermel and Harrold, "Analyzing regression test selection
  techniques", IEEE TSE 1996). A build system makes the selection a cache lookup by key: an action
  runs again only when the hash of what it reads moved (Bazel's action cache; Mokhov, Mitchell and
  Peyton Jones, "Build Systems a la Carte", 2018). Google's TAP selects by the build graph's affected
  targets and runs post-submit in batches, then finds the culprit (Memon et al., "Taming
  Google-Scale Continuous Testing", ICSE-SEIP 2017). This tree has all three: D(L, t) and K
  (commit-verdicts.md 2), push and change runs, and the culprit search of `hosted_ranges.py`.
  Safety has two halves. One is that the key holds every read. The audit draw and
  `lane_input_closure.py` check that, and section 13 of verify-incremental.md checks it for shapes.
  The other is that the plan skips exactly the units whose key holds a pass. Nothing checks that
  second half, and it is where the plan job's silent failure of 2026-12-09 lived. Section 7 checks it.
- **A defect's life cycle.** IEEE 1044-2009 classifies an anomaly's life as recognition,
  investigation, action and disposition. Trackers name the states new, assigned, fixed, verified and
  reopened (Bugzilla's life cycle). The disposition is reached only when the failure is observed
  gone, not when a fix is claimed. Chromium's practice is the one closest to this tree. A sheriff
  files and assigns a builder's failure, the fixing change names it in a footer (`Fixed:`), the
  tracker marks it fixed when the change lands, and it is verified when the builder passes after it.
- **Flakes.** A test that passes and fails at the same code is flaky (Luo, Hariri, Eloussi and
  Marinov, "An Empirical Analysis of Flaky Tests", FSE 2014). Re-running and taking the pass hides
  it, and Google's TAP reports one test in seven as flaky at least once (Micco, "Flaky Tests at
  Google and How We Mitigate Them", 2016). This tree's rule is stricter than a retry policy.
  Re-execution classifies and never turns a fail into a pass (RFC 0001 8.2). A key that held both
  verdicts is flaky, and only a change of its inputs, or a quarantine entry with a debt
  (`deploy/quarantine.json`, RFC 0001 8.3), takes it out of the red count.

## 2. One ledger, three sources, nothing kept twice

| fact | where it lives | who writes it |
|---|---|---|
| the unit's verdict at a commit, with its fingerprint and first failing line | the hosted runs (jobs, steps, `lane-plan` artifacts, the jobs' annotations) | the runs; read, never copied (`commit_verdict.observe`) |
| the red's disposition: the unit is red on main since a tip, who owns it | `deploy/red-lanes.json`, one row per red unit | the red sheriff (`red_life.py --sheriff --land`, a timer), as an item of its own; the owner by the coordinator; the fleet's postsubmit tier the same way |
| the claim that a change repays the red | the fixing commit's trailer `Repays: <unit>` | the author; held by gate 0t at the landing |
| the red's history: opened, closed, opened again | the history of `deploy/red-lanes.json` on main's first parents | git |

The file is the disposition, as it already is for the fleet's reds, and hosted CI feeds it now
(coordinator, 2026-12-10: one ledger, no second one).
Everything else about a red is derived from the runs and from git when it is read, so the ledger
and the runs cannot disagree. The tracked file stays because pre-push gate 0t must judge a landing
from the merged tree alone, with no network (red_lanes.py, "The file is tracked").

## 3. The identity of a red

- **The unit** uses `deploy/red-lanes.json`'s vocabulary: a lane (`C1co`), a part of one
  (`C1cs:shard-0-of-2`), and, new, `job:<job id>` for a hosted job unit, which runs no lane
  step (Platform's jobs and the hosted-only jobs of `ci.yml`, lane_verdicts.py "Units"). A hosted
  lane step instance (`interop/E7`, or a matrix instance `windows/C1x/x86_64`) is its lane or its
  part. Every instance of a lane shares the lane's digest, so a red in one instance is the lane's red.
  The instance stays in the evidence. A job unit's id names the job of the workflow that runs it,
  and two workflows never share a job id among the units the sheriff writes (`--check`, ID).
- **The red** is the unit and the first tip of main it was seen red at (the row's `tip`). It is
  printed as `<unit>@<tip[:12]>`, with the handle the repaying session reads: the run, the job's
  name and the first failing line (`run`, `job`, `line` in the row).
- **The first failing line** is the first error annotation of the failed job (`run-ci.sh` writes
  one per failed lane, its title naming the lanes and its body the first panic or `FAILED` line,
  ledger segment-0003), read from `check-runs/<job>/annotations`, a page that never changes once the
  job completed. A job with no annotation has `line` empty, never invented.

## 4. The states, derived

`red_life.life(row, observations, claims)` gives each row one state. Its inputs are the row, the
unit's observations at the commits of main's first parents from `tip` on (each a verdict and a
fingerprint, the newest run's per commit, folded with section 8's rule), and the landings after
`tip` whose commits say `Repays: <unit>` (each the first-parent commit of main that brought it):

| state | when |
|---|---|
| `open` | no claim has landed, and no observation after `tip` passed |
| `claimed` | a claim landed at L, and no run judged the unit at a commit that contains L (fix landed, not yet judged) |
| `verified` | the first verdict at a commit that contains L is a pass at a fingerprint none of the red's failures had |
| `still red` | the first verdict at a commit that contains L is a fail |
| `flaky` | a pass at a fingerprint the red failed at: a retry, which closes nothing (section 8) |
| `cleared` | a pass at a new fingerprint and no claim: the red went with no change naming it (an image, or a fix that did not say so) |

`owned` is not a state of its own: any state but `verified` and `cleared` may have an owner, and
an `open` row with none is `unowned`. The coordinator names the owner in the row
(`red_life.py --own <unit> --owner <lane>`, an edit of the file committed like any other); the
sheriff keeps an owner when it rewrites a row.

The sheriff opens a row for a unit red at the newest commit a run judged it at and with no row, and
removes the row of a `verified` or `cleared` red. Gate 0t then holds nothing for it,
and the removal is the disposition on the record. A row added for a unit whose earlier row was
removed within `RECUR_DAYS` (14) is `recurred`, read from the file's history.

One command answers the brief's question with no run read by hand:

    red_life.py --repo <owner/name> [--json]
        open N (unowned u), claimed M, still red after a fix s, flaky f, recurred K
        then one line per row: <unit>@<tip> state owner run/job "first failing line" [claim L]

## 5. Which rows close the queue, and the sheriff that lands the rows

A row closes the landing queue to the changes that move its unit (gate 0t, MOVES) when its unit is
a test case, and only then. A row of a lane, a part of a lane or a hosted job lets a `Repays:` of
its unit land, and holds no other landing. The rule follows the unit's grain, not where the red was
seen (coordinator, 2026-12-10). "A red closes the queue only to what reaches it" holds only for a
unit fine enough that few changes reach it: a lane step that runs hundreds of tests (C1bnl alone
reported 49 failures at once) is moved by nearly every landing, so closing on it would close the
whole queue. A test case's key (section 10) is moved only by the changes that reach that test, so its
row closes the queue as the fleet's rows were meant to.

The rows are written by a program, not by hand: the red sheriff, an author like any other, as
Chromium's sheriff bots and autorollers are. A systemd user timer (`deploy/red-sheriff/`) on a
machine with a clone of its own and `gh` logged in runs `red_life.py --sheriff --land`: it reads
main's hosted runs, and when a row of `deploy/red-lanes.json` changes it commits that file alone and
lands it as an item through `scripts/land.sh`, waiting for the item's end before the next reading.
A reading that changes nothing lands nothing. What it writes is a function of the runs, the tree and
the day, rows sorted by unit, so two readings of the same runs land one file. When the runs cannot
be read, no row changes, and the file says why in its field `sheriff` (`{"unread": <why>,
"since": <date>}`, present only while the runs cannot be read and removed by the first reading that
succeeds). A failed reading is not a verdict, so it changes no row.

It is not a derive action of the landing queue, though it was one first. A derive is a function of
the candidate's declared inputs, cached and run again by its key (bx RFC 0024): one that reads the
network has an output its key does not name, needs a credential on every slot the integrator
places it on, and wrote, on the first landing, the note "No such remote 'origin'" of a slot that
holds no remote at all. It also sat in another action's chain with no key: `deploy/**` of
`regen-codegen` meets `deploy/red-lanes.json`, so every regeneration ran a reading of GitHub, and
one whose tree took the sheriff's declaration while it ran was refused. `derive_outputs_gate.py`
now refuses an action without a key in another action's chain. The integrator's derivations stay
pure; reading GitHub is the bot's, and its result is judged by the pre-push hook like every item's.
It left in two landings, because the integrator takes `[land] derive` from main and runs it against
the candidate's declaration: an item that removed the list entry and the action together was
refused by the list it removed.

The same file is written by items too: the coordinator names an owner, and the fleet writes its
rows. So the sheriff's items and the others meet in one file, and `[land.merge.red-lanes]` merges it
by its rows (`red_lanes.py --merge`), as `[land.merge.ratchet-table]` merges the ratchet table.
A row one side wrote, changed or removed is that side's. A row one side removed and the other
changed is removed, since a removed row is a red that a run saw go. A field both sides changed
differently refuses, and the item returns as a conflict.

## 6. A claim must move what it claims to repay (gate 0t, UNMOVED)

A landing whose commits say `Repays: u` but move nothing u reads is refused. Such a change cannot
change u's verdict. The run after it would judge u at a key that already failed: by section 8 that
is red or flaky, never verified. The refusal moves this to the landing, before a day is lost.
"Moves" is what gate 0t already reads for MOVES (`red_lanes.digest_moved`: the lane's or the
part's digest at both ends). A landing that changes a workflow file moves every unit, since K holds
the job's definition, env, runner and actions. A job unit reads the whole tree and is moved by any
change. A red the tree did not cause (a runner image) has no claim to make: it is `cleared` by
the run that passes it at the new image's key.

## 7. The plan held to its own rule, at every run

The plan of a run (`lane_verdicts.py --plan`) skips a unit whose key holds a pass. After the run,
`lane_verdicts.py --sound --run <id>` reads the run's plan and jobs and checks that rule from
outside the plan. It runs in `jobs-judged.yml`, after `--unjudged` and over each run that one read
as having run a job (`--sound --pending`), and sets the status
`plan sound (<workflow>)`:

- **P1, made.** The plan was made (`plan_unmade`, today's `--made`). An unmade plan reused
  nothing and judged everything it ran, so it is sound but costly, and the status says so.
- **P2, only a held pass.** Each reused unit names its source run R, and R judged the unit pass at
  the same key: R's own step passed, or R's plan reused it in turn (followed to its source, at most
  `SOUND_HOPS` runs). A reused verdict whose source is a fail, a flake, a skip or no run is
  unsound.
- **P3, the same inputs.** A reused unit's fingerprint at the run's commit equals its fingerprint
  at R's commit (`commit_verdict.LocalPrints`, two trees read afresh by the reader of fingerprints,
  not by the plan's key path). This catches a key mapped to the wrong unit (a part, a matrix
  instance, a stale table of lanes) and a manifest entry that did not belong to the key.
- **P4, ran what it did not skip.** A unit the plan did not reuse, whose job ran, has a step
  verdict, or its job's prerequisite step failed and masked it (`lanes_gate.py` MASK). This is
  `--unjudged` at step level.

A violation is a red of the run (the status is `failure`, with one line per unit), and
`commit_verdict.py` reads a run whose plan is not sound as it reads an unmade plan: it inherits no
pass that plan reused, and those units are `unjudged` with why. A run with no such status, or whose
statuses cannot be read, keeps its plan: soundness is a finding against a plan, never presumed.
The status names the run in its target, so two runs of one commit are each judged. P3 shares the lane reader with the
plan (`lane_digest`). It checks the plan's bookkeeping, not the key's completeness, which the audit
draw checks.

## 8. No retry makes a red green (defects a and b)

- **The record.** A pass at a key whose entry is a fail does not replace it. The key becomes flaky
  (`Manifest.flaky`: the key with its failing and passing run and attempt), which a plan never
  reuses and always runs again, as an observation. A fail at a key that was flaky keeps it flaky. A
  flaky key leaves that state only by aging out of the manifest (`KEEP_DAYS`), and by then the
  repair has moved the key anyway. The same holds for two attempts of one run.
- **The commit's verdict.** A unit whose observations at a commit disagree is `fail` there, with
  `flaky: true`, whichever came last. The culprit search already stops at a flaky observation and
  names it (`hosted_ranges.flaky`).
- **The way out** of a flaky unit is the one RFC 0001 8.3 gives: repair it (its key moves), or
  quarantine it with a debt.

## 9. The confirmation run

A repaired red must be judged by the next run that can judge it, and that run must run it:

- It runs it. The red's key holds a fail and the repair moved the key (section 6). At the new key
  the manifest holds no pass, so every plan runs the unit until one judges it.
- The run that can judge it is the kind that owes the unit (`commit_verdict.owed`). A push unit
  is judged by the next push run, which judges every commit since the last one (hosted-verdict-flow
  2.6). A change-cadence unit is judged by the change run the dispatcher owes the head
  (`night_dispatch.change_owed`), whose head contains the landing.
- A unit only a night judges would wait for the next night, up to a day. `red_life.py --confirm
  --apply` asks for it: for each night title that owes a `claimed` unit, one ask
  (`night_dispatch.ask`) of that night at the newest landing that claims one. That commit contains
  every earlier claim, so one run confirms them all. An ask pending for the same title and commit,
  or a night already in flight past the landing, is not asked again. An ask made within
  `night_dispatch.PERIOD_H` hours counts as asked whatever became of it, so a run that answered
  and judged nothing is asked again a day later, not every hour. `night-dispatch.yml` runs it in
  its job `confirm` beside each dispatch, so a landing that claims a nightly unit is asked for
  within the hour. It reads the runs since the oldest repay alone, which keeps an hourly reading
  inside the token's quota.

## 10. Per test case

A lane step's verdict folds the verdicts of the test cases it runs. A red step with one failing
test out of three hundred is one red, and the run that confirms its repair runs all three hundred.
The finer unit is the test case, T(u, t) of docs/design/test-fixtures.md section E: a crate, a test
target, a test name and the form it is built in. Its id is `<unit> :: <package>|<target>|<test path>`:
the bx unit that ran it (a lane or a part, `runci_plan.UNIT_NAME`, which has no space), the
separator deploy/test-sets already puts between a leg and a name (`test_legs.SEP`), and the name a
test leg records, byte for byte (test_legs.py: the target as cargo prints it, `doc`, or
`<stem>|bin`; the test path as libtest lists it). An id is a test case iff it holds the
separator, and the name is taken from a leg's listing or run, never built again. The form is not in
the id. The key and the filter
that runs one test file (`scripts/lib/test_target.sh`, `wz_test_args`) are the testenv lane's
(`lane_digest`, `lane_graph`, `runci_plan`, `wz-plan`). This lane reads them and owns nothing of
them. On that key:

- an observation per test, read from the failed job's log: a leg prints one row per test it
  failed, `test-sets failed: <layer> <label> :: <name>` (`test_legs.FAILED`), the name written
  as the rows of the tests it ran (`test-sets ran:`), so the failed test's id is
  `<unit> :: <name>` with no name built again. The names a layer runs are already recorded
  (`deploy/test-sets`, `scripts/lib/test_sets.py`), and the observation is read beside that
  record, not kept in a second store of names. Now the sheriff writes them into the lane's row
  (`evidence.tests`, `red_life.failed_tests`), so the session that repays a red reads which
  tests failed without opening the run;
- a red per test case, whose row unit is the test case's id: the row closes the queue to the changes
  that move that test's key (section 5), and its claim is `Repays: <test case id>` (the trailer's
  grammar in the commit-msg hook and in `red_lanes.REPAYS` already takes that id);
- a confirmation that runs the failing tests by name first (the leg's test filter), then the leg.

The rows, the trailer and gate 0t take that id now, and the failed tests are in the lane row's
evidence. A row per test case, which closes the queue only to the changes that reach that test,
waits for the testenv lane's test key (test-fixtures.md E2, its fourth step: the part's digest
with the part's private test modules replaced by the test's defining file). Under the lane's digest
a test case's row would close the queue as wide as the lane's, which section 5 refuses. Until then a red is a lane step's, a leg part's or a hosted
job's (section 11, step 9).

## 10a. Per leg part

A lane parted by its legs (`runci_plan.LEG_PARTED`: Layer C0, C1ay, C1mc) is judged by the fleet
part by part: a part is a set of legs joined by `--after`, named by its first leg, a bx unit with
a digest, a receipt and a row of its own (`<lane>:<part>`). A hosted job runs such a lane whole,
so its step was one red however many parts failed, and a part that turned red under a lane already
red opened nothing. Three readings keep the part the unit everywhere:

- **The ledger's lines.** A red ledger prints a line a failed leg, `runci legs failed: <lane>
  <leg>`, and then their count, `runci legs closed: <lane> <n>` (`_runci_legs_close`). A log
  that lost a line or the count names no set (`runci_plan.failed_legs`), which is never read as
  "no new red".
- **The hosted reading.** The sheriff reads a red step of such a lane as a fail of each part a
  failed leg belongs to and a pass of every other, at the commit's own parts, and a green step as
  a pass of each part (`red_life.by_parts`). A red part's row names the legs it failed
  (`evidence.legs`). Its fingerprint is the lane's digest: the lane's digest moves whenever a
  part's does, so a fail is never taken for a pass at new inputs. A red step whose failed legs
  are not known whole stays the lane's.
- **The postsubmit verdict.** Each tip's record says which reds are new and which carried from
  the tip judged before on main's first parents (`postsubmit.turned`), and its lines name each
  new red. A red is carried only when the tip before did not pass it and a row stands for it, so
  the carried set takes a unit only from the reds the tip before carried or said new, and never
  one nothing on main names the first red tip of. Of a carried part, a leg red now and not at the
  tip before is named under the part (`new_legs`, read from the log the failed run kept).

## 11. Steps (each a commit; each selftest case written red first)

1. This note, and the pointers from commit-verdicts.md 2 and two-tier-verification.md 7.
2. Defect a: `Manifest.flaky`, kept by `record`, read by `decide`. Red first: a fail then a pass
   at one key is not reused; two attempts of one run, fail then pass, are flaky.
3. Defect b: `commit_verdict.fold` gives a flaky unit `fail`. Red first: fail then pass at one
   commit reads `fail`, `flaky`.
4. `red_lanes.py`: `job:<id>` units, the optional fields `owner`, `run`, `job`, `line`, the
   file's `sheriff` field, MOVES held to test-case rows, and the refusal UNMOVED. Red first: a
   `Repays:` of a unit the landing does not move is refused, one of a moved unit is not, and a lane
   row no longer refuses a landing that moves the lane.
5. `scripts/lib/red_life.py`: the observations of main's first parents, `life`, the summary, and
   `--sheriff` (the rows the sheriff opens and closes, written with `red_lanes.closed` and
   `opened`). Red first: each state of section 4 from fixture observations, and a recurrence from a
   fixture history of the file.
6. `red_life.py --sheriff --land` and its timer (`deploy/red-sheriff/`; a derive action at first,
   taken out, section 5). Red first: an unreadable reading writes the `sheriff` field and no row; a
   reading that changes no row lands nothing; one that does is one commit of the file alone.
7. `red_life.py --confirm` and its step in `night-dispatch.yml`. Red first: a nightly unit's
   claim with no night past it is asked once per title at the newest landing, and a push unit's
   claim asks nothing.
8. `lane_verdicts.py --sound` (P1 to P4), its step in `jobs-judged.yml`, and `commit_verdict`
   reading the status. Red first: a reused unit whose source run failed, and one whose fingerprint
   moved, are each unsound.
9. Per test case (section 10). Now: the test case id in the rows, the trailer and gate 0t, and a
   leg's failed tests in its lane row's evidence (`test_legs.FAILED`, `red_life.failed_tests`).
   On the testenv lane's test key: a row, a claim, `life` and `--confirm` per test case, and a
   confirmation that runs the failing tests by name first.

## 12. Boundaries

- **testenv lane** (`lane_digest`, `wz-plan`): the keys, including a test target's. This lane only
  reads them.
- **The DLL lanes** (`dll_lanes.py --reds/--pick`): they read the clone's receipts, never a hosted
  verdict, and a flaky unit is red there.
- **The hosted reds being repaid now** are the first user: their repays name the unit in
  `Repays:` once the sheriff has written its row.
- **bx**: the landing queue runs pre-push gate 0t as it runs every gate, and lands the sheriff's
  items as it lands every item. No derivation of it reads the network.
- **The machine of the sheriff**: the coordinator's to choose and install
  (`deploy/red-sheriff/install.sh`), one with a clone the sheriff alone moves and `gh` logged in.

## 13. What is left

- Rows per test case, on the testenv lane's test key (section 10, step 9).
- Until the sheriff's timer is installed on a machine, no row of a hosted red is written.
- The test-case pass that confirms a repair (section 10, the last bullet) is the plan's to run.
  The testenv lane owns its filter.
- The fleet's postsubmit tier and hosted CI write the same rows. While no clone is the fleet's
  sheriff, hosted CI is the only source.
- A red of a class S lane (a statistic) is judged by its sample (two-tier-verification.md 10). Its
  `verified` needs a passing sample at the new key, which the hosted runs do not yet run.
