# A bx request: a [land] stamp folded into the merge

Status: design, 2026-12-04.

The bx change that `docs/design/ledger-entry-at-author-time.md` depends on: a stamp run in the
integrator's worktree and folded into the merge commit.

## 1. What

A `[land]` key that runs one command in the integrator's own candidate worktree after the item
is put on the base, and folds what it changes into the candidate's last commit (the merge
commit under `strategy = "merge"`). It is neither a fleet action nor a separate commit.

## 2. Why

wz files a ledger round per item with `derive = ["file-round"]`. Each derive is
`bx --actions` on the fleet (minutes of fixed cost, `land/attempt.rs` `run_actions`) plus a
hooked derived commit, inside the queue's serial section. mnemosyne Round 1349 moves the entry
into the author's commit under a content id. What remains for the integrator is one O(landed)
write: stamp each new entry's round (`seq`). `derived = "commit" | "return"` cannot express
"fold a local step into the merge".

## 3. Interface

```toml
[land]
stamp         = "bash scripts/stamp-round.sh"   # run by the platform shell at the worktree root
stamp_outputs = ["docs/.atomic/**"]             # the only paths it may change
```

- When: after the put (merge or picks), before `derive` and the checks. On a rebased or
  re-merged candidate it runs again on the new candidate.
- Where: in the integrator's worktree, as the queue's user, with the environment the integrator
  gives `derive` (`as_the_queue`, `gives_its_bx`). It is never dispatched.
- Result:
  - exit 0 with no change: nothing happens;
  - exit 0 with changes inside `stamp_outputs`: `git add` those paths and
    `git commit --amend --no-edit` of the candidate's last commit. The amend passes the
    repository's commit hooks, and wz's pre-commit proves a stamp-only diff cheaply;
  - a refused amend, a non-zero exit, or a change outside `stamp_outputs`: return the item as
    `stamp-failed` with the paths or the exit status. Reset the worktree and push nothing.
- Account: one line per run in the attempt's log (`land: stamp: <cmd>: <n> path(s), amended`).
- Lease and stop: under the same watch as `derive`.
- Both `stamp` and `derive` may be declared; stamp runs first.

## 4. How wz verifies it

1. A rehearsal queue (`[land] ref` = a scratch branch) with two items, each adding one ledger
   entry. Expected: both land, each merge commit carries its entry with `seq` = high water + 1, no
   commit beyond the merges, and the account shows `stamp`, no `derive` and no fleet action.
2. A stamp that writes outside `stamp_outputs`: the item returns as `stamp-failed`, naming the path.
3. A stamp that exits 1: `stamp-failed`, nothing pushed.
4. Re-merge after a base move: the stamp runs again and numbers from the new high water.
5. Timing: the stamp's share of an attempt, before and after, read from the account.
