# Parallel landing: an item waits only for the items it conflicts with

Status: steps 2 to 5 of section 7 withdrawn on 2026-12-05 (section 8); step 6 is open. The
structure is bx RFC 0083 (sections 4.2 to 4.4); this note is what this repository would declare so
the queue can compute it.

## 1. The defect, measured

`bx-fleet land independence` over the last 50 landings: "waits by kind: everything 435". Every
item waits for every item before it, so the queue lands by prefixes (bx RFC 0024, 4.7b), one at a
time (`window_max = 1`). The cause is RFC 0083's principle 5: the landing is judged by the
pre-push hook and `[land]` names no bundle the queue can plan dry, so bx cannot tell what an item
reaches, and an item it cannot read conflicts with everything.

## 2. What bx computes from what we declare

For an open item X on the target's value R, bx plans the landing bundle dry at R and at R+X
(`bx --checks <bundle> --keys`) and compares the units by name. X reaches a unit whose key differs,
or that only one plan has. Two items conflict when (RFC 0083, 4.3):

1. the paths they change overlap (with the outputs of the derive actions they reach);
2. they reach a common unit;
3. they reach a common derive action;
4. either changes `[land]`.

A unit with no `inputs` (its key is the whole tree), one whose argv names a commit or range, or one
with `cache = false` is reached by every item and causes NO conflict (principle 4,
`land/reach.rs` `Every`): it only runs again on a combined tree. Conflicts therefore come only
from units that are cached and keyed by narrow inputs. Those units are what this note has to
declare.

## 3. The landing bundle `[checks.land]`

`[land] checks = "land"` (coordinator, 2026-12-05): the integrator judges each candidate with this
bundle, which gives bx a results file per candidate. With that file bx replaces the predicted reach
with the exact one, and blames a failure on the items that reach the failed unit (4.2, 4.6). The
alternative, `reach = ["land"]` with the hook still judging, would compute reach from units no
landing runs, so the conflicts would protect nothing the queue judges.

The planner is `scripts/lib/land_plan.py`, and it is the only one: `verify-once.sh --tier
presubmit` plans through it as well. It selects with `gate_ledger.make_plan` (mode `changed`,
tier `presubmit`), which is the selection `verify-once.sh` already makes over `lane_digest`. A
presubmit lane is planned when its digest D(L, t) differs between the merge base of the base and
the head:

- the base is `BX_LAND_BASE` (the target's value R) and the head is `BX_LAND_TIP` (the
  candidate), or `--base` and `--head` for an author's run;
- a lane the quarantine list holds at its digest is left out: it is an observation that never
  blocks (RFC 0001, 8.3), and postsubmit observes it;
- a lane with a receipt at its digest is still planned: in the queue, bx's cache decides what runs.

It writes no second input list:

- **name and argv**: those of the lane's `[checks.ci]` unit (`runci_plan.unit`), so the two bundles
  run the same command.
- **D lanes** (69 presubmit today): `cache = true`, with `inputs` being the paths
  `lane_digest.record` hashes:
  - the tracked files of the lane's cargo closure (manifests and `Cargo.lock` among them), its
    executed lines and its `decl` globs;
  - each submodule it reads, as `<path>/**`;
  - the scripts its spec names;
  - the files every unit runs through or its digest reads: `scripts/run-ci.sh`, the planner, the
    hosted workflows, `scripts/lib/lanes.toml`, the toolchain pin, `bx.toml` and the oracle pins.

  `lane_digest` hashes only the definitions a lane runs from `scripts/run-ci.sh` and only the
  `[tools.*]` tables of `bx.toml`. A bx key holds whole files, so an edit anywhere in those files
  reaches every D lane. These are the units that make two items touching the same crate conflict,
  and keep two disjoint items apart.
- **E lanes** (83 presubmit): `cache = false` and no `inputs`. Their verdict also depends on
  what the machine provisions, which bx's key does not hold. That is why `[checks.ci]` keeps no
  verdict, and why D(L, t) of an E lane holds the machine's identity. They are reached by every
  item, cost a re-run on a combined tree, and order nothing.
- A unit with `inputs` runs in a copy of them with its reads followed (bx RFC 0020, 5.2). A read
  that `lane_digest` missed makes the unit unmeasured, and it runs again on the whole tree,
  uncached. `bx --checks land --learn <unit>` names the read, and the fix goes into the lane's
  `decl` (`lane_input_closure.py` is the audit for that).
- The machine part of a D lane's digest (`rustc`, `cargo`, `cc` and `python3` versions) is not
  in bx's key. The toolchain pin is an input, so `rustc` and `cargo` follow the tree. `cc` and
  `python3` are the fleet's, as they are for every cached set of bx.

Opaque and postsubmit lanes are not in the bundle: they are judged on main after the landing
(postsubmit), as they are today.

**This moves the presubmit tier from the author's branch to the queue's candidate**: the tree
that lands is the tree that was judged (the Not Rocket Science Rule). The author's run plans
through the same planner and the same bundle, so a D unit the author already passed at the same
inputs is a cache hit in the queue.

### Two prerequisites in bx

Both are filed in `parallel-landing.bx-request.md`. Until both are met, `[land]` keeps the hook's
judgement (step 5 waits for them).

1. **The plan does not see `BX_LAND_BASE` and `BX_LAND_TIP`.** RFC 0024 and RFC 0083 (4.2, step 4)
   run the planner with them. RFC 0066 (4.4) gives a confined plan only a fixed list of variables,
   and no `BX_*` (`confine.rs` `environment`, `CARRIED`). `land_plan.py` refuses to plan without
   a base, so the dry plan fails and the item conflicts with everything. It does not guess a base.
