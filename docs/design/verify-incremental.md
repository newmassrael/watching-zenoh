# Incremental verification: every action keyed by what it reads, a red batch split by digest

Status: design, 2026-12-10, branch `verifyinc-1209`. Owner ruling: "ignore cost, the most
long-term correct, textbook, ultimate structure" for the slow landing of a batch. Section 9 is the
order of the work; section 8 is what bx would need, asked of the bx session and not of this tree.

## 1. The defect, measured

Batch 33 (thirteen lanes merged on one branch) ran `bash scripts/verify-once.sh` four times. The
second run compiled the 304 build shapes of the lanes it was to run and one of them failed, so no lane
ran. After the repair the fourth run compiled all 304 shapes again (6797 s) and then ran 158 lanes.
One failed shape cost the whole shape step a second time, although the repair moved the inputs of a
few shapes only.

Two other causes of the wall time were bx's, not this tree's, and are named so that a measurement
after this work is not read as theirs:

- **The class of the work.** `verify-once.sh` ran its bx calls as `interactive` work (bx's default,
  weight 2 in the fleet's fair queue, bx RFC 0046, 4), although its receipts are what a landing is
  judged by. It now exports `BX_CLASS=land` (weight 4) once its plan is made, and a plan or a check a
  person only reads runs no bx and sets no class (section 9, step 7).
- **A batch asked back.** When a machine asked a batch back for a higher-ranked run (bx RFC 0090,
  4.6), the batch's unstarted units went straight back into the queue and the yielded batch still
  counted as a place of its set. bx fixed it in its commit df8758a6 (RFC 0090 4.6 amended
  2026-12-10): the unstarted units wait again with no try spent, and the set queues anew.

## 2. What a verdict is keyed by today (read from the source)

- **A lane** is keyed by D(L, t) (`scripts/lib/lane_digest.py`, "What the digest holds"): its spec,
  its env and the listing of its inputs, the cargo closure of what it builds among them. Its receipts
  live under `<git common dir>/wz-receipts/<lane>/<d[0:2]>/<d>/` (`gate_ledger.py` `digest_dir`,
  `write_receipt`, `receipts`). The commit, the branch and the merge are not in the key, so a
  lane whose inputs a re-merge left alone keeps its pass. The lanes of batch 33 behaved so: the
  158 of the fourth run had never run, because the second run stopped before them.
- **A build shape** is keyed by nothing. `scripts/preflight-shapes.sh` asks `gate_ledger.py plan`
  for the lanes to run, reads their shapes (`preflight_shapes.py units`) and hands every one of them
  to `bx --checks preflight`. What a shape's run says is printed (`report`) and its seconds kept
  (`record`, machine-local history), and its verdict is kept nowhere. So every run of the shape step
  compiles every shape of every lane that has no pass, whatever was compiled before. That is the
  defect of section 1.
- **`--only-red`** selects the lanes whose receipts at their CURRENT digest stand failed
  (`gate_ledger.make_plan`, mode `only-red`). A repair moves the digest of the lane it repairs, and
  at the new digest there is no receipt: the lane drops out of the plan, the plan is empty, and
  `verify-once.sh --only-red` prints "nothing to run; every lane the branch moved has a pass". The
  repaired lane was never judged. That is a false pass, and it is why a repair is re-run with the
  default mode and pays for every lane not yet judged.

## 3. The structure: verification as a build of content-addressed actions

A verdict is the output of an action, and an action is a function of what it reads. A build system
that records, for each action, the hash of its command and of the content it read, and reuses an
output whose key it finds, is a build system with constructive traces ("Build Systems a la Carte",
Mokhov, Mitchell and Peyton Jones, 2018; Bazel's action cache; Nix's derivations). Such a system
rebuilds after a failure exactly the actions whose key the repair moved and the failed ones, and it
never asks which commit, branch or merge the tree came from.

This tree already has that for lanes. It is extended to the second kind of action, the shape, with
the same store, the same verdict rules and a key defined the same way:

| action | key | store | selection |
|---|---|---|---|
| lane L | D(L, t), `lane_digest.py` | `wz-receipts/<lane>/` | no pass at D(L, t) |
| shape s | S(s, t), `lane_digest.build_digest` | `wz-receipts/shapes/` | no pass at S(s, t) |

Both keys must be SOUND (RFC 0001, 4.4): the inputs listed are a superset of what the action reads,
so equal keys give equal verdicts. A key may be wider than what is read (that costs a run), never
narrower (that reuses a pass a change could break).

## 4. S(s, t): the key of one build shape

A shape is one compile-only cargo command (`preflight_shapes.py`, `Shape`). Its key is

    S(s, t) = SHA-256 of the canonical record {"schema": "wz-build-digest/1", "spec", "env", "inputs"}

- **spec**: the unit's argv as bx runs it (directory, environment words, every cargo word with the
  lints and the target selectors), and the blob of the program that runs it.
