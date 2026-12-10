# Claim to bx: every step of the development flow is a span, so its bottleneck is measured

From watching-zenoh, 2026-12-10. Status: draft of a bx RFC, for the bx session to take, adopt or
answer. Owner instructions of 2026-12-10: what is the bottleneck must always be answerable from a
record ("어떤 게 병목이 되는지 항상 조사 가능하게 기록"), designed as the long-term, textbook
structure, cost aside; and bx must support all of it, measurably ("bx 에서 모든 걸 지원해야 한다,
측정 가능하게"). bx runs the builds, the worktrees, the landings and the provisioning, so bx is the
producer and the owner of the record. watching-zenoh keeps no trace store, collector or analyzer
of its own; its part is section 10, the steps of its own scripts that go through bx's door.

## 1. The defect, measured

What the flow leaves today is fragments, and the largest waits are in none of them.

| what | where it is recorded today | what it lacks |
|---|---|---|
| landing queue: submit, land, return, cancel | the queue's log, `refs/bx-land/main/log` on the remote | when the integrator PICKED an item (derived, not recorded); a reader of a local copy of the ref read nothing after 2026-12-05 (fixed in watching-zenoh by reading the remote, commit e27daa0eca) |
| a landing's merge, derive, judge, push | the integrator's per-attempt account, read through `bx-fleet land account read` | a machine-readable record; 68 of 932 landings of the baseline had no readable account |
| a bx run's steps | its log's `BX_PHASE` lines, `BX_RUN_WAIT`, `bx: exit=` | a record outside the log: the log lives in the tree's `target/bx-logs` and goes with the worktree; nothing names the change the run served |
| what a run needed | `peaks.tsv` (38 columns: hold, admission wait, overhead, 137) | the job, the caller and the change |
| a worktree | `worktrees.tsv`: when it was asked for, by which session | how long `bx-wt new` took (measured by hand: 6 to 10 minutes and more) |
| hosted CI | GitHub's API, runs and jobs | nothing on this side; read on demand |
| the fleet's changes | the fleet repository's commit log, `~/.config/bx/land/integrators` | a time-stamped marker any reader of the flow can join on |
| land.sh's preflight, a session's wait for its coordinator, a coordinator's wait for a measurement | nowhere | everything |

So every question "what was the bottleneck" was answered by a person reading logs and guessing.

### 1.1 The baseline before pc6 joined (2026-12-03 00:00 to 2026-12-10 09:35 UTC)

Read by the coordinator with `scripts/lib/land_flow_stats.py` from the remote queue log at
94fbee47af. A cell is count: p50/p90/max.

| measure | value |
|---|---|
| landings (batches/items) | 864/932, 4.87 batches an hour, 1.08 items a batch (max 8) |
| queue length max/mean | 16/0.83 |
| (a) author latency (tip commit to submit) | 932: 12s/86s/1h35m |
| (b) queue wait (submit to derived pick) | 932: 0s/2m29s/3h26m |
| (c) merge, from accounts | 186: 27s/73s/15m50s |
| (c) derive, from accounts | 800: 0s/2m30s/50m45s |
| (d) judge+push, from accounts | 186: 58s/3m04s/8m24s |
| (c+d) merge+judge+push, no derive | 614: 41s/60s/5m24s |
| (c) merge+derive, inferred from commits | 63: 2m09s/6m50s/1h58m |
| (d) judge+push, inferred | 63: 66s/2m23s/21m26s |
| attempt (pick to land) | 864: 46s/5m08s/1h59m |
| (e) total, submit to land | 932: 49s/8m26s/3h47m; p90 within 5 minutes: no |
| (f) returns | 72: conflict 36, judge 23, derive 13 |
| (g) re-submits per change | 858: 0/0/17 |
| derive commits/fast-forwards | 233/575 |

By day, submit to land:

| day (UTC) | items | p50 | p90 | max |
|---|---|---|---|---|
| 2026-12-03 | 41 | 4m18s | 7m44s | 10m21s |
| 2026-12-04 | 63 | 6m34s | 3h18m | 3h47m |
| 2026-12-05 | 214 | 46s | 19m36s | 46m07s |
| 2026-12-06 | 132 | 40s | 60s | 4m27s |
| 2026-12-07 | 227 | 44s | 2m27s | 8m26s |
| 2026-12-08 | 147 | 45s | 4m25s | 8m58s |
| 2026-12-09 | 35 | 4m58s | 8m09s | 17m09s |
| 2026-12-10 | 73 | 6m59s | 33m33s | 55m35s |

NOT IN THE BASELINE, and not reconstructible from what is left: land.sh's preflight (3 to 10
minutes by hand), `bx-wt new` (6 to 10 minutes and more), a run's wait for a machine's admission
where its log went with its worktree, a session's wait for its coordinator, the coordinator's wait
for a measurement or a check it was handed, runs lost to a reboot or an OOM kill. The "before" of
any comparison is as long as the producers of section 5 have been writing: every day they do not,
the change of 2026-12-10 (pc6) loses a day of baseline.

