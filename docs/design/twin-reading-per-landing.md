# The twin read at every landed prefix

Status: design, 2026-12-07, on `origin/main` `9e8d1920fc`, branch `twin-per-landing-1207`;
D1 to D5 decided by the coordinator the same day (section 5).
Nothing here was built or measured by this note; a figure is cited where it lies, and one no
reading holds is named an estimate. It implements `api-one-body-per-job.md` section 5.1, rules 1,
3, 4 and 5 for the case `pico-api-coop-nostd` (the twin).

## 1. What exists, and what is missing

- **The reading.** `size_ledger_gate.py` reads a case by job: it builds the case and its zenoh-pico
  reference (`read_case`, the cost gate's builds), places every byte in a job of the ledger's
  `jobs` and grades each job and family against `jobs.ceilings`, with no tolerance
  (`grade_jobs`); `--check` also refuses a ceiling raised against the ledger at
  `WZ_SIZE_LEDGER_BASE` (`raised_ceilings`). A case can be named alone (`--measure ID`).
- **Where it runs.** Only in Layer C1cs, every case in one lane (`scripts/run-ci.sh`
  `layer_c1cs_capability_cost`), which is `tier = "postsubmit"`, `cadence = "nightly"` in
  `scripts/lib/lanes.toml` and, since 2026-12-07, runs in ci.yml's scheduled run only
  (`capability-cost`, its `if`). bx's timings read 209 to 1,466 s a shard of two on the fleet.
- **The twin's ceilings** are the reading of 2026-11-30 (`deploy/size_ledger.json`,
  `jobs.ceilings."pico-api-coop-nostd"`). Reading O (`api-one-body-per-job.md` section 1) is over
  them in at least session (198,294 against 167,726), links, doors, advanced, connectivity and
  collections, so the twin's job grade has read FAIL every night, and a FAIL that is always there
  says nothing about the landing that grows a job.
- **The postsubmit tier** (`scripts/postsubmit.sh`, `scripts/lib/postsubmit.py`) judges each tip of
  main by lane digest, confirms a failure, bisects the landings that moved a red lane to its
  culprit, and in the sheriff's clone writes the red unit's row in `deploy/red-lanes.json`; while
  the row stands pre-push gate 0t refuses every landing that moves the unit unless it says
  `Repays: <unit>`. Nothing starts it after a landing yet (bx RFC 0024, 4.11 has no step after a
  landing; `docs/design/postsubmit.bx-request.md` section 1 asks for one): the main session runs it
  after each `scripts/land.sh` that landed.

What is missing is a unit that reads the twin alone, small enough to run at every tip, and a
ceiling that is the last landed reading rather than a reading a week old.

## 2. Not in the queue

The reading does not run before a merge, in neither of the queue's places:

- `[land] derive` runs its actions on the integrator for every candidate, before the judge. It is
  for files derived from the candidate (`abi-file`, `file-round`), and `window_max = 1` judges one
  candidate at a time, so a build of the twin and its reference there would stand in front of every
  item that follows.
- `[land] checks` replaces the pre-push hook as the judge. The owner's decision of 2026-12-05 is a
  landing within five minutes, judged by the hook's publication, pin and SSOT gates
  (`scripts/land.sh`, header); the twin's reading is a release build of one library, a CMake build
  of zenoh-pico, the allocator's build and a DWARF walk in Python, which no measurement puts under
  that.

After the landing, a reading of each landed prefix names the landing that grew a job exactly (its
first parent is the prefix before it), so what a pre-merge block would add is the window of the
landings that go in while the reading runs. Section 3.5 bounds that window with gate 0t.

## 3. The design

### 3.1 A lane of the twin alone: `C1tw`

A new dispatch line of `scripts/run-ci.sh`, `layer_c1tw_twin_jobs`, with the kconfig leg C1cs has
and one leg:

    python3 scripts/lib/size_ledger_gate.py --landing pico-api-coop-nostd

`--landing CASE` is a new mode of the gate. It reads the one case as `--explain` does (the same
build in the case's own target directory, so a fleet machine that built it for C1cs builds nothing
again) and fails on:

- what makes the reading no figure: a build or reference that cannot be read, unclassified or
  unattributed bytes over the ledger's limits, a frames record that cannot be written (the
  findings `run_case` already has);
- a job, a family or `other` over its ceiling in the tree (`grade_jobs`). The total, the sum of
  the jobs, is printed beside the sum of their ceilings and not graded on its own: every job under
  its ceiling keeps it under that sum.

It does not grade the case's area rows: those carry the area ratchet's tolerance and stay C1cs's.
It prints the explain tables (rule 1 reads by `--explain`), so the log of two consecutive prefixes
names the modules that moved, and one machine line:

    size-ledger-landing: {"case": ..., "library_sha256": ..., "total": N, "jobs": {...}}

which the sheriff reads (3.3). bx keeps a passing unit's log with its verdict and hands it back to
`bx --checks --show-passing` (bx RFC 0020), so the line needs no artifact channel bx does not have.

Its entry in `scripts/lib/lanes.toml`: `class = "D"` (as C1cs: a release build under the pinned
toolchain, the reference from the submodule), `tier = "postsubmit"`, `cadence = "nightly"`,
`packages = ["crates:wz-capi-pico-lib"]`, so its digest moves with every crate the twin links,
the ledger, the gate and the zenoh-pico submodule, and with nothing else. Every lane of the dispatch
table is a step of a hosted workflow (`unwired_lane_lint.py`), and the fleet plans a lane's unit
from that job (`runci_plan.py`, "A lane a schedule runs"), so it is a step of ci.yml's nightly
`capability-cost` job after C1cs, on both shards: the shard that built the twin reads it again
from its case directory, the other builds it. No push runs it: a hosted push holds six runners
(ci.yml, PUSH TIER). The tier rule of `two-tier-verification.md` section 4 then applies as it does
to every lane: if the postsubmit runs measure its median at most 300 s, the entry moves to
`presubmit` and `scripts/verify-once.sh` reads the twin on a branch before it lands, which is rule 2
of section 5.1 (a structural step is read at its branch tip). Until measured, it is postsubmit.

### 3.2 The ratchet is the tree's: the ceilings are the last landed reading

The lane's verdict is a function of the tree it reads, the ceilings included, so it stays class D:
its pass at a digest may be inherited by any tip of that digest, its failure is confirmed and
bisected by the postsubmit tier unchanged, and its red row closes the queue to the landings that
move the twin through gate 0t unchanged.

The alternative, a verdict that compares the tip's reading with the reading of the tip before it,
kept in the receipt store, is not a function of the digest: a landing that reverts a saving
returns the twin to a digest whose pass was judged against a larger predecessor, inherits that
pass, and its growth is never read. It is not taken.

So "may not exceed the merge-base's" (rule 1) holds when the tree's ceilings are the reading of the
last landed prefix. A landing that grows a job fails at its own tip; a landing that shrinks one
passes, and its reading is committed as the new ceilings (3.3) before the slack it opened can be
spent.

### 3.3 The sheriff lowers the ceilings

After `postsubmit.sh` closes a tip at which `C1tw` passed and read a job under its ceiling, the
sheriff's clone (`wz.postsubmit-sheriff`, as for the red rows) writes the lower ceilings and lands
them:

- `postsubmit.sh` asks bx for the passing `C1tw` unit's kept log at the tip
  (`bx --checks ci --show-passing` over that one unit, which runs nothing when bx holds its pass);
- `postsubmit.py ceilings --head <tip> --log <it> --write deploy/size_ledger.json` reads the
  `size-ledger-landing` line from it and writes, per key, the lower of the tree's ceiling and the
  reading (`size_ledger_gate.lowered`, the one rule `grade_jobs` prints), with the reading's date; a
  clone that is not the sheriff's, or a tip at which `C1tw` did not pass, writes nothing.
- `postsubmit.sh` commits it with the red rows of the same tip (one commit, one landing) through
  `scripts/land.sh`.