- **The runner is its own program.** Today a unit runs `preflight_shapes.py run-shape`, so the
  runner's identity would be the whole reader, which changed about twenty times in the last two weeks for
  reasons that move no verdict. The run is moved to `scripts/lib/shape_runner.py`, a program of its
  own that imports nothing of the tree; its blob is in every shape's key, and a change to the reader
  moves no shape. This is the action's tool declared as an input, as Bazel declares a tool.
- **env**: the toolchain pin's blob and what the planning machine's pinned toolchain reports
  (`rustc -vV`, `cargo -V`, `cc --version`, `python3 --version`), as for a lane
  (`lane_digest._env`), without the machine's identity.
- **inputs**: the listing `lane_digest` makes for a lane, restricted to this one call:
  1. the cargo closure of the packages the call builds (`lane_digest`'s reading of the call, then
     `lane_graph.inputs` with the features the call asks), with the workspace's own files (root
     manifest, lock, toolchain pin, cargo configurations);
  2. of a package built only as a dependency, the sources without their test-only items and no test,
     bench or example (`lane_graph.test_free`), so a test edit moves only the shapes that compile
     that package's tests;
  3. **what the closure names outside itself** (`lane_graph.named_reach`, new): every tracked file
     below a place a kept source's string literal, a `mod` or a dependency manifest's string may
     name, read whole and followed until nothing new is named. This is how
     `include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../out/wz-codecs/", ...))` reaches the
     generated sources under `out/`, and a build script reaches a file by its path. The package
     closure alone does not hold them: `lane_graph.inputs` of `wz-codecs` lists 27 paths and none
     under `out/`. Without this the key would be narrower than the build, and a regenerated source
     would inherit a pass;
  4. the submodule pins and the lock entries of the closure.
  A call the reader cannot resolve (a computed manifest, an unknown package) is keyed by the whole
  tree: it is reused only on the same tree, never wrongly.

S(s, t) is narrower than D(L, t) of the lane that makes it: a lane holds every call it makes and the
scripts it runs; a shape holds one call. A change to a script moves the lane and no shape; a change
to one crate moves the shapes whose closure holds it and no other.

## 5. The shape store and its verdicts

Receipts of shapes live in the lane store's tree, under `wz-receipts/shapes/<d[0:2]>/<d>/`, written
by link(2) under the SHA-256 of their bytes, as a lane's are (`gate_ledger.publish`). A receipt
holds the shape's name, its digest, the call it keys (directory, manifest, packages, features), its
verdict, the exit, the host bx ran it on, the commit it was judged at and the time.

- **pass**: exit 0. **fail**: another exit. **unmeasured**: no result, or exit 3, the machine has no
  standard library for the shape's target (`NO_TARGET`); it is no verdict and is run again.
- The standing rules are the lanes' (`gate_ledger.standing`): a digest that holds a pass and a fail
  is flaky, never inherited, and a run at it cannot clear it.
- The store is advisory, as for lanes: it spares a run, and nothing that admits a candidate to main
  reads it.

