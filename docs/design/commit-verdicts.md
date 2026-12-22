# Every commit of main has a verdict of every lane

Status: reference, 2026-12-22.

Continuous integration, by its definition, judges every commit of the trunk: each commit carries a
verdict of everything the project checks. This note says how the hosted runs of this repository
reach that, what each part is, and how it sits on the workflows that were already there
(docs/design/hosted-verdict-flow.md). The cost of judging every commit is not paid by running
everything at every commit: a lane's verdict is a function of what the lane reads, so a commit that
did not move a lane's inputs inherits the verdict of the commit that did (a content-addressed cache
of verdicts, as Bazel's remote cache and Nix's store are of build outputs).

## 0. What was measured

- On 2026-12-10, 10 of the 12 push runs of `ci.yml` on main ended `cancelled`: each waited in the
  run group and a later landing replaced it. GitHub keeps one run in progress and one pending per
  concurrency group, and a newer pending run replaces the older whatever `cancel-in-progress`
  says. The commits of a replaced run had no verdict of their own.
- The lanes whose jobs a push does not start ran only in the night (`cadence = "nightly"`, 176 of
  207 lanes). A red written on one day was seen when the next night ran, and a night that did not
  run (the schedules were dropped, hosted-verdict-flow.md 2.4) left it unseen for days: the 44
  broken links Layer C1bz reported were written by commits of 2026-12-06 to 2026-12-09.
- A run that judged its range could still end `cancelled` (a job's timeout), and three workflows
  that read a finished run passed over every run that ended so.

## 1. No run of main is cut

`ci.yml`'s group never cancels a run in progress on a push or a dispatch:
`cancel-in-progress` is `${{ github.event_name == 'pull_request' }}`, true only for a pull
request, whose run judges a head its next push replaces. `workflow_cache_save_gate` (rule 4)
holds every workflow a push to main starts to `false` or to that one expression. The header of
`ci.yml` restates the 2026-10-01 decision ("latest-only" read as if a run in flight could be cut)
and keeps its old text with its grounds.

A pending run a newer landing replaces is not given a run of its own; its commits still get a
verdict three ways:

- the push run that runs next judges every commit since the push run before it (hosted-verdict-flow
  2.6, `hosted_ranges.py`), and `push-range-verdict.yml` sets that verdict on each commit of the
  range as a status;
- `commit_verdict.py` reads, for each kind of run (push, change, night) no run of which judged a
  unit at the commit, the runs of that kind nearest it (`neighbour_runs`: from the one that judged
  its range, and from the newest before; on each side, nearest first, the runs that judged a unit
  the nearer ones did not, to the first whose plan was made or four), and gives the commit that run's verdict of each unit whose fingerprint is the
  same at both commits, its own or a pass its plan reused (`inherited`, `by: range` or
  `earlier`), `moved` for the others; each commit is planned with its own lane parting, and a
  fingerprint that cannot be read leaves that unit alone unjudged;
- the change runs (section 3) judge each commit the night dispatcher reaches, lane by lane.

The fingerprint (`commit_verdict.local_prints`) is what the plan's key holds of the tree and the
job, read from the clone at each commit:

| item | read from | why it is in |
|---|---|---|
| the lane digest `D(L, t)` of the units the step runs (`lane_verdicts.units_of`: its part, the whole lane, or every part of a parted lane), joined by `joint_digest` | `lane_digest.digest` at the commit, with the hosted reader | what the lane reads of the tree |
| a job unit's tree digest (every path of `git ls-tree -r` but the ledger's) | `lane_verdicts.tree_digest` | a job with no lane step reads the whole tree |
| the job's definition with the matrix value put in | `Unit.job_def` | the commands and settings the job runs |
| the env of the step over the job's and the workflow's | `Unit.env` | what the lane reads of its environment |
| the runner label | `Unit.runs_on` | the machine class it ran on |
| the actions the job uses, as written | `Unit.uses` | the code of the steps around the lane |
| the matrix value | `Unit.matrix` | which instance of the job it is |

Not in it: the runner image and the actions' resolved commits, which the key `K` holds but a
commit does not name; both commits are judged by runs of one day's images, and the night's audit
distrusts a key a later run contradicts. A unit of an opaque lane or of a class S lane has no
fingerprint and is never inherited this way, as it is never reused by key.

A run whose plan was not made (its plan job failed) can end its jobs well with every lane step
skipped: it judged only the jobs it ran whole, so the next run on its side is read for the lane
steps. What a reading costs is the planning of both trees and the hosted API. Every unit a
neighbour judged is planned at the commit in one call, which analyses the lanes side by side; each
neighbour's commit is planned for the units it is asked, and a unit that moved between the commit
and the nearer run on a side is not asked of a farther run on that side. The fingerprints are kept
by commit, workflow and the version of the code that reads them (`commit-verdict/prints` in the
plan store), and so are the API pages that cannot change (a commit, a compare of two commits, an
artifact, a run once it completed: `commit-verdict/api`); a second reading of a commit plans
nothing and asks the API only the run listings and the commit's statuses.

