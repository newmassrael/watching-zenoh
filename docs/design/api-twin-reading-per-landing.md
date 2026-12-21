# The API twin read at every landed prefix

Status: reference, 2026-12-22.

Why the API twin (`pico-api-coop-nostd`) is read by job after each landing, by a lane of its own,
against ceilings that are the last landed reading. It implements `api-one-body-per-job.md`
section 5.1, rules 1, 3, 4 and 5 for the twin. What the code does is in the code: the reading,
`--landing`, the trailers, `--ceilings` and the merge driver in `scripts/lib/size_ledger_gate.py`
(module doc, "The ratchet at every landing"); the lane in `scripts/run-ci.sh`
(`layer_c1tw_twin_jobs`) and `scripts/lib/lanes.toml`; the sheriff's lowering in
`scripts/lib/postsubmit.py` (`ceilings`) and `scripts/postsubmit.sh`; gate 0s in
`.githooks/pre-push`; the trailers' form in `COMMIT_FORMAT.md` 3a.

## 2. Not in the queue

The reading does not run before a merge, in neither of the queue's places:

- `[land] derive` runs its actions on the integrator for every candidate, before the judge. It is
  for files derived from the candidate (`abi-file`, `file-round`), and `window_max = 1` judges one
  candidate at a time, so a build of the twin and its reference there would stand in front of every
  item that follows.
- `[land] checks` replaces the pre-push hook as the judge, which is to judge a landing within five
  minutes by the hook's publication, pin and SSOT gates (`scripts/land.sh`, header); the twin's
  reading is an optimised build of one library, a CMake build of zenoh-pico, the allocator's build
  and a DWARF walk in Python, which no measurement puts under that.

After the landing, a reading of each landed prefix names the landing that grew a job exactly (its
first parent is the prefix before it), so what a pre-merge block would add is the window of the
landings that go in while the reading runs. Gate 0t bounds that window: a red `C1tw` is a row of
`deploy/red-lanes.json`, which closes the queue to every landing that moves the twin's digest until
a commit says `Repays: C1tw`, and the culprit search bisects the landings since the last judged tip
with the lane alone, so each red is attributed to one landed prefix.

The lane is postsubmit and nightly on hosted (a step of ci.yml's `capability-cost` job, since every
lane is a hosted step, `unwired_lane_lint.py`); the tier rule of `two-tier-verification.md`
section 4 moves it to presubmit once its measured median is at most 300 s.

## 3. The ratchet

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

The sheriff's clone commits the lowered ceilings with the red rows of the same tip, in one landing
(`scripts/lib/postsubmit.py`, `ceilings`). The cost, stated: each landing that lowers a job brings
one more landing of the ledger alone, and that landing moves the lane's digest, so `C1tw` runs once
more at its tip. That run reads the same library (its inputs differ by the ceilings only) and
passes at equality; it builds nothing again on a machine that kept the case's target directory.
Only steps that save bytes lower a ceiling.

A job grows only where a commit's trailer accounts for it (`Size-Move`, `Size-Profile`,
`Size-Rebase`). Since an author has no reading of the twin before landing, the usual place of a
move is the repay round of a red `C1tw`: its reading names the moved bytes, and its commit carries
`Repays: C1tw` and the `Size-Move` that accounts for them. The trailer check needs no build, so it
runs in the landing judge (gate 0s) and a raise no trailer accounts for is refused before it lands
rather than read red after.

Each job has two numbers: the target, zenoh-pico's bytes for the job (`api-one-body-per-job.md`
section 1), which does not move with wz's readings and is never graded; and the ratchet, which
moves down to each reading and up only by a trailer.

## 4. What this note does not claim

- That reading every landed prefix keeps the twin from growing: it names the landing that grew it,
  and gate 0t holds the landings that reach the twin until the growth is repaid.