## 6. Selection after a red

- **The shape step** compiles, of the shapes of the lanes about to run, those with no pass at their
  S(s, t). After a red it compiles the failed shapes and the shapes the repair moved, and prints every
  other with the commit its pass was judged on. Because the selection is by key and not by mode, it is
  the same under `--only-red`, `--all` excepted (`--all` compiles every shape of the lanes).
- **`--only-red` for lanes** becomes: the failed units and the units whose digest moved. A lane runs
  when its receipts at its current digest stand failed, or when it has no verdict at its current
  digest and this line of history judged it at other inputs (`gate_ledger.line_verdict`: its newest
  measured receipt whose commit is the head or an ancestor of it). A lane the repair moved is still
  red until a run at its new digest passes, so the false pass of section 2 is gone, and a lane the
  line passed and a later commit moved is judged again at its new inputs. A lane this line never
  judged is left to the default mode; a receipt of a branch the head does not contain says nothing.
- **`--keep-going`** (verify-once): when a shape fails, the lanes none of whose shapes stands failed or
  flaky at its key run (`preflight-shapes.sh --held-out`, `gate_ledger.py without`), and the run
  still ends 1. Without the flag the rule stays the owner's of 2026-12-05: no lane runs while a shape
  fails.

With these, the four runs of batch 33 would have been: run 2 compiles 304 shapes, 303 pass and are
kept; run 4 compiles the one failed shape and the shapes the repair moved, then runs the lanes.

## 7. A red batch is split by digest, and the passing part lands

An integration batch is base B with members m_1..m_n merged on it in order (each a second parent of
a merge on the batch's first-parent line). When the batch is red, RFC 0001 6.3 gives the order, and
`scripts/lib/batch_bisect.py` makes it a plan:

1. **The red units.** The lanes whose receipts at their digest at the batch head stand failed, and the
   shapes whose receipts judged at the head failed. Each is named with its key at the head.
2. **Culprit by digest.** For each member m_i the candidate B+m_i is made as a commit object
   (`git merge-tree --write-tree`, `git commit-tree`; no checkout, no ref). Member m_i is a suspect
   of a red unit U when it moves U's key: K(U, B+m_i) differs from K(U, B). B is green on U (it was
   admitted), so a member that moves no red unit cannot be its cause on its own.
3. **The clean candidate.** The members that are suspects of no red unit are merged on B in the
   batch's order (a member whose merge conflicts there joins the suspects). For each red unit the
   plan reads its key at the candidate: equal to its key at B is green by B's admission; equal to a
   key with a pass is inherited; equal to the failing key is red without a run (an interaction the
   clean members carry together, which moves them to the suspects and the candidate is made again).
   The candidate is then an ordinary branch: `verify-once.sh` on it runs only what has no pass at
   its keys (most were judged on the batch), and `land.sh` lands it.
4. **Bisection of the suspects.** Where a red unit has several suspects, they are halved in batch
   order; the next candidate is the clean candidate with the first half. Its red units' keys again
   decide what needs a run: a key that equals the failing key is red with no run. This is sound for
   one D lane or one shape where B is green on it and no later suspect touches its inputs again
   (RFC 0001 6.3, item 2); elsewhere the plan says the order is a guess and the run decides.

`bash scripts/verify-once.sh --bisect` prints that plan for HEAD against `--base`: the red units, each
member's suspicion with the key that moved, the clean candidate's commit and the commands that judge
and land it, and the next halving.

## 8. What bx would need (for the bx session)

None of sections 4 to 7 needs bx: the receipts are this tree's, and the candidate is an ordinary
item. Splitting the queue's own batches would need:

1. **Batch items and their bisection in `bx --land`.** RFC 0024 4.7b judges prefixes, and a red
   prefix returns its front unit only when every prefix holding it failed. A queue that takes several
   items in one candidate needs, on red: the failing units of the results file, the reach of each item
   (RFC 0083, 4.2) to name the suspects, the candidate of the items that reach no failing unit judged
   and landed first, and the suspects halved in queue order. The culprit report of RFC 0001 6.3 items
   1 and 2 is the same computation.
