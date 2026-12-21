# Request to bx: a post-landing step and a confirmation on another machine

Status: design, 2026-12-05.

Two things watching-zenoh asks of bx. Design: `scripts/postsubmit.sh` and `scripts/lib/postsubmit.py`
(the postsubmit tier: every lane of a new tip of main judged once, by digest, its culprit and its
flakes found).

## 1. `[land]` runs a command after a landing, in the submitter's clone

### What

A `[land]` key naming one command that runs after an item of this clone has landed, in this
clone, with the new tip of the target as an argument:

```toml
[land]
after = "bash scripts/postsubmit.sh --tip {tip}"   # run by the platform shell at the clone's root
```

- When: once per landing push that took an item submitted from this clone, after the push was
  confirmed (bx RFC 0024, 4.6), not before; never for an item returned.
- Where: in the clone that submitted the item (`bx --land` there waits for the landing), not in
  the integrator's: the receipts the command writes live in this clone's git directory, and the
  integrator's clone does not share them.
- Result: its exit status and its last line go to the landing's account and to what
  `bx --land` prints; a non-zero exit changes nothing about the landing.
- Several landings in a row: one run per new tip, in order; a run still going when the next
  landing arrives is not stopped, and the next waits for it.

### Why

bx RFC 0024, 4.11 declares no step after a landing. Until one exists the main session runs
`scripts/postsubmit.sh` by hand after each `scripts/land.sh` that landed, which a busy session
forgets, and a red found a day late is attributed across more landings.

## 2. A confirmation that asks for another machine

### What

`bx --checks <set> --unit <unit> --confirm <file>` runs the unit on any machine the scheduler
picks, the first run's among them. A way to ask for a machine other than the first run's:

- either `--confirm` itself prefers a machine other than the host its file's `observed` names,
  falling back to that host only when no other is a candidate and saying so in the results line;
- or an option `--avoid-host <host>` with the same fallback and the same saying.

The results line of the confirmation says whether the machine differed (`host` already names it).

### Why

A failure confirmed on the machine that failed first cannot separate the change from the machine
(a full disk, a stale cache, a port held by a leftover process). RFC 0001, 8.2 of watching-zenoh
asks for repetitions on distinct machines. wz must not pin a host (`bx --host`) for it: the
choice of machine is bx's. Until bx can be asked, wz records each run's `host` in its receipt and
says a red whose two fails ran on one machine as `red (same host)`.

## How wz verifies it

1. Request 1: a rehearsal queue (`[land] ref` = a scratch branch) with two items from one
   clone. Expected: `after` runs twice, once per new tip, in order, in the submitting clone, and
   the account shows each exit status; an item returned runs nothing.
2. Request 2: a unit that fails on its first run, confirmed with `--confirm` on a fleet of two
   candidates. Expected: the results line names the other host; with one candidate it names the
   first host and says it fell back.