### 1.2 What the records left can say (one-off reading)

Section 12 holds the one-off reading of the records left (the queue's log with its accounts, this
workstation's bx jobs with their logs and `peaks.tsv`, the hosted runs), 2026-12-04 to the moment
pc6 joined, by the analysis of section 8: which resource the changes waited on, per machine
admission waits and 137s, and how much of each change's lead time no record covers.

## 2. The model

Distributed tracing as Dapper defined it and OpenTelemetry standardized it.

- A TRACE is one change. Its id is the change's `Change-Id`: the oldest Change-Id among the
  commits the change carries beyond its base (`git log --reverse base..tip`, first trailer found),
  which every later submit of the same change keeps (a round descriptor commit added on top, a
  rebase, a re-submit after a return). A producer that cannot know it names the work
  provisionally, `commit:<sha>` or `wt:<worktree>`, and an alias resolves it (section 3).
- A SPAN is one piece of work done for it: `id` (16 hex digits), `parent`, `trace`, `kind`, `name`,
  `actor` (who asked: a session, the integrator), `resource` (whose capacity it used),
  `host`, `queued_at`, `started_at`, `ended_at`, `outcome`, `wait_reason`, `attrs`.
- WAIT AND SERVICE ARE SEPARATE: queued_at to started_at is the span's wait for its resource
  (Wq), started_at to ended_at its service (Ws), and W = Wq + Ws is its time in the resource, the
  quantity Little's law and queueing theory are about. A span that waited for nothing it knows of
  has no queued_at.
- A RESOURCE is `<class>:<instance>`, the classes closed: `host` (a machine: its cores, memory,
  disk and checkout slots), `integrator` (a queue's integrator), `hosted` (a hosted runner
  label), `session` (a Claude session, coordinator or agent), `author`, `remote` (a git server),
  `bx` (bx's own work on the caller's side: placement, transfer, conclusion), and `unrecorded` (the
  time no span covers, which analysis reports and never names a constraint).
- A WAIT REASON is closed too: `queue` (its turn behind other work), `admission` (a machine's
  reservation), `slot` (a checkout path), `memory`, `cores`, `lock` (a tree's or a store's),
  `runner` (a hosted runner), `input` (a session's next message), `dependency` (another span's end),
  `other` (said in attrs). An agent's `BX_RUN_WAIT unmet=` words map onto it: `path` to slot,
  `memory` and `pressure` to memory, `cores` to cores, the rest to admission, the words kept in
  attrs.
- An OUTCOME is `ok`, `error`, `refused`, `returned`, `cancelled`, `killed` (137, an OOM kill),
  `timeout` (124) or `lost`: a span that began and never ended, once older than a day (a reboot, a
  kill of the supervisor). A lost span is an error of its resource in USE, not a silent gap.
- CONTEXT PROPAGATION: a producer hands the trace and its own span to what it starts in the
  environment (`BX_TRACE`, `BX_PARENT_SPAN`; the W3C Trace Context's `traceparent` carries the
  same two fields, but a Change-Id is not its 128-bit trace id, so bx's own names), and bx carries
  both through a job to the machine that runs it, so a run started inside a step is that step's
  child wherever it runs.
- KEYED IDS join two producers without either knowing the other's state: a span id may be
  derived from words both know (sha256 of the words, 16 hex digits). land.sh's wait for its item
  and the queue's item are one parent and child keyed by the submitted commit; a Claude tool span
  is keyed by its `tool_use_id`.

## 3. The schema

JSON Lines, one record a line, schema id `bx.flow/1` (a later schema is a new id; a reader refuses
an id it does not know and says which). Every record has `schema`, `ev`, `at` (when it was
written, epoch seconds, so UTC), `host` and `writer`. The kinds of `ev`:

| ev | fields | written by |
|---|---|---|
| `start` | span, kind, name, resource, and any of trace, parent, actor, queued_at, started_at, wait_reason, attrs | a producer as the work begins |
| `end` | span, ended_at, outcome, attrs | a producer as it ends |
| `span` | the fields of both | an adapter that reads a finished record |
| `mark` | name, actor, time, attrs | a stateless producer (a hook); spans are folded from an actor's marks by declared pairs |
| `gauge` | resource, name, value, time, counts | a resource's own view of its state (a queue's length, an agent's runs waiting); `counts` is `in_system` or `waiting`, so the check pairs it with L or with L_q |
| `alias` | from, to, time | a provisional trace stands for a change; a worktree's alias holds for the work up to its time |
| `marker` | name, scope, time, attrs | a fleet change (section 9) |

A start and an end, not a span written at the end: a run killed with its supervisor leaves its
start, and the record says it was lost; a span written only at its end vanishes with it. A reader
folds a span's records in the order they were written, a field a newer record sets replacing the
older. Validation is the writer's: a record that does not validate is not written, and the
producer says so once and goes on.

Two lines of the same span:

    {"schema":"bx.flow/1","ev":"start","at":1796894106.2,"host":"pc6","writer":"bx-job-20261210T091506Z-c2a1",
     "span":"3f1c0a9b7d2e4f60","parent":"9a0b1c2d3e4f5061","trace":"I3c0...","kind":"bx.admit",
     "name":"bx.admit","resource":"host:pc6","queued_at":1796894106.2,"wait_reason":"slot",
     "attrs":{"unmet":"path,pressure","position":1}}
    {"schema":"bx.flow/1","ev":"end","at":1796894190.7,"host":"pc6","writer":"bx-job-20261210T091506Z-c2a1",
     "span":"3f1c0a9b7d2e4f60","ended_at":1796894190.7,"outcome":"ok"}

## 4. The store, its collection and its retention

- One file per writer per UTC day, `<state>/flow/records/<host>/<YYYY-MM-DD>/<writer>.jsonl`,
  appended only and by that writer alone: no lock, no lost update, and the records of the fleet
  merge as a union of files, because each file's path names the host that wrote it. A writer is
  one process (a job's supervisor, a bx-wt call, the integrator), so `O_APPEND` of whole lines
  is all the coordination it needs.
- Times are epoch seconds (UTC) with the host's id; analysis compares times of one host as they
  are and of two hosts within the fleet's clock discipline (NTP), which bx states and checks
  (an agent's answer carries its clock; a skew above a second is said).
- The fleet's records are brought to the machine that analyses them by bx-fleet, by the same
  union: a host's files are copied as they are, an appended file from its last length.
- Adapters (the queue's log, the hosted runs) write `span` records whose content decides
  whether they are new: collecting again writes only what changed.
- Retention: raw records 180 days, by day directory; what the analysis derives (the reports of
  section 8) is regenerable and kept by whoever asks. A comparison across a fleet change needs
  both of its windows inside the retention.

## 5. The producers in bx

| producer | spans (kind: boundaries) | resource | wait reason, outcome |
|---|---|---|---|
| a bx run (every job) | `bx.job`: the job's request to its end; children `bx.place`: start to `prepare` (options, registry, reach, decide, record); `bx.transfer`: prepare, state, send, compare, setup; `bx.admit`: the admission, a wait from its ask to its grant; `bx.run`: the command; `bx.conclude`; `bx.effects`: the artifacts fetched back | `bx:placement`, `bx:transfer`, `host:<machine>` for admit and run, `bx:conclude` | admit: from the last `BX_RUN_WAIT unmet=`, with position, start expected and bound in attrs; run: killed for 137 or an OOM kill with its cause (own, machine, inner), timeout for 124, the cores given and used, peak and committed memory in attrs |
| a set of checks or actions | `bx.set`, a child `bx.batch` per machine, a child `bx.unit` per unit; a kept verdict is a unit of no length, `attrs.cache=hit`; a unit another caller runs is a wait, reason dependency | the batch's machine | the unit's status |
| bx-wt | `bx-wt.new` with children: checkout, submodules, seed; `bx-wt.rm`, `bx-wt.restore`, `bx-wt.adopt` | `host:<machine>`; the store's lock as a wait, reason lock | ok, error |
| the landing queue, `bx --land` (submitter) | `land.wait`, the submitter's wait from submit to the item's end, keyed by the submitted commit | `bx:land` | the item's end: ok, returned (with cause), cancelled |
| a return | `change.rework`: from a return to the next submit of a change sharing its Change-Id, its actor the submitter | `author:<session>` | ok when it is submitted again; open while not |
| the landing queue (integrator) | `land.item`: queued at submit, started at the PICK (recorded, no longer derived), ended at land, return or cancel; children `land.merge`, `land.derive` (its job, a `bx.job` child), `land.judge` (the pre-push hook), `land.push` | `integrator:<queue>` | queue; returned with cause conflict, derive, judge; a gauge of the queue's length at each event |
| provisioning, converge, upgrade, drain, taint | `fleet.<verb>` spans of the machine they act on, and a marker (section 9) | `host:<machine>` | ok, error |
| sync and remote execution | `bx.sync` (a tree sent to a slot), `bx.remote` (a step of remote execution) | `bx:transfer`, `host:<machine>` | slot |

Each span's trace is `BX_TRACE` as the caller gave it, else the change the caller's tree carries
(section 2), else `wt:<worktree>`.

## 6. The repository's door: `bx span`

A repository's own steps go into the same record through one command, so a repository writes no
record of its own:

    bx span begin --kind K [--resource R] [--wait-reason W] [--queued-at T] [--key WORD]... [--attr K=V]...
        prints the span id; the parent is BX_PARENT_SPAN, the trace BX_TRACE or the tree's change
    bx span end ID --status N | --outcome O [--attr K=V]...
    bx span run --kind K [...] -- COMMAND...      the command under a span, its status passed through
    bx span mark --name N --actor A [--attr K=V]...
    bx span alias --from commit:<sha>|wt:<name> --to TRACE

Every form ends 0 whatever happened to its record, and says on standard error once when it could
not write it: the record never stops the work it records. A repository's kinds are its own
(`<repo>.<kind>` in the record, so two repositories' `preflight` do not merge), declared in its
`bx.toml` `[trace]` table with the resource each uses, so the record's reader knows them.

A Claude session is a producer through the same door: a Claude Code hook calls
`bx span hook` with the hook's JSON on its standard input. The mapping:

| hook event | record |
|---|---|
| UserPromptSubmit | mark `turn.begin` (a turn of the session is service of `session:<id>`) |
| Stop | mark `turn.end`; the time to the next turn.begin is a wait of the session, reason input |
| PreToolUse / PostToolUse / PostToolUseFailure | start / end of `session.tool`, keyed by `tool_use_id`, the command's head in attrs (so a `bx-wt new` the session ran is timed even before bx-wt writes its own span) |
| SessionStart, SessionEnd, SubagentStop, Notification, PreCompact | marks of those names |

The session's role (coordinator, agent) comes from the environment its starter sets; its trace is
the worktree its working directory is in. Installing the hook is the coordinator's, in the user's
Claude Code settings, not a repository's.

## 7. The ids that join

- land.sh's `land.wait` and the integrator's `land.item` are keyed by the submitted commit, so
  the item hangs under the submitter's wait whichever wrote first.
- A landing's candidate is aliased to the change it landed, so a hosted run of the candidate
  resolves to it.
- A worktree's work before a submit belongs to the change submitted from it: the submit writes
  `wt:<name>` to the change at its time, and a span of the worktree resolves to the first such
  alias at or after its end.
- A job carries `BX_TRACE` and `BX_PARENT_SPAN` to its machine, so a run started by a step is that
  step's child.

## 8. Analysis

- THE CRITICAL PATH OF A CHANGE: its spans form a tree by parent, under a root that spans the
  change from its first span to its done (the HORIZON: landed, the end of its landing queue item
  that landed; or verified, the end of the last hosted run of what it landed). The critical path
  is the longest path through the tree with spans as activities and happens-before as edges, the
  backward pass of the critical path method computed on intervals by the rule of CRISP: from a
  span's end, the child that ended last at or before the cursor is on the path, the cursor moves
  to its begin, and the time between is the span's own. A span's own time before its started_at
  is wait (for its reason), after it service; the root's own time is `unrecorded`. The segments
  add up to the change's lead time exactly, so each change's lead time is attributed whole: to
  resources, to waits and services, and to what no record covers.
- THE CONSTRAINT OF A WINDOW (theory of constraints): of the changes done in a window, the
  resource and reason whose WAIT on their critical paths adds up to the most. Work queues in front
  of the constraint, so the largest wait names it, not the largest service. The unrecorded share
  is reported beside it and is a finding of its own when it is large (a producer is missing there).
- USE PER RESOURCE AND WINDOW (Gregg), from the spans alone, no separate instrument: utilization
  (the share of the window at least one span served; the mean number serving, L_s), saturation
  (the mean number waiting, L_q; the most at once; the waits' p50/p90/max), errors (outcomes other
  than ok, by outcome, lost included).
- LITTLE'S LAW AS A CHECK THAT THE RECORD IS WHOLE: for each resource, L measured from the area
  its spans cover (an open span to the window's end) against lambda W from the arrivals that left;
  they differ beyond boundary effects only where spans began and never ended or ended unseen.
  Where the resource samples its own queue (a gauge), the gauge's time-weighted mean is held to
  the spans' L or L_q, as the gauge says it counts. Each departure beyond a tolerance (25% at 10 arrivals or more) is a finding.
- OUTPUTS: `bx --flow report` (the constraint table, by window), `bx --flow waterfall <change>`
  (each span in time, its wait and service, the critical path marked), `bx --flow use`,
  `bx --flow check` (the findings, exit 1 on any), `bx --flow compare` (section 9).

A reference implementation of the model, the writer, the reader, the adapters and the analysis,
each with a selftest (critical paths in sequence, in parallel, nested and cut at the horizon;
USE; Little's law whole and holed; the adapters on fixtures of the queue's log, a bx log, a
peaks row and a hosted run), was written in watching-zenoh on 2026-12-10 and used once for
section 12; it is not kept there. bx may take it as the bx session sees fit.

## 9. Fleet changes as markers, and before and after

A fleet change is a `marker` record with the change's time, scope and words:

| marker | source today | example |
|---|---|---|
| `host.join`, `host.leave` | the fleet repository's commit (`hosts:`, a new machine) | da0e678 2026-12-10T09:07:28Z "pc6: a new Linux machine for watching-zenoh" |
| `host.drain`, `host.active`, `host.taint`, `host.converge`, `host.upgrade` | the fleet repository's `hosts:` and `capabilities:` commits | c68298d 2026-12-10T01:57:37Z "pc5: taints measure"; 762ab94 2026-12-08T22:20:49Z "pc5 draining for its upgrade" |
| `integrator.move` | the fleet repository's `queues:` commits, `~/.config/bx/land/integrators` | dd18410 2026-12-05T15:43:20Z "watching-zenoh's integrator leaves hkl002" |
| `queue.config` | a change of `[land]` in the repository's `bx.toml` (window, derive actions) | |
| `release` | a bx release published (`tuf:` commits) | 93adae0 2026-12-10T09:16:05Z |

bx writes the marker where it makes the change (bx-fleet's commit, bx-wt's integrator move),
and an adapter of the fleet repository's history writes the ones already made.

`bx --flow compare <marker>` is an interrupted time series:

- two windows of equal length on both sides of the marker (the length given, or the shorter of the
  time since the previous marker of the same scope and the time since the marker), so a weekday
  is compared with a weekday and a day's cycle with a day's cycle; a further marker inside a
  window is named, because the comparison then measures both;
- the same measures in both, side by side: lead time per change p50/p90 (landed and verified),
  queue wait, derive, judge+push, returns by cause and the return rate, each machine's admission
  wait, service and 137s, `bx-wt new`, a session's wait for input, the constraint and the
  unrecorded share;
- the WORK MIX of each window (builds, tests, measurements, sets, landings, by kind and by count
  and by machine time), because a different mix confounds the comparison: a week of measurement
  runs after a machine joins is slower per run whatever the machine did; the mix is shown, and a
  measure is also given per kind (lead time of landings that derived nothing, admission waits of
  runs of one command key), so the comparison holds the mix fixed where it can;
- the difference with an interval: a bootstrap interval of each quantile's difference, and for
  daily series of more than a week, segmented regression (a level change and a slope change at the
  marker, with the series' own trend before it); a difference inside its interval is said as no
  measured change, not as a change.

## 10. watching-zenoh's part: the steps its scripts put through the door

When bx gives `bx span`, watching-zenoh wraps these steps and nothing else; until then they stay
as they are. The trace is the change HEAD carries beyond `origin/main` (section 2).

| script and step | span kind | boundaries | resource | attrs, joins |
|---|---|---|---|---|
| `scripts/land.sh`, whole | `wz.land` | after the dirty-tree refusal to every exit (a trap of EXIT, its status) | the calling session (`CLAUDE_CODE_SESSION_ID`), else this machine | the tree |
| land.sh, `git fetch -q origin main` (before the preflight) | `wz.land.fetch` | the fetch | `remote:origin` | status |
| land.sh, `land_preflight.py --check` | `wz.land.preflight` | the preflight's process | this machine | its exit: 0 submit, 1 refused, else not judged |
| land.sh, the round descriptor (write, `file-round.sh --check`, its commit) | `wz.land.round` | from the descriptor's name to its commit | this machine | only when ledger arguments are given |
| land.sh, `bx --land <sha>` | `land.wait` (bx's own) | the call | `bx:land` | keyed by the submitted commit, so the queue's item is its child; before it, aliases `wt:<worktree>` and `commit:<sha>` to the change |
| land.sh, `git fetch` and the move onto `origin/main` | `wz.land.rebase` | the fetch to the reset or rebase | this machine | error when the rebase conflicted |
| `scripts/verify-once.sh`, each lane it runs | `wz.lane` | its `bx --checks` call | (the set's own spans are bx's) | the lane, its digest, a kept receipt as cache=hit |
| `scripts/postsubmit.sh`, the base worktree it asks for | (bx's `bx-wt.new`) | | | its header tells a person to make the worktree once; the span is bx-wt's |
| `scripts/size-verdict.sh`, the base worktree it asks for | (bx's `bx-wt.new`) | | | likewise |

What watching-zenoh changed already: `land_flow_stats.py` reads the queue's log from the remote by
its own name (commit e27daa0eca), so its readings of the landing flow are of the queue as it is.

## 11. How bx's change is verified

1. A run on a fleet machine that waits for a slot: its `bx.admit` span says reason slot and the
   unmet words, its `bx.run` the machine; killing its supervisor leaves a start that the reader
   calls lost the next day.
2. A run killed by its ceiling: outcome killed, cause own, 137 in attrs.
3. `bx-wt new`: a span with its checkout, submodules and seed children, their sum its length.
4. A landing of two items with a return: two `land.item` spans with recorded picks, the returned
   one with its cause, both under their submitters' `land.wait` by key; the queue's gauge agrees
   with the items' L_q within the tolerance.
5. `bx span run` around `false` ends 1 and writes outcome error; with the record's directory
   unwritable it still ends 1 and says once that it did not record.
6. `bx --flow compare` on the pc6 marker with fixture records: equal windows, the work mix of
   each, an interval for each difference.

## 12. The one-off reading of what is left (evidence)

Read once on 2026-12-10 by the coordinator, with the reference implementation of section 8, from
the remote queue's log with the integrator's accounts (6,321 records), this workstation's bx jobs
with their logs and `peaks.tsv` (61,555 records), window 2026-12-04 00:00 to 2026-12-10 09:07 UTC
(pc6 joined at 09:07:28). Horizon: landed. Not read: the hosted runs (the reading of the API
failed on a TLS handshake timeout), and 1,043 bx jobs whose log names its machine in free text
(`# where: remote (hkl001)`), which the reading did not parse: a structured host field in bx's own
record is what section 5 asks.

### 12.1 Where the 872 changes' lead time went

Lead time per change p50/p90/max: 63s/19m02s/18h24m. On the critical paths: wait 32.6%, service
41.9%, unrecorded 25.4%.

| resource on the critical paths | wait | service | share | wait per change p50/p90/max |
|---|---|---|---|---|
| `integrator:main` (the queue and the landing) | 2d09h | 2d08h | 64.4% | 3m11s/39m02s/5h06m |
| unrecorded (no span covers it) | 45h05m | - | 25.4% | in 54 changes |
| the author (tip commit to submit) | - | 18h02m | 10.2% | - |

Constraint of the whole window: the landing queue's wait (`integrator:main`, reason queue). By day:

| day (UTC) | changes | lead p50/p90/max | queue wait on the paths | its share | unrecorded |
|---|---|---|---|---|---|
| 2026-12-04 | 63 | 11m55s/3h43m/18h24m | 43h36m | 46% | 25% |
| 2026-12-05 | 206 | 62s/31m21s/2h19m | 6h32m | 22% | 9% |
| 2026-12-06 | 131 | 46s/1m32s/4h14m | 1m52s | 0% | 71% |
| 2026-12-07 | 225 | 58s/3m37s/2h42m | 18m33s | 2% | 52% |
| 2026-12-08 | 146 | 62s/4m59s/46m11s | 29s | 0% | 15% |
| 2026-12-09 | 34 | 4m58s/8m16s/88m40s | 17m01s | 6% | 30% |
| 2026-12-10 | 67 | 8m20s/52m08s/2h07m | 7h02m | 35% | 16% |

What the unrecorded quarter is, read from the slowest changes' waterfalls: the time from a
return to the next submit of the same change. The slowest change (18h24m) was returned 38 s after
its first submit and submitted again 18h17m later; the second slowest (8h47m) was cancelled,
returned once after 1h49m of queue, and waited 3h17m in the queue on its third submit. The rework
after a return, a session's fixing of a conflict or a judgement, has no span anywhere: section 5
asks bx to open one at a return (`change.rework`, the author's, from the return to the next submit
of a change sharing its Change-Id) so the record names it. On 2026-12-06 and 2026-12-07, when the
queue barely waited, that rework was most of the lead time.

### 12.2 The machines, by USE (every bx span, the whole window)

bx's runs do not reach a change's critical path in this reading: no run carries the change it
served (no propagation), so the machines are read by USE alone. That is the second gap section 2
closes.

| machine | U | L_s | L_q | most waiting | admission wait p50/p90/max | runs | 137 (killed) | other errors |
|---|---|---|---|---|---|---|---|---|
| the workstation (runs placed here) | 77.2% | 4.87 | 0.02 | 9 | 21s/74s/9m51s | 30,276 | 41 | error 5,615, timeout 10, cancelled 4, lost 1 |
| hkl001 | 46.2% | 2.19 | 0.04 | 11 | 53s/3m08s/9m46s | 5,731 | 52 | error 1,228, timeout 4 |
| pc2 | 40.4% | 1.76 | 0.04 | 9 | 52s/5m10s/19m43s | 3,867 | 12 | error 794, timeout 2 |
| pc5 | 30.5% | 1.18 | 0.07 | 11 | 1m50s/21m57s/74m26s | 1,265 | 14 | error 274 |
| pc4 | 19.9% | 0.64 | 0.03 | 5 | 1m30s/4m43s/11m54s | 1,377 | 52 | error 260 |

The `error` counts are the commands' own non-zero exits (a failing test is a run that worked), not
bx's. bx's own steps: placement served 5.2% of the window at 0.09 at once; the transfer, the
admission's round trip and the conclusion were each under 0.2%.

### 12.3 Whether the record is whole

Little's law held for every resource read from spans (L against lambda W within 3%), so the spans
that exist are consistent. The findings: 14 bx jobs and 1 run began and never ended (lost); and
the queue's own length (its log's count of the items open, 0.934 on average) is 43% apart from the
items' L_q (0.533). The gauge counts the item being landed as well as the ones waiting, so it is
the queue's L, not its L_q; the reading paired it with L_q, and the departure is that pairing.
Section 3's gauge therefore names what it counts (in the system, or waiting), and the check pairs a
gauge with L or with L_q by that name.

## 13. References

- B. H. Sigelman, L. A. Barroso, M. Burrows, P. Stephenson, M. Plakal, D. Beaver, S. Jaspan,
  C. Shanbhag. Dapper, a Large-Scale Distributed Systems Tracing Infrastructure. Google
  Technical Report dapper-2010-1, 2010. (Traces, spans, parents, annotations; always-on, low cost.)
- OpenTelemetry Specification: Tracing API (spans, span kinds, links, status), Context
  Propagation, and the semantic conventions; W3C Trace Context Recommendation (`traceparent`).
- J. D. C. Little. A Proof for the Queuing Formula: L = lambda W. Operations Research 9(3), 1961;
  and J. D. C. Little, S. C. Graves, Little's Law, in Building Intuition, Springer, 2008
  (measurement use and boundary effects).
- L. Kleinrock. Queueing Systems, Volume 1: Theory. Wiley, 1975. (Wait and service, W = Wq + Ws.)
- B. Gregg. Thinking Methodically about Performance. ACM Queue 10(12), 2012 (the USE method).
- E. M. Goldratt, J. Cox. The Goal. North River Press, 1984 (the theory of constraints).
- J. E. Kelley, M. R. Walker. Critical-Path Planning and Scheduling. Eastern Joint Computer
  Conference, 1959 (the critical path method).
- Z. Zhang, M. K. Ramanathan, P. Raj, A. Parwal, T. Sherwood, M. Chabbi. CRISP: Critical Path
  Analysis of Large-Scale Microservice Architectures. USENIX ATC 2022 (the critical path of a span
  tree).
- D. G. Reinertsen. The Principles of Product Development Flow. Celeritas, 2009 (queues as the
  cost of flow; work in progress).
- N. Forsgren, J. Humble, G. Kim. Accelerate. IT Revolution, 2018 (lead time for changes as the
  measure of delivery).
- A. K. Wagner, S. B. Soumerai, F. Zhang, D. Ross-Degnan. Segmented regression analysis of
  interrupted time series studies in medication use research. Journal of Clinical Pharmacy and
  Therapeutics 27(4), 2002; J. L. Bernal, S. Cummins, A. Gasparrini. Interrupted time series
  regression for the evaluation of public health interventions: a tutorial. International Journal
  of Epidemiology 46(1), 2017.
- B. Efron, R. J. Tibshirani. An Introduction to the Bootstrap. Chapman & Hall, 1993.
