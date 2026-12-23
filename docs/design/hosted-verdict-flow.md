# The hosted verdict of main

Status: in progress, 2026-12-14.

What holds the hosted verdict of `main` and the changes to it; the workflows and
`scripts/lib/lane_verdicts.py`, `night_dispatch.py` and `hosted_ranges.py` own the behaviour.
The figures of section 1 were read with the Actions API on 2026-12-08, 07:38Z to 07:52Z.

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
  both full-capability profiles, `host-peer-ext-admin` and `host-peer-ext-admin-st`) kept the
  two-argument closure. The author checked the crates it touched; the queue's judge (the pre-push
  hook) runs publication, pin and SSOT gates and no compiler; Layer C1pw, which compiles those
  profiles' library, runs once a night. `main` held a compile error of that library until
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

A run that the ordinary cancel refuses is one GitHub's `force-cancel` is documented for
(`POST .../actions/runs/{id}/force-cancel`). Until the owner decides it (2026-12-08), the watch only
prints a line proposing it and asks for it with `--force-cancel`, which the workflow does not pass;
a run not taken is named, the watch goes on to the next run, and it exits 1 naming each one. A
stall is aged from the run's last change of state (`updated_at`), and the watch also fails on a job
of a CI push run that has been ready past a bound with no runner (section 4; the bounds and their
measurements are in `scripts/lib/stalled_run_watch.py`). The watch is also started
by `workflow_run` `requested` of CI, Nightly and Platform on `main`: a stall holds a group only
while a later run of it waits, and a later run being requested is that moment, an event GitHub does
not drop the way it drops a schedule. The schedule stays as the net.

### 2.3 The full-capability library compiles before it lands, as a presubmit lane

Lane C1pw (`pico_windows_package.py --type-check-release`: each full-capability profile's library, its
debug and its release build, `cargo check` for x64 and x86 Windows) is the one check that compiles the
full-capability profiles, and it is postsubmit, nightly, because it was never measured
(`scripts/lib/lanes.toml`). A landing that breaks only a full-capability profile therefore reaches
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
3. The machine it is placed on can make the venv its provisioner installs the pinned kconfiglib
   into (`python3-venv`). Its unit did not ask for it: the planner's hand list named the package
   for E, C1st, C1p32 and Qz, and seven lanes that run the provisioner (C1pc, C1pw, C1pd, C1cs,
   C1tw, C1pl, C1nh) asked nothing, so a machine without it took their units and failed them
   before they built. The planner now reads the need off the lane's function
   (`runci_plan.py`, `KCONFIG_PROVISIONER`), for every lane that provisions, in the same edit
   that starts provisioning, and the unit asks the tool, not the package: `tools =
   ["kconfiglib"]`. The package is what building that tool takes, so its entry's `packages`
   carries it, and a machine that holds the tool ran the same provisioner and can make the venv.
   Asking the machine for the package itself made C1cs, C1tw and C1nh, class D, ask for something
   their key does not hold (`lanes_gate.py` FIELD); a store tool is keyed by its version and
   install inputs, so asking it leaves them class D.

   The tool store's copy is not what the lane runs. Its entry is keyed by its install inputs, the provisioner among them, so
   teaching the provisioner to reuse it would make every machine's entry stale and leave the
   landing's action no machine until each is provisioned again; and the lane's verdict is the
   same either way, since the key holds the pin and its hashes (`scripts/requirements-kconfig.txt`
   and the provisioner are among the files its analysis reads). The lane's `reason` stays: the
   installed copy is the machine's.

The landing then pays nothing for it, and a branch that moves nothing the library reads pays
nothing either.

### 2.4 The night is started by main's runs, not by a schedule

Measured 2026-12-08 09:00Z over the runs on `main` since 2026-12-04 00:00Z (4.4 days):

| stream | asked | given |
|---|---|---|
| `nightly.yml`, `13 0 * * *` | 5 | 1 (47775651872, 2026-12-07 07:54Z, 7 h 41 min late) |
| `ci.yml`'s night, `13 12 * * *` | 4 | 1 (47966963280, 2026-12-08 01:58Z, 13 h 45 min late) |
| `platform.yml`, `43 2 * * *` | 4 | 1 (47816658022, 2026-12-07 12:06Z) |
| `ci.yml`'s record run, `47 */3 * * *`, since 2026-12-07 14:14Z | 6 | 2 |
| `stalled-run-watch.yml`, `*/15 * * * *` | about 420 | 12 |
| `cache-prune.yml`, twice a day | 9 | 8 |

A night that is not given leaves every nightly lane's red unjudged for another day, and nothing
says so. The given fraction is not a rate to plan by: it ran from 3 % to 89 % in the same days.

The night is started by an event GitHub does not drop: a run of `ci.yml` on `main` that ended
(`workflow_run` `completed`), the moment `main` has moved. A small workflow,
`night-dispatch.yml`, asks `scripts/lib/night_dispatch.py` whether the night is due and
dispatches `nightly.yml` on `main` when it is (`workflow_dispatch`, which a run's
`GITHUB_TOKEN` may start: docs.github.com, "Triggering a workflow from a workflow"). The night is
due when all three hold:

1. no run of `nightly.yml` on `main` is in flight (queued, waiting, pending or in progress), so a
   dispatch never queues a second night behind the first;
2. the newest night that ran (a run with a job; a pending run replaced with none ran nothing) did
   not judge the commit `main` is at now: a night of the same tree says nothing new;
3. that night was created at least 24 hours ago, the period the schedule asked for.

The rule reads the runs, not the event that made them, so a manual dispatch counts as a night as a
scheduled one does. `nightly.yml` loses its schedule: with two starters a night could run twice
in a day, and the rule is the one place that says when it runs. A day with no landing runs no
night, which judges nothing new; a run of `ci.yml` that ended cancelled does not start the
dispatcher's job (its `if`), so it takes a runner for under a minute about 13 times a day (59
runs of `ci.yml` on `main` started in the 4.4 days above), not on each of the 531 replaced ones.

The dispatcher also has an hourly schedule, as the net, not the trigger: a landing whose `ci.yml`
run ended while a night was in flight, or under a day after one, is asked about by no later event
when no landing follows it. A schedule given one hour in thirty still starts that night within a
day and a half; one that is not given costs nothing, and the next landing asks again.

Two readers read the night by its event and would miss a dispatched one: `ci.yml`'s
`nightly-verdict` job (`event=schedule`) and `soft_job_gate.py --hosted` (`MAIN_EVENTS`). Every
run of `nightly.yml` is a whole night (its dispatch takes no input), so the job reads its runs by
no event; the gate reads the dispatched runs of every workflow whose dispatch takes no input
(`main_events`), and a dispatch that takes inputs, which may narrow its run, stays unread.

