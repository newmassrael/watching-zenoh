# Parallel landing of independent items

Status: design, 2026-12-05.

How the landing queue could let an item wait only for the items it conflicts with. The landing
bundle that would have told bx what an item reaches was withdrawn (section 3); the window (section
2) is open. The structure is bx RFC 0083 (sections 4.2 to 4.4); `[land]` in `bx.toml` owns the
values.

## 1. The defect, measured

`bx-fleet land independence` over the last 50 landings: "waits by kind: everything 435". Every
item waits for every item before it, so the queue lands by prefixes (bx RFC 0024, 4.7b), one at a
time (`window_max = 1`). The cause is RFC 0083's principle 5: the landing is judged by the
pre-push hook and `[land]` names no bundle the queue can plan dry, so bx cannot tell what an item
reaches, and an item it cannot read conflicts with everything.

bx computes a conflict from what a bundle declares: for an open item X on the target's value R it
plans the bundle dry at R and at R+X and compares the units by name (RFC 0083, 4.3). A unit with
no `inputs`, one whose argv names a commit or range, or one with `cache = false` is reached by
every item and causes no conflict (principle 4, `land/reach.rs` `Every`), so only cached units
keyed by narrow inputs can separate two items.

## 2. The window

`window_max = 4`, `window_floor = 1`. The limit of 1 was set because the hook was heavy and ran on
shared workstation cores (the comment on `[land]` in `bx.toml`). A candidate's local work is the
hook's publication and per-push gates (seconds), and four candidates bound the queue's fleet
share. Raise the window when `bx --land-queue --stats` shows items waiting on the window rather
than on a conflict. The window moves in its own last commit: that commit edits `[land]`, so it
conflicts with everything anyway. It is measured again once the derive phase is shortened.

## 3. Why the landing bundle was withdrawn (owner decision 2026-12-05)

Local verification and landing each finish in under five minutes, and but for a few checks
automated verification runs only on hosted CI. The queue therefore runs no lane: `[land]` names
no checks and its judge is the pre-push hook cut to the publication, pin and SSOT gates
(`two-tier-verification.md`, section 11). A bundle that judged presubmit lanes in the queue, and
the split of the hook it needed, have no place under that ruling.

The exact inputs of the `file-round` derive went with it. Their use was reach, and a shorter derive
is not what the queue's record shows: over the 161 landings it held (2026-12-02 to 2026-12-05)
the derive phase took 125 s median and 317 s at the 90th percentile, a landing with nothing to
derive spent about as long between its candidate and its push (193 s median, against a 75 s judge
and push), and `abi-file` wrote nothing in any of them. The phase is the fixed cost of two remote
actions, not the size of their inputs.
