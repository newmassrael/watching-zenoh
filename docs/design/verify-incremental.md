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

## 7. A red batch is not split here: the queue lands item by item

The first form of this work split a red integration batch by digest in this tree
(`scripts/lib/batch_bisect.py`, `verify-once.sh --bisect`): the members that move a red unit's key
were its suspects, the others were merged on the base as a clean candidate, and the suspects were
halved. It is withdrawn, and the module and the option are removed in their own commit, for three
reasons read from bx's own documents:

1. **The queue already does it, for every item.** bx RFC 0024 4.7 and 4.7b: the integrator judges
   prefixes of the queue (main and the items before each one) at once, up to a window of 20, returns
   only the item whose prefix broke, and judges again the prefixes behind it (a gate reset). That is
   a Zuul dependent pipeline. A batch made by hand (`int-*`) hides its members from that structure:
   the queue sees one item and can only return it whole, so the split had to be rebuilt here.
2. **The cause is the hand-made batch, not the lack of a split.** Without `int-*` batches each lane
   is an item of its own (section 12), the queue's prefixes are the split, and a red returns one
   lane, not thirteen.
3. **The judgement of a candidate is a cache question.** What made a re-judged candidate expensive
   was re-running what was already judged; bx RFC 0020 answers a unit whose key holds a pass from its
   result cache, and this tree's receipts do the same for `verify-once.sh` (sections 4 to 6). With
   both, judging a prefix again costs only the units its items moved.

The culprit computation by key (a member moves a red unit's key) stays true, and bx RFC 0084 4.14
makes it with what a run read instead of a declared key: "the items that reach a failed unit are the
items that changed a line of its record". It belongs to the queue, which holds the items.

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
8. (Withdrawn, section 7.) `scripts/lib/batch_bisect.py` and `verify-once.sh --bisect` were built
   and then removed: the landing queue splits by item.

## 10. Measurement (run by the coordinator, through bx)

On a batch branch with one shape made to fail and then repaired in one crate:

    bash scripts/preflight-shapes.sh --plan                 # before: every shape; after: the counts
    bash scripts/verify-once.sh                              # red at the shape step; receipts kept
    # repair in one crate, commit
    bash scripts/preflight-shapes.sh --plan                  # shapes to compile, shapes inherited
    bash scripts/verify-once.sh                              # the shape step's seconds (lap "shapes")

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