**Cost against the pool.** The account has 20 concurrent hosted jobs, 28,800 job-minutes a day.
The other repository held at least 15 of them at 07:41Z and 10, with 5 more runs queued, at 09:00Z;
what is left to this tree is about 5 runners, 7,200 job-minutes a day. Measured runs:

| run | jobs | job-minutes | wall, from creation |
|---|---|---|---|
| `nightly.yml` 47775651872 | 49 | 860 | 417 min |
| `ci.yml` night 47966963280 | 46 | 374 | 245 min |
| `platform.yml` 47816658022 | 24 | 160 | 128 min |
| `ci.yml` record run 47988135513 / 47839459083 | 36 (6 run) | 69 / 90 | 114 / 72 min |
| `ci.yml` push run 47990191600 | 36 (6 run) | 70 | 170 min |

One night of `nightly.yml` a day is 860 job-minutes, 12 % of the 7,200 left, and at 5 runners it
takes at least 172 minutes of wall time. The dispatcher moves no cost: it runs the night the
schedule asked for, once a day at most, and only when `main` moved.

**`ci.yml`'s night** moved the same way, as a second step. Its dispatch takes one input,
`night`; a job's `if` names its run in the words `lanes_gate.py` holds (`PUSH_RUN`
`(github.event_name != 'workflow_dispatch' || !inputs.night)`, `NIGHTLY_RUN`
`(github.event_name == 'workflow_dispatch' && inputs.night)`), and `soft_job_gate.py` and its
port count a push's jobs by the same words. The night is named "CI night" (`run-name`), which is
how the dispatcher and `nightly-verdict` tell it from a push run, and the concurrency group is
keyed by `night` too, so a manual dispatch of the push run's jobs does not replace a waiting
night. A schedule beside the push is now a CADENCE finding: its run would be neither.

**One night at a time.** The two schedules sat twelve hours apart so that the nights of a day
queued for the pool one after the other. The dispatcher keeps that by rule, not by clock: while
a night of any workflow is in flight it dispatches none, and of the nights due the one whose last
night is oldest goes first (`night_dispatch.py`, `choose`).

**`platform.yml`'s night** moved as a third step. Its dispatch takes inputs that narrow a run
(`host`, `only`); a run over both hosts and every target is the night, named "Platform night",
and the concurrency group is keyed by that too. The trigger-paths gate held that the workflow
kept its schedule; its reason is that the lane judges every change to a crate it builds, which a
push path list over the lane's dependency closure did until 2026-12-07 and a run over the whole
tree does once a night. A schedule promised that night and gave it 1 time of 4, so the gate now
holds the workflow to a whole night of the dispatcher's table instead.

**The table.** Which workflows have nights, the inputs that dispatch each and the name it is read
by are data, `scripts/lib/nights.json`, read by the dispatcher and by the trigger-paths gate.
`night_dispatch.py --check` holds each workflow to it: the workflow takes the dispatch with the
inputs named, its `run-name` names the night, and no schedule starts it beside the dispatcher.


### 2.5 A candidate commit is judged on its commit, with no ref

A candidate is one commit of the core, which another repository may pin; it carries no
branch or tag of its own here. Every hosted run a candidate owes (the push run's jobs of `ci.yml`,
each night of `scripts/lib/nights.json`, so `ci.yml`'s night, `nightly.yml` and `platform.yml`
over both hosts) has to run on that commit, and its verdict has to be read back by the commit.

- **Run.** `ci.yml`, `nightly.yml` and `platform.yml` take a dispatch input `sha`. They are
  dispatched on `main`, so the workflow files are `main`'s, and every job checks out
  `${{ inputs.sha }}`; empty, the checkout takes the dispatched ref's head as before.
- **Name.** A dispatched run's `head_sha` is the branch's head, never the input, so the name is
  what ties a run to its commit: `<title> @ <sha>`, the title the table gives the run
  ("CI", "CI night", "Nightly", "Platform night"). `nightly.yml` names its own nights "Nightly"
  now, so that no reader of the branch's nights takes a candidate's run for one.
- **Groups.** The concurrency group of each carries `inputs.sha`: a candidate's run and the
  branch's own never replace each other while they wait.
- **Caches.** A candidate's run saves no cache (`!inputs.sha` in every save condition): it runs
  on `main`'s ref, and an entry it wrote would be restored by `main`'s runs.
- **Dispatch and verdict.** `night_dispatch.py --sha <commit> --apply` asks the dispatcher for every
  run of the candidate, served one at a time before the nights (2.6, decision 6), and prints the
  ask's run id; `night_dispatch.py --verdict <commit>` reads the
  newest run of each name and prints one JSON line, the candidate's verdict (red when any run
  ended other than in success, naming its red jobs; missing or pending while a run is not made
  or not done; green otherwise) and each run's, with exit 0, 1 or 3 by that verdict.
- **Held.** `night_dispatch.py --check` holds each workflow to it: the `sha` input, a `run-name`
  of the `@` form, a checkout of this repository with that `ref` in every job, and no save a
  candidate's run would make. `soft_job_gate.py` drops a candidate's run from `main`'s runs.

`mutation.yml` (Layer Cmut) is a night of the table too, named "Mutation", dispatched as the
others are and owed by a candidate as they are; its schedule (`41 4 * * *`) went with the move.


### 2.6 A push run judges a range of commits

Measured 2026-12-08 14:00Z over `ci.yml`'s runs on `main`:

| | |
|---|---|
| landings (first-parent commits of `main`) | 247 on 2026-12-07, 157 on 2026-12-08 to 14:00Z |
| push runs made on 2026-12-08 | 100: 84 ended `cancelled` with no job, 10 ran, 6 in flight or waiting |
| runs that ran | all 10 ended `failure`, 5 of their 6 jobs red each time |
| last green push run | 43677168173 on d43d73683, 2026-11-15 |
| a run that ran, end to end | 40 to 170 min; its jobs ran 4 to 16 min each and waited 5 to 54 min for a runner |

A `cancelled` run with no job is not a lost verdict. The group (`cancel-in-progress: false`)
keeps one run in flight and one waiting, and a push replaces the waiting one: greedy batching with
one run in flight, the policy a post-submit builder of a busy repository uses (a build's
"blamelist" in buildbot, `GREEDY_BATCHING` in the LUCI scheduler). Each run that ran judged every
commit since the run before it that ran. What is missing is that nothing says so: a list of 84
`cancelled` runs reads as no verdict, and a red is not narrowed to the commits that could have
caused it. Ranges do not make `main` green; they make the first red range of a lane findable.

