# Two-tier verification: presubmit gates a landing, postsubmit judges main

Status: design, 2026-12-05, branch `preflight-1204`. Owner ruling of 2026-12-05: "ignore cost,
the most long-term correct textbook structure". The presubmit tier is this branch's; the
postsubmit tier is another worker's (`scripts/postsubmit.sh`): section 3 fixes its interface,
and section 10 says how it is built against it. The bx changes it needs are asked in `two-tier-verification.bx-request.md`.
Section 11 (owner, 2026-12-05) withdraws the presubmit tier as a landing step: no lane runs before
`scripts/land.sh`, hosted CI judges the lanes on every push to main, and `verify-once.sh` runs
again only a red lane that run named. Where sections 1 to 9 say otherwise, section 11 holds.

## 1. The defect, measured

`bash scripts/verify-once.sh` judges a branch by running every lane of `scripts/run-ci.sh` whose
digest D(L, t) the branch moved (RFC 0001), in one `bx --checks ci` call. Each landing therefore
waits on the slowest lane it moved. On the batch of 2026-12-04 the run took about two hours, and
about thirty lanes were red, nearly all for a compile or clippy error in a feature shape that a
compile alone finds in minutes (`scripts/preflight-shapes.sh` now does).

How long each lane takes is measured: bx keeps every unit's time in its timings file (key
`check ci/<unit>`), and the median of the last five runs, bx's own estimate, puts the 196 lanes of
2026-12-05 in these bands:

| median of the last 5 runs | lanes |
|---|---|
| up to 2 min | 129 |
| 2 to 5 min | 23 |
| 5 to 10 min | 18 |
| 10 to 20 min | 11 |
| over 20 min | 9 |
| never measured | 6 |

Twenty lanes decide the wall time of every landing that moves them, and most of them judge things
no landing in a day is likely to break (an upstream suite, a sanitizer, a mutation scope).

## 2. The textbook structure

- Software Engineering at Google, ch. 23 (Continuous Integration): presubmit runs the fast,
  reliable tests a change affects and gates the submit; post-submit runs everything, on the
  submitted code, continuously, and finds the culprit of a failure (TAP). A test too slow or too
  flaky for presubmit is not dropped: it moves to post-submit.
- Same book, ch. 18 (Build Systems): an action is keyed by the content of its inputs, so an
  unchanged action is not run again. Here that is D(L, t) and the receipt store
  (`scripts/lib/lane_digest.py`, `scripts/lib/gate_ledger.py`); Bazel's action cache is the same
  idea.
- Bazel's test `size`: a test DECLARES how big it is, and the runner enforces it with a timeout
  and warns when the declaration is too large. The tier below is declared the same way and held
  to what is measured.
- Zuul and bors (the Not Rocket Science Rule): main moves only through a queue that judges the
  merged tree. Here that is `bx --land` and the pre-push hook; this note changes what the author
  runs before submitting, not the queue.

## 3. The two tiers

**Presubmit** is the landing gate. It runs, on the branch about to land:

1. the compile shapes of the selected lanes (`scripts/preflight-shapes.sh --lanes`), and no lane
   while one fails;
2. the selected lanes: the presubmit lanes whose inputs the branch changed (section 5), minus
   those with a pass at their digest.

