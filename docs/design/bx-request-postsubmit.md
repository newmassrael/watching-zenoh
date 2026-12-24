# Request to bx: a reading a candidate files and a confirmation on another machine

Status: design, 2026-12-05. Request 1 was rewritten on 2026-12-24: a reading and its filing.

Two things watching-zenoh asks of bx. Design: `scripts/postsubmit.sh` and `scripts/lib/postsubmit.py`
(the postsubmit tier: every lane of a new tip of main judged once, by digest, its culprit and its
flakes found).

## 1. The queue takes a reading, and a candidate files it

bx answered on 2026-12-24 that it designs this as its debt 869. What follows is what wz needs of it;
the names of the keys and of the parameters are bx's.

### What

One declared command that reads outside the tree, and one derive action that files what it read:

- The reading. The queue runs the command in a clean checkout of the target's tip, with the path to
  write to and `{last}`, the landing that held the last reading. It writes one file. bx keeps the
  file in its content store under its hash, and the queue's record holds the hash and the time. No
  landing waits for a reading or fails by it.
- The filing. The derive action takes the reading as an input. The hash is chosen once, when the
  candidate is formed, and stays through the judgement. It is part of the action's key.
- A candidate that is red for what its reading brought is formed again without the reading. The
  reading is recorded as refused and no item is returned for it.
- `{last}` moves only when a landing holds a reading, so one that never landed is read again.
- The result of a reading (when, the tip, the hash, the exit status, the last line, the seconds) is
  read by `bx --land-queue --json`. Its bound in time is a key of its own.

### What the owner decides

That such a command may reach the network, and the credential it reads GitHub's API with, one that
may read public runs and nothing else. wz makes and moves no token for it. Without a credential the
command says `unread` and makes no reading.

### Why

An action's output must be a function of its inputs, and a hosted run is no input a tree declares.
A reading kept under its hash is one. The records of main's runs went into every item of the queue
for want of it, and the rows of the reds were read by nobody for nine days (red-lifecycle.md 5a).

Two earlier forms were dropped. A command in the submitter's clone would run once for each submitter,
in a clone that may be gone. A command after the push that submits an item of its own makes a
landing out of every reading.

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

1. Request 1: a rehearsal queue (`[land] ref` = a scratch branch). A reading ends while a candidate
   is judged: that candidate lands with the hash it was formed with, and the next one takes the new
   hash. A reading that does not parse is recorded as refused, and the item lands without it. After
   a reading that never landed, the next command is given the same `{last}`.
2. Request 2: a unit that fails on its first run, confirmed with `--confirm` on a fleet of two
   candidates. Expected: the results line names the other host; with one candidate it names the
   first host and says it fell back.