Decided (coordinator, 2026-12-08, on the owner's rule of 2026-12-07: the long-term, textbook
structure, cost not a reason to defer):

1. **The range is derived, and its verdict is published on each commit.** A push run that ran
   judges `(H', H]`: `H` its head, `H'` the head of the push run on `main` before it that ran (a
   run that ended `cancelled` with no job was replaced waiting, the rule
   `night_dispatch.newest_ran` reads). The replaced commits are the first-parent commits of that
   range. No list of them is kept beside git and the run list; but a replaced commit read alone
   showed only its `cancelled` run, and a verdict it inherits must be in the record a reader of
   that commit reads (coordinator, 2026-12-09). So when the run ends, `push-range-verdict.yml`
   sets its verdict on every commit of the range as a commit status of one context
   (`hosted_ranges.py --publish-pending`): the head's as its own run's, every other's naming the
   run and the head that judged it in its place. The statuses are written from the derivation when the
   run ends and say which run they come from; a reader that doubts one derives the range again.
2. **The push trigger and the group stay.** The group already is greedy batching one deep. A
   dispatcher of push runs, as the nights have, would rebuild that and lose the status a push run
   sets on its commit. A replaced run costs a run record and a run of each `workflow_run`
   listener. Accepted at first, that cost was found to hold the push tier's own runners back: on
   2026-12-11, 37 of the 42 push runs of six hours were replaced, their listeners held a runner
   for 12,800 s in all and 25 of them were queued for one at once. So each listener of the run
   ends has a group, one running and one waiting, and reads every run that ended and that it has
   not read (`lane_verdicts.ReadRuns`, kept in an Actions cache entry of the workflow); a job
   that reads what a run judged starts only when a run that ran a job has ended; and none of them
   fetches what it does not read: 84 in 100 of those seconds were two jobs that each fetched
   main's whole history, 200 to 240 s, for a reading of seconds (1.1 GB, of which the commits and
   trees are 31 MB).
3. **Every run that starts ends; no forced full run by count.** No started run is cancelled (the
   group never cancels in flight, the stall watch only a run that never got a job), so each
   commit of `main` is in exactly one range once the run after it ends.
4. **A reader names the ranges**, `scripts/lib/hosted_ranges.py`: for each push run of `main` that
   ran, its range (count, first and last commit) and each unit's verdict, a lane read from its
   step (`run-ci.sh --layer <lane>`) and a job with no lane step as `job:<name>`; `--json` for
   a reader that hands a range's red units on. `ci.yml`'s `nightly-verdict` job prints the run's
   own range in its summary.
5. **A red is searched for its culprit, as TAP does.** For a unit red in the newest run that judged
   it, the span is `(G, F]`: `G` the newest push run that passed it, `F` the oldest red one
   after `G`. The digest narrows it first: only a commit that moves the unit's digest
   (`lane_digest.py`, read with `F`'s declaration, kept where the fleet's search keeps them) can
   have made it red; a `job:` unit has none, so every commit is a candidate. One candidate is the
   culprit, named with nothing run. Several are bisected by running them: the next commit is asked
   of the night dispatcher as a run of the push jobs at that commit ("CI @ <c>", decision 6), and
   each later call reads what the runs at each candidate said; the search is a function of the runs
   (`hosted_ranges.py --culprits [--apply]`). A named culprit becomes its repay item: the round's
   files the fleet's search writes (`postsubmit.keep_repay`, `postsubmit/repay/<unit>/<F>/` of the
   receipt store) with the Change-Id of the item that landed it, and the `scripts/land.sh` line
   that files them beside the fix.

   **Flaky quarantine.** Two observations of a unit at one commit that disagree (two attempts of a
   run, or a push run and an asked run of its head) make it flaky there. A flaky observation is
   never read as a pass or a fail; the search stops at it and names it. The unit then goes on the
   quarantine list (`deploy/quarantine.json`, `quarantine_gate.py`): an entry citing the flake,
   with the debt that owns its fix as its own repay item and an expiry. A unit the list holds at a
   run's head is left out of that run's red units and printed with its entry, and no culprit is
   searched for it.
6. **A candidate commit is judged by the whole postsubmit set on its fixed commit, ahead of the
   nights.** Its runs are asked of the dispatcher (`night_dispatch.py --sha <c> --apply`), not
   dispatched at once: an ask is a run of `night-dispatch.yml` named `Ask <runs> @ <sha>`, the
   whole record of it. The dispatcher serves asked runs one at a time with the nights and before
   them, oldest ask first, and runs when any run of the table ends. A culprit search's runs are
   asks too. The push keeps its six runners; the queue holds the rest.
7. **A lane's verdict is cached by the digest of what it read** (Bazel's action cache): a lane that
   passed at a digest on hosted runners is not run again at that digest there, keyed by the digest
   with the runner image (`ImageOS`, `ImageVersion`) in it. D and E lanes, never S; a red is
   never cached; only hosted's own passes count, so hosted stays the second, independent judge.
   Its correctness condition is a complete input declaration, so:
   - a lane whose record is opaque (`lane_digest.py`: it reads its whole tree) is never cached;
   - a declaration is held complete by running the lane in a sandbox that holds only its declared
     inputs, where reading any other file fails the lane;
   - only a lane that passes there is cached.

   No lane runs in such a sandbox today, so **no lane meets the condition yet**. The sandbox
   comes first. It is a bind-mount view of the record's `inputs` (`bwrap --ro-bind`, which the
   fleet already provisions for the raw-link tests). Each lane joins the cache when it passes
   there, and a lane that fails there stays uncached with the undeclared read named in this note.

**Cost.** The push costs what one run in flight costs, whatever the landing rate: about 10 to 20
runs a day at six jobs of 4 to 16 minutes, under 2,000 runner-minutes; a replaced run costs nothing.
A culprit search costs one push-jobs run per bisection step, log2 of the candidates the digest left;
a candidate commit its five runs; both are queued, not added to the push's six. Cost is not a
reason to defer any of these.

**Order.** 1 to 5 and 6 in code now: `hosted_ranges.py`, the ask queue of `night_dispatch.py`.
Then 7: the sandbox, the lanes that pass in it, the cache.