2. **A shorthand declaration has no `arch`.** `bx.toml` is in the shorthand form, which bx reads as
   a `linux` platform of any architecture (`Shorthand::as_declaration`). A kept verdict needs
   the platform's `arch` (`verdicts.rs` `platform_properties`). Without it no unit gets a key, so
   every unit is uncached, reaches everything, and orders nothing.

## 4. The pre-push hook keeps only what no land unit judges

The hook still runs on the landing push. It keeps:

- **Publication** (it judges the push, not the tree): 0r, 0q, 0p, 0 (confidential vocabulary),
  0b and 0b2 (home paths), 0c (identities).
- **Per push**: 1, the schema pin over the pushed commits (its subject is the range), and 2c, the
  previous hosted verdict (network).
- **What only this clone can judge**: 2f, the citation form against the machine's upstream
  checkout (`--resolve-if-pinned`), and 2c3, the count guards read from this clone's cache
  (`--cached-only`). No lane judges either at presubmit, so neither runs twice.

It drops the gates a presubmit lane of the bundle already judges, so nothing runs twice:

| Gate | What it runs | The lane that judges it |
|---|---|---|
| 2 | `validate_once.py` (validate-workspace) | A |
| 2b | `audit-crossimpl-proof.sh`, when a claim moved | A4 |
| 2c2 | `run-ci.sh --layer C0d` | C0d |

A refusal by the hook on the landing push still counts as the candidate's failure (RFC 0024,
4.7b, 8).

## 5. The `file-round` derive action

Today its inputs include `scripts/lib/**`, so every item that changes any library script reaches
`derive:file-round`, and all such items conflict with each other. The inputs become exactly what a
filing reads to write its output:

- `docs/rounds/pending/**`, `docs/.atomic/**`, `mnemosyne.toml`;
- `scripts/file-round.sh`, `scripts/append-round.sh`, `scripts/lib/ledger-round.sh`;
- `scripts/lib/round_descriptor.py` and the modules it imports, `scripts/lib/home-path-scan.sh`,
  `scripts/lib/tree_citation_gate.py`, `scripts/lib/round_prose_shape.py`, and the gate
  `scripts/wz-verify.sh` runs for the prose.

The list is checked with `bx --action file-round --trace`. The outputs stay `docs/.atomic/**` and
`docs/rounds/pending/**`. Only an item that carries a descriptor, mutates the store or edits
those scripts reaches it. Two such items conflict, and should: the round number depends on their
order.

Residue: the citation checks of the round's prose read the files the prose cites, which are not
inputs. Those citations were checked at author time by `land.sh`. `ledger-entry-at-author-time.md`
deletes `file-round`, and the residue with it. The ABI file action gets the same treatment when
its lane lands.

## 6. The window

`window_max = 4`, `window_floor = 1`. The limit of 1 was set because the hook was heavy and ran on
shared workstation cores. A candidate's heavy work is now fleet units placed under the queue's
fair share (RFC 0083, 4.7), and its local work is the hook's publication and per-push gates
(seconds). Four candidates bound the queue's fleet share. Raise the window when
`bx --land-queue --stats` shows items waiting on the window rather than on a conflict. The window
moves in its own last commit, after the checks are proven: that commit edits `[land]`, so it
conflicts with everything anyway.

## 7. Steps and acceptance

1. This note.
2. `scripts/lib/land_plan.py` with its selftest, and `[checks.land]`.
3. `file-round`'s exact inputs.
4. `verify-once.sh --tier presubmit` runs `bx --checks land` through `land_plan.py`, so an
   author's D passes are kept where the queue looks them up.
5. After both bx prerequisites (section 3): `[land] checks = "land"`, and the hook drops gates 2,
   2b and 2c2 (section 4). This item changes `[land]`, so it conflicts with everything and lands
   alone.
6. `window_max = 4`, alone.

Acceptance, measured by the coordinator once step 5 runs:

| What | Expected | Measured |
|---|---|---|
| `bx-fleet land reach` on two open items touching disjoint crates | disjoint reaches | |
| the same on two items touching one crate | a shared unit, the D lane of that crate | |
| a D lane the author passed with `verify-once.sh` | a cache hit in the queue | |
| time per item, before (hook judgement, window 1) and after | | |
| `bx-fleet land independence` waits by kind | "everything" replaced by paths, unit, derive | |

## 8. Steps 2 to 5 withdrawn (owner decision 2026-12-05)

The owner ruled that local verification and landing each finish in under five minutes and that,
but for a few checks, automated verification runs only on hosted CI. The queue therefore runs no
lane: `[land]` names no checks and its judge is the pre-push hook cut to the publication, pin and
SSOT gates (`two-tier-verification.md`, section 11). Withdrawn with that:

- steps 2, 4 and 5: the landing bundle `[checks.land]` judged presubmit lanes in the queue, which
  the ruling moves to hosted CI, and section 4's split of the hook is replaced by the cut one;
- the two requests of `parallel-landing.bx-request.md`, which only the bundle needed;
- step 3, `file-round`'s exact inputs. Its use was reach (section 5). A shorter derive is not
  what the queue's record shows: over the 161 landings it holds (2026-12-02 to 2026-12-05) the
  derive phase took 125 s median and 317 s at the 90th percentile, a landing with nothing to
  derive spent about as long between its candidate and its push (193 s median, against a 75 s
  judge and push), and `abi-file` wrote nothing in any of them. The phase is the fixed cost of
  two remote actions, not the size of their inputs.

Step 6, the window, is not withdrawn; it is measured again once the derive phase is shortened.
