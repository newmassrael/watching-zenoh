# Verdicts in the fleet

Status: in progress, 2026-12-20.

Where this tree's full gate gives its verdict, and the order in which it moves there.

## 1. The defect

Hosted CI was the only place the full gate ran, and it gave almost no verdicts.

- Run 41939089182 queued its 44 jobs at 00:22 and was still running at 05:45.
  Its jobs waited up to 163 minutes for a runner.
- The workflow's concurrency group keeps one running run and replaces the
  pending one. The seven CI runs created behind it (rounds 4247 to 4254) each
  ran zero jobs.
- Sampled every 20 minutes from 00:20 to 05:20, the hosted jobs running on the
  account were 19 to 21 each time. That is the plan's cap of 20. Another
  repository of the account held 13 to 19 of those slots; this one held 1 to 7.

So the runner pool is shared by every repository of the account, and how fast
this tree is judged is decided outside it. A red found that way surfaced rounds
after the commit that caused it, and most commits were never judged at all.

The `ubuntu-22.04` image being deprecated (actions/runner-images#14254) was
suspected first and is not the cause: `ubuntu-latest` jobs of the other
repository queued the same way. The deprecation is still real. Brownouts start
2027-03-23 and the image retires 2027-04-17. Stage 2 below removes the
dependency.

## 2. The structure

**Every commit `main` points at was judged, before it got there, on its own
tree, by the whole gate.** This is the Not Rocket Science Rule (G. Hoare,
2014; bors, Zuul, Uber's SubmitQueue). The gate runs on the build fleet, whose
capacity this tree's owner decides.

The fleet already holds the parts, each decided in bx under the same
instruction:

| Part | bx RFC | State on 2026-11-14, read from bx's code |
|---|---|---|
| A set of checks spread over the machines, unit by unit | 0004 | built |
| A unit's pass kept under the content of its inputs, so an unchanged unit is not run again | 0020 | stages 1-6 built |
| The image a unit runs in, declared by the tree and part of the key | 0034 | adopted, its stage 2 not built: a `bx.toml` has no `[image]` and a check set or unit no `image` |
| The record store the image lives in | 0032 | its primary built (`bx-fleet` `store.rs`), with `[records]` for a tree whose locks it keeps (0058) |
| The image accepted only under a key the tree pins | 0033 | its signing stage (3, `[image] trust`) not built |
| One integrator per branch that lands only what its gates judged, in queue order, speculatively | 0024 | built; this tree's integrator runs and `scripts/land.sh` submits to it |

The integrator is serial and lands in queue order. Taken together, these give
two properties: a unit whose inputs did not change costs a cache hit, and a red
cannot reach `main`.

Hosted CI keeps what the fleet cannot judge: the macOS and Windows legs
(`platform.yml`). It also runs a scheduled clean-room run of the same image,
which checks the image's hermeticity rather than judging a commit.

## 3. Stages

Each stage is its own round and lands on its own.

1. **The gate as a set of units** (round of this document). `[checks.ci]` in
   `bx.toml` and its planner `scripts/lib/runci_plan.py`. A unit is one lane of
   `scripts/run-ci.sh`, run the way a hosted job runs it. Verdicts are not kept
   yet, because a lane's oracles are provisioned per machine and so are not in
   the key. Measured: lanes A, C0b, D and L passed as units on three machines.
2. **The image.** An image on `ubuntu-24.04` that carries every oracle a lane
   now gets from its machine: the apt set, the Rust pins, zenohd, zenoh-c and
   zenoh-pico at their pins, the Zephyr SDK, the arm compilers, qemu and the
   pinned mnemosyne-cli.
   - This tree's own tool builds it, pushes it to the fleet's record store (bx
     RFC 0032) and signs it with a key pinned in the tree (RFC 0033).
   - The tree holds only the lock: one line per key ending in the OCI index
     digest, the format of RFC 0034 4.1.1.
   - `bx.toml` names that lock in `[image]` (lock, select, repository, trust).
   - Then `cache = true` goes on `[checks.ci]`. It is sound only once every
     input of a verdict is in the key, either inside the image or read from
     the tree. A unit that still needs a machine-only layer declares
     `image = "none"` and keeps no verdict.
   - This waits on bx: RFC 0034's stage 2 (the `[image]` declaration, a unit
     run in the image's root filesystem, the digest in the key) and RFC
     0033's stage 3 (the signature checked against the pinned key). The
     record store it pushes to (RFC 0032) has its primary.
3. **The whole set, green, in the fleet.** `bx --checks ci` passes all lanes.
   Wall clock and machine time are measured against the hosted run.
   - First run (2026-11-06): 180 units, 160 pass. The tree reds were repaid
     on their own. Six other failures came from a unit that ran the lane bare,
     without the provisioning lines its hosted job runs first. A unit is now
     `runci_plan.py --layer <id>`, which runs those lines and the lane under
     the job's env; the six pass.
   - Each unit now states what the lane fails without (`needs`, `packages`,
     `capabilities`, read from the armed-oracle census and the lane's use of
     the namespace sandbox), and bx places it only where that is present.
     C1bn and C1bs (the latter through the sandbox) pass there.
   - U no longer reads the network. The releases API's answer is an input the
     tree carries (`scripts/lib/upstream_releases.json`, written by
     `upstream_release_distance.py --fetch`, with the sha256 of its body), and
     the lane judges the pins against it on any machine. Whether upstream has
     published since is not a verdict on a commit: `--watch` judges it on a
     schedule in `upstream-watch.yml`, outside the check set.
   - Left, fleet provisioning: C1cc needs valgrind beyond the one machine that
     has it.
4. **Judged before landing.** RFC 0024 is built and is `main`'s one writer:
   `scripts/land.sh` submits to the queue, and its integrator judges each
   candidate with this tree's pre-push hook, run for the landing push's own
   line. RFC 0024 spells "judged by the whole gate" two ways: `[land] checks
   = "ci"`, or the hook itself asking `bx --checks ci` for a push to `main`.
   Its 4.11 dropped the first draft's `gate` command, which this stage once
   named. Neither is declared yet, for two reasons that stage 2 removes:
   - **The queue would not drain.** With nothing kept, every candidate runs
     the whole set. Stage 3 measured 13,074 s and 26,303 s of wall clock for
     it over the whole fleet. From 2026-11-07 to 2026-11-14 about 98 landings
     filed a round on `main`, 3 to 37 a day (the ledger commits there). That
     is a load λT of about 2 to 4 on an average day and up to about 11 on the
     busiest, and a queue with λT above 1 grows without end; speculation does
     not help, since each speculative candidate runs the whole set again.
     `bx --land-queue --stats` reports the measured value.
   - **One question, asked twice.** With `checks` set the hook does not judge
     the candidate and still runs on the landing push, so a candidate the set
     passed can come back `hook-refused` after hours. With the hook asking
     `bx --checks ci`, the set runs for the judgement and again for the
     landing push, unless the second run finds the first one's verdicts
     kept. RFC 0024 3.6 chooses the hook form for that reason: the judgement
     and the push ask one question under one key.
   So the hook form needs kept verdicts (stage 2), and a load below 1 also
   needs each lane to declare the files its verdict reads (`inputs`), so that
   a candidate which does not reach a lane finds its verdict kept. Then the
   hook's push to `main` asks `bx --checks ci`, `[land]` keeps judging by the
   hook, and the queue's measured load decides the window.
5. **Hosted CI narrowed.** The per-push Linux jobs of `ci.yml` give way to the
   scheduled clean-room run. `platform.yml` stays.

## 4. Hosted runs on main until stage 5

Measured 2026-11-27 (UTC), because the five newest `CI` runs on `main` had all
ended `cancelled` and the question was whether the workflow cancels them.

- It does not. `ci.yml` and `platform.yml` group by workflow and ref with
  `cancel-in-progress: false`. Run 45909596193 (CI, 61a9fcee17) entered the
  group at 23:42 and at 01:10 had 11 of its 68 jobs done, 2 running and 55
  waiting for a runner. Every run created behind it (48dba85264, 52e388a62c,
  ab08ef71d1, 97be171dc4) waited pending and was replaced by the next landing,
  with zero jobs run (run 45918353357: `total_count` 0). 5bb80bcd7a is the one
  pending now, and it runs when 61a9fcee17's run ends. Platform shows the same
  shape.
- So the cancelled runs are the group replacing a waiting run, and the cause is
  that landings arrive faster than runs finish. From 13:20 to 00:52, 22 CI runs
  were created on `main`, about 1.9 an hour. The two that graded in that span
  took 8 h 47 min (45798145950, 72ce26dae9) and 4 h 51 min (45879236459,
  d99bf406e9) from creation to their last job.

What each choice costs, with those numbers.

| Group on `main` | Runs per burst | Which commits are graded | Holds at 1.9 landings an hour |
|---|---|---|---|
| Per commit, never cancelling (R311y706) | one per landing | every one, in time | no: see below |
| Per ref, cancelling in progress (R311y619) | every run started, all but the last cut | none while landings keep coming (R311y701 to R311y703) | no |
| Per ref, never cancelling (now) | the one in flight and the newest | the newest commit when the run in flight ends; it contains every landing since the last graded one | yes |

- Per commit does not give more verdicts here, it gives none. A run of 72 jobs
  used 1,083 and 1,208 job-minutes (runs 45798145950 and 45879236459). At 1.9
  landings an hour that is about 2,100 to 2,300 job-minutes an hour, 34 to 38
  runners busy without pause, against an account pool of 20 that another
  repository already holds most of (measured 2026-11-05, above). The load
  `λT` is at least 9 to 17 with `T` the measured 4.9 to 8.8 hours, and a queue
  above 1 grows without end: each run waits longer than the one before it.
- Cancelling in progress throws away the hours a run already spent and, under a
  steady stream of landings, leaves no commit graded at all.
- Never cancelling grades by range. As long as `main` only moves forward, the
  graded commit descends from every commit landed since the previous graded
  one, and every hosted job judges the whole tree at its sha, so each landing
  is covered by the next graded run. What it costs is stated: a red is
  attributable to a range (up to about ten landings in the span above) and
  needs a bisect, and the verdict arrives up to two run lengths after the
  landing. A replaced run costs nothing: it ran no job.

How it is read and held.

- A job that ended `cancelled` is read by whether it started
  (`scripts/lib/hosted_cancelled_kind.py`): one that never started was replaced
  and ran nothing, and one cancelled after it started is a red, never a
  replacement. A red holds no push back; it is paid as a round of its own
  (owner decision 2026-12-05).
- `scripts/lib/workflow_cache_save_gate.py` (rule 4) fails a workflow that a
  push to `main` starts when its group is not keyed by `github.ref`, when
  `cancel-in-progress` is anything but `false`, or when a job has a group of
  its own, which would replace a waiting job of an earlier run.
- A verdict for each landed commit is stage 4's, judged in the fleet before the
  landing, not the hosted group's: how many hosted runners this tree gets is
  decided outside it.

## 5. One push in six slots (measured 2026-12-07)

The owner decided on 2026-12-06 that there is no paid plan and no runner of this tree's own. So a
push to `main` has to fit in what the account's twenty concurrent jobs leave beside the other
repository, which holds about fourteen on average: about six. The target is at most six jobs of
a push at once and at most 60 minutes from the run's start to its last job.

Measured with the Actions API over 1,000 runs (2026-12-05 03:45 to 2026-12-06 15:05 UTC):

| what | measured |
|---|---|
| a CI run a push started, that ran jobs (3) | 82 jobs, 1,042 to 1,362 job-minutes, 7.2 to 11.3 h, at most 8 to 10 of its jobs at once |
| a Platform run a push started, that ran jobs (14) | 23 jobs, 110 to 321 job-minutes, 1.2 to 4.3 h; all 14 ended failure |
| runs a newer push replaced while they waited | CI 268, Platform 206, Cache prune 410; no job ran in any of them |
| this tree's job-minutes a day | 4,225 (CI 2,526, Platform 1,387, Fuzz 245, the rest 67); six slots are 8,640 |

Six jobs for 60 minutes are 360 job-minutes; with each job's own setup and the wait for a free
slot between jobs, a push is held to about 300.

How each lever was decided:

| lever | decision | why |
|---|---|---|
| cancel a run in flight when a newer push arrives | not used | the owner's decision of 2026-10-01 keeps the run in flight; a replaced run already costs nothing (no job ran in any of the 474 replaced CI and Platform runs above), and cutting the run in flight would throw away the only verdict on the way |
| start only six jobs on a push | used (2026-12-07, `ci.yml` PUSH TIER) | run 47711311365 (4c466326f4) made 42 jobs and 70 minutes in 32 still waited for a runner, so the group held every later landing pending; the six runs created behind it were each replaced with no job run (47712664541: `total_count` 0). A run of six jobs of at most 30 minutes ends within the hour, and the newest landing's run starts then |
| group the night of `ci.yml` apart from the pushes | used | the group is keyed by `github.event_name` and the dispatch's `night` input too: in one group a push would replace a waiting night, and a night in flight would hold every push behind it for hours |

Lanes judged once a night instead of on every push (`cadence = "nightly"` in
`scripts/lib/lanes.toml`, run by `nightly.yml`, which `night-dispatch.yml` starts once a day when
`main` has moved; a red is printed on the next push run by `ci.yml`'s `nightly-verdict` job). Each
is judged once a day, and the push still judges the part of its defect class the column names:

| lane | what a push still judges of it | moved |
|---|---|---|
| C1bzr | a doc link broken at the largest configurations (C1bz) | 2026-12-06 |
| C1cn | clippy at each crate's largest sets (C1bf) and with the defaults off (C1cf) | 2026-12-06 |
| C1bnl | the feature-only tests compile (C1bf); the planes', modes' and gates' lanes run their own | 2026-12-06 |
| Vmiri | the same units' tests, natively (C1) | 2026-12-06 |
| C0mut | each verdict leg's own selftest (C0) | 2026-12-07 |
| C1ob | every committed lock resolves (L) | 2026-12-07 |
| Vasan, Vtsan, Vcov | the same tests, natively (C1 and the feature lanes) | 2026-12-07 |
| Z8 | the e2e lanes against a real zenohd (interop) | 2026-12-07 |
| C1pl | the pico C library on each engine (C1pc) | 2026-12-07 |
| C1bn | the analyzer crates' lanes (C1bt, C1bw, C1bx, C1by) | 2026-12-07 |
| C0det | each Python selftest once, and what a selftest may reach read from its code (C0) | 2026-12-07 |
| C0ld | the digest's own fixtures, and the declared lanes held to the dispatch table and the jobs (C0) | 2026-12-24 |
| C0wv | each gate's selftest and check (C0, C0s); the postsubmit tier runs the lane after each landing | 2026-12-25 |

A postsubmit lane nothing on a push stands in for stays on the push: C1cs and F (sizes), C1cap
(the wz-capture tests), C1bz (doc links), C1cf (builds with the defaults off). E stays because
`release.yml` runs it on a tag push too.

That still left 42 jobs on a push, and the run of 4c466326f4 (47711311365) had 32 of them
waiting for a runner 70 minutes after it started. So the same day a push was held to six jobs,
and every other job of `ci.yml` moved to its own run, the night (a schedule at 12:13 UTC until
2026-12-08, a dispatch of `night-dispatch.yml` since), the jobs of F,
C1cap, C1bz, C1cf and E with them: `ci.yml`'s PUSH TIER. Each job below is in one tier, and
`soft_job_gate.py` fails a push that could hold more than six runners at once (PUSH_JOBS) or
whose longest chain of jobs by `timeout-minutes` passes 60 minutes (PUSH_TIME). A presubmit
lane of a nightly job still gates, in the fleet, the landing of each branch that moves it; what
the night takes is the second, hosted judgement on main.

| job | tier | why |
|---|---|---|
| `ci` | push | the workspace build and its tests (C1 and the job's other legs) and every committed lock (L): the most a red can break, for one runner |
| `validate-codegen` | push | the store's integrity and the gates that read it (A to A5, C0i, U, C0b to C0g): a red there is a broken SSOT under every later landing |
| `gate-provenance` | push | the static gates of Layer C0, this one with them |
| `feature-gates-peel-2` | push | clippy `-D warnings` over the workspace (C2), with C1bo, C1cj |
| `feature-gates-peel-4` | push | C4, C4b, C1i, peeled off `feature-gates-peel-2` at 97% of its budget, and C1bv, C1ch, moved from `ci` at 97% of its own; it waits for `nightly-verdict` and takes the runner that job leaves, so a push still holds six |
| `pico-dll-windows` | push | the x64 DLL packages of `host-peer-all` (every pico extension on) in both threading arms, built and given their regression test on Windows, and zenoh-pico's programs on them without the control; observed until two consecutive main runs read both packages green (owner, 2026-12-07: the Windows DLL's correctness comes before its size and speed); the night's package rows had stood red a week |
| `nightly-verdict` | push | prints the nights' reds on the push run |
| `capture-shard` | nightly | C1cap, which the postsubmit tier runs after each landing that moves it; the other crates' tests run in C1 (`ci`) |
| `codegen-verify` | nightly | B, B2, Bc; the generated code is built and tested with the workspace (C1) and linted (C2) |
| `session-planes`, `session-observer` | nightly | each session feature plane (C1c to C1h, C1sb, C1g); the session crates at their defaults run in C1 and C2 |
| `defaults-off` | nightly | C1cf; the builds at the defaults run in C1 and C2 |
| `pico-client-only`, `pico-i686` | nightly | C1co, S, C1nh, C1p32; the pico DLL builds on the push (`pico-dll-windows`) |
| `fuzz-regress` | nightly | Fzl, the fuzz workspace through clippy (presubmit: the fleet runs it at a landing); Fz, the replay of the seeds and reproducers; `fuzz.yml` fuzzes once a day as well |
| `footprint` (4 shards) | nightly | F, the codec footprint |
| `capability-cost` (2 shards) | nightly | C1cs, the sizes of the C ABI builds; it gave its runners to `pico-dll-windows`, which the owner puts ahead of size, so a size red is learned the next night |
| `differential-coop` | nightly | E19, zenoh on the cooperative engine against upstream's; the postsubmit tier runs it after each landing that moves it |
| `interop`, `cross-mcu`, `zephyr-mcu`, `zephyr-admin` | nightly | the cross-implementation proofs, the MCU builds and QEMU, the Zephyr images: a push builds for the host only |
| `feature-gates`, `feature-gates-peel`, `routing-adminspace`, `adminspace-lanes`, `transport-modes`, `isolated-crates`, `tokio-matrices` | nightly | each feature set, transport mode and isolated crate; the defaults run in C1 and C2 |
| `allfeat-clippy` (its count of shards derived) | nightly | C1bf, clippy at each crate's largest sets; clippy at the defaults stays on the push (C2) |
| `analyzer-crates`, `analyzer-docs` | nightly | C1bt, C1bw, C1bx, C1by, C1bz |
| `capi-c-arms` | nightly (`nightly.yml`) | C1cc, C1ce, C1st, C1sp, P, the ABI arms and the second oracle |
| `e2e-demo`, `e2e-demo-pico`, `e2e-pico-library`, `e2e-router-scale` | nightly (`nightly.yml`) | the demo-spawning e2e lanes, and the programs linked to wz's pico library; `release.yml` runs E on a tag push too, and the postsubmit tier after each landing that moves it |
| `upper-testers` | nightly (`nightly.yml`) | C1ut, the conformance suite's upper testers above every library; the postsubmit tier runs it after each landing that moves it |
| `portability` | nightly (`nightly.yml`) | the macOS and Windows build; `platform.yml` judges those hosts once a night as well |

The jobs marked `nightly.yml` run in that workflow's night rather than `ci.yml`'s. `upper-testers`
began there; the other five moved: the
step each lane job ends with, which keeps a failed lane's logs, took `ci.yml` past
`soft_job_gate.py`'s OVERSIZE ceiling, and those five were night-only with no job needing them.

The Platform workflow (`platform.yml`: Windows, macOS and the Linux rows beside them, 42 jobs)
runs once a night too, at 02:43 UTC, and on a manual dispatch; a push no longer starts it. The
same `nightly-verdict` job prints its reds on the next push run, under the lane name Platform.
One Windows question stays on the push: whether the x64 DLL of `host-peer-all`, every pico
extension on, builds in both threading arms and passes its regression test, `ci.yml`'s
`pico-dll-windows`, by the same actions as the night's
`package-windows` and `pico-upstream-windows` (`.github/actions/pico-windows-package`,
`.github/actions/pico-upstream-programs`). It took `capability-cost`'s runners the day the
push was held to six, after the night's package rows had stood red for a week with nothing on
a push asking. Each workflow's concurrency group is one per event, so a push, the night and a
manual dispatch never replace each other's waiting run.

| lane | what a push still judges of it | moved |
|---|---|---|
| Platform | the same crates' tests on Linux (C1 and the feature lanes); nothing stands in for a Windows or macOS host, whose reds are read once a day | 2026-12-07 |

Its runs that a push started ended failure on all 14 read; moving it does not repay that red,
which is attributed as debt of its own.

Lane 0 (rustfmt over every workspace, shellcheck, actionlint) runs once a night too, in
`ci.yml`'s `preflight-lints` job:

| lane | what a push still judges of it | moved |
|---|---|---|
| 0 | every `.rs` a landing adds or changes is formatted, read from the commit for main (pre-push gate 1c), as each commit's staged `.rs` is (pre-commit); a workflow file GitHub cannot read fails the push run it starts, before any job runs; each staged shell script passes `bash -n` (pre-commit) | 2026-12-07 |

Its rustfmt half took about 650 s of an 863 s step (run 47576409937) with no output, because
each workspace ran `cargo fmt --all`, which also formats every path dependency: every workspace
that path-depends on crates/ re-checked crates/ and vendor/sce, 4,939 files for one whose own
are 7. Each
workspace now checks its own members (24 s for all of them on a workstation), and a tracked
source no member holds is checked by path as before.

## 6. What the landing judge already judges, and where each check runs once

The local tier (docs/design/two-tier-verification.md, section 11) is judged before a landing
reaches main. A push run does not run it again, except where the row says so:

| check | where it runs once | on a push run |
|---|---|---|
| Cargo.toml and Cargo.lock pairing | pre-commit | not run (Layer L resolves every lock, another check) |
| rustfmt of each commit's staged `.rs` | pre-commit | not run |
| rustfmt of each `.rs` a landing adds or changes, its merge included | pre-push gate 1c, the landing judge | not run (the whole tree, lane 0, once a night) |
| identity and home paths a commit publishes | pre-commit, then pre-push 0b, 0b2, 0c on the pushed range | not run (C0i drives these gates only as fixtures) |
| confidential vocabulary | pre-push gate 0 | not run |
| `COMMIT_FORMAT.md` | commit-msg | not run |
| one writer of main, the queue's refs | pre-push 0p, 0q | not run |
| schema and tool pin | pre-commit, then pre-push gate 1 on each pushed commit | not run |
| no pending ABI record on main | pre-push gate 1b | not run (C0 runs `abi_register.py --check`, the register's consistency, which is another check) |
| SSOT, `validate-workspace` | pre-commit, then pre-push gate 2 on the landed tree | run again by Layer A (`validate-codegen`), 5 s: kept, because the mnemosyne-cli install it would save (163 s) is needed by A3, A4 and C0i in the same job |

## 7. What this does not decide

- How the account's hosted slots are shared between repositories. Once stage 5
  lands, this tree no longer needs them for its verdict.
- The server's rule that only the integrator's identity moves `main` (RFC
  0024 4.12 and 10.4). The owner sets it once the queue has been the only
  writer for a week with its load below 1; until then gate 0p is the only
  thing that keeps a second writer out.
- Where the integrator runs and with which identity (RFC 0024 13a.2 and
  13a.3). Those are bx's and the fleet's.

## 8. The lanes no run finishes (measured 2026-12-26)

A lane of `ci.yml` alone is answered by a run of that workflow or by nothing. Of its last 60
push runs on main 58 were cancelled by the next landing's and the other two had not ended, and
a push run holds the jobs of the push tier alone. The others are its night's: of its seven
nights since 2026-12-14 four were cancelled, and of the 48 jobs of the newest (51561790474,
32 hours old) 9 were cancelled. Of the lanes no fleet set asked for, twelve had no answer in that
night (B2, Bc, C1ay, C1ba, C1bb, C1bc, C1m, C1n, C1nh, C1ns, E6c, E6d), and C1nh and C1ns had none
in any of the five newest nights that ended.

**The set.** `[checks.postsubmit-rest]` judges the lanes that no other set after a landing
judges and `nightly.yml` does not run: 169 of the 221, `mutation.yml`'s one among them, and C1st,
whose night job reaches GitHub's limit before its step. They are read from `lanes.toml` and
`nightly.yml` at each turn (`postsubmit_forms.rest_of`), so a lane added tomorrow is one of
them with no list to write it in. The lanes of class S are left out, since one run is no
answer of theirs.

**A turn.** Lanes of which a unit moved since its last answer, each whole, until 8 units are
taken; between 01:00 and 07:00 in Korea 8 for each hour left. Half are of the lanes that were
answered once, those of tier `presubmit` first and then the one longest unanswered, since no
landing waits for a lane and what one broke is found here; the others are of those that waited
longest, one never judged first (of those the twelve above first, `REST_FIRST`). A unit of over
an hour (`LONG`) would hold the next turn, so `[checks.postsubmit-long]` judges it, a day after its
last answer. What moved is said by the lane's digest, and what was answered by bx's account, so
no record of its own is kept. A red waits its turn as a pass does: it is asked for at once by its name.

**The count.** The jobs of those lanes that ended lately took 15 hours of hosted machines
together, by the median of each, and some 17 with those that did not. The jobs that
`nightly.yml` runs took 63 (run 51663364264), 20 of them the legs and reduced documents another
set judges already. The fleet answers 140 units an hour of the legs, some 48 s each on a hosted
machine, which is two hosted hours an hour beside its other work. At that rate a night of six
hours takes 11 of the 17, so a round is a night and a half where the legs take no place; the
day's turns, 8 units a landing, come on top. With `nightly.yml`'s other 43 hours in the round it
would be five to six nights, which is why the lanes that run answers are not in it. A lane is longer
than a leg and pays the fixed cost of a run less often, so the rate is a floor until the first
turns are read.