**Each lane its own verdict.** A job's prerequisites (checkout, toolchains, caches) end at its
`ready` step; every step from its first lane to its last runs on that step alone
(`!cancelled() && steps.ready.outcome == 'success'`), so a lane runs whatever an earlier lane
found and the job's conclusion is the sum of its lanes'. A failed prerequisite runs no lane, and a
step of the job says so: no verdict, never a pass or a fail. `lanes_gate.py` (MASK) holds every
job of the hosted workflows to it; the search still reports a candidate a run judged nothing of as
`masked`, which now means a failed prerequisite.

**What these do not do yet.**
- A quarantined lane's step still fails its hosted job. The readers leave it out of the verdict;
  the job's own conclusion follows when a lane step reads the list.

### 2.7 A hosted run runs only the lanes whose digest moved

The owner decided on 2026-12-09 that this tree uses neither a paid runner group nor a self-hosted
runner (4.2 stays a recommendation no one will take up). The coordinator decided the rest the same
day: the root of the pool's wait is that a hosted run runs every lane whatever moved. A night ran
its 38 jobs each time and a push run its six, while a landing moves a few lanes. A lane whose digest
did not move since a hosted run passed it is not run again; its verdict is that run's, said so.

For hosted reuse, the sandbox condition of 2.6, item 7, is replaced by the audit below. The
coordinator made this decision under the owner's delegation of 2026-12-05 (the coordinator
decides). It is not the owner's decision. Its grounds:

- a hosted runner already isolates each job in a fresh VM, so nothing one job leaves on a machine
  reaches the next;
- the runner image's version is in the key;
- an opaque lane (one whose record reads its whole tree) and an S lane are never reused;
- a declaration that leaves out an input shows up as an audit red, naming the lane.

Item 7's other rules stay: an opaque lane is never reused, an S lane never, a red never.

**The key.** A lane step's verdict is keyed by K = SHA-256 of a canonical JSON of:

- `D(L, t)`, `lane_digest.digest` at the run's head for the step's unit (`<lane>` or
  `<lane>:<part>`): its spec (its `lanes.toml` entry, the planner's unit, the env and the
  provisioning the hosted job gives it, the dispatch script's definitions it runs), its inputs (every
  tracked file, gitlink and lock entry it reads) and its env (the toolchain pin, the `[tools.*]`
  tables of `bx.toml`, the oracle pins);
- what the digest does not hold and a hosted verdict depends on (the hosted part, `H`): the runner
  label and the image it ran on (its series and version, the `Image` group at the top of the job's
  log); the job's whole definition with its matrix value put in (a shard is its own key), the
  workflow's `env` and `defaults`, and the step's own `env`; the run's event and its dispatch
  inputs but the commit one names; and each `uses:` of the job resolved to the commit its tag names
  when the plan is made (a moved tag of an action is a new key; a local action is its directory's
  tree and the actions it uses). An E lane's machine identity is the runner image's, since a hosted
  runner has none of its own to keep.

A job that runs no lane step (Platform's jobs, nightly.yml's `portability`, ci.yml's `pico-dll-windows`) is a
unit of its own, one per matrix value, whose verdict is its job's conclusion and whose
`D` is every tracked path of the tree but the ledger (`docs/.atomic/`, `docs/rounds/`, which no
build or test reads): it runs again whenever anything else moved, and never on a pass of another
tree. A label other than the plan's own (`windows-latest`, `macos-latest`) is keyed by the image
its jobs last ran on, which the record keeps from each run's job logs; a label no run has named yet
has no key.

The toolchain is an exact channel (`rust-toolchain.toml`, `1.97.0`), so its pin's blob names the
compiler; the zenohd, zenoh-c and zenoh-pico oracles are named by their pins in `D`. What neither
names (a package a lane installs from the network at no pinned version) is a lane's own defect: its
inputs are incomplete, which the audit finds.

**The store.** One rolling manifest in the Actions cache, `lane-verdicts-<run id>-<attempt>`: a JSON
map from K to the verdict a run gave the unit there (`verdict` `pass` or `fail`, `lane`, `unit`,
`job`, `run`, `attempt`, `commit`, `at`), and the runs it has recorded. A
publisher restores the newest manifest (the prefix `lane-verdicts-`), adds the passes of the run that
ended and saves it under the run's key; entries older than `KEEP_DAYS` leave it. Only runs of `main`
save (push runs, nights and candidates, all on the ref `main`): a cache saved on a pull request's ref
is not readable by `main`'s runs, so a fork cannot write a pass `main` reads. Two publishers that
restore the same manifest lose one's additions to the other's save, which costs a run of those lanes
again and never a false pass. A class in `.github/cache-classes.json` declares it.

Why the cache and not another store: a commit status cannot be found by its key; an artifact
expires and is found only by listing a run's; a ref of the repository written by a workflow puts a
writing token on `main`'s runs. The cache is keyed, scoped by ref, and written by the run itself.

**The plan.** Each run of CI, Nightly, Mutation and Platform starts with a `plan` job
(`scripts/lib/lane_verdicts.py --plan --workflow <file>`) that every other job needs: for each unit
of the run's jobs it computes K, and a K the newest manifest holds is reused. Its outputs are the
jobs to run, the lane steps reused and the matrices it writes: a job none of whose units runs is
skipped and takes no runner; a lane step reused is skipped by its `if`; a job another running job
needs, or one with a static matrix, runs whole (its outputs and its instances are one); Mutation's
matrix is the scopes the plan does not reuse. The plan writes its reading as the run's `lane-plan`
artifact (each unit's K and, when reused, the run and commit it reuses), puts the reused units and
their runs in the step summary, and sets one commit status on the head (context `lane reuse
(<workflow>)`). A plan that cannot compute or read reuses nothing and names every job: a failure of
the plan is a run of everything, never a skip. That holds where the planner cannot start too (an
argument it refuses, an import, its syntax): on 2026-12-09 CI's plan at bc02d638f3 exited 2 on an
argument its tree's planner did not know, the plan job failed and its 31 jobs were skipped, so the
commit got no verdict. So the plan step reads the planner's exit rather than failing the job (an
error annotation and a summary line say it), and each output of the plan job falls back when the
step wrote none: `jobs` to every job of the workflow, `reuse` to none, `matrices` to every row
of each dynamic matrix (Mutation's scopes, which `--check` holds to the table's; section 2.9). The planner the plan job runs is its
workflow's own revision (`github.workflow_sha`), not the commit the run judges: it fetches that
commit and plans it by `--rev "$WZ_JUDGED_SHA"` (a dispatch's `sha`, else the run's own). On
2026-12-09 Nightly (run 48257677096) and Platform (run 48267323899), dispatched at a commit older
than their workflow file, checked that commit out; its planner refused the file's call (exit 2),
the plan job failed and 21 jobs were skipped. Mutation (run 48283960434) fell back to every job,
but its dynamic matrix had no row and the run ended with one job. A table key and a plan of the
judged commit are the workflow's planner's, so they agree with each other whatever the judged
commit is. `lane_verdicts.py --check` (`check_plan_job`) holds each plan job to that shape, and
`night_dispatch.py` lets that one checkout be the workflow's revision. `lane_verdicts.py --check` holds every
job to the plan's guard and every lane step to its own, each output to its fallback, and every
call a workflow makes to the planner to the planner's own parser (`parse_call`), at each choice
of an expression in it. One job does not wait for the plan: ci.yml's
`nightly-verdict` (bookkeeping). One push job waits for it besides the plan, for the runner it
leaves and nothing it makes: `feature-gates-peel-4` (`AFTER_ONLY`). The plan keys only the units of the jobs its run's event runs (a
night's jobs on a dispatched night, the push's on every other run) and analyses only their lanes;
it prints its seconds by phase, and `--profile` its costliest calls. It stands in front of every
push job, so its 8 minutes and `pico-dll-windows`'s 52 (the longest of its measured runs, with
room) hold the push's 60.