- Gate 0t holds no landing that changes `deploy/red-lanes.json` alone; it is widened to a landing
  that changes that file and lowers ceilings of `deploy/size_ledger.json` and nothing else, since
  the ledger is an input of C1cs too, and a red row of C1cs would otherwise hold the sheriff's
  lowering (`red_lanes.py`, "--judge", MOVES).

The cost, stated: each landing that lowers a job brings one more landing of the ledger alone, and
that landing moves the lane's digest, so `C1tw` runs once more at its tip. That run reads the same
library (its inputs differ by the ceilings only) and passes at equality; it builds nothing again on
a machine that kept the case's target directory. An estimate of how often: only steps that save
bytes lower a ceiling.

### 3.4 A move between jobs and a profile move are commits that name them

Rule 1 lets a job grow where the bytes moved from another job and the two net to 0 or less; rule 5
records a change of the twin's profile with both sides' bytes. Both raise a ceiling, which
`raised_ceilings` refuses. They become trailers of the commit that raises it (`COMMIT_FORMAT.md`
3a, beside `Repays:`):

- `Size-Move: <case> <from> -> <to> <bytes>`: the change raises `<to>` by at most `<bytes>` and
  lowers `<from>` by at least `<bytes>`, both keys of `<case>`'s ceilings; a family's bytes are its
  job's too, so a move out of `doors/payload` lowers `doors` as well, unless it goes to another
  family of `doors`;
- `Size-Profile: <case>`: the change raises `<case>`'s ceilings to a reading under a new profile;
  it must change a file the case's features are read from (its registered profile and the preset
  its `base` line names, `profile_paths`), and the commit's body states both sides' bytes
  (rule 5);
- `Size-Rebase: <case>`: section 3.7.

The commit-msg hook takes the three in the trailer paragraph, as it takes `Repays:`.

`raised_ceilings` reads the trailers of the commits between the base and the tip, and refuses a
raise no trailer accounts for, a trailer whose keys are no ceilings, and a move whose two keys do not
net to 0 or less. Since the author has no reading of the twin before landing (3.1, postsubmit),
the usual place of a move is the repay round of a red `C1tw`: its reading names the moved bytes,
and its commit carries `Repays: C1tw` and the `Size-Move` that accounts for them.

The check of the trailers against the ledger needs no build. It runs where a ceiling can move:
in `--check` (after the landing), and as a static mode
`size_ledger_gate.py --ceilings BASE..HEAD` that the landing judge runs (pre-push gate 0s, beside
0t, D4), so a raise no trailer accounts for is refused before it lands rather than read red after.

### 3.5 Per landed prefix, and what holds the queue

`postsubmit.sh` judges the newest tip. When several landings went in since the last judged tip and
more than one moved `C1tw`'s digest, the culprit search bisects them with the lane alone
(`postsubmit.py`, "Finding the culprit"), so each red is attributed to one landed prefix. A red
`C1tw` is a row of `deploy/red-lanes.json`, and gate 0t closes the queue to every landing that
moves the twin's digest until a commit says `Repays: C1tw` (rule 4, "a FAIL stops the next landing
batch until it is paid", narrowed to the landings that reach the twin).

The trigger stays the main session's run of `scripts/postsubmit.sh` after each landing until bx has
the step after a landing (`postsubmit.bx-request.md`, request 1). `scripts/land.sh` runs no lane
(owner 2026-12-05) and is not changed.

### 3.6 Two writers of the ledger's ceilings meet at merge

The sheriff's lowering, a repay's move and an author's edit of the ledger's rules meet in
`deploy/size_ledger.json`, whose ceilings of a case are one line. A merge driver,
`size_ledger_gate.py --merge %O %A %B %P`, declared as `[land.merge.size-ledger]` in `bx.toml` and
as `wz-size-ledger` in `.gitattributes`, as the other row tables are:

- everything but `jobs.ceilings` merges as git's text merge, a conflict there refusing;
- each ceiling key merges by itself: a key one side changed takes that side; a key both sides lowered
  takes the lower; a key both sides changed otherwise refuses, which returns the item as a conflict.

### 3.7 Two numbers per job: the target, and the ratchet that starts once at a reading

