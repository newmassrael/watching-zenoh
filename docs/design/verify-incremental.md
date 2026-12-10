# Incremental verification: every action keyed by what it reads, one lane landed as one item

Status: design, 2026-12-10, branch `verifyinc-1209`. Owner ruling: "ignore cost, the most
long-term correct, textbook, ultimate structure" for the slow landing of a batch. No lane runs
before a landing (owner, 2026-12-05 and 2026-12-10): hosted CI judges every push to main, and
`verify-once.sh` runs again only a red lane that run named, on its repair; every run this note
speeds up is such a run. Section 9 is the
order of the work; section 8 is the boundary with bx and where these keys move when bx keeps them.

## 1. The defect, measured

Batch 33 (thirteen lanes merged on one branch) ran `bash scripts/verify-once.sh` four times. The
second run compiled the 304 build shapes of the lanes it was to run and one of them failed, so no lane
ran. After the repair the fourth run compiled all 304 shapes again (6797 s) and then ran 158 lanes.
One failed shape cost the whole shape step a second time, although the repair moved the inputs of a
few shapes only.

Two other causes of the wall time were bx's, not this tree's, and are named so that a measurement
after this work is not read as theirs:

- **The class of the work.** `verify-once.sh` ran its bx calls as `interactive` work (bx's default,
  weight 2 in the fleet's fair queue, bx RFC 0046, 4), although the landings behind a red wait on
  its run. It now exports `BX_CLASS=land` (weight 4) once its plan is made, and a plan or a check a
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

- **pass**: exit 0, and every file and variable the build read is in its key (section 13).
  **fail**: another exit. **unmeasured**: no result; exit 3, the machine has no standard library for
  the shape's target (`NO_TARGET`); exit 5, the build passed and what it read could not be read
  (`UNAUDITED`); exit 4, the build passed and read what its key leaves out (`UNSOUND`, a red of
  the run, section 13). None of these is a verdict, and each is compiled again.
- **A failure is a mark, not a verdict** (bx RFC 0020, principle 2: only passes are stored). A fail
  receipt is kept so that a re-run knows what to compile again and `--only-red` knows what was red;
  it never spares a run. A key that holds a pass and a fail is flaky: it is compiled again, and its
  pass is not inherited, so a lucky run is never what a later run reuses. The shapes a run holds out
  (`--held-out`) are those this run saw fail, never those an earlier run recorded.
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
- **`--keep-going`** (verify-once): when a shape fails, the lanes none of whose shapes this run saw
  fail run (`preflight-shapes.sh --held-out`, `gate_ledger.py without`), and the run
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

## 8. The boundary with bx, and where these keys move

The bx session answered (2026-12-10) what of sections 4 to 7 is bx's:

- **B, splitting a red batch, is bx's and exists.** bx RFC 0024 4.7 and 4.7b: prefix speculation in a
  window of 20, the longest green prefix lands, a gate reset behind a returned item. Nothing is asked
  of bx; this tree stops making batches (section 12) and removes its own split (section 7).
- **C, a verdict kept by the key of what a unit reads, is bx's design.** bx RFC 0020 (the result cache;
  only passes are stored), RFC 0084 (a check unit's verdict keyed by its run's recorded reads), RFC
  0091 (a `bx --` run as actions answered by a kept pass) and RFC 0045 (one rustc call, one remote
  action). This tree's receipts are the same idea held by a repository that bx does not yet answer
  for, and they move into bx in stages.