A run is judged by whether it ran, not by its conclusion: `push-range-verdict.yml`,
`jobs-judged.yml` and `night-dispatch.yml` start on every finished run, and the readers pass over
only a run that ended cancelled with no job (`hosted_ranges.ran`, `lane_verdicts.replaced`). Each
of them has a group that keeps one running and one waiting, so each reads every ended run it has
not read and not only the one whose end started it (docs/design/hosted-verdict-flow.md, 2.6).

## 2. The verdict of a lane is keyed by what it read

The store is the one hosted-verdict-flow 2.7 made, extended, not a second one:

- The key of a unit (a lane step of a job instance, or a job with no lane step) is
  `K = sha256(D(L, t), the job's definition, its env, the runner image, the actions' commits, the
  run's context)` (`lane_verdicts.hosted_key`). `D(L, t)` is the lane's input digest
  (`lane_digest.py`, RFC 0001 4.2). The context is the event and the inputs, less the commit
  `sha` names (the digest stands for it) and less the inputs that only choose jobs
  (`lane_verdicts.SELECTING`, `key_context`).
- The manifest (`lane-verdicts.yml`, the Actions cache `lane-verdicts-<run>-<attempt>`) maps each
  key to `{verdict, run, commit, job, at}`, `verdict` `pass` or `fail`. Every finished run of every
  hosted workflow is recorded, one at a time and none lost (`lane_verdicts.py --record --pending`
  reads the runs the manifest has not recorded).
- A run's plan reuses a unit whose key holds a pass and runs the rest; a key that holds a red is run
  again, since a red is the one verdict that must be seen to go. A pass that follows a red at the
  same key does not replace it: the key is flaky, never reused, and its unit reads `fail` at the
  commit (docs/design/red-lifecycle.md 8). The plan keeps what it reused in
  the run's `lane-plan` artifact (`reused: {run, commit}`): the commit inherits that run's pass.
- Audits run a drawn share of reusable units anyway on a night and distrust a key whose pass a run
  then contradicts (`audited`), so a key that misses an input is found.

## 3. Cadences: push, change, nightly

A lane's `cadence` (`scripts/lib/lanes.toml`, schema `wz-lanes/7`) says which hosted run judges it
at a commit of main:

| cadence | judged by | when |
|---|---|---|
| `push` | the push run of `ci.yml` | every push to main (six runners, 60 minutes: the PUSH TIER) |
| `change` | the change run of its workflow | each commit of main the night dispatcher reaches, newest first |
| `nightly` | the night of its workflow | once a day, for a lane one run of which is longer than a change run's job may take |

A change run (`scripts/lib/nights.json`, `change`) is the night of a workflow at one commit, named
`<title> @ <sha>`, less the jobs whose `if` holds `!inputs.change` (the jobs of the nightly
lanes): "CI change" (`ci.yml` with `night` and `change`), "Nightly change", "Mutation change".
Its plan reuses every unit whose key holds a pass, so it runs what the commit moved. `change`
chooses jobs and nothing else (`lane_verdicts.check_selecting` refuses a job that reads it
outside its `if`), so a change run's pass and the night's are one key's. The audit draw is the
night's alone. `lanes_gate.py` (CADENCE) holds each lane's cadence to the jobs that run it and the
`!inputs.change` in their `if`.