Each job of the twin has two numbers (D3):

- the **target**, zenoh-pico's bytes for the job (`api-one-body-per-job.md` section 1, reading O),
  in the case's `targets`. It does not move with wz's readings, and it is never graded: a job
  whose ratchet reaches it prints `met`, and its steps are done. The doors families keep the
  targets `edge-parity.md` gave them.
- the **ratchet**, `wz_at_most`, which only moves down to each reading (3.3), up only by the
  trailers of 3.4.

The twin's ratchet of 2026-11-30 is under reading O in at least six jobs (section 1), so `C1tw`
would be red at its first tip, and its row would close the queue to nearly every landing. Once,
before the lane counts, the ratchet is set to the reading of `--landing` at the tip it is declared
on: lowered where that reading is under it, raised where it is over. The commit carries
`Size-Rebase: pico-api-coop-nostd` and writes the case's `rebase` record in the ledger (`date`,
the `tip` read and `why`); `raised_ceilings` takes a rebase only for a case whose ceilings at the
change's base hold no such record, so it is taken once. The targets are untouched by it.

## 4. Steps

| step | change | files |
|---|---|---|
| S1 | `--landing CASE`, its machine line, the total's grade, `lowered` | `scripts/lib/size_ledger_gate.py` |
| S2 | the trailers in `raised_ceilings`, `--ceilings BASE..HEAD` | `size_ledger_gate.py`, `COMMIT_FORMAT.md` 3a |
| S3 | `--merge` and its declarations | `size_ledger_gate.py`, `bx.toml`, `.gitattributes` |
| S4 | the lane `C1tw` | `scripts/run-ci.sh`, `scripts/lib/lanes.toml` |
| S5 | the sheriff's `ceilings` step, gate 0t's widening | `scripts/lib/postsubmit.py`, `scripts/postsubmit.sh`, `scripts/lib/red_lanes.py` |
| S6 | the landing judge's ceiling gate 0s | `.githooks/pre-push`, `scripts/lib/hook_default_region_gate.py` and its port |
| S7 | the twin's ratchet set to a reading, the targets of section 1 | `deploy/size_ledger.json`: the targets on this branch, the ratchet by the main session from a run of S1 |

Each step carries its selftest cases in `--selftest` of the module it changes. S7 needs a build of
the twin, which this lane does not run: it is the main session's, from `bash scripts/run-ci.sh
--layer C1tw` (or `--landing` alone) in the fleet, after S1 to S5 landed.

## 5. Decisions (asked, then decided by the coordinator on 2026-12-07)

All five were approved; D3 with the split of section 3.7 (target and ratchet), D4 with the gate in
the landing judge.

- **D1.** The reading runs after the landing, as the postsubmit lane `C1tw`, not in `[land]`
  (section 2). Recommended.
- **D2.** The ratchet is the tree's ceilings, lowered by the sheriff's commit after each green
  reading (3.2, 3.3), at one ledger landing and one more `C1tw` run per lowering; not a comparison
  of receipts, which is not a function of the digest. Recommended.
- **D3.** The twin's ceilings are set once to the reading at the tip `C1tw` is declared on, raising
  the jobs over them (3.7). Without it the lane is red from its first run.
- **D4.** The trailers `Size-Move`, `Size-Profile` and `Size-Rebase` (3.4), and whether the
  ceiling check runs in the landing judge as a pre-push gate (milliseconds, no build) or only in the
  lanes after the landing.
- **D5.** `C1tw` has no hosted job of its own; the nightly C1cs holds the same ceilings on hosted.
  Every lane must be a hosted step (`unwired_lane_lint.py`), so, approved the same day, it is a
  step of the nightly `capability-cost` job (3.1).

## 6. What this note does not claim

- How long `C1tw` takes: the twin has no row in `scripts/lib/c1cs_case_weights.tsv`, and C1cs's
  shard times hold about twelve cases each. Its first postsubmit runs measure it.
- That reading every landed prefix keeps the twin from growing: it names the landing that grew it,
  and gate 0t holds the landings that reach the twin until the growth is repaid.