The shapes run as `bx --checks preflight` units, so they are RFC 0084's, not 0091's (0091 is a
`bx --` run, the agent's single cargo commands). The map:

| bx stage | what this tree does then |
|---|---|
| now | S(s, t) and the shape receipts (sections 4 to 6); every pass checked against the build's dep-info (section 13) |
| 0084 stages 1 and 2 (record in shadow, whole-tree copy) | declare `[checks.preflight]` with `cache = true`, `wrap = false`; compare bx's `shadow` field of each unit with this tree's standing at S(s, t), and file each disagreement |
| 0084 stage 3 (lookup by record) | drop `preflight_shapes.py select`, `receipts` and the shape store; bx answers a unit from its kept pass, and `--inputs` and the dep-info audit go with them, the record being the reads themselves |
| 0084 stage 4 (artifact actions) | the generators a unit runs first (`wz_config.py --write`) become artifact actions, so their outputs are keyed by their inputs |
| the same stages for `[checks.ci]` | D(L, t) and the lane receipts go the same way |
| 0091 stages 1 to 3 | the coder's `bx -- cargo check` is answered by a kept pass; the hook's rule C4b, which refuses a command that passed on identical content, is then bx's and is removed |

Until a stage lands, this tree's key is the one the run is judged by, and its soundness is this
tree's to prove (section 13), which bx's recorded reads will then make unnecessary.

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
9. D(L, t) follows what a closure names outside its packages (`named_reach` in `lane_digest.py` and
   in the Rust port `wz-plan`). Red first: a change to such a file moves the lane that builds it.
10. `--only-red` by lineage in the Rust ledger (`wz-plan/src/ledger.rs`), and a sibling part's
    receipt read without a warning in both. Red first: a lane red at its old digest and moved by the
    repair is in the plan.
11. A failure is a mark (section 5). Red first: a flaky shape is selected, and a shape an earlier run
    failed is not held out of this run's lanes.
12. The key checked against what the build read (section 13). Red first: a source that includes a
    file through `env!` keeps its key when the file changes, and the check names that file.
13. (Withdrawn, section 12.) `land.sh --verify`, a run of verify-once before the submission, was
    built and reverted: no lane runs before a landing.
14. The rule of `CLAUDE.md` and `docs/agent-reference.md`: a lane lands as one item, no lane runs
    before `land.sh`, and the cost of verification is shared by the input-keyed receipts (owner,
    2026-12-10). Landed on its own, ahead of this branch.

## 10. Measurement (run by the coordinator, through bx)

On demand, as measurements and not as a landing step, on a lane branch with one shape made to
fail and then repaired in one crate:

    bash scripts/preflight-shapes.sh --plan                 # before: every shape; after: the counts
    bash scripts/verify-once.sh                              # red at the shape step; receipts kept
    bash scripts/verify-once.sh                              # same head: nothing compiled again
    # repair in one crate, commit
    bash scripts/preflight-shapes.sh --plan                  # shapes to compile, shapes inherited
    bash scripts/verify-once.sh --only-red                   # the shape step's seconds (lap "shapes")

A shape printed `UNSOUND` is a key to repair before any figure is read (section 13).

The before figure is the 6797 s of batch 33's fourth run for 304 shapes. The after figure is the
shape step's seconds of the run after the repair, and its count of compiled shapes; the plan prints
both.

## 11. Not done here, and why

- **A lane's key is not checked against what it read.** Section 13 checks a shape's key with cargo's
  dep-info; a lane runs scripts and tests whose reads no single file lists. bx RFC 0084 records them
  (strace), and that is the check a lane's key gets, at 0084 stage 1 (section 8).
- **A lane's flaky digest is still judged by the rule of 2026-12-05**: it is not run, and a pass at it
  is kept as a fail. The shapes now follow bx RFC 0020 (compiled again, the pass not inherited);
  whether lanes follow is the owner's, because it makes a flaky lane cost a run each time.
- **A variable a build read while it had no value is not checked.** A build script's
  `rerun-if-env-changed=CC` of an unset `CC` is no read of a value here, and a machine where it is set
  builds otherwise under the same key. Holding every such name would make most keys machine-local;
  bx RFC 0084 records the environment the run saw, which is the check this needs.
- **The Rust port's parity** (`wz-plan parity`) now has `named_reach` on both sides; it runs as its
  own lane, not here.

## 12. One lane, one item

The batch of section 1 was made by hand: thirteen lanes merged on `int-*` and landed as one item.
The queue (section 7) can return only what it is given, so one red returned thirteen lanes. The rule
is now the owner's of 2026-12-10: a lane lands as an item of its own, and the cost a batch was made to
share (owner, 2026-10-09: one verification for many items) is shared by the input-keyed receipts
instead: a lane or a shape whose key holds a pass is run by nobody again, whichever run reaches it.
This is the rule change `docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md`
section 3.5 left to the owner at its stage M4; that stage's unit bounds (`land_unit.toml`) and
`land.sh --split` are not made here.

`bash scripts/land.sh` already submits a branch as one item, and it runs no lane: no lane runs
before a landing (owner, 2026-12-05 and 2026-12-10; RFC 0001 stage M3). Hosted CI judges the lanes on
every push to main, a red there is a round with an owner, and `verify-once.sh --only-red` runs that
red lane again on its repair. A first form of this section added `land.sh --verify`, which merged
origin/main and ran verify-once before the submission; it is reverted, since it put back the very
step the owner removed.

## 13. The key checked against what the build read

S(s, t) is read from the tree: the closure of the packages a call builds, what its sources and
manifests name, the toolchain. A read the tree does not show (`include!(env!(..))`, a build script
that opens a path it computes) is not in it, and a pass kept under such a key would be reused where
the build reads something else. So every pass is checked:

- A unit is handed its key's listing (`--inputs`, the files and gitlinks of `build_record`, compressed),
  and runs cargo with `--message-format=json-render-diagnostics`. Its key is made without that word:
  the listing is a function of the key.
- On a pass the runner (`shape_runner.py`) reads each artifact's dep-info (`.d`, the Makefile rules
  rustc writes with `--emit=dep-info`), and the `rerun-if-changed` and `rerun-if-env-changed` of each
  build script cargo ran. Every path under the checkout must be a listed file or under a listed
  gitlink; every path outside it must be under the target directory, cargo's home or the toolchain's
  sysroot; every variable that had a value must be one the unit sets (`CARGO*` and the ones cargo
  sets for a build script are cargo's, made from what the key holds).
- A read outside that is `UNSOUND` (exit 4): the run is red, the read is named, no pass is kept, and
  the key is repaired in `lane_graph`. An artifact whose dep-info cannot be read is `UNAUDITED` (exit
  5), unmeasured. This is RFC 0001 section 4.4's first mechanism (a traced audit: declared covers
  read) for a shape, with the build's own record of its reads in place of a trace, and the
  verifying trace of Build Systems a la Carte (Mokhov, Mitchell, Peyton Jones, 2018) applied to a
  key a constructive reading made.