A selected lane that `deploy/quarantine.json` holds at its digest (RFC 0001, 8.3, the entry read
from the branch's own tree by `quarantine_gate.active`) still runs and is still recorded, and its
failure, flake or unmeasured run blocks nothing: the run prints the lane, the entry's debt and its
expiry. Once it has failed or flaked at a digest, a later plan prints it `quarantined` and does
not run it again at the same inputs. On the day after its expiry the entry holds nothing, and the
lane gates again.

`bash scripts/verify-once.sh` plans this tier by default, on demand and never before a landing
(section 11) (`--tier presubmit`; `--tier postsubmit`
runs both tiers' lanes, and their shapes first only with `--preflight`). Target: 10 minutes
of wall time. The target is measured (`--plan` prints the expected time, section 6, and a run
prints what it took) and is not a gate: a landing is never refused for being slow.

**Postsubmit** is continuous on main after landing. Its interface, which its owner implements:

- Trigger: every commit main gains (a landing's merge commit). It judges main, never a branch.
- What it runs: every lane of G(main) of class D or E whose digest moved since the last main
  commit it judged, both tiers (postsubmit is the superset; a presubmit lane's pass is inherited
  from the receipt its landing wrote), and the samples of the class S lanes.
- How: `bx --checks ci` units, as presubmit runs them, with `gate_ledger.py` plans
  (`verify-once.sh --tier postsubmit --base <main before the landing>` is the same plan).
- Output: a receipt per lane in the clone's receipt store, keyed by digest (executor kind
  `postsubmit`), so a later presubmit run inherits every pass and reruns every failure.

## 4. Which lanes are presubmit: an attribute of the lane

A lane is presubmit when all four hold, and postsubmit otherwise:

1. **Deterministic**: its class is D or E. A class S lane is a statistic (RFC 0001 5.5) and never
   gates a landing. An E lane is deterministic given the machine environment bx provides.
2. **Inputs declared**: it is not opaque (`lane_digest.py`: its inputs are read off its commands
   and its entry). An opaque lane's inputs are the whole tree, so it would be selected by every
   change, and a gate that selects by inputs cannot hold it.
3. **Within the unit budget**: its expected time (section 6) is at most
   `PRESUBMIT_UNIT_SECS` = 300 s. Lanes run side by side, one to a machine, so the slowest selected
   unit bounds the wall time from below. 5 minutes for a lane leaves the rest of the 10 minute
   target for the compile shapes and bx's fixed cost (40 s on a quiet workstation, 300 s under
   load, measured 2026-12-04). A lane never measured is postsubmit until a postsubmit run
   measures it under the budget: presubmit is earned by a measurement, not assumed.
4. **Runs on a fleet machine**: it is a unit of `[checks.ci]` that the fleet places (every lane of
   the dispatch table is; a unit no machine satisfies is reported by bx and never run).

The tier is DECLARED in the lane's entry in `scripts/lib/lanes.toml`
(`tier = "presubmit" | "postsubmit"`, schema `wz-lanes/2`) and held to the rule:

- `lane_decl.py` refuses a value other than the two words, and `tier = "presubmit"` on a class S
  lane (rule 1);
- `runci_plan.py --check` cross-checks the declaration against the units it plans: a unit whose
  lane declares no tier is refused (`TIER`), every part of a parted lane is its lane's tier, and
  the check prints how many lanes and units each tier holds;
- `lane_digest.py --check` refuses a presubmit lane that is opaque (rule 2);
- rule 3 is a measurement, which lives on a machine and not in the tree, so it is held the way
  Bazel holds a size: `unit_times.py tiers` prints, for every lane, the tier rules 1 to 3 give
  from this machine's measurements beside the declared one (`DIFFERS` where they part), and
  `verify-once.sh --plan` names a selected presubmit unit whose expected time is over the budget
  (`OVER-BUDGET`). Rule 4 is bx's to say when it plans the set. Moving a lane is an edit of its
  entry, reviewed like any other.

The first declaration (2026-12-05) applied the rules to the measurements of that day: 152 lanes
presubmit, 44 postsubmit (the 3 class S lanes, the 4 opaque lanes C0, Ero, Q and Z8, 31 lanes over
the budget and 6 never measured).

The tier is not part of a lane's key (`lane_decl.canonical` leaves it out): it says when a lane
runs, not what it judges, so moving a lane between tiers reuses its receipts.

## 5. Affected selection

A lane's inputs, inputs(L, t), are what `lane_digest.py` hashes: the cargo closure of the packages
its cargo calls build (`lane_graph.py`, from the workspaces' manifests and locks, the graph
`cargo metadata` reports), every tracked script and data file its executed lines name,
transitively, and its declared `decl` globs. A presubmit lane is selected when its digest at the
branch's tip differs from its digest at the merge base:

    selected(base, tip) = { L in presubmit(tip) : D(L, tip) != D(L, base) }

That is the reverse-dependency closure of the change, computed from the other side. A changed
path is owned by a package or is a script or data file; the lanes that read it are those whose
closure holds that package (the package's reverse dependencies in the cargo graph, up to the
packages a lane builds) or whose inputs name the file. A digest moves exactly when one of its
inputs, its spec or its environment does, so comparing digests selects the same lanes as walking
the reverse edges, and it is the one implementation: no second index of the graph to drift from
the one the receipts are keyed by. `gate_ledger.py plan --tier presubmit` prints, for each selected
lane, why it moved (`lane_digest.explain`).

An opaque lane is never presubmit (rule 2), so no presubmit selection falls back to the whole
tree.

A lane that is a collection of independent checks is selected per check, not as a whole: its
parts are units of their own and each part's digest reads only what its part runs. Layer C0, the
static gates, is the first (`runci_plan.LEG_PARTED`): its leg ledger names some two hundred
gates and what each leans on, a part is one set of legs joined by `--after` (a gate and its
selftest), and its digest reads the lane's function less every other part's legs
(`runci_plan.leg_slice`, in `lane_digest.py` and its Rust port). A change of one gate's script
moves that gate's part and no other. C0 stays postsubmit until every part has declared inputs
(the whole lane is opaque today because some of its legs are) and a measured time; then the
whole lane moves to presubmit, and a landing runs only the gates it touched.

## 6. Expected time

bx records how long each unit took where it ran, one row a run: `<where> <seconds> <key>
<host>`, in `$BX_TIMINGS` or `$XDG_STATE_HOME/bx/timings.tsv` (`~/.local/state/bx` by
default), the key `check <set>/<unit>`. bx schedules a set by a model of its rows (`speed::fit`
in bx's `speed.rs`): a unit u takes r(u) / f(h) on machine h, fitted by least squares on the
logarithms of each (unit, machine)'s median of its last five runs, the machine factors held to a
geometric mean of 1; a unit the model has no row with a machine for takes the median of its last
five runs (`unit_secs` in bx's `fanout_cmd.rs`). `scripts/lib/unit_times.py` computes the same
model from the same rows, and `verify-once.sh --plan` prints:

- each selected unit's expected time r(u), its time on an average machine, or `unmeasured`;
- the sum, the longest unit, and how many machines the model measured;
- the lower bound of the wall time, max(max r / max f, sum r / sum f): the longest unit on the
  fastest machine, or the work spread over every machine (one lane to a machine: every unit
  takes the `run-ci-lane` token), whichever is larger;
- the compile shapes and their expected time, from `preflight-shapes.sh --plan` (its own history
  of each shape's seconds).

A run prints the minutes its lanes took and the minutes of the whole run.

bx has no command that prints these estimates; reading its timings file is reading the format its
`bin/bx` documents, and the request asks for a command so this reader can be dropped.

## 7. A postsubmit red becomes a repay round

1. The postsubmit run on main commit C writes a failing receipt for lane L.
2. The culprit is the first landing after the last main commit with a pass of L whose merge moved
   D(L): the receipts of L by digest along main's first parents name it, and a bisect over those
   landings settles a lane whose digest moved more than once.
3. The red is paid as a round of its own, as a hosted red is (`CLAUDE.local.md`; its life from the
   run that saw it to the run that saw it go is docs/design/red-lifecycle.md): diagnose from
   the receipt's log, attribute to the culprit's Change-Id, fix, and land the fix through
   presubmit like any item, its ledger entry naming the lane and the culprit.
4. Until the fix lands, presubmit runs of other branches that move L do not inherit a pass of L
   (there is none at main's digest); a presubmit lane fails them, and a postsubmit lane is not
   their gate.

## 8. The residue, stated

A failure of a postsubmit lane can live on main for one round: from the landing that causes it to
the landing of its repair. Landings in that window may build on it, and the culprit search reads
more than one landing when they move the same lane. That is the trade the ruling makes for a
landing gate of minutes instead of hours. It is bounded by the postsubmit run's latency (one run
per landing) and by rule 2: a lane whose inputs cannot be read is postsubmit, and the debt of
declaring its inputs is what moves it back.

## 9. The steps

1. This note.
2. `tier` in `lanes.toml` (schema `wz-lanes/2`, the python reader and its Rust port), every lane
   declared from the rule, and the cross-checks of section 4.
3. `gate_ledger.py plan --tier`: the presubmit selection of section 5, a moved lane of the other
   tier printed as `postsubmit` and not run.
4. `verify-once.sh --tier presubmit` as its default, no landing step (section 11): the compile shapes, then the lanes;
   `--plan` with the expected time of section 6, read by `unit_times.py`, and its `tiers`
   report of section 4.
5. `two-tier-verification.bx-request.md`: a command that prints bx's estimates, timings rows
   that say how a run ended, and verdicts kept in the fleet under the caller's digest. Scheduling
   by measured duration is built in bx (RFC 0046 section 9) and asked nothing.

## 10. The postsubmit tier as built

`scripts/postsubmit.sh` and `scripts/lib/postsubmit.py` hold the interface of section 3; their
docstrings say what each step decides. Where the build reads the interface more strictly, or
does not yet hold it:

- **Trigger.** The main session runs `bash scripts/postsubmit.sh` after each `scripts/land.sh`
  that landed, in a worktree of its own with a detached HEAD. bx's `[land]` has no step after a
  landing, and the integrator's clone does not share the submitter's receipt store; both are
  asked in `postsubmit.bx-request.md` (1). A run is idempotent per tip: a tip with a record is
  not judged again unless `--again` asks.
- **Some units.** `scripts/postsubmit.sh --only <unit>[,<unit>...]` judges the units named at the
  newest tip of main, through the same steps and into the same store, and writes no record of the
  tip. It is how a lane whose runs cost hours is judged by hand: Layer Vasan's parts are verdicts
  of their own (`runci_plan.VERIFY_PARTED`), so `--only Vasan` runs the parts whose inputs moved
  and a red one leaves the others their green.
- **Selection.** A tip's run selects every D and E lane of G(tip), both tiers, whose digest holds
  no pass in the store, rather than comparing with the last tip it judged. The two select the
  same lanes when every tip was judged; when one was not (a run skipped, a clone new), the
  store still says which digests hold no verdict, so nothing between them goes unjudged.
- **Confirmation.** A lane that fails once at the tip runs once more at the same digest in the
  same run, as bx's queue confirms a failure (`--unit --confirm`, bx RFC 0083, 4.6). Two fails
  are red, a fail and a pass are flaky: both runs are kept with their logs and machines, and the
  digest is never read as a pass again, here or in a presubmit plan (`gate_ledger.standing`).
  bx chooses the second run's machine; asking for another one is `postsubmit.bx-request.md` (2),
  and until then a red whose two fails ran on one machine is said as `red (same host)`.
- **Record.** Each receipt is keyed by digest with mode `postsubmit` (or `confirm`, `bisect`) and
  names the log of its bx call, kept in the store by its SHA-256. The tip's record lists each
  lane's outcome; the run exits 0 green, 1 red or unmeasured, 3 flaky and nothing red.
- **Quarantine.** The tip's own `deploy/quarantine.json` is read as a presubmit plan reads the
  branch's (`gate_ledger.quarantine_at`); a red or flaky lane an unexpired entry holds is
  `quarantined`, printed with `gate_ledger.held_line`, and keeps the tip green.
- **Culprit.** Section 7, step 2: `postsubmit.py culprit` walks main's first parents to the last
  pass of the lane, keeps only the landings that moved D(L), and bisects them when more than one
  did, the lane alone run at each step. It writes the repay round's decision, verification and
  carry files in the store and prints the `scripts/land.sh` line that files them with the fix.
- **Samples.** A class S lane runs as the sample its entry declares (`sample = { runs, passes }`
  in `lanes.toml`, every run by default): its runs are units of their own in the tip's bx call,
  one receipt holds the sample, and from there it is judged as a D or E lane's run is (confirmed,
  red, flaky, culprit). A passing sample is not reused at another tip (RFC 0001, 5.5): there the
  lane is deferred until a landing moves its inputs. A presubmit plan still defers every S lane.

## 11. The local tier is a short list (owner decision 2026-12-05)

The owner narrowed the ruling of section 3: "local verification and landing must each finish in
under 5 minutes; heavy automated verification runs only in CI", then "except for a few important
ones, move everything to CI". So the local tier is not a budget a planner fills with presubmit
lanes: it is the list below, and every other check runs on hosted CI on each push to main
(`ci.yml`), a red there paid as a round of its own (section 7). Sections 3 to 6 stand for
`verify-once.sh` as a tool that runs a lane on demand; it is no landing step, and neither
`scripts/land.sh` nor the queue runs a lane.

| where | check | measured |
|---|---|---|
| pre-commit | Cargo.toml and Cargo.lock pairing, rustfmt of the staged `.rs`, schema pin, validate-workspace through `validate_once.py` | the whole hook with commit-msg: 6.0 s with the store validated, 1.6 s replayed (2026-12-05, this item's commits) |
| pre-commit | the identity and the home paths a commit would publish, `bash -n` of each staged shell script | inside the line above; milliseconds each |
| commit-msg | `COMMIT_FORMAT.md` | inside the line above |
| pre-push and the landing judge | 0q, 0p, 0, 0b, 0b2, 0c (publication, one writer), 1 (schema and tool pin), 1b (no pending ABI record on main), 1c (each `.rs` a landing adds or changes is formatted, read from the commit for main; added 2026-12-07), 2 (SSOT, `validate_once.py`) | the queue's judge and push, the hook run twice: 82 s median, 204 s at the 90th percentile over 146 landings to 2026-12-05 |
| the author, before `land.sh` | `cargo check` of the crates it touched and the tests it wrote or changed, by name | a rule of the agents, not a hook |

Gates 1 and 2 are beyond the owner's first list: they judge the tree the integrator merged (the
store's merge driver, `atomic_store_merge.py`, writes it), which no earlier hook saw, and they
cost one or two seconds when the store is unchanged.

What left the hooks, and the hosted lane that runs it:

| check | was | hosted lane |
|---|---|---|
| upstream citation form | pre-push 2f | Z (`--resolve`), and a leg of C0 |
| doc-link expansion | pre-push 2c2 | C0d |
| count guards from the cache | pre-push 2c3 | the lane that owns each guard; every lane is wired (`unwired_lane_lint.py`) |
| claim-scoped cross-impl audit | pre-push 2b | A4 |
| the previous hosted run's verdict | pre-push 2c | none owed: it reads that run, and a red no longer holds a push back |
| committed locks resolve | pre-commit 7 | L |
| the pico C ABI register | pre-commit 9 | a leg of C0; the landing's `abi-file` action numbers what it finds |

`hook_default_region_gate.py` (and its port) holds the list: a required row the ordinary push
does not run, or a deferred one it does, is red, and every deferred or moved row names its hosted
lane and a token of the check, so the gate refuses a lane `run-ci.sh` does not register, one no
hosted workflow runs, one whose code (its function's closure, `lane_digest.function_closure`)
does not run the check, and a check still run by the pre-commit hook it left. It runs in hosted
Layer C0, so no check that left the local hooks is left unrun.

A landing took, over the 146 landings of the queue's log to 2026-12-05 (from an item's turn to
its push, the queue's own record): 238 s median and 487 s at the 90th percentile; the merge and
the derive actions (`abi-file`, `file-round`) 128 s median and 364 s at the 90th percentile,
the judge and push 82 s and 204 s. The derive phase is what passes five minutes, and it is the
next measurement.

## 12. Hosted CI judges a lane on every push or once a night

On hosted CI, the time a run takes is its job-hours divided by the runners it gets. The account
shares twenty runners with other workflows and repositories. The ten runs on main to 2026-12-06
took 4.9 to 11.3 h for 17 to 24 job-hours each, and nearly all of that time was waiting for a
runner. So a lane also declares its hosted cadence (`cadence` in `lanes.toml`, schema
`wz-lanes/4`):

- `push`, the default: judged on every push to main.
- `nightly`: judged once a day: by `ci.yml`'s night, by `nightly.yml` (the lanes `ci.yml`
  has no room for, under GitHub's 500 KB per workflow file; started once `main` has moved, by
  `night-dispatch.yml`, as are the other two) or by `mutation.yml`'s night, dispatched the same way.

A presubmit lane may be nightly too. The tier and the cadence answer two questions: the tier
says whether the lane gates the landing of a branch that moves it, in the fleet, and the cadence
says how often a hosted runner judges it again on main. A push may hold only six runners for 60
minutes (owner decision 2026-12-06; `docs/verdicts-in-the-fleet.md`, "One push in six slots"),
so most lanes of either tier are judged on main once a night, and the presubmit ones are still
judged at every landing that moves them. The cadence is not part of a lane's key: it says when
the lane runs, not what it judges.

`lanes_gate.py` holds the cadence to the workflows (CADENCE):

- Every job of a workflow that both a push and a schedule start says in its `if` which run it
  belongs to.
- No job runs a lane on a run other than the lane's declared cadence.

The first nightly lanes are C1bzr, C1bnl, C1cn and Vmiri, 47 percent of a push run's job-minutes,
and Cmut, which was already nightly. On 2026-12-07 C0mut, C1ob, Vasan, Vtsan, Vcov, Z8, C1pl and
C1bn followed, so that a push fits in about six of the account's slots
(`docs/verdicts-in-the-fleet.md`, "One push in six slots", which lists each lane with what a
push still judges of it). `ci.yml` writes, for each of them, what a push still judges
of its defect class. The same day every job of `ci.yml` but six moved to its scheduled run
(PUSH TIER in `ci.yml`), presubmit lanes with them, and `soft_job_gate.py` fails a push that
could hold more than six runners at once or run past 60 minutes (PUSH_JOBS, PUSH_TIME). Then
C0det, the two runs of every Python selftest, left C0's push job for the night
(`nightly.yml`, `python-determinism`): about eight of that job's 30 minutes, which C0 outgrew. A
nightly red is printed on the push runs that follow it (`ci.yml`'s `nightly-verdict` job).