**The record.** `lane-verdicts.yml`, when a run of those workflows on `main` ends, reads every
finished run of the last days that the manifest has not recorded (`--record --pending`), so a
record that waited in the group and was replaced loses no run: of each, the `lane-plan` artifact
and the jobs. A unit that ran and judged enters the manifest under the K of the image its own job
ran on, with its verdict; a unit that ran and judged nothing (cancelled, skipped) leaves it. `hosted_ranges.py` reads the
same artifact: a step or a job the plan skipped for a reused pass is that pass, named with the run
and the commit it is from, never `masked`.

**The tests.** A second job of `lane-verdicts.yml` reads the same runs for the names their layers
printed (`scripts/lib/test_sets.py --gather`) and keeps what main's records of `deploy/test-sets` lack
as the artifact `test-records`. The next landing with a round carries it (`scripts/land.sh`,
`--carry`), and the queue files it. A recorded test a layer that passed lists no more is carried by
no landing: it fails that job and sets the status `tests kept (<workflow>)` on the commit the run
judged, which `nightly-verdict` names among the night's reds.

**Red is never reused.** A red (failed, timed out) enters the manifest as the verdict at its key,
which says what that key was judged and is never reused: the plan runs the unit again at its next
run whatever its digest, and names the run whose red it is. A skipped or cancelled unit enters
nothing and takes out what its key held.

**The audit.** A key that leaves out an input the lane reads turns a red into a reused pass. Each
night runs `AUDIT_SHARE` of the lanes it would reuse anyway (one constant, first a quarter, raised
when an audit red appears), chosen by the key and the night so each lane is audited within a bounded
number of nights, and a run that fails a lane the manifest holds as a pass
under the same K is a red of its own: the lane's declaration is incomplete, named with both runs.
The audited lane's pass is not reused until its declaration is repaired.

**Running.** The owner asked on 2026-12-09 that the nights run only what they need, so the plan
moved from observing after the run to the head of each run. Measured on a workstation that day: a
plan with an empty plan store 63 to 166 s, and 8 s with a warm one. The warm store is 513 MB, which
the cache budget has no room for, so a hosted plan is a cold one. The manifest of schema 1, written
while observing, is read as empty: the first run of each workflow runs everything and lays the
first passes.

**Measured reuse, 2026-12-09.** The records of `lane-verdicts.yml` that day (runs 48219683401,
48224880259 and 48230523633, each a night's plan) keyed 234 of 240 lane steps and reused none; the
plan took 414, 136 and 126 s. CI's plan at 38ed7c45b7 keyed 30 of 32 units, reused none and took
75 s, 70.5 of them reading the lanes. No key held from one landing to the next: of 234 keyed
steps, the same `D` at consecutive landings 0 times. Read back at 38ed7c45b7 and its next landing
764beb29cb (189 paths), 0 of 467 units kept `D` for four reasons, each a key wider than what the
lane reads:

- every lane held every `[tools.*]` table of `bx.toml` and the planning machine;
- every lane held the planner's modules whole, `scripts/lib/git_tree.py` among them, so any edit
  of one moved all 467;
- every part of C0 read the crates: a message outside its legs (`echo "... needed by
  scripts/lib/crossimpl_corpus.py"`) was read as running that module, whose glob names the
  integration tests;
- before ae589e97e7, `guarded-test.sh` ran `test_legs.py` through a variable interpreter, so its
  selftest's `cargo test --workspace` fixture put every crate in every lane.

With a lane keyed by the tools it asks, a python text by what its runs reach and a printed path
read as no name, the same pair keeps `D` for 82 of 467 units (69 C0 parts, and Bc, FM, C0b, C0g,
C1h, D, L, E2, E3, E4, E6b, E6e, E6i, E6j, E7). About 250 of the rest build crates, and a landing
that touches any crate moves all of them; the next narrowing keys a Rust lane by the dependency
closure of what it builds.

**Judging the narrower keys.** Reading what a python text's runs reach costs the plan time, and a
plan that grows by more than reuse saves gains nothing. The judgement is the first run of `main`
after the narrowing lands, on a hosted runner (a time on a loaded workstation or build host is
not one): its plan job's `the plan took N s` and `seconds by phase` against 75 s (ci.yml's plan at
38ed7c45b7), and the job-minutes of the lane steps that run reused. The narrowing stays when the
plan's increase is less than the lane time reuse saved; otherwise one commit takes back the reach
keys (`_reached_code` and its Rust port) and keeps the tools key and the printed-path reading.

**What it costs and what it bounds.** The plan job is one runner for the time `lane_digest` takes
over the run's lanes, ahead of the run's jobs; the soft-job budget of the push chain carries it. A
landing that moves one lane runs that lane's job, and a night after a quiet day runs only its audit.

### 2.8 One reading of a commit's lanes, read by every run of it

**Measured.** CI's plan at 38ed7c45b7 took 75 s, 70.5 of them in the `lanes` phase (listing the
units and analysing what each reads) and little in making digests. Read on a loaded workstation (a
reference, not a judgement), every one of the 476 units took about what ci.yml's 31 lanes took
(81.9 s against 92.7 s at 8ca3407a66): the analysis is shared by the lanes, so reading all of them
costs about what reading one workflow's does.