The night dispatcher (`night_dispatch.py`) serves one run at a time: an asked run first (a candidate
commit's, a culprit search's), then a change run owed at the head of main (`change_owed`: no run
of the workflow judged the head as it would), then a night that is due; a night that has been due
`AGING_H` hours goes before the change runs, and every run yields to a push run in flight for at
most `AGING_H`. A change run's wait counts from the oldest landing its workflow has not judged
(`change_since`), so landings that keep coming do not start it again and it runs at the head within
`AGING_H` of that landing; the push verdicts it goes before come later for it. When landings come
faster than the change runs, the commits between are not run.
For a lane red at the newest commit a change run reached, `hosted_ranges.py --culprits --change
<title>` reads the change runs of that workflow in first-parent order, takes the span between the
newest commit that passed the lane and the oldest red one after it, keeps the commits that moved
the lane's digest, and either names the culprit (one candidate, or a bisection that has closed)
as a status `first red: <lane> (<title>)` on that commit, or asks a change run at the commit that
halves the candidates (`postsubmit.bisect_step`, the fleet's bisection). `night-dispatch.yml`
runs the search each time a change run ends, so every step narrows the span by one answer.

### The lanes that stay nightly, and why

The bound is the push run's own, 60 minutes: a change run whose job ran longer would fall behind
the landings it judges. Each lane kept has a `cadence_reason` with the hosted runs that measured it.

| lanes | job | hosted time |
|---|---|---|
| C1bp, C1cd, E2, E5z, E6, E6b, E6e to E6j, E7, E7b, E7b2, E7c, E7g, E8, E8t, E9 to E18, E13c, Epico, Ero, Ewire, Ewirez, M, Z | `ci.yml` interop | 193 and 114 min (CI nights 48318019751, 48433023537; timeout 240) |
| C1p32 | `ci.yml` pico-i686 | its 90 min timeout, twice (same runs) |
| C1cc, C1ce, C1cq, C1sp, C1st, P | `nightly.yml` capi-c-arms | GitHub's 360 min job limit (Nightly 48298372495) |
| Zpu | `nightly.yml` pico-upstream-linux | 81 min (Nightly 48298372495; timeout 150) |
| FM | `nightly.yml` formal-models | shard 2 at its 60 min timeout, twice (Nightly 48024251886, 48298372495) |

Every other lane of the night is `change` (131 lanes): the longest of their jobs measured 45 min
(transport-MODE and routing lanes at their 45 min timeouts), the mutation scopes 35 min at most
(Mutation runs of 2026-12-03 to 2026-12-08), the Miri units 51 min, the sharded Z8 suite 5 min a
shard. `platform.yml` stays a night whole (its Windows packages 110 and 88 min, its DLL programs
70 and 66 min, Platform nights with run 48121151063 among them); it runs no lane of `lanes.toml`, and its jobs are owed
by "Platform night" alone. A commit the night has not reached reads each nightly unit as unjudged,
owed by the night (section 4).

## 4. One commit's verdict, read in one call

`scripts/lib/commit_verdict.py --sha <commit>` prints one JSON line (`wz-commit-verdict/1`): every
unit of every hosted workflow as the commit defines it, each with the runs that owe it (`owed_by`:
`push` or a title of `nights.json`), its verdict (`pass`, `fail`, or `unjudged` with why), the
run that gave it, and `inherited {run, commit, job}` when that run's plan reused a pass at the same
key; the lists `lanes`, `jobs`, `reds`, `unjudged`, `culprit_of` (the first-red statuses the
bisection set on this commit) and the verdict `green`, `red` or `partial`. Exit 0 answered, 4 the
runs could not be read, 2 a usage error. `--check` holds the tree to owing every unit to some run.
`read_commit` is the same answer for a caller that imports it; the DLL pin tool (`dll_lanes.py`)
reads a commit's lanes through it. `--root DIR` names the clone read (by default the one the file is in):
the code may run from a copy anywhere, its sibling modules imported from its own directory, and
its records kept in the store of the clone it reads.

## 5. Why the reuse is sound

A verdict is reused only where the key holds every input the verdict depends on:

- `D(L, t)` covers what the lane reads, by construction (`lane_digest.py`) and by audit
  (`lane_input_closure.py`, the night's draw). A lane whose digest is the whole tree (opaque) is
  never reused and runs at every change run; shrinking the opaque list is the lane-digest work's,
  not this.
- A class S lane is a statistic and is never reused (RFC 0001 5.5).
- What the run adds beyond the tree (the runner image, the actions' commits, the job's definition,
  its env, the event and the inputs that reach a job) is in `K`; the inputs left out of `K` are the
  commit and the inputs a job may read only in its `if`, which `check_selecting` holds.
- The tier and the cadence are not in the key: they say when a lane runs, not what it judges.
- A red is never reused, nor a key that held a red and then a pass (flaky), and a pass an audit
  contradicts distrusts its key. Whether a plan kept to this is checked after every run
  (docs/design/red-lifecycle.md 7).

## 6. Relation to the workflows

| workflow | before | now |
|---|---|---|
| `ci.yml` | push run (six jobs); night with `night`; candidate with `sha` | also the change run (`night` and `change`, "CI change @ <sha>"); a pull request's run alone is cancelled by a newer one |
| `nightly.yml`, `mutation.yml` | the night | also the change run ("Nightly change", "Mutation change"); the plan audits on the night alone |
| `night-dispatch.yml` | asks, then nights | asks, then change runs at the head, then nights; the culprit search of the change runs |
| `lane-verdicts.yml` | records each run's passes | records pass and fail by key, every finished run, none lost |
| `push-range-verdict.yml` | set a push run's range, not for a cancelled run | every push run that ran, whatever its conclusion, none lost |
| `jobs-judged.yml` | name the jobs a run meant to run that judged nothing | the same, for a cancelled run that ran too, none lost |
| `platform.yml` | the Platform night | unchanged |

## 7. What is left

- `commit_verdict.py` reads at most four runs of a kind on each side of a commit, not every run:
  a unit whose inputs moved against the nearest runs is unjudged there though a farther run may
  have judged the same inputs. The manifest
  of `lane-verdicts.yml` holds every key; reading it by key needs the image and the actions' commits
  of a run, which a commit does not name.
- `soft_job_gate.py` judges a workflow's soft jobs by main's own runs and leaves out every run
  named for a commit, the change runs among them.
