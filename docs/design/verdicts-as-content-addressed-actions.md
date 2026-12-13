# Verdicts are content-addressed actions: bx keys, keeps and reuses them; wz says what a pass means

Status: design, 2026-12-12, branch `verdict-cas-1212`. Owner direction of 2026-12-12, given through
the coordinator: build the machinery that records verdicts in the structure that is the most correct
in the long term, textbook and ultimate, whatever it costs. This is phase 1: the inventory, the
mapping, what bx lacks, the migration order and what retires. No code is written before the
coordinator approves it. Line citations are at `d30dee948b` (origin/main when this was written)
unless a commit is named; the queued commits are cited by their own id. The bx documents cited are
the bx repository's `docs/rfc/` at `2c19b69b`.

## 1. Summary

- **One defect, three failures.** wz keys a lane's verdict by D(L, t), the digest of what the lane
  is predicted to read, and keeps it in its own receipt store. The code that turns a run into a
  verdict (what a pass must show), the code that computes the key, and the code that compares two
  commits' verdicts are outside the key. Each was versioned by hand or not at all, so a change of
  any of them was read as a change of the verdicts (section 2).
- **The rule.** A verdict is a function of everything its computation read: the subject's files,
  the tools and the machine environment, and the judging code itself. Its key holds every one of
  them by content. A verdict is never read under a key that omits one, and a version number never
  stands for code (section 3).
- **The structure.** Each lane at a commit is two actions. The *observation* is the lane's run: the
  expensive part, keyed by what the run read (bx RFC 0084's read record), its product the report of
  the tests it ran. The *judgment* is wz's meaning: the report's test names against the subject's
  test record and guarded legs; cheap, keyed by the judging code, the report's digest and the
  record's. A change of the meaning judges the kept reports again in seconds and runs no lane. Two
  commits are compared under one judgment (section 5).
- **Who does what.** bx keys, keeps, finds and reuses (RFC 0084 records, 0091 runs as actions, 0105
  products and early cutoff, 0004 section 20 judging at a commit). wz keeps the meaning alone:
  `deploy/test-sets`, the guarded legs, the quarantine list, the lane declaration's classes and
  tiers, and the definition of the DLL (section 4.3).
- **What bx lacks** (section 6, requests not sent): lookup by read record (0084 stage 3) with the
  machine-side lines checked on the machine; failures remembered by key; a set's keys at several
  commits; a unit's product addressable at a commit; the keep rule's own version in the key; tool
  lines for the libraries a tool loads; a production unit keyed by its record; shadow recording for
  a set whose passes may not yet answer.
- **The order** (section 7): stage 0 makes today's store obey the rule now, in the target's shape;
  stage 0.4 splits the planner's store, whose slot files broke one name, one
  content (4.4); stages 1 to 6 move each store onto bx behind a shadow, and each retires only after
  its shadow
  agreed. What retires, and when, is section 8.

## 2. The three failures, read as one defect

### 2.1 A newer reader refused an older commit's declaration (queue item 1888)

`dll_lanes.py` derives which lanes are the DLL's at any asked commit with the RUNNING reader written
over the commit's `scripts/lib` (`overlay`, `scripts/lib/dll_lanes.py:331`; `derive_at`, 359).
The running reader's `wz_config.load_decl` judged the older commit's `deploy/wz-config.toml` by
rules the commit never had to meet, and the derivation failed. Item 1888 (`e38ea99204`,
`5dfd60b089`, on main) made the derivation read the declaration unjudged
(`DECL_UNJUDGED_ENV`, 231) and had the commit's OWN reader judge it (`own_verdict`, 515, kept by
the projection's tree and that reader's tree, 548). The repair is right and is the rule of this
design applied once: the verdict "this declaration holds" is a function of the declaration and of
the code that judges it, and its key now holds both. The same mix of two readers remains in the
reads of the receipts (2.3).

### 2.2 A schema change made every older pass read as unmeasured (queue item 1897)

Item 1897 (`b86f668097`) made a pass a verdict only when its kept log shows the tests its layer
ran (`unread_at`, `b86f668097:scripts/lib/gate_ledger.py:1024`), wrote receipts under
`RECEIPT_SCHEMA = 2` (177) and read every pass of an earlier schema as no verdict
(`tests_unread`, 536). The new rule is a change of the judging code. The store keys receipts by
D(L, t) alone (`scripts/lib/gate_ledger.py:27-40`, `digest_dir` 416, `receipts` 508), so the
only way to keep the old rule's passes from answering under the new rule was a hand-kept number
read on every receipt; and since what the old passes lacked was a READING of their logs, not a run,
every lane whose pass predates the number had to run again. A judging code in the key would have
re-judged the kept logs and run nothing whose log was kept.

### 2.3 The pin and the candidate risked being counted by different rules

`dll_lanes.py --pick` compares the pinned commit's reds and units not judged with each candidate's
(`pick`, `scripts/lib/dll_lanes.py:701`; `debt`, 674). Both are read by the running code:

- the digest of each unit at the old commit is computed by the RUNNING `lane_digest`
  (`provider_of`, 813; `units_at`, 828), while the receipts at that commit were written under the
  digest the commit's own `lane_digest` computed when it ran. A change of the key function between
  them is a unit "not run" that ran;
- the receipts are judged by the running `gate_ledger` (`standing_of`, 853). After 2.2 the pin's
  passes were no verdict and the candidate's were, so the pin lost for the reader's change alone.
  `0aa36a29fd` holds the decision while the pinned commit has an older schema's pass
  (`REJUDGE`, `0aa36a29fd:scripts/lib/dll_lanes.py:218`; the hold, 745) and passes a candidate that
  holds one.

### 2.4 What the three share

In each, a function that decides a verdict (a declaration's judge, a pass's judge, a key's maker)
was
used on data it was not the key of. The textbook answer is the same each time (Mokhov, Mitchell and
Peyton Jones, "Build Systems a la Carte", ICFP 2018 and JFP 2020): a task's result is keyed by its
inputs AND by the task itself; Bazel's action key holds the command and the digest of every tool
and input; a Nix derivation holds its builder. bx has that model already (RFC 0084 1, 2.4; 0091 3;
0105 3). wz's store keeps a second copy of the job and lacks it.

## 3. Principles

1. **The key holds every input, by content.** The subject's files the computation read, the tools it
   ran, the machine environment it read, and the code that decides the verdict. A verdict found
   under
   a key that omits an input is not a verdict (bx RFC 0084 principle 1, theorem 1).
2. **No version number stands for code.** A change of what a pass means is a change of the code that
   says it, and so of the key. `RECEIPT_SCHEMA` and `stale_schema` are a key kept by hand; they
   retire (section 8).
3. **The expensive observation and the cheap judgment are two actions.** The judgment takes the
   observation's product by content (bx RFC 0105 4.6, "a unit's verdict is a function of the bytes
   it
   received"). A changed judgment re-judges kept products: early cutoff in the sense of Shake and of
   "Build Systems a la Carte", with the observation as the intermediate result.
4. **Two commits are compared under one judgment.** A comparison asks every commit's observation of
   the same judging code: the asking tree's. A commit whose observation that judgment cannot read is
   "to judge", never red and never green.
5. **A key is computed by one function.** No reader recomputes a writer's key with another function
   and looks it up. Under bx the key is bx's alone; until then (stage 0) a commit's digest is
   computed by the commit's own key function.
6. **One store.** Verdicts are kept where bx keeps them (bx RFC 0091 principle 6: "a repository's
   scripts keep no verdict cache of their own"). wz keeps the meaning, not the verdicts.
7. **A prediction is not a key.** D(L, t) is an inference of what a lane reads (as Pants' dependency
   inference is, bx RFC 0084 2.5); it selects, explains and estimates. The key is what the run was
   observed to read.
8. **A failure is remembered by its key and never answers.** A pass at a key that failed is a flake
   and is never a pass (docs/design/red-lifecycle.md 8; bx RFC 0112).

## 4. Inventory: every place wz keys, keeps or reuses a verdict today

### 4.1 Stores and reuses

| # | Place | Code | What is kept, under what key | What the key omits |
|---|---|---|---|---|
| V1 | The author receipt store | `scripts/lib/gate_ledger.py:27-40` (layout), `STORE_DIR` 165, `SCHEMA` 171, `publish` 421, `write_receipt` 499, `receipts` 508, `_sound_receipts` 538, `record` 968 | one JSON per run of a lane unit: verdict, exit, host, commit, log ref; under `<git common dir>/wz-receipts/<lane>/<d[0:2]>/<D>/` | the judging code (2.2); the key function's version (2.3); for an E lane, the machine environment (its `host` is kept, not keyed; `scripts/lib/lanes.toml:7-11`); D's `env` is the PLANNING machine's tool versions (`scripts/lib/lane_digest.py:103-107`), not the runner's |
| V2 | The receipt's schema and its reading | `RECEIPT_SCHEMA` `b86f668097:scripts/lib/gate_ledger.py:177`, `tests_unread` 536, `unread_at` 1024; `stale_schema` `0aa36a29fd:scripts/lib/gate_ledger.py:544` | a pass of schema < 2 read as unmeasured | it IS the omission of V1 kept by hand |
| V3 | The plan's reuse | `make_plan` `scripts/lib/gate_ledger.py:796`: `unchanged` (824, 846), `inherited` (850), `flaky` by `standing` (674), `line_verdict` (606), quarantine (`quarantine_at` 763) | a lane whose D the branch did not move is taken as judged at the base's admission with NO receipt read; a pass at D is inherited from any commit | as V1; "unchanged" reuses a verdict nobody recorded (the base's admission ran no lane, docs/design/two-tier-verification.md) |
| V4 | The build shapes' receipts | `shape_receipts` 580, `write_shape_receipt` 585; S(s, t) `scripts/lib/preflight_shapes.py:3509`, `shape_receipts_of` 3645; `scripts/preflight-shapes.sh:33` | a cargo check/clippy verdict under S(s, t) (`lane_digest.build_record`, 8428) | the judging code of a shape receipt; the runner's toolchain beyond what the planning machine reports |
| V5 | verify-once's flow | `scripts/verify-once.sh:221` (plan), 348 (`bx --checks ci`, cache off), 357 (`test_sets.py --unjudged`), 369 (record), 394-400 (pending records committed) | V1's receipts, written after reading bx's output | as V1 |
| V6 | The postsubmit tier | `scripts/lib/postsubmit.py`: `plan` 422, `record` 542, `tips_dir` 562, `cache_key` 594, `culprit` 641, `keep_flake` 911, `retry` 921, `close` 965 | V1's receipts; a tip record per tip under `postsubmit/<tip>/`; flake records; culprit bisection reads receipts at D | as V1 |
| V7 | The DLL reds and the pick | `scripts/lib/dll_lanes.py`: `verdict_line` 648, `debt` 674, `pick` 701, `reader` 767, `provider_of` 813, `units_at` 828, `standing_of` 853, `keep_receipts` 868, the judging lock 2375 | reads V1 at a D the RUNNING reader computes for an older commit (2.3) | the key function of the writer; the judging code |
| V8 | The DLL derivation cache and the reader overlay | `reader_hash` 323, `overlay` 331, `derive_at` 359, `cache_dir` 428, `cached` 437, `derivation_key` 556, `derivation` 567; docs/design/derive-content-addressed.md 4.2 | which lanes are the DLL's, under `<projection tree>-<reader hash>` in `$XDG_CACHE_HOME/wz-dll-lanes` | the interpreter and git that run it (tools). The reader IS in the key: this is the one of V1 to V8 that has the shape |
| V9 | A commit's own verdict on its declaration | `own_verdict` 515, `OWN` 497 (item 1888) | refused or not, under `<projection tree>-<the commit's reader tree>` | the interpreter |
| V10 | D(L, t) and its memos | `scripts/lib/lane_digest.py`: `SCHEMA` 342, `record` 7515, `digest` 7614, `_reader_version` 6152; the plan store's memos (`STORE` 6057, `DIGEST_STORE` 8829, `stored_output` 8496) | D is the key of V1, V3, V6, V7, V11, V12; the memos are analyses keyed by the reader's version | D: the analyser's version (a correct analyser does not need it; an unsound one leaves its passes reusable). The memos are keyed right |
| V11 | The hosted manifest | `scripts/lib/lane_verdicts.py`: `SCHEMA` 143, `MANIFEST_PREFIX` 178, `hosted_key` 379, `Manifest` 405, `enter_verdict` 569, `table_key` 816, `record_run` 1252 | a hosted pass under K = D, the job, the runner image, the actions, the run context (docs/design/hosted-verdict-flow.md 2.7) | the code that enters a run into the manifest (its schema word); the hosted harvest of the test record |
| V12 | A commit's verdict by inheritance | `scripts/lib/commit_verdict.py`: `observe` 310, `PRINTS_STORE` 766, `LocalPrints` 775, `version` 799 | a unit's fingerprint per commit, keyed by the reading code's version; a neighbour run's verdict inherited where fingerprints are equal | the fingerprint holds D (as V10) |
| V13 | The store validator's pass | `scripts/lib/validate_once.py`: `FORMAT` 68, `key_of` 151, `lookup` 157, `record_pass` 175, `gather` 340 | a pass of `mnemosyne-cli validate-workspace` under the digest of everything it reads, the program's bytes included | nothing found: the program (the judging code) is in the key |
| V14 | The size receipts | `scripts/size-verdict.sh:15-20, 37` | an image's symbol listing under the commit's tree id | the machine's C toolchain and linker that build it |
| V15 | Guard rule C4b (outside the repository, the owner's) | the owner's hook library `wz-check-memo.sh` (header 4-12, `wz_memo_key` 42) and `guard-wz-agent-no-verify.sh` (442-464) | a subagent's cargo command that passed, under the command and the worktree's tree | the toolchain, the environment, the machine (bx RFC 0091 2.2 says the same) |
| V16 | bx's own result cache, as wz uses it | `bx.toml:1150-1159` | `[checks.ci]` is NOT `cache = true` (its key would hold the tree and the command but not the machine's oracles); the cached `[actions.*]` are products, not verdicts | - |
| V17 | The planner's store (memos of the analyses V10 makes; no verdict) | `scripts/lib/plan_store.py:4-21, 66-72`; its writers `scripts/lib/lane_digest.py` 2317, 5215, 6194, 6231, 6338, 7828, 7905, 7964, 8493, 8864, 8899 | records under `<git common dir>/wz-plan-store/<store>/<reader version>/<name>.json`, said to be content-addressed (`plan_store.py:6-8`) | four of its stores name a SLOT, not a content, so one name holds other bytes over time (4.4) |

### 4.2 Readers of the stores

`scripts/lib/verdict_ledger.py:58, 638, 664` (every receipt as an observation of main),
`scripts/lib/red_life.py:500`, `scripts/lib/land_flow_stats.py` (plan times, V5's
`keep_plan_time` `scripts/lib/gate_ledger.py:458`), and the culprit search of V6. They read V1's
files directly; under bx they read bx's results (section 6, B3).

### 4.3 The meaning wz keeps (not verdicts; they stay)

| Meaning | Where |
|---|---|
| The tests each layer must run, and those removed on purpose | `deploy/test-sets/*.txt`, `removed.toml`, the pending files; `judge_layer` `scripts/lib/test_sets.py:207`, `judge_report` 298, `unread_tests` (`b86f668097`) |
| The guarded legs and their in-lane verdict | `scripts/lib/nondefault_test_legs.toml`, `test_legs.py --verdict`; `layer_legs`/`guarded_layers` (`b86f668097:scripts/lib/gate_ledger.py:382`) |
| Which lane failures block nothing for a while | `deploy/quarantine.json`, `quarantine_gate.active` `scripts/lib/quarantine_gate.py:258` |
| A lane's class (D, E, S), tier, sample rule | `scripts/lib/lanes.toml:7-21`, `lane_decl.py` |
| What the shipped DLL is, and so which lanes are its | `derive_inputs.py`, `pico_windows_package` (`dll_lanes.py` module docstring, "The derivation") |
| How a comparison of two commits is counted | `dll_lanes.debt`, `pick` (674, 701) |

### 4.4 The planner's store breaks "one name, one content" (measured 2026-12-12)

**Measured.** Two runs of `lane_digest.py --check` wrote to one clone's `wz-plan-store`, and bx
refused to take their writes back (rc 2; the gate's own verdict was OK): `analyses/14716816c6fba789/
7b3b...cfc.json` and `reader/ef71e50c976cda58.json` each had two contents under one name, and the
store's tree held `.usage`, a count that changes on every trim. A content-addressed store rests on
one rule, one name for one content; here it does not hold.

**Cause, read from the code.** `plan_store.py`'s docstring says a record under a key is the record
any checkout would make for it (`scripts/lib/plan_store.py:6-8`). Five stores read for this design
keep that rule: the name is a digest of every input and the bytes are a function of them (`texts`
2317, `context` 5215, `parts` 7828, `programs` 8493; `rust-scan` by blob id,
`scripts/lib/lane_graph.py:1776`). Four do not: their name is a SLOT and their bytes are what the
last writer saw.

| Store | Name | Bytes | Why two runs write two contents |
|---|---|---|---|
| `analyses` | sha256 of (entry, lane, part) under the reader's version (`_store_file`, `scripts/lib/lane_digest.py:6227-6231`) | the latest four analyses of that slot, each with the commit it was made at, the latest first (`_store`, 6330-6345; `_STORE_DEPTH` 6236) | the name omits the commit and the content read; two runs at different commits, or at the same commits in another order, keep other lists |
| `reader` | sha256 of the reader file's PATH (`_reader_file`, 6191-6194) | the reader version with each hashed file's size and modification time in ns (`_keep_reader_version`, 6215-6221) | the bytes hold the time a checkout's files were written, which differs between two lays of one tree (a bx slot, a new worktree), not only between two readers |
| `program-keys` | sha256 of the program's call and the machine's report (`_program_key_file`, 7893-7905) | the last eight (commit, key) entries (`_keep_program_key`, 7960-7964) | as `analyses`: the name omits the commit |
| `digests` | (commit, declarations' commit, machine mark) (`_Digests._file`, 8859-8864) | a table of the lanes' digests that each run GROWS by the lanes it computed (`of`, 8866-8889; `keep`, 8891-8899) | two runs that computed other lanes write other partial tables, and the later rename loses the earlier's lanes |

And beside the records: `.usage` (the size a trim counted) and `.lock` (`plan_store.py:66-72`,
285-287), and every read moves a record's modification time to keep the LRU order (`read_text`,
145-155). None of this makes a digest wrong (each slot is read through a test of its own, `_carried`
6107, the reader's stat check 6197-6212), so no verdict was misread; it makes the store something no
content-addressed system can take: two contents under one name cannot both be its content.

Not read for this design, and so audited by stage 0.4's selftest rather than named clean here:
`explanations` (8628-8640, a table read whole that may grow as `digests` does), `formal-units`,
`spaces`, `probes`, and the stores of `commit_verdict.py`, `verdict_ledger.py` and
`preflight_shapes.py` kept in the same directory.

**The fix (stage 0.4).** The store is split by kind, as Git splits its object store from its refs
and index, and as bx RFC 0105 4.5 splits products from the realisation records that point at them:

1. **Records** (the content-addressed tree). Name = sha256 of every input, the reader's version
   among them; bytes = canonical JSON (`sort_keys`, no time, no path, no pid) of a function of those
   inputs; written once, by rename, never rewritten. An analysis is a record named by (reader, lane,
   part, entry, commit); a lane's digest one named by (reader, commit, declarations' commit, machine
   mark, lane), or the whole table written only whole.
2. **Indexes** (mutable, outside that tree, one clone's): which records of a slot were made last
   (the carry search of `_carried` reads it, as today's latest-four list), and the per-checkout stat
   memo of the reader's version, which belongs under the checkout's products directory, not the
   clone's. An index names records; losing it costs work and changes no result.
3. **Bookkeeping** (`.usage`, `.lock`, the LRU order): outside the record tree, as files a
   transfer never carries.

A selftest holds the rule: two processes that plan different commits into one store leave no name
with two contents, and the record tree holds no file that is not a record.

**Built (stage 0.4).** One thing the plan above left open was settled by reading bx: a command's
writes to its slot's git directory come back to the tree it was sent from file by file, on
condition, and only git's locks (`<name>.lock`) are left out (bx `crates/bx-agent/src/history.rs`,
`own_means`, `is_lock_path`; bx RFC 0029 4.3). An index or a count kept anywhere in the clone's git
directory would meet another checkout's of one name and other bytes, which is the refusal measured
above. So:

- records stay in the clone's store, one name a content: `analyses` and `program-keys` by their
  slot and the commit, `digests` and `explanations` one record a lane, `commit-verdict/prints` one
  a unit, `preflight-shapes/readings` by the facts a reading read; `verdict-ledger/leg-logs` is
  named by the job and the code that picks its lines;
- indexes (a slot's latest commits, the readings' latest, the reader's stat memo) are ONE
  CHECKOUT's, under its products (`target/wz-plan-store/.index`), where no transfer carries them;
  the record of the commit asked is found by its name whether or not an index names it, so a new
  checkout loses only the carry search;
- the trim lock stays beside the records it guards (`.books/<store>/trim.lock`), and the size a
  trim counted is the checkout's (`.books` under its products); a record's modification time
  stays its LRU order, which is no content.

The selftest of `lane_digest.py` runs six processes over one store (plans of other changes, other
lanes of one commit, the same in another order) and is red on any name with two contents and on
any file of the shared store that is neither a record nor a lock. An older commit's own reader
(stage 0.2, `dll_lanes.own_digests`) still writes its own layout under its own version.

**Moved out of the git directory.** A judging run on another machine wrote 25,514 records into its
slot's git directory, and bx, which carries a git directory's files back on condition (bx RFC 0029
4.3), refused them all where they met the tree's own, so the run ended 2 though its verdict was
made. A record is a cache entry, and a cache is no effect of a run (RFC 0029 4.1: a directory
with a `CACHEDIR.TAG`, and the user cache), so the records are now the machine's: under the user
cache (`$XDG_CACHE_HOME`, else `~/.cache`, `watching-zenoh/plan-store`), tagged, shared by
every checkout of the machine and, through `[view] shared` in `bx.toml` (bx RFC 0035), by every
run of the repository there. Products (`target/`) were the other place a cache is not carried;
they are one checkout's, and would start each worktree, and each slot, with no record.

## 5. The mapping onto bx action keys

### 5.1 The observation O(u, C): a check unit of `[checks.ci]`, kept by its read record

- **Action.** The unit `bx --checks ci` runs today, at commit C (in a checkout of C, or
  `bx --checks ci --at C`, bx RFC 0004 section 20), with `cache = true` and the verdict found by
  its read record (key format 4, bx RFC 0084 4.5).
- **Key.** Recipe: the argv (`runci_plan.py`'s unit line), the environment bx gives the unit,
  the platform properties, `bx-kind`, the key format (0084 4.5; 0091 4.3). Record: every tree file
  the run opened or stat'ed (`file`), each directory it listed (`list`), each path it looked for and
  missed (`absent`), each submodule's commit (`gitlink`), each program it executed outside the
  tree by content (`tool`: `rustc`, `cc`, `python3`, a provisioned oracle), each home path it
  read (`home`: the oracles under `$HOME/.cache/watching-zenoh`, checked on the machine, 0091 4.6
  step
  4), and each product it used (`output`, 0084 4.19, 0105 4.6).
- **The judging code's digest.** The code that makes the lane's exit status (`scripts/run-ci.sh`'s
  lane function, every `scripts/lib` module it runs, `test_legs.py --verdict` of a guarded leg)
  is a set of `file` lines of the record: in the key by content, as observed, not as predicted.
  bx's own code that makes a verdict of an exit is the key format and the keep rule (B5).
- **Product.** The report of the run: for each layer, the block of tests it ran and the timings
  it took, the lines `test-sets ran:` and `test-sets timed:` print today, written as a file under
  an ignored path the unit declares as `products` (a production unit, bx RFC 0105 section 20).
  Today these are read back from bx's passing output (`--show-passing`,
  `scripts/verify-once.sh:348`).
- **What D(L, t) becomes.** A predictor: `--plan` estimates, `--explain` says why a unit moved, the
  hosted plan keys by it (5.10). No verdict bx keeps is found by it.
- **Classes.** D and E lanes are both observations: E's machine environment is in the record
  (`tool`, `home`), so the class tells nothing the key does not. S lanes are `cache = false` units:
  never kept (RFC 0001 5.5).

### 5.2 The judgment J(u, C): wz's meaning, a cheap action over the report

- **Action.** A product action (bx RFC 0105), `[actions.judge]`, run per (u, C). Its run is
  `test_sets.py` comparing the report with the record; its product is the verdict file
  (`pass`, `fail` with the tests that differ, or `unmeasured` with why: the report does not show a
  guarded layer's closed block).
- **Key.** Inputs: the judging code (`scripts/lib/test_sets.py`, `test_legs.py`, the modules they
  import) of the tree that asks; the subject's meaning data (`deploy/test-sets/**`, `removed.toml`,
  the leg table, the dispatch script's guarded layers) at C, taken as a source of this repository
  (`sources = [{ git = "self" }]`, bx RFC 0107 4.5.4, `--source subject=C`); the report, by its
  product digest (0105 4.6). So the key holds the judging code's digest, the record's and the
  report's.
- **Own judgment and asked judgment.** In C's own set, J is C's code: a landing and a postsubmit
  run judge a commit by its own meaning. A comparison of commits (5.4) asks every commit with the
  asking tree's J. Both are the same action with a different judging-code input, so neither reads
  the other's verdict.
- **Early cutoff.** Changing the meaning changes J's key only: every kept report is judged again in
  seconds; no lane runs. This is what item 1897 needed and could not have (2.2).
- **The pending test records.** What a pass's report adds to or removes from the record is a
  product of J, folded on the landing by `[actions.test-sets]` as today (`bx.toml:1100-1120`).

### 5.3 The plan modes of verify-once

| Mode today | Under bx |
|---|---|
| `changed` (V3) | the default: every presubmit unit is looked up; a unit whose record holds at HEAD answers with its kept pass (and its report); the rest run. "unchanged" without a receipt disappears: an unrecorded verdict of the base is not one |
| `only-red` | the same call: failures are not kept, so they run; a key that failed and later passed is a flake (B2) |
| `--all --reason` | `--again` with `BX_AGAIN_REASON` (0091 4.9), compared with the kept pass, never ahead of it |
| `--narrow` | a narrowed unit is another unit (another argv); its J stands on the whole unit's kept pass at the merge base, looked up by `--keys --at <base>` (B3) |
| tiers, quarantine | the plan's and J's meaning, read from C's `lanes.toml` and `quarantine.json` |

### 5.4 The comparison of commits (the DLL pick)

- For the pinned commit P and each candidate C: the DLL's lanes at that commit (5.5), each unit's
  observation O(u, P) (`bx --checks ci --at P --keys`, B3), and J_R over each kept report (5.2, B4),
  R being the asking tree. A unit with a J_R pass counts nothing; a J_R fail or a failed observation
  (B2) is a red; a unit with no kept observation, or one J_R cannot read, is "to judge" and the
  decision holds while P has one, as `0aa36a29fd` holds it by hand (2.3).
- One judgment counts both sides (principle 4), and no digest is recomputed by a reader (principle
  5): the observation keys are bx's.

### 5.5 Which lanes are the DLL's, and the overlay

- **The derivation** is the product action of docs/design/derive-content-addressed.md 4.5
  (`[actions.dll-derive]`): inputs `scripts/lib/**` (the reader: the deriving code's digest) and the
  commit's projection (the declared paths, 4.1 and 4.2 there). Its key is the key V8 has by hand,
  now
  bx's: the reader overlay (`overlay`, `scripts/lib/dll_lanes.py:331`) is the action's copy (reader
  R's inputs, subject C's projection) and retires as code of its own.
- **The commit's verdict on its declaration** (V9, item 1888) is a product action of the commit's
  own code: inputs `scripts/lib/wz_config.py` and what it imports, and the declaration files, all at
  C (`bx --product decl-verdict --at C`, bx RFC 0105 18).
- **Early cutoff of the projection** (optional, B8): a projection action whose product is the
  projection's listing makes two commits that differ only outside the declaration one derivation, as
  the projection's tree id does by hand today.

### 5.6 The postsubmit tier and the culprit

`bx --checks ci --at <tip>` with `confirm = true` (bx RFC 0112: a failed unit runs once more on
another machine and its verdict stays the failure) replaces `retry` and the flake records; the tip
record is the set's results file (0004 20 8). The culprit search walks first parents asking each
commit's keys (B3) and bisects by running the unit there; a step already judged is a lookup, as
today (`postsubmit.py` module docstring, "Finding the culprit").

### 5.7 Build shapes, size, the store validator, the hook

| Store | Action | Key |
|---|---|---|
| V4 shapes | `[checks.preflight]` with `cache = true`, format 4 | the record: the sources cargo read, the toolchain programs (`tool`), the target directory as build cache (0084 4.3) |
| V14 size | a product action per image (its product the symbol listing), the base built from `sources = [{ git = "self" }]` and `--source base=<merge base>` (bx RFC 0107 4.5.4) | the record, so the C toolchain and linker are `tool` lines |
| V13 validator | a run of `mnemosyne-cli validate-workspace` answered from its kept pass (bx RFC 0091, `[runs] record`) | the run's record; the program's bytes are its `tool` line |
| V15 guard rule C4b | retired by the owner after bx RFC 0091 stage 2 (0091 4.21) | the run's recipe and record |

### 5.8 The hosted track

The hosted runners do not run bx; their manifest (V11) is a second content-addressed store by
design (docs/design/hosted-verdict-flow.md 2.7). This design does not move it. It applies the rule
to it in one step of its own (stage H, section 7): K gains the digest of the code that enters a run
into the manifest and of the hosted judgment of the test record, in place of its schema word.

## 6. What bx lacks (requests to the bx session; not sent)

| | Request | Why wz needs it | Where bx stands |
|---|---|---|---|
| B1 | Find a check unit's pass by its read record (key format 4) and check the machine-side lines (`tool`, `home`, `above`) on the machine that would run it | 5.1: without it `[checks.ci]` would be kept under format 3, whose key omits the machine's oracles (`bx.toml:1150-1155`) | RFC 0084 stage 3 and 0091 4.6 step 4; stages 0 to 2 (shadow) built |
| B2 | Keep every non-pass observation (fail, unmeasured, blocked) under its verdict key, never answering from it; a later pass at a key that failed is not kept as a pass, across calls; `--keys` says `failed <run>` | principle 8; 5.3 `only-red`; 5.4 reds; 5.6 | RFC 0084 decision 7 keeps a failure's record only in the result file; RFC 0112 holds a failure against a pass within one call |
| B3 | `bx --checks <set> --at <commit> --keys` with format-4 states, for several commits in one call: per unit its key and `kept <run>`, `failed <run>`, `blocked`, `miss <first line that differs>`, `unknown <why>` | 5.3 `--narrow`; 5.4; 5.6; the readers of 4.2 | 0004 20 takes `--at` with `--keys`; format-4 states are 0084 stage 5 |
| B4 | A check unit's kept product addressable at a commit: `bx --product <set>/<unit> --at <commit> [--if-kept]`, so an action of another tree takes it by content | 5.2, 5.4: J_R over a commit's report | 0105 18 is for actions; 0105 20.13 leaves `--explain-product <unit>` to its stage 2 |
| B5 | The keep rule's own version in the key: when what bx keeps changes (the checks of RFC 0020 5.1, the classifier table of 0084 4.3, as on 2026-12-11), the passes kept under the earlier rule stop answering | the defect of section 2 one level down: a pass kept under the earlier rule (one that read a home path) answers under the later one | `bx-verdict-key` versions the key's form (0020 4.1); the 2026-12-11 amendment did not move it |
| B6 | `tool` lines for what an executed program loads from a tool or toolchain store (a compiler's driver library), or a stated reason the executable's digest pins it | 5.1: D holds `rustc -vV` today; a record that drops it omits an input D held | 0084 4.3 classes the toolchain directories as environment |
| B7 | A production unit (0105 section 20) keyed by its read record, with no declared `inputs` | 5.1: most lanes declare none, and a hand-written list cannot be narrow and right (0084 2.1) | 0105 20.3 requires declared inputs |
| B8 | (cost only) A source of this repository projected by paths, keyed by the tree of those paths | 5.2 J's key moves only when the record moves; 5.5 the projection becomes bx's | 0105 4.9 and 0107 4.5.4 key a source by its commit id |
| B9 | Record-only (shadow) for a set whose passes may not answer yet | stage 1: compare bx's "would have answered" with wz's store before anything answers | 0084 stage 1 records only `cache` units |

## 7. The migration order

Each stage writes its failing test first, and none leaves a verdict read under a key that omits an
input: a stage either adds inputs to the key a verdict is read under, or moves reading to a key that
holds a superset of the one before. A store retires only after its shadow agreed for the period of
bx RFC 0075 (two weeks, with no "would have answered" whose real run was not a pass).

| Stage | What moves | Why no input is omitted | Needs |
|---|---|---|---|
| 0.1 | wz only, now. Receipts become observations: the verdict of a receipt is J (`test_sets.unread_tests` and the layer's guarded legs) evaluated when it is read, over its kept log and the record at its commit; nothing derived is kept. `RECEIPT_SCHEMA`, `tests_unread` and `stale_schema` go; a receipt's format is a word no earlier reader takes as judged. A pass whose tests J cannot read is "to judge" (it runs; the pick's hold now keys on that reading, `REJUDGE`, not on a schema); a pass whose log was kept is judged again in seconds | the judging code is now an input of every verdict read, by being the code that reads (its digest is the code that runs); a log is content-addressed by its SHA-256 (`keep_log`, `scripts/lib/gate_ledger.py:487`) | - |
| 0.2 | wz only, now. A reader that looks up receipts at another commit keys them by that commit's own `lane_digest`, run over the clone in a copy of the commit's `scripts` (`dll_lanes.own_digests`; its analyses and digests kept in the plan store by that reader's version), never by the running one: the DLL reds and pick (`provider_of`) and the culprit search's lookups (`postsubmit.Digests.own`). A comparison of commits (the culprit search's moved landings) stays one reader's, and a digest kept for it is keyed by that reader's version | the writer's key function finds the writer's receipts; a mismatch is no longer read as "not run"; a kept comparison digest names its function | - |
| 0.3 | wz only, now. The pick counts every commit by J_R alone (0.1) and holds while the pinned commit has a pass J_R cannot read. Each commit's own J (its `gate_ledger`, run over the clone's receipts in a copy of its `scripts`, `dll_lanes.own_standings`) is read beside the count and never counted: a line's `"meaning"` names the units it reads otherwise, `"pin_meaning"` the pinned commit's, so a person sees where a change of meaning, not of the code judged, moved a pin | one judgment counts both sides; the other is said, not used | 0.1, 0.2 |
| 0.4 | wz only, now. The planner's store is split into records, indexes and bookkeeping (4.4) | a record's name holds every input of its bytes, so one name has one content; nothing is read under a slot's name as content | - |
| 1 | `[checks.ci]` records in shadow; wz compares bx's "would have answered" with its own plan's inherited and unchanged rows | nothing answers from bx | B9 (or B1's shadow if bx records non-`cache` units) |
| 2 | `[checks.ci]` `cache = true`, answered by records; lanes write their report as a product; verify-once becomes the bx call and J; V1 is written beside it for one window, then V1, V2, V3 and V5 retire | format 4 holds every file the run read (a superset of D's inputs), the tools by content, the home oracles checked on the machine, and the keep rule's version | B1, B5, B6, B7, B2 |
| 3 | J is `[actions.judge]`; the pick asks bx (5.4); the derivation and the declaration verdict are product actions (5.5); V7, V8, V9 and the overlay retire | J's key holds the judging code, the record and the report; the derivation's key holds the reader and the projection | B3, B4; derive-content-addressed.md stage 2 |
| 4 | postsubmit and the culprit on bx (5.6); `verdict_ledger.py`, `red_life.py` read bx's results; V6 retires | as stage 2 | B2, B3 |
| 5 | shapes on `[checks.preflight]` `cache = true`; size images as product actions; V4 and V14 retire | as stage 2, and the linker and C toolchain become `tool` lines V14's tree id lacked | B1, B6 |
| 6 | D(L, t) keys no verdict bx keeps; its schema word guards no stored verdict | D is a predictor only | stage 4 |
| H | the hosted manifest's K gains the judging code's digest in place of `SCHEMA` (5.8) | adds an input | - |
| O | the owner retires C4b (bx RFC 0091 4.21) and, after 0091 stage 2, the validator's cache moves to a recorded run | 0091's key is a superset of both | bx RFC 0091 stage 2 |

Stage 0 is worth doing before bx's stages land: it removes the three failures now, and it is the
target's shape (observation, then judgment) on today's store, so stage 2 changes where the
observations are kept, not what a verdict means.

## 8. What retires, and when

| Retires | When | Replaced by |
|---|---|---|
| `RECEIPT_SCHEMA`, `tests_unread`, `stale_schema`; the pick's hold by schema | stage 0.1 | J evaluated on read; the hold keyed by J's reading (`gate_ledger.judged`, `unread`) |
| The planner store's slot files (`analyses`, `program-keys`, `reader`, `digests` as grown tables) and `.usage` in the record tree | stage 0.4 | records, indexes outside the tree |
| The running reader's digests of older commits in `dll_lanes` (`provider_of`) | stage 0.2 | the commit's own key function |
| The receipt store `wz-receipts` (lanes, logs, plans), `gate_ledger.py`'s plan modes, `SCHEMA` | stage 2 | bx's result cache and its records |
| The verify-once plan, its "unchanged" and "inherited" rows | stage 2 | bx's lookup |
| `dll_lanes`' receipt reads, `keep_receipts`, the judging lock, the reader overlay, `$XDG_CACHE_HOME/wz-dll-lanes` (derivations, `own`, `objects`) | stage 3 | bx lookups and product actions |
| `postsubmit/<tip>` records, flake records, `retry` | stage 4 | bx's results, `confirm`, blocked keys |
| The shape receipts (`shapes/`) and `wz-preflight-history.jsonl`'s role as a verdict | stage 5 | `[checks.preflight]` kept passes |
| The size receipts (`$HOME/.cache/watching-zenoh/size-receipts`) | stage 5 | product actions |
| D(L, t) as a key (it stays as a predictor) | stage 6 | the read record |
| The hosted manifest's schema word as a guard | stage H | the judging code's digest in K |
| Guard rule C4b; the validator's cache | stage O, the owner's | bx RFC 0091 runs |

Not retired: the meaning of section 4.3, the plan store's memos (keyed by the reading code, which
is the rule), `lane_digest` as a predictor, and the hosted manifest as a store.

## 9. Open points for the coordinator

1. Stage 0 now, or straight to bx's stages: stage 0 costs a few commits in `gate_ledger.py`,
   `dll_lanes.py`, `postsubmit.py` and `test_sets.py` and removes the three failures before bx
   moves.
2. docs/design/derive-content-addressed.md decision 7 keeps a local cache in front of the fleet
   product. Under principle 6 it is a second store; it is a store of a product, not a verdict, so
   this
   design leaves it to that decision and names it.
3. A comparison under the asking tree's J (5.4) judges an older commit by rules it never had to
   meet. That is the point of comparing under one rule; the commit's own verdict (its landing) stays
   its own J's. The coordinator decides whether the pick may also report the commit's own J.
4. The requests B1 to B9 go to the bx session when this is approved.