**Who reads one commit.** A push starts one workflow, ci.yml, whose `plan` job every other job
already `needs`: within a run the reading is made once. Across runs it is made again by each: the
nights of CI, Nightly, Platform and Mutation, which `night-dispatch.yml` starts one at a time once
`main` has moved, most often at the head the push run read; a re-run attempt; a candidate's
dispatch at a `sha`. `lane-verdicts.yml` reads each run's own plan and plans nothing. On
2026-12-09 the three nights' plans the record read took 414, 136 and 126 s.

**Why no caller workflow.** Calling ci.yml, Platform and Mutation from one workflow would make the
push run start Platform and Mutation again (2.4 took them off the push), or make the night one run
of every night's jobs at once, which is the pool's wait that 2.4 and 4 measure; and the night
readers find each night by its workflow and name. Runs started apart share a reading through a
store, not through `needs`.

**The table** (`make_table` in `lane_verdicts.py`) is one JSON reading of a commit:
its format, the reader's version (`_reader_version`), the tree, the reader it was read with
(`hosted`, the reader `keyer` uses: a runner's machine is its image, held in K), and for every unit
of `lanes(root, rev)` its lane, part, `opaque`, `class` and `D(L, t)` (none for an opaque or S
unit). All units, not one workflow's: the cost is the same and every later reader finds its own.
About 476 entries of 150 bytes.

**Where it is kept.** The Actions cache, class `lane-table`, key `lane-table-<tree>-<reader>` with
no restore prefix: a table of another tree or another reader's code is never restored. The first
job of a run that reads lanes (each `plan` job) restores it by that key, which
`lane_verdicts.py --table-key` prints without reading any lane; on a miss the plan makes the table
where it would have read it (`--table <file>`), plans from it, and a later step saves it. As with the manifest, only `main`'s runs save where `main`'s runs read, so a pull
request cannot place a table `main` reads; and of those only a run that judges no dispatched `sha`
(`night_dispatch.py`, a candidate's run saves no cache). No ref and no commit holds it: a derived reading kept
in the tree would be an input of the lanes that read the tree, and could disagree with it.

**How it is read.** The plan's `keyer` and `parts_reader` take their units and each `D` from
the table when `rev`'s tree, this process's reader version and the hosted reader are the table's.
A table of anything else, or none, is made again in its place; one that cannot be made leaves the
plan to read the tree as before, and a unit the table lacks is read from the tree. The plan's
summary says which (`the lanes' table: ...`). `lane_digest` itself is unchanged, so local readers (`red_lanes`, C0) and the Rust
port read as they did. The table is the same function's answer to the same inputs, so reading it
cannot reuse what making it would not.

**Selftest.** At one tree and reader the plan reads the table and makes no record; one byte of a
lane's input is another tree, so another key, and the units are made; a table of another reader
version, another tree or another reader is not read; a unit the table lacks is made; a table that
does not parse is no table.

**Judged by** the first night after it lands: each plan after the first at one head says
`table read` and its `lanes` phase falls from 126-414 s to the restore's seconds.

### 2.9 A job a run meant to run is judged, or named as not judged

**Measured.** On 2026-12-09 a red of one job took the verdicts of others with it, and the run read
as having fewer reds, not as having lanes nobody judged. Nightly's plan job failed (run
48257677096) and all 21 jobs that need it were skipped: GitHub reads an `if` that calls no status
function as `success() && (...)`, and every job's guard was `contains(fromJSON(needs.plan.outputs.jobs),
'<job>')` alone. Mutation's planner did not plan (run 48283960434), its outputs fell back, and
`matrices` fell back to none, so its one dynamic matrix had no row and the run ended with one job.
Platform's `pico-upstream-windows-single-thread` reads the package its producer builds, and its
`if` had no status function: a red of the package skipped it. CI's push run 48288561557 listed
25 jobs skipped after 4 failed; those were the night's jobs, which a push run does not start by its
cadence (`PUSH_RUN`, `NIGHTLY_RUN`), not jobs a red skipped, and nothing told the two apart.

**The rule.** No job's running hangs on another job's outcome. Every `needs` of a planned workflow
is the plan (its outputs) or an artifact a job reads:

| workflow | job | needs, besides the plan | what it reads | before | now |
|---|---|---|---|---|---|
| every planned one | every job | (the plan) | `jobs`, `reuse`, `matrices` | implicit `success()`: a plan red skipped all | runs when the plan job did not pass |
| ci.yml | cross-mcu | interop | the zenohd oracle artifact (Layer Qa) | `!cancelled()` | the same, by the guard |
| ci.yml | zephyr-admin | interop | the zenohd oracle artifact (Layer Qza) | `!cancelled()` | the same, by the guard |
| nightly.yml | nondefault-census-join | nondefault | every census shard's units | `always()` | the same, and the guard |
| nightly.yml | reduced-docs-settle | reduced-docs | every shard's findings | `always()` | the same, and the guard |
| platform.yml | pico-upstream-windows | package-windows | the package | `!cancelled()` | the same, by the guard |
| platform.yml | pico-upstream-windows-single-thread | package-windows-single-thread | the single-threaded package | implicit `success()`: skipped | runs, and its download names the missing package |

None is an order alone, so none is cut: a consumer runs after its producer's red, its download
of the producer's artifact fails before it judges anything, and the reading of the run below names
that red as no verdict, not as a finding of the consumer's own.

**The guards.** Each job of a planned workflow carries `!cancelled() && (needs.plan.result !=
'success' || contains(fromJSON(needs.plan.outputs.jobs), '<job>'))`, then its cadence: the plan
names it, or the plan job did not pass, and `!cancelled()` is the status function that keeps a red
need from skipping it. A lane step's guard reads the plan's `reuse` only from a plan job that
passed (`needs.plan.result == 'success' && needs.plan.outputs.reuse || '[]'`). A planner that did
not plan (it exits non-zero) has the outputs it may have written emptied by the plan step, so the
plan job's outputs fall back to every job and every row, and the step keeps a plan of schema
`wz-hosted-lane-plan-unmade/1` with the run's event and inputs; the upload of the plan runs
whenever the run goes on (`!cancelled()`). A plan not made, by a planner that exited non-zero or
one that failed and said so (`failed`), runs every job and reuses nothing, so the plan job's last
step (`lane_verdicts.py --made`) fails it then: the run is red for it, and every job still runs by
its guard. From 2026-12-09 to 2026-12-10 every plan failed so (cargo could not load the workspace
of a checkout made without its submodules) and no run said it; the plan job now checks its
submodules out, and a commit other than its checkout's is read with each submodule at that
commit's gitlink (`scripts/lib/gitlinks.py`).

**The check.** `lane_verdicts.py --check` (`check_runs`) evaluates each job's `if` as GitHub does,
with its implicit `success()`, its loose equality and its lazy `&&` and `||`, on every run the
workflow's triggers can start (each value of a boolean or choice input of a dispatch): a job must
run alike when the plan step wrote nothing, when the plan job did not pass, and when a job whose
artifacts it reads failed, as its own condition says with the plan naming it; a dynamic matrix
must get every row of the tree when no plan was written; and each name a run gives a job (as
written, for a job skipped whole, and each instance's) must read back as that job. Run on the
workflows before this change it names 90 pairs of a job and a run a plan red skipped, the Platform
consumer, the Mutation matrix and the two jobs whose `if` fails on an output the plan job never
wrote; it runs in Layer C0 beside the planner's selftest.

**The reading of a run.** `jobs-judged.yml`, when a run of CI, Nightly, Mutation or Platform on
`main` ends, runs `lane_verdicts.py --unjudged --pending` over every ended run it has not read
(2.6): of each, it reads the run's workflow file at its head, its
`lane-plan` artifact and its jobs, evaluates each job's `if` with the plan naming what it named
(every job, for a plan its planner did not make) and every need passed, and names each job meant to
run that was skipped or is not listed, and each red after a job whose artifacts it reads did not
pass. It sets the status `jobs judged (<workflow>)` on the commit the run judged, red when it named
one, and fails. A run that kept no plan names a job meant on only some of its event's runs as not
known. ci.yml's `nightly-verdict` reads the newest night of each workflow the same way and names
each such job beside the night's reds, so a night is green only when it judged what it meant to.

## 3. What this leaves

- **The pool.** Every hosted verdict of this tree waits on the account's twenty jobs, most of which
  the other repository holds; the lever is in that repository (latest-only groups and a push tier
  of its own), and this tree can only ask for it.
- **The record run is removed (owner, 2026-12-08).** It was added because `main` had no
  successful push run in 60 (2026-12-07); section 1 shows why: every push run that started ran to
  its end (59 of 59) and each found a content red, and none was cut. A record run judged the push
  tier on the commit `main` is at, which the next push run judges too: the push run in flight is
  never cancelled and the newest landing's run starts when it ends (2.1). It cost what a push run
  costs, 69 to 90 job-minutes on six runners for 72 to 114 minutes, eight times a day asked (550 to
  720 job-minutes, 8 to 10 % of the 7,200 left to this tree), and it was given 2 of 6. It added no
  verdict a push run does not give and took runners from the push runs that do. With it went its
  cron and `run-name` in `ci.yml`, the cron in the concurrency group's key, and `RECORD_CRON` in
  `lanes_gate.py` and `soft_job_gate.py`; a push job's `if` is `(github.event_name != 'schedule')`.
- **One run per landing.** At the landing rate measured in `docs/verdicts-in-the-fleet.md` (Hosted
  runs on main) a group per commit needs more runners than the pool has; the group judges the
  newest landing each time its run ends, and that run answers for every landing it contains.
- **The reds.** Each graded run's reds are content, paid by the lane that owns each.

## 4. The pool: a verdict in finite time

**The criterion.** Every commit that lands on `main` is, within a bound on time, either judged by a
run of its own or inside a range whose two ends are judged runs (2.6). The group already gives the
shape (one run in flight, never cancelled, and the newest landing pending behind it), so if a push
run starts as soon as the run before it ends and each run lasts at most T (the longest push job's
`timeout-minutes`), a landing is judged, or lies in a range judged at both ends, within 2T. That
holds only while there is capacity reserved for the push tier: at least W runners free whenever a
push run is ready, where W is the number of jobs it runs at once (six). In a pool shared with
others, a push job waits behind whatever entered the queue before it, and that wait has no bound.

**Measured** with the Actions API, 2026-12-07 12:00Z to 2026-12-08 16:07Z (every job of every run
of the account that ran one; nothing was built):

- The account is on the Free plan. Its limit is 20 concurrent jobs, five of them macOS, for the
  whole account and not per repository (docs.github.com, "Actions limits"). Between 2026-12-08
  01:00Z and 14:00Z the 15,600 runner-minutes of that window went 11,699 (75 %) to the account's
  other repository and 2,452 (16 %) to this one. From 09:45Z every 15-minute sample read 19 or 20
  jobs in flight.
- Jobs are served in the order they became ready. On 2026-12-08 at 13:23Z the candidate commit
  e940ec1b2 was dispatched as its runs (2.5), and they became ready together: the night of `ci.yml`
  (43 jobs), `nightly.yml` (52), the night of `platform.yml` (22) and the push jobs of `ci.yml` (35),
  all at that commit. The push run of 81ae3bbcd
  (48071119728) became ready at 13:35Z, behind about 150 jobs, and at 16:08Z five of its jobs still
  had no runner. Its group held every later landing pending.
- Over the 28 hours, this tree's job-minutes were: push 1,931 (33 %, jobs of 8 minutes median and
  49 at most); `nightly.yml` 1,668 (29 %); `platform.yml` 974 (17 %, of its 71 jobs 51 on Windows
  and 12 on macOS); the nights and the removed record run of `ci.yml` 986 (17 %); mutation and fuzz
  214. A job of the push run waited 6 minutes for a runner at the median and 152 at most; one that
  needed every saving job waited 148 minutes to run for 4 seconds.
- Run 47900405510 (462bffd9e, 2026-12-07 19:24:35Z) has no job and is `queued` still. When it was
  created its group (the key then had no `inputs.night` or `inputs.sha`) was held by 47896786320,
  and 47903652547 entered the same group at 19:48Z: the pending run should have been replaced
  then, and only 47903652547 was, at 19:50Z. No run has that key now, so no group holds it. It is
  held by GitHub. It takes no runner, and only a force-cancel removes it.

### 4.1 Three ways, judged against the criterion

**(a) Self-hosted runners on the build fleet.** The fleet's machines (the bx registry) would carry
the push tier, with W of their capacity reserved as runs that bx admits like any other
(`docs/rfc/0065` in bx), so the fleet's ledger shares the machines between the runners, bx's own
builds and the account's other repository's use of the fleet.

- *The risk.* A workflow started by `pull_request` runs the workflow file of the pull request, so a
  fork can name any `runs-on` label it likes; an `if` in this tree's file cannot keep it off a
  runner. GitHub's own guidance is that self-hosted runners should almost never serve a public
  repository (docs.github.com, "Secure use reference", Hardening for self-hosted runners). A
  repository-level runner of a user account serves every workflow of the repository, a fork's
  approved pull request included. The approval setting puts a person's reading of every fork's
  diff in the place of a boundary, and it is not one.
- *The isolation that is one.* The runners do not serve this public repository at all. They are
  the runner group of an organization whose only repository with access is a private verdict
  repository. Only the owner can read it, so nobody else can fork it or open a pull request in it.
  The queue's integrator pushes `main` to that repository when it lands, and the dispatcher sends
  its nights, candidates and culprit searches there. Its workflows are this tree's push, night and
  dispatch workflows and nothing triggered by a pull request. It posts each run's verdict back to
  the public commit as a commit status, through an app whose only permission is `statuses: write`.
  `hosted_ranges.py` reads the private repository's runs. The public repository keeps
  `pull_request` on GitHub-hosted runners. Each runner is just-in-time and ephemeral (one job, then
  gone) and runs its job in a fresh VM or container under an account that holds no fleet key, no
  ssh identity and no secret beyond its job token, with outbound traffic limited to what a lane
  fetches.
- *The criterion:* met, while the fleet reserves W for it.
- *Sharing with the other repository:* this tree leaves the 20 hosted jobs to it. On the fleet, bx's
  ledger is what shares, by reservation.
- *What it costs the design:* hosted is the second judge, independent of the fleet (2.6, item 7). A
  verdict run on the fleet's machines is no longer independent of the bx lanes it was meant to
  check, and its images drift from GitHub's `ubuntu-22.04` and `windows-latest` that the lanes are
  written against. The fleet is also the busiest pool there is: at 15:54Z on 2026-12-08 the
  machine bx chose had no free core.

**(b) A paid plan.** Standard runners go to 40 concurrent jobs on Pro (a user account), 60 on Team
and 500 on Enterprise. An organization on Team or Enterprise also gets larger runners, which have
their own limit of 1,000 concurrent jobs (docs.github.com, "Actions limits"). Each larger runner is
a pool that scales out to a maximum concurrency set on it, in a runner group whose repository
access is chosen ("Larger runners"; "Controlling access to larger runners").

- *A higher standard limit alone* (Pro's 40) is still one pool served in order of readiness. The
  other repository's demand reached the whole of 20 by itself, and one candidate commit of this
  tree put 150 jobs ahead of a push run at once. Doubling the pool halves a wait that has no bound, so it
  does not meet the criterion.
- *Larger runners in runner groups* do. This tree's push tier and its culprit searches run only in
  a group that no other repository can use, with a maximum concurrency of at least W. The nights,
  candidates and Platform runs go to a second group of this tree. The other repository gets a
  group, or the standard pool, of its own. A push run then waits for nothing but its own group's
  previous run.
- *Pull requests* run on GitHub's ephemeral VMs, as they do now, so there is no new risk.
- *Hosted stays independent of the fleet.*
- *Sharing with the other repository:* each group's maximum concurrency is the share, set by the
  owner. That is a partition, where the standard pool shares only by order of arrival.
- *What it asks:* larger runners and runner groups are organization features, so the repository
  moves to an organization. Usage in a public repository is billed by the minute, which this design
  does not weigh.

**(c) Fewer jobs.** Merging jobs and narrowing matrices lowers this tree's demand, and W is already
six. It does not bound the wait. The wait is set by the demand of others in a pool served by order
of arrival, and the other repository alone filled it. A merged job also runs longer (T grows) and
moves nearer the six-hour limit of a hosted job and the disk of one runner, which is why the jobs
were split. It meets the criterion only on top of (a) or (b), and it shares with the other
repository only by taking less.

### 4.2 Recommended: (b), larger runners in runner groups

**The push tier goes first, now (coordinator, 2026-12-09).** Until a group reserves W for the push
tier, the one lever in this tree is the order of arrival: a night or an asked run that is due is not
dispatched while a push run of `main` is in flight (queued, pending or in progress), so its 43 to 52
jobs do not enter the queue ahead of the push jobs (`night_dispatch.py`, `yields`). On 2026-12-09
at 01:13Z the CI night 48197397628, dispatched at 00:35Z when a push run ended, held 26 jobs queued
ahead of the five queued jobs of push run 48200234397. A yielded run goes when the push group is
idle, which the dispatcher sees at the end of each CI run and every hour.

*The aging bound, `AGING_H` = 12 h.* Without one, a day of landings with no gap would keep the
nights from running: on 2026-12-07 247 landings and push runs of 40 to 170 minutes left the group
idle for none of the working day. A night is due `PERIOD_H` (24 h) after the last, so with the bound
the nights are at most 36 h apart, the same order as the one-a-day schedule they replaced, and an
asked run (a candidate commit, a culprit search's step) waits behind push runs at most half a day.
A change run waits as long at most from the oldest landing not judged yet, not from the newest, whose
wait each landing started again: on a day of landings it then never ran (read in the dispatcher's
rule on 2026-12-14, not in a run's log).
A shorter bound puts a night ahead of the push runs on an ordinary busy day, which is the starvation
this ends; a longer one lets a night and a candidate's verdict slip past a day. It is one constant,
moved here when either measurement moves.

It is the one way that reserves capacity for the push tier without making the verdict depend on the
fleet it judges, and without putting the fleet's machines within reach of a fork. Its shape:

- this tree in an organization on Team or Enterprise;
- a group for the push tier and culprit searches, with a maximum concurrency of at least six, that
  only this repository can use;
- a group for the nights, candidate commits and Platform runs;
- the other repository on a group or on the standard pool of its own;
- `pull_request` on the standard runners;
- each push job's `runs-on` naming its group.

The bound is then 2T for a landing to be judged or to lie in a range judged at both ends. A red
range adds the culprit search, log2 of its candidates push runs in the same group.

Two watches make a breach of the bound visible as a red. First, a push job ready for longer than a
bound without a runner is a capacity red. Second, a run that is `queued` with no job past a bound is
force-cancelled and recorded; this is the defect 47900405510 shows, and the watch's `gh run cancel`
cannot remove it (section 1).

**What is the owner's.**
- The organization and the plan.
- Each group's maximum concurrency, which is the share between the two repositories.
- Force-cancelling 47900405510.

**What follows in this tree once decided.**
- The groups in each push job's `runs-on`, held by `lanes_gate.py` per tier.
- The repository's new path in `hosted_ranges.py` and the landing queue's remote.
- The two watches in `stalled-run-watch.yml`.
