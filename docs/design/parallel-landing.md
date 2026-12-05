# Parallel landing: an item waits only for the items it conflicts with

Status: design, 2026-12-05, branch `landpar-1205`. The structure is bx RFC 0083 (sections 4.2 to
4.4); this note is what this repository declares so the queue can compute it.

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

`[land] checks = "land"`: the integrator judges each candidate with this bundle, which gives bx a
results file per candidate. With that file bx replaces the predicted reach with the exact one, and
blames a failure on the items that reach the failed unit (4.2, 4.6). `checks` names the landing
bundle, so `reach` is not needed as well.

The planner is `scripts/lib/land_plan.py`. Its units are the presubmit lanes (two-tier
verification, section 4) whose digest D(L, t) moved between `BX_LAND_BASE` and `BX_LAND_TIP`:
`lane_digest.select`, the selection `verify-once.sh --tier presubmit` already makes. It writes no
second input list:

- **name and argv**: those of the lane's `[checks.ci]` unit (`runci_plan.unit`), so the two bundles
  run the same command.
- **D lanes** (69 presubmit today): `cache = true`, with `inputs` being the exact paths of
  `lane_digest.record`:
  - the tracked files of the lane's cargo closure, its executed lines and its `decl` globs;
  - the scripts its spec names;
  - the environment files its digest reads (the toolchain pin, `bx.toml`, the oracle pins).

  These are the units that make two items touching the same crate conflict, and keep two disjoint
  items apart.
- **E lanes** (83 presubmit): `cache = false` and no `inputs`. Their verdict also depends on
  what the machine provisions, which bx's key does not hold. That is why `[checks.ci]` keeps no
  verdict, and why D(L, t) of an E lane holds the machine's identity. They are reached by every
  item, cost a re-run on a combined tree, and order nothing.
- The bundle's platform names `arch`, because bx refuses a cached set without it.
- A unit with `inputs` runs in a copy of them with its reads followed (bx RFC 0020, 5.2). A read
  that `lane_digest` missed makes the unit unmeasured, and it runs again on the whole tree,
  uncached. `bx --checks land --learn <unit>` names the read, and the fix goes into the lane's
  `decl` (`lane_input_closure.py` is the audit for that).

Opaque and postsubmit lanes are not in the bundle: they are judged on main after the landing
(postsubmit), as they are today.

**This moves the presubmit tier from the author's branch to the queue's candidate**: the tree
that lands is the tree that was judged (the Not Rocket Science Rule). The author's
`verify-once.sh --tier presubmit` plans through the same planner, so a D unit the author already
passed at the same inputs is a cache hit in the queue. **Decision for the coordinator:** this is
the alternative to `reach = ["land"]` with the hook still judging. In that variant the units the
reach is computed from would be units no landing runs, and the conflicts they make would protect
nothing the queue judges.

## 4. The pre-push hook keeps what is per push and cheap

The hook still runs on the landing push.

- **Publication** (it judges the push, not the tree): 0r, 0q, 0p, 0 (confidential vocabulary),
  0b and 0b2 (home paths), 0c (identities).
- **Per push**: 1, the schema pin over the pushed commits (its subject is the range), and 2c, the
  previous hosted verdict (network).
- **Repository gates that read the whole tree**: 2 (validate-workspace), 2b (cross-impl proof
  audit, when a claim moved), 2f (upstream citation form), 2c2 (lane C0d) and 2c3 (count guards
  from the cache). Each takes seconds.

As units, the whole-tree gates would reach every item, so they would add no conflict and would
cost bx's fixed overhead (40 to 300 s, measured 2026-12-04) on every candidate. So they stay in
the hook. A refusal by the hook on the landing push counts as the candidate's failure (RFC 0024,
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
fair share (RFC 0083, 4.7), and its local work is the hook's publication and whole-tree gates
(seconds). Four candidates bound the queue's fleet share. Raise the window when
`bx --land-queue --stats` shows items waiting on the window rather than on a conflict.

## 7. Steps and acceptance

1. This note.
2. `scripts/lib/land_plan.py` with its selftest (D, E and unmoved lanes; argv equal to
   `[checks.ci]`'s; exact inputs equal to `lane_digest.record`'s), and `[checks.land]` with its
   platform.
3. `file-round`'s exact inputs.
4. `[land] checks = "land"`, `window_max = 4`, and the hook's header saying which gates moved.
   This item changes `[land]`, so it conflicts with everything and lands alone.
5. `verify-once.sh --tier presubmit` plans through `land_plan.py`.

Acceptance: `bx-fleet land reach` on two open items that touch disjoint crates shows disjoint
reaches; on two items that touch the same crate it shows a shared unit (the D lane of that crate).
`bx-fleet land independence` over the landings after step 4 shows the waits by kind falling from
"everything" to "paths", "unit" and "derive".
