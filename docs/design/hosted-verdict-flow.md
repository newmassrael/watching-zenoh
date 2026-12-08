# The hosted verdict of main: what holds it, and three changes

Status: design, 2026-12-08, on `origin/main` `d345eaa3e5`, branch `ciflow-1208`. Every figure
below was read with the Actions API between 07:38Z and 07:52Z that day; nothing here was built.

## 1. Measured

- **The runs that were cancelled ran nothing.** 593 runs of `ci.yml` were created on `main` from
  2026-12-04 to the time of reading. 531 ended `cancelled`, and each one read had no job
  (`total_count` 0: 48011310094, 48002035286, 47995753416, 47993968714): a run that waited pending
  in its group and was replaced by the next landing's (one running and one pending per group, a
  rule of GitHub's; `cancel-in-progress` is `false` in every workflow a push starts). The 59 that
  started (56 pushes, 3 scheduled) all ran to their end, and every one ended `failure`. No run in
  flight was cut. A commit of `main` is not green because each run that judged one found a red.
- **The verdict run was held open after its verdict.** Run 47990191600 (663de46851) was created at
  04:55:10Z; its jobs waited 73 to 121 minutes for a runner and the last verdict job ended at
  07:00:38Z. Its `evict-superseded` job, which needs every saving job, then waited for a runner of
  its own until 07:45:11Z and ran for 4 s. For those 44.5 minutes the group held every later
  landing pending, and the run that would have judged the newest landing did not start.
- **The runners are the account's, and another repository holds most of them.** At 07:41Z the
  account's other repository had nine runs in progress holding at least 15 of the 20 concurrent
  jobs, and 17 more runs queued. This tree's push run is six jobs, and its jobs waited over an hour.
- **The Platform run started.** 47994178989 (a manual dispatch, 88c2ab6ef5) had 17 of its 21 jobs
  started from 05:25:45Z; at 07:51Z four Windows package jobs still waited for a runner. A run's
  status reads `queued` while any of its jobs waits; it is the only run of its group
  (`workflow_dispatch`), so no group holds it. What delays it is the pool above.
- **A schedule here is a best effort.** The stalled-run watch (`*/15 * * * *`) was given 3 runs in
  the 24 hours before 2026-12-08 05:00Z, of 96. The record run of `main` (`47 */3 * * *`) was
  given 2 since it was added on 2026-12-07 (14:14Z, 04:38Z). GitHub delays and drops scheduled
  events under load (docs.github.com, "Events that trigger workflows", `schedule`).
- **The watch stopped at the first run it could not cancel.** Its last run (47989727155) failed:
  `gh run cancel 47900405510` exited 1 for a CI run queued with no job since 2026-12-07 19:24:35Z,
  and the script raised there, so no later run was looked at.
- **The landing judge compiled nothing.** bea2eb31a3 gave the closure `QueryableSink::shared` takes
  a third argument, the queryable's id. wz-capi-pico's admin space (feature `admin-space`, on in
  both release profiles, `host-peer-ext-admin` and `host-peer-ext-admin-st`) kept the
  two-argument closure. The author checked the crates it touched; the queue's judge (the pre-push
  hook) runs publication, pin and SSOT gates and no compiler; Layer C1pw, which compiles the release
  profiles' library, runs once a night. `main` held a compile error of the shipped library until
  84c336916d, landed in dda08e6d88.

## 2. The changes

### 2.1 A verdict run ends with its verdicts

A job that only keeps house does not belong to the run whose end the group waits for. The
eviction of superseded cache generations leaves `ci.yml`, `nightly.yml` and `platform.yml`;
`cache-prune.yml`, which `workflow_run` `completed` of each of the three already starts, applies
the same superseded pass right after the run (`cache_prune.py`, pass 3). `evict-superseded` needs
every saving job, so it could start only when the run's verdicts were in: it deleted nothing earlier
than `cache-prune.yml` does, and it cost the group a wait for one more runner. The savers' series
step (`cache_prune.py --saver-spec`, read only by that job) goes with it.

`workflow_cache_budget_gate.py` rule 8 holds the new place: each of the three workflows is named in
`cache-prune.yml`'s `workflow_run`, and none of them carries an eviction job.

### 2.2 The stalled-run watch goes on, and does not wait for its schedule

A run that the ordinary cancel refuses is force-cancelled (`POST .../actions/runs/{id}/force-cancel`,
GitHub's documented way for a run stuck in a state the cancel does not take); a run neither takes is
named, the watch goes on to the next run, and it exits 1 naming each one. The watch is also started
by `workflow_run` `requested` of CI, Nightly and Platform on `main`: a stall holds a group only
while a later run of it waits, and a later run being requested is that moment, an event GitHub does
not drop the way it drops a schedule. The schedule stays as the net.

### 2.3 The shipped library compiles before it lands, as a presubmit lane

Lane C1pw (`pico_windows_package.py --type-check-release`: each release profile's library, its
debug and its release build, `cargo check` for x64 Windows) is the one check that compiles the
release profiles, and it is postsubmit, nightly, because it was never measured
(`scripts/lib/lanes.toml`). A landing that breaks only the release profile therefore reaches
`main` (bea2eb31a3, paid by 84c336916d). The check belongs in the presubmit tier
(`docs/design/two-tier-verification.md`, section 4), which runs a lane on a branch before it
lands, only when the branch moves the lane's digest, and keeps the pass as a receipt. It does not
belong in the integrator's pre-push hook:

- The integrator's clone does not share the submitter's receipt store (two-tier section 10), so a
  hook row would run again what the branch's presubmit run already judged, and a red found there
  returns an item after it waited its turn in the queue.
- The queue lands one item at a time (`[land] window_max = 1`), so what a hook row costs every
  later item waits for. Each `bx` call costs 40 s to 300 s before cargo starts (2026-12-04); at
  08:30Z on 2026-12-08 every fleet host had no free core, the integrator's host 1 GB of its 5 GB
  free with a run of this repository waiting there for 2 GB. The landing's five minutes
  (2026-12-05) is spent by the call's own cost under load before one check runs.

What moves it, in order:

1. A postsubmit run of C1pw on `main` records its time (`unit_times.py`): presubmit is earned by
   a measurement (rule 3).
2. At most 300 s: its entry declares `tier = "presubmit"`. Over: it is parted by profile, each
   part a unit of its own, and each part is measured again.
3. Its interpreter is the pinned kconfiglib bx's tool store provides (`[tools.kconfiglib]`, the
   copy the landing's `abi-file` action already uses), so its reason line goes with the move.

The landing then pays nothing for it, and a branch that moves nothing the library reads pays
nothing either.

## 3. What this leaves

- **The pool.** Every hosted verdict of this tree waits on the account's twenty jobs, most of which
  the other repository holds; the lever is in that repository (latest-only groups and a push tier
  of its own), and this tree can only ask for it.
- **The record run.** It is a schedule, so a best effort, and when it is given a run it takes the
  same six runners as a push run, on nearly the same commit. With 2.1 the push group's run ends at
  its verdict and the newest landing's run starts then. Whether the record run stays is the owner's
  (2026-12-07).
- **One run per landing.** At the landing rate measured in `docs/verdicts-in-the-fleet.md` (Hosted
  runs on main) a group per commit needs more runners than the pool has; the group judges the
  newest landing each time its run ends, and that run answers for every landing it contains.
- **The reds.** Each graded run's reds are content, paid by the lane that owns each.
