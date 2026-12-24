# Request to bx: a post-landing step and a confirmation on another machine

Status: design, 2026-12-05. Request 1 was rewritten on 2026-12-24: it runs in the integrator.

Two things watching-zenoh asks of bx. Design: `scripts/postsubmit.sh` and `scripts/lib/postsubmit.py`
(the postsubmit tier: every lane of a new tip of main judged once, by digest, its culprit and its
flakes found).

## 1. `[land]` runs a command after main moved, in the integrator

### What

A `[land]` key naming one command the integrator runs after its landing push was confirmed (bx
RFC 0024, 4.6), with the new tip of the target as an argument:

```toml
[land]
after = "bash scripts/after-landing.sh {tip}"   # run by the platform shell at the tree's root
```

- Where: in a clean checkout of the new tip the integrator keeps for it, with history and the
  remote, never in the tree of a candidate. The command may commit there and submit the commit with
  `bx --land --submit`. It never pushes the target.
- When: once for a push that moved the target. The next round does not wait for it, and it holds no
  lease. The landings that arrive while one runs are one next run, at the newest tip.
- Which command: the landed tree's own declaration, so a change of it takes effect at its landing.
- Result: when it ran, the tip, the exit status, the last line and the seconds are kept in the
  queue's record and read by `bx --land-queue --json`. A non-zero exit, or an integrator that ends
  in the middle, changes nothing about a landing; the next push runs it again.
- Its bound is a key of its own. A run past it is ended and recorded as that.
- The network: it reads GitHub's API, so it needs a credential that may read public runs and
  nothing else. Which store gives an integrator's machine that credential is bx's to answer.
  Without one the command says `unread` and changes no row.

### Why

bx RFC 0024, 4.11 declares no step after a landing. What has to follow one is then a person's to
remember, or a timer's on a machine a person set up, and neither was found to run: the reds' rows
were read by nobody for nine days (red-lifecycle.md 5a), and the records of main's runs went into
every item of the queue instead of into one. The first form of this request ran the command in the
submitter's clone. That clone may be gone when its item lands, and each submitter would run it.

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

1. Request 1: a rehearsal queue (`[land] ref` = a scratch branch) with three items, the second and
   third landing while the command of the first runs. Expected: `after` runs twice, at the first
   tip and at the third, and the record shows each exit status. An item returned runs nothing, a
   command that exits 1 returns no item, and one that submits an item runs again when it lands.
2. Request 2: a unit that fails on its first run, confirmed with `--confirm` on a fleet of two
   candidates. Expected: the results line names the other host; with one candidate it names the
   first host and says it fell back.