2. **The judgement reads the repository's receipts by key.** The integrator would ask the repository's
   planner (`gate_ledger.py plan`) which units have no pass at their keys on the candidate, so a
   candidate whose units were judged in the batch runs nothing again. RFC 0083 4.2 runs the planner
   with `BX_LAND_BASE` and `BX_LAND_TIP`; RFC 0066 4.4 does not pass them to a confined plan
   (`parallel-landing.bx-request.md`, item 1, withdrawn with its steps). This would need it again.
3. **Shapes in the queue.** `[checks.preflight]` units would carry their S(s, t) as the unit's key
   (bx RFC 0020: a unit with a key and `cache = true`), which needs the shorthand declaration's
   `arch` (`parallel-landing.bx-request.md`, item 2).

## 9. Steps (each a commit; each selftest case written red first)

1. This document.
2. `lane_graph.named_reach`: the files a closure names outside itself. Red first: a fixture crate
   whose source `include!`s a file two directories up is not listed.
3. `lane_digest.build_record` and `build_digest`: S(s, t). Red first: a change to a file the call
   names outside its package moves the key; a change to another crate's file does not; a change to a
   dependency's test does not; an unknown package is keyed by the whole tree.
4. `scripts/lib/shape_runner.py`: the run of one shape, moved out of `preflight_shapes.py`.
5. The shape store (`gate_ledger.py`: `shape_receipts`, `write_shape_receipt`) and
   `preflight_shapes.py select` and `receipts`; `preflight-shapes.sh` keeps a verdict per shape and
   compiles only shapes with no pass. Red first: a shape with a pass at its key is not selected; a
   failed one is; a shape the repair moved is.
6. `--only-red` by lineage (`gate_ledger.make_plan`). Red first: a lane failed at its old digest and
   moved by the repair is in the plan.
7. `verify-once.sh --keep-going`, and its bx calls as landing work (`BX_CLASS=land`). Red first: a
   part of a held lane is not left out; a run whose text sets no class, sets it before the plan's
   exit, or calls bx before it, is refused (`gate_ledger.land_class_problems`, held against the
   script itself).
8. `scripts/lib/batch_bisect.py` and `verify-once.sh --bisect`. Red first: the members read off every
   commit of the range; the second half halved; a failing key read as green; a member that needs
   another applied to the base alone; a candidate's key equal to the base's read as anything else.

## 10. Measurement (run by the coordinator, through bx)

On a batch branch with one shape made to fail and then repaired in one crate:

    bash scripts/preflight-shapes.sh --plan                 # before: every shape; after: the counts
    bash scripts/verify-once.sh                              # red at the shape step; receipts kept
    # repair in one crate, commit
    bash scripts/preflight-shapes.sh --plan                  # shapes to compile, shapes inherited
    bash scripts/verify-once.sh                              # the shape step's seconds (lap "shapes")
    bash scripts/verify-once.sh --bisect                     # on a red batch: the split

The before figure is the 6797 s of batch 33's fourth run for 304 shapes. The after figure is the
shape step's seconds of the run after the repair, and its count of compiled shapes; the plan prints
both.

## 11. Not done here, and why

- **The lane key has the gap of 4.3 too.** `lane_graph.inputs` does not follow what a closure names
  outside itself, so D(L, t) of a lane that builds `wz-codecs` does not list `out/wz-codecs/` unless
  the lane names it. Giving D(L, t) `named_reach` moves every lane's key once and needs the Rust
  port's digest (`tools/wz-verify/wz-plan`, `wz-plan parity`) moved in the same change; it is filed
  as its own item.
- **The Rust port of the ledger** (`tools/wz-verify/wz-plan/src/ledger.rs`) is not on the path of
  `verify-once.sh` and keeps the old `--only-red`; it is not parity-checked (`parity.rs` compares
  `lane_digest.py` only).
