# Every commit of main has a verdict of every lane

Continuous integration judges every commit of the trunk. The hosted runs of this repository do not
run at every commit: a push run waits in its concurrency group, and a newer landing replaces a run
still pending (GitHub keeps one run in progress and one pending per group; the replaced run ends
`cancelled` with no job, whatever `cancel-in-progress` says). This note says how one commit's
verdict is read all the same, through `scripts/lib/commit_verdict.py`, on the stores
docs/design/hosted-verdict-flow.md made. The cost is not paid by running every commit: a lane's
verdict is a function of what the lane reads, so a commit that did not move a lane's inputs has the
verdict of the commit that was run (a content-addressed cache of verdicts, as Bazel's remote cache
and Nix's store are of build outputs).

## 1. The verdict of a unit at a commit

A unit is a lane step of a job instance, or a job that runs no lane step (`lane_verdicts.units`).
At a commit, a unit's verdict comes from, in this order of trust:

1. a run whose head is the commit and that ran the unit: its step's or job's conclusion;
2. a run at the commit whose plan reused the unit for a pass at the same key `K` (hosted-verdict-flow
   2.7): `pass`, `inherited {run, commit, job}` naming the run that passed it; a step the plan
   skipped is read as that pass, never as `skipped`;
3. for a kind of run (a push run, a night, a change run) no run of which ran at the commit (its push
   run was replaced while it waited, or the night ran at another commit), the runs of that kind
   nearest it, its own verdicts and the passes its plan reused, unit by unit where the unit's
   inputs are the same (section 2);
4. otherwise `unjudged`, with why.

## 2. Inheritance from the nearest runs of a kind

`neighbour_runs` reads, for each kind of run the commit owes and has no run of that judged a
unit, the runs of that kind on each side of it: after it, from the one that judged the commit's
range, the oldest after it was committed whose judged commit (the commit its name gives, else its
head) holds it, found by the compare API halving the runs in time order (a commit that holds it is
followed only by ones that do), as `hosted_ranges.py` sets a push run's range; before it, from the
newest. Each side gives the runs, nearest first, that judged a unit the nearer ones did not, until
every unit the kind owes is judged, a run whose plan was made is read, or four runs. A run whose
plan was not made (its plan job failed) can end its jobs well with every lane step skipped: it
judged only the jobs it ran whole, so the next run on its side is read for the lane steps. Which is read first decides
which verdict is asked first, not what makes it the commit's: that is the fingerprint. A run's
verdict of a unit, its own or a pass its plan reused at the same key, is the commit's only when the
unit's fingerprint is the same at both commits; it is then `inherited` with `by` (`range` or
`earlier`), `range_run` and `range_head`. A unit whose fingerprint differs is `moved`: the run
judged other inputs, and the commit's verdict of it is owed by a run that reaches it. A unit the
nearer run gave its verdict is not read from the farther one, whose reading costs.

So a unit only a night owes, such as a shard of the formal models (Layer FM, `formal-models/FM/<k>`),
has at every commit the verdict of the nearest night that judged the same inputs: the shard's
fingerprint is the FM lane's digest with the shard's matrix value and env, and a shard that night's
plan reused is the pass the plan names, read through that night.

Each commit is read as a compared tree (`lane_digest.lanes`, `judged=False`): planned with its
own script's parting, so a tree whose parting this code would refuse is still read, and a lane
parted at one commit and whole at the other has other units there, so another fingerprint. A
fingerprint that cannot be read leaves that unit `fingerprint unreadable: <why>` and every other
unit as it is.

What a reading costs is the planning of both trees and the hosted API. Every unit a neighbour judged
is planned at the commit in one call, which analyses the lanes side by side; each neighbour's
commit is planned for the units it is asked. A unit that moved between the commit and the nearer
run on a side is not asked of a farther run on that side. The fingerprints are kept by commit,
workflow and the version of the code that reads them (`commit-verdict/prints` in the plan
store), and so are the API pages that cannot change (a commit, a compare of two commits, an
artifact, a run once it completed: `commit-verdict/api`); a second reading of a commit plans
nothing and asks the API only the run listings.

The fingerprint (`commit_verdict.local_prints`) is what the plan's key holds of the tree and the job,
read from the clone at each commit:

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

## 3. The answer

`commit_verdict.py --sha <commit>` prints one JSON line (`wz-commit-verdict/1`): every unit with
its verdict, conclusion, run, `inherited` and why; the runs read, each marked `range` when it was
read for its range; `lanes`, `jobs`, `reds`, `unjudged` and the verdict `green`, `red` or
`partial`. Exit 0 answered, 4 the runs could not be read, 2 a usage error. `read_commit` is the
same answer for a caller that imports the module (the package pin tool). `--root DIR` names the
clone read (by default the one the file is in): the code may run from a copy anywhere, its sibling
modules imported from its own directory, and its records kept in the store of the clone it reads.

## 4. Why the inheritance is sound

- `D(L, t)` covers what the lane reads, by construction (`lane_digest.py`) and by audit
  (`lane_input_closure.py`). A lane whose digest is the whole tree (opaque) has no fingerprint.
- A class S lane is a statistic and is never inherited.
- What a job adds beyond the tree is in the fingerprint; what a run adds beyond the job (image,
  actions' commits) is the same for runs of one day and is audited by key.
- A red is inherited as a red: a range run's failure of an unmoved unit is the commit's failure.