## 14. An analysis carried over an added or removed path

A lane's analysis (`lane_digest.analyse`) is made once per tree and carried to the next tree when
nothing it read differs (`_carried`). Until now any path added or removed anywhere refused the
carry (`Delta.wide`), and a merge of origin/main always adds some path, so every analysis of every
lane was made again after every merge: hundreds of analyses, the plan's largest cost on a tree the
store does not know.

What an added or removed path can change is the answer to a question the analysis asked of the
tree's paths: whether one is there, which are below a directory, which a glob or a pathspec matches,
which are gitlinks. Those questions are the analysis's existence dependencies, and they are recorded
as it runs (`git_tree.probe`):

- The tree's table (`git_tree.Entries`) records each lookup ("at") and each walk of every path
  ("all"); `under`, `glob` and `gitlinks` record their listing; the set of directories
  (`git_tree.Dirs`) records each membership ("dir").
- A reading that scans every path for a narrower question states that question itself and scans
  unrecorded: the graph's files (`lane_graph.manifest_inputs`, `_read`), the files `cargo fmt`
  reads (`format_inputs`), a git pathspec.
- A cache of a reading keeps what making it asked and asks it again for each reading that takes the
  value (`git_tree.kept`): `names_in`, `_places`, `_named_places`. Without that, the second lane
  to read a text would not record what the first asked.

An analysis keeps its probes (`Analysis.probes`, in the store too). It is carried over an added or
removed path where no probe gets another answer at the new tree (`git_tree.moved`); a moved path
of the context (a manifest, a lock, the toolchain, a gitlink) and a path it read still refuse it.
This is the dynamic-dependency trace of Build Systems a la Carte (section 13) applied to a
reading's questions about a directory, as a build system records a directory listing it took.

The selftests hold both directions: an analysis carried over a shifted path is the one made afresh
there (`lane_digest` selftest, pairs of fixture commits that add, remove and re-add paths), and each
kind of question, and the cache's replay, is red when it stops being recorded.

## 15. A shell is read for what it runs and opens

A lane's inputs are what its texts run and open, not every name its texts spell. Four readings were
wider than the shell, and each made a lane opaque or moved hundreds of units on a change no lane read:

- A word that glues an expansion onto the start of a name (`"netns_net_${net}"`) can call only a
  function whose name starts with that text (`glued_prefixes`, `called`). It was read as a call by
  any name, which put the whole dispatch script and every computed cargo call in it into a lane that
  sources a library with such a word.
- A cargo call's `--manifest-path` that a `for` over literal words or a constant decides is one call
  for each word (`_word_values`), as a `-p` selector already was; it was read as computed.
- A word the shell matches against a string is no path (`_matched`): the operand of a parameter
  expansion's pattern operator (`${entry##*/}`), the right side of a `[[ ]]` comparison and a
  `case` pattern. `*/` read as a glob named every file of the tree, so a sourced library that strips
  a directory name made the dispatch script an input whole of every lane that sources it.
- An interpreter a variable holds (`"$py" -I x.py --flag`) is read off the variable's bindings in
  the whole file the line is in (`program_values`, `call_modes`); every binding must be a literal
  interpreter or `$(command -v W)` of one. Unread, every mode of the script was read, the branches
  its call sites never take with them. A variable the file binds nowhere (the environment gives it)
  still reads every mode: what it runs is not on the text.
