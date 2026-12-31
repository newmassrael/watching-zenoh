# Agent reference

Status: reference, 2026-12-22.

This file is NOT auto-loaded. `CLAUDE.md` carries the rules every session needs
and points here, by section name, for the detail that only matters when the
matching action is being taken (pushing, adding a license header, citing
upstream, bumping a pin). The rules themselves are `CLAUDE.md`'s; the hooks and
scripts named here own their behaviour.

## 1. Local CI gates (read before a push or when a hook refuses)

The whole gate is moving from hosted CI to the build fleet, judged before a
commit lands; the structure and its stages are in `docs/verdicts-in-the-fleet.md`.
Today `bx --checks ci` runs every lane of `scripts/run-ci.sh` as a fleet unit
(`--` plus `python3 scripts/lib/runci_plan.py --only <ids>` runs a subset).

`.githooks/` provides three hooks. One-time install per clone:

```
git config core.hooksPath .githooks
python3 scripts/lib/merge_drivers.py --install
```

The second line registers, under the name `.gitattributes` gives each
(`wz-<name>`), every merge driver a `[land.merge.<name>]` of `bx.toml`
declares: the row tables, the tokio exit ratchet, the red lanes, the size
ledger, the derived files, the notes' row tables and the build profiles.
Each is the declared command followed by the second half `merge_drivers.py`
states: where the branch's copy of the program predates its arguments, it
writes git's text merge into the file and leaves the path unmerged, so the
merge stops there and a person reads it. Run it again when a landing changes a declaration. A clone
without a driver falls back to git's text merge of its paths, silently, so
`merge_drivers.py --check --clone` refuses it by the driver's name in the
land preflight and in pre-push gate 0d. The landing queue's integrator does
not read `.gitattributes`: bx installs each `[land.merge.<name>]` into its
clone as `merge.bx-land-<name>` and its `info/attributes` lines, which
outrank `.gitattributes`, and gate 0d holds that clone to them.

- **pre-commit** -- seven checks; ~0.35s for a ledger-only commit, plus
  rustfmt when a `.rs` is staged. Checks 5, 6 and 8 refuse an identity or a
  home path the commit would publish and a staged shell script that does not
  parse; the lock freshness and ABI register checks left the hook on 2026-12-05
  for hosted Layers L and C0 (owner: local verification within minutes). (1) a staged
  `Cargo.toml` or `crates/**/Cargo.toml` without `Cargo.lock` (R52.1);
  (2) rustfmt on the staged bytes of every `.rs` that
  `scripts/lib/rust-fmt-scope.sh` holds (any Cargo workspace's) (R311au);
  (3) **schema pin (R311y418)**, via `scripts/lib/schema-pin-gate.sh` --
  refuses the commit when the **index's** store `schema_version` exceeds
  `MNEMOSYNE_MAX_SCHEMA` in `scripts/install-mnemosyne-cli.sh`, i.e.
  when a local mutate has migrated the store past what the pinned CI
  reader can open; and when that ceiling moves without `MNEMOSYNE_REV`
  moving too, since raising the ceiling alone only silences the gate.
  Check 4 is blind to the schema case in the shape that has fired (the
  local binary that just migrated the store can still read it, so it
  passes while hosted Layer A reds); every firing so far surfaced on
  hosted CI, never locally. Bump
  `MNEMOSYNE_REV` and `MNEMOSYNE_MAX_SCHEMA` together, in their own
  commit. (4) `mnemosyne-cli validate-workspace` -- blocks any commit
  that introduces a new T1 orphan or a resolved-but-still-ledgered
  entry (drift catch). A commit that stages no file the validator reads
  is not asked for (`scripts/lib/validate_once.py --commit`).
- **commit-msg** -- enforces `COMMIT_FORMAT.md` (subject and body
  <=72 bytes per line, no multi-line bullet wraps, no
  Co-Authored-By / "Generated with Claude Code" / emoji).
- **pre-push** -- by default only the publication gates (0q, 0, 0b, 0b2, 0c),
  main's one writer (0p), the schema pin (1), no pending ABI record on main (1b),
  no gate header waiting for its landing's round on main (1d), no test module of the commit
  for main that reaches the host outside its crate's `tests/system` and did not on main (1g), the
  pico ABI crate's
  `pinning-lock` naming every feature of the crate (1h), each script a ported gate keeps
  as its row of `scripts/lib/retired-scripts.tsv` holds it (1i), no capability macro
  a landing's profiles state otherwise than the ABI baselines record it (1j), each non-default
  feature decided in the feature-gate tables of `scripts/lib/feature_gate_diagnostic.py` (1k),
  no crate's tests waiting on the host outside the
  one guard in more places than main's do (1n), nothing the tree owes that main's does not, by its name
  (1o; `scripts/lib/held_counts.py`, where a gate states no number, a new one is a row with
  its reason and a count is made anew for the files that moved alone), the SSOT (2), and what the landing
  changes compiled (1p, below)
  (owner, 2026-12-05: local verification and a landing each
  within five minutes, every other check on hosted CI on each push to main; the
  opt-in extended sweep that ran the rest locally was deleted). The owner's
  2026-09-23 instruction supersedes the accumulated local-sweep requirements:
  **slow checks belong in hosted CI**, even when they only parse source files.
  One push spent over 16 minutes in static checks; the previous full hook took
  about 90 minutes. Historical warm timings are not a current runtime budget.

  **What a landing changes compiles before it** (owner, 2026-12-26; gate 1p):
  the library that ships, with the features of each release profile, where what it
  is built by moved, the packages that changed, each `cargo check` in its default
  form, and the session core's library with every feature on and with all but what
  raises a bound, in the fleet (`scripts/lib/land_compiles.py`). An item judged
  alone, whose pass by itself lands nothing, is asked for no build. The integrator starts it beside the derive
  and the hook (`[land.ahead]` of `bx.toml`), and the hook waits for what is
  left and says for how many seconds. A build that fails returns the item. No
  test, lint or other form is asked before a landing.

  **The forms a landing reaches compile after it** (owner, 2026-12-25; from
  2026-12-19 the hook compiled the first 30 before it, gate 1l).
  `python3 -I scripts/lib/nondefault_legs.py forms --range <merge-base>..<tip>`
  lists the forms a change reaches: the feature sets of the legs that build
  each line it changed, as `cargo clippy --all-targets -- -D warnings` of one
  package each, ranked by how many of the change's conditions each answers
  (the forms a moved predicate takes a line out of or puts it into, and
  those that hold one side of a name, a call or an arm the change touched
  and leave the other off, first; then the plain build of each changed
  package). What no form of the package answers is asked of the packages
  that depend on it. A package of another workspace that builds a changed one
  by its path (`conformance/differential-coop`, whose tests are lane E19) is
  asked where it names a `pub` item the change took or moved. Each is a unit
  of `[checks.land-forms]`, one package a unit, never two packages with
  `--all-features` in one command. They compile after the landing: bx judges the set
  `[checks.postsubmit-forms]` at each landing (`[land] after` of `bx.toml`),
  whose plan (`scripts/lib/postsubmit_forms.py`) asks for the forms the
  landing reaches, the red ones and those of the packages that have waited
  longest, each by the digest of the command and of every file it reads
  (`leg_forms.key_of`). Its units
  ask for the fleet's lowest band, so what a landing waits for goes first
  and bx decides how many run at once. Beside the forms a turn judges the
  lanes of `postsubmit_forms.LANES` (E19, zenoh on the cooperative engine;
  C0s; C0wv, the tests of
  `tools/wz-verify` and each gate held to its reads; E, zenoh-pico's programs and the
  conformance suite's upper tester against wz's pico library; C1ut, the suite's upper testers
  above every library; Z8, upstream's own tests over the cooperative engine, whose report comes
  back beside the answer; C1cap, the shard Layer C1 leaves out; C1cm, the pico library's tests over
  memory that faults until it is committed, as Windows gives it), each by what it
  reads, in the set
  `[checks.postsubmit-lanes]`, one turn at a time. `[checks.land-compiles]` asks first
  whether the C interface compiles with every feature a host holds at once, the engine under it
  with its tests and as one thread steps it, and the
  session core with none, and again what stands red of its builds. `[checks.postsubmit-gates]` judges every
  static gate (Layer C0) in a few units (`scripts/lib/gate_turn.py`), whose last
  line names each red gate; six dear legs are a unit each, asked again only once what they read moved. `[checks.postsubmit-legs]`
  judges the test legs of C1bnl, and between 01:00 and 07:00 in Korea as many of
  those that owe an answer as the night has hours for. `[checks.postsubmit-rest]` goes
  round the other lanes that the hosted night does not run, half of a turn's places to the answered
  ones that moved since and half to the longest unjudged, and `[checks.postsubmit-long]` round their
  units of over an hour, each a day after its last answer
  (`docs/verdicts-in-the-fleet.md` § 8). bx keeps the answers with
  the queue's record, and `scripts/land.sh` prints what is red there after
  each submission, as `--status` does: each red unit of either set with the
  landings since it last passed and the item and branch of each, of a form
  those alone that changed a file it reads, and RED where main got no answer.
  Whoever landed one of those items repairs it. `bx --land-queue --after N`
  counts the last N landings whose turn answered. Changes of
  2026-12-19 reached 1, 5, 92 and 233 forms, so most items are compiled
  whole before they land. `--first N` and `--after N` print a part of the
  ranking; run the first forms yourself before you submit an item that
  changes a feature-gated path. It is a compile check, not a lane run: no
  test runs and no lane verdict is read.

  **No verdict is red.** A lane that measures or compares and ends with
  nothing measured (NOT-MEASURED, an empty table, nothing run) fails: hosted
  runs arm `WZ_DECLINED_EXPECT`, so run-ci.sh fails a lane that ran nothing,
  and a measuring leg's NOT-MEASURED ends it in a failure. The red sheriff
  (`red_life.py`) reads a lane step a run cut while it ran as a fail too, and
  opens each red's row with the owner the `owners` table of
  `deploy/red-lanes.json` names for its area (unit, lane, longest
  `<prefix>*`, then `*`), so each red of a night has a row and an owner the
  next morning: job, first error, the first commit of the red, owner.

  **Land through `bash scripts/land.sh`** (owner, 2026-10-27). Several
  sessions land on `main` from worktrees of several clones, and a push that
  filed ledger round N used to lose the hook's minute to another push that
  filed N, then be refused by origin after its hook passed. `main` therefore
  has one writer, the bx landing queue (`bx --land`, bx RFC 0024; `[land]` in
  `bx.toml`). `land.sh --commit <sha>` submits that commit, which must be the
  folder's HEAD, as `refs/bx-land/main/items/<id>`,
  prints `LAND_ITEM=<id>` and ends without waiting, so a session keeps more
  than one item open; one integrator, a systemd user unit
  `bx-land@<key>.service` over its own clone, merges it onto `main`, files
  the ledger round its descriptor carries (`file-round`, placed on a machine
  that holds the pinned ledger CLI, with the number the store gives it on that
  tree), judges the result with this repository's pre-push hook and pushes.
  `bash scripts/land.sh --wait <item>` waits for its end and, once it landed,
  moves the branch that submitted it onto `origin/main`
  (docs/design/land-submit-side.md, 7). Append-round arguments after `--`
  (without `--entry-id`) are written as a descriptor under `docs/rounds/pending/`
  (`round_descriptor.py write`, which judges only what the descriptor alone
  decides) and committed into the item; its impact ids, citations and prose
  shape are judged once, by the integrator's `file-round` on the candidate
  (docs/design/land-submit-side.md). A lane that changes or adds an entry of the store's inventory commits
  `docs/rounds/pending/<slug>.inventory.toml` (its form: `scripts/lib/inventory_edits.py`), which the same
  filing applies; a returned item keeps that commit, and
  `bash scripts/land.sh --commit <sha>` with no round submits it again. Before it submits, `land.sh`
  says what the queue would return the item for that git alone decides
  (`scripts/lib/land_preflight.py --check`): a conflict with `origin/main`,
  made as the integrator merges, with `bx.toml`'s merge drivers; a merge of the
  item that pre-push gate 0m refuses (some seconds for each merge whose
  generated files are derived again, once in a clone); and a conflict with an
  open item ahead of it, the items stacked in the queue's order. It names the paths, the other
  side's commits on them and how to land, and submits nothing (exit 1). It
  reads git's objects for seconds and is no lane. It refuses too an item that
  changes nothing, round descriptors aside, that main and the open items do not
  hold already, and names the items that hold it; a round of the ledger alone
  says `--ledger-only` (docs/design/land-submit-side.md, 8). `--land-after <item>` passes
  that item to `bx --land`, for a branch that merged an open item's commit to
  resolve its conflict with it. `--status` shows the queue
  (`bx --land-queue`). Exit codes, submitting: 0 submitted, 1 a step
  refused, 2 usage or a dirty tree, 3 the queue did not take it; waiting: 0
  landed, 1 returned, 3 cancelled or not known, 4 landed but the branch was not
  moved onto `origin/main`.

  **Verification lanes run after the landing, not before it** (2026-11-26,
  2026-12-05). Neither `land.sh` nor the queue runs a lane: admission is the
  integrator's judgment by the hook. Hosted CI runs every lane on each push to
  main, and a red there is a round with an owner. No lane runs before
  `land.sh`. `bash scripts/verify-once.sh` (planner and store
  `scripts/lib/gate_ledger.py`) runs again, in the fleet and by digest, a red
  lane that run named, on its repair; it is no landing step. It reads the lane set, each
  lane's class and its digest D(L, t) from `scripts/lib/lane_digest.py`, which
  hashes the definitions of `run-ci.sh` the lane runs (its function, what that
  calls, the code outside functions), its environment and every tracked file it
  can read; `lane_digest.py --explain <lane> --base <ref>` says why a lane
  moved. A lane is run when its digest moved from the merge base with the base
  and the clone holds no pass at that digest; the units run in one
  `bx --checks ci` call, and a lane with a pass is INHERITED, printed with the
  commit it was judged on. Class S lanes (statistics) are never run or reused
  here. Each verdict is a receipt in the clone's receipt store,
  `<git common dir>/wz-receipts/<lane>/<digest[0:2]>/<digest>/<sha256>.json`,
  named by the hash of its bytes and published with link(2), so no receipt is
  ever overwritten (the defect that removed the first receipts on 2026-10-19).
  No receipt is written from a dirty or untracked checkout, a receipt whose bytes
  or key do not match is ignored and reported, and a failure is never reused.
  Nothing that admits a candidate to `main` reads receipts.

  `verify-once.sh` modes (none is run before a landing): the default (the
  lanes the branch moved, without a pass), `--only-red` (the lanes whose latest verdict at their current digest
  failed), `--all --reason '<why>'` (every lane; without a reason it is refused
  when the store already holds a verdict at any of their digests, with a line
  starting `verify-once: REFUSED --all:` and exit 3; the reason is kept in each
  receipt), `--plan` and `--check` (run nothing), `--summary` (one line per
  judged lane: lane, digest, verdict, executor class, for a round's
  verification). Do not chain `run-ci.sh` lanes by hand to get the same
  answer: a chain re-runs every lane the store already judged.

  Gate 0p refuses a push to `main` from any clone that is not the
  integrator's (`git config wz.land-integrator true`). Refs of the queue
  (`refs/bx-land/<branch>/...`) get only the public gates (confidential
  vocabulary, home paths, identities) over what they add
  (`scripts/lib/push-refs.sh`); the repository's own gates judge the candidate
  after the integrator has put it on the tip. bx writes no installation's path
  into the queue's public log (bx RFC 0024, 4.3a). The previous hosted run's
  verdict holds no push back (owner, 2026-12-05): a red there is paid as a
  round of its own. `--ack-red` and `WZ_ACK_RED` are gone, since a verdict
  that depends on the pusher's environment cannot be reproduced by a queue
  integrator.

  The integrator's clone has to be a directory named `watching-zenoh`, hold the
  six submodules (`validate-workspace` fails without `vendor/`), read the
  clone-local term list (`.git/wz-nda-terms.txt`, linked to the main
  checkout's), carry an identity gate 0c accepts, set `core.hooksPath
  .githooks`, and be marked `git config wz.land-integrator true`; mark no other
  clone, since the marker admits every push to `main` it makes. Until the
  server's rule admits only the integrator's identity to `main` (RFC 4.12, the
  owner's step), the marker is the only thing that keeps a second writer out.

  The hook's gates are the one writer of main (0p), the queue's refs (0q),
  confidential vocabulary, home paths and identities (0/0b/0b2/0c), the schema
  and tool pins (1), no pending ABI record on main (1b), no gate header citing
  `R<landing>` without its row of `deploy/gate-landings.toml` on main (1d) and workspace SSOT validation (2). Every other check runs on hosted CI on each push to main
  (owner, 2026-12-05); the opt-in extended sweep that ran them below a policy
  boundary was deleted as a second copy of hosted CI.
  The gate `hook_default_region_gate` (`scripts/wz-verify.sh`) holds the list: the checks every
  push runs, with each one's measured seconds, the checks left to hosted CI with
  the `run-ci.sh` lane each is left to, and a refusal of any switch
  (`WZ_PREPUSH_...`) that would bring a local sweep back.

  The static gates, feature tests and census, Layer 0, changed-crate tests,
  documentation checks, reduced-feature checks, clippy and workspace builds run
  on hosted CI. Verify the change's focused behavior during development; do not
  repeat a broad CI sweep just because a push is about to happen.
  `bash scripts/verify-once.sh` re-runs a named red lane, and
  `bash scripts/run-ci.sh` runs the whole local CI.

- **One lane, one item** (owner, 2026-12-10). A worker on one item verifies
  only that item: its build and the tests it wrote or changed, by name, and
  clippy in the forms its change reaches, which
  `python3 scripts/lib/nondefault_legs.py forms --range origin/main..HEAD`
  prints as commands, so no form is picked by hand. It
  does not run the full gate array, the Layer C0 family or the count-guard
  oracle. Each lane lands as an item of its own with `bash scripts/land.sh`;
  lanes are no longer merged by hand on an integration branch and judged
  there before a push. The queue judges items by their prefixes (bx RFC 0024
  4.7b) and returns only the item that broke. What the batch of 2026-10-09
  was for, one verification paid for many items, is now the input-keyed
  receipts': a lane (its digest) or a build shape (its key) that holds a pass
  is not run again by any item, and a red re-runs only what failed and what
  the repair moved. Do not hold work waiting for a hosted run; read its
  result when it arrives. Never skip a failing gate and never bypass the
  hooks.

**How complete the tests are.** Two lanes measure the suite rather than the code: a
change is made to the code and a test has to fail. Layer C0mut does it to every leg of
the analyzer's verdict on every push (`scripts/lib/verdict_leg_mutation.py`). Layer Cmut
does it to the scopes of `deploy/mutation_ratchet.json` with cargo-mutants, nightly
(`.github/workflows/mutation.yml`), and holds the mutants each scope's tests miss to its
committed list of them; every missed mutant it prints is a test to write
(`docs/mutation-testing.md`).

**Whether the code is correct and safe.** Four opt-in lanes measure the cooperative engine's
crates in the feature sets the C library and the MCU kit images build them in
(`scripts/lib/verify_plan.py`), on the nightly `crates/wz-fuzz` pins (`scripts/verify.sh`), each a
hosted job of its own: Layer Vcov holds each crate's line, branch and function coverage to
`deploy/coverage_floor.json` and writes the functions no test reached; Layer Vtsan runs the tests
and the C programs under ThreadSanitizer, Layer Vasan under AddressSanitizer, and Layer Vmiri the
arena and host's-lock units under Miri. Run one with `bash scripts/run-ci.sh --layer <id>`; what each
proves and what it does not is `docs/verification.md`.

**A lane's legs (open-debt item 938).** A lane of `scripts/run-ci.sh` either
stops at its first red (`|| return 1`, the right shape when each step reads the
previous one's build) or declares its legs in a leg ledger:
`_runci_legs_open <lane> || return 1`, then
`_runci_leg <leg> [--after <leg>,...] -- <command>` per leg, then
`_runci_legs_close` as the lane's last command. A leg whose dependency did not
pass is recorded `skipped: depends on <dep>`; every other leg runs; the close
fails the lane once and names every failed and skipped leg, and so do the
run's final verdict line and its `::error` annotation. Repairing a red in a
ledger lane therefore shows the lane's other reds on the same run. A gate's
grade leans on its own `.selftest` leg. `tools/wz-verify/wz-verify/src/gates/runci_leg_ledger_gate.rs`
(Layer C0) holds these rules, refuses a `trap ... RETURN` (a lane's files go
under `_runci_lane_mktemp`, which `run_layer` removes), and holds two counts to
a ratchet that may only fall: lanes off the ledger that stop between two or
more checks, and `cargo test` commands that can run more than one test binary
without `--no-fail-fast`.

**Soft jobs and steps.** A `continue-on-error` job or step, or a step whose
command ends `|| echo "::warning::..."`, concludes `success` whatever it did,
so a reader of run verdicts never sees it; for a soft STEP the jobs API says `success` too and
only the job log holds the verdict. Every such site has an entry in
`deploy/soft_jobs.json`: why it is soft, the condition that makes it a gate,
`promote_after_green`, `allowed_consecutive_red`, and an expiry at most 90
days after its date, moved only by a renewal that says why. `python3
scripts/lib/soft_job_gate.py --check` (Layer C0) refuses a site with no entry, an entry with no site, a lapsed entry and
a malformed one, and a workflow file over 480,000 bytes (GitHub starts no run of one past
500 KB, so every verdict of the file is lost at once). It also fails the workflows a push to
main starts when they can hold more than six runners at once (PUSH_JOBS, a matrix row a job,
jobs ordered by `needs` not held together) or when their longest `needs` chain by
`timeout-minutes` passes 60 minutes (PUSH_TIME): the owner's 2026-12-06 limits for a push,
`ci.yml`'s PUSH TIER. The hosted half belongs to the first move of a round, beside
the previous run's jobs, and to the preflight before a landing:

```
python3 scripts/lib/soft_job_gate.py --hosted-last      # the last main runs of each workflow
python3 scripts/lib/soft_job_gate.py --hosted <run-id>  # the runs named
```

It prints each soft site's reading per matrix row, newest run first, and exits
1 when a site has been red on more consecutive main runs than its allowance
(and while it recovers from that, until it has the greens that would promote
it); it prints `promote:` with the edit when a site has earned its gate, and
exits 3 (NOT-MEASURED, never a pass) when gh, the network or a log cannot be
read. It refuses no push: a soft site that breaks
its promise is a debt to pay as its own round, not a reason the fix for some
other red cannot land.

`pre-commit` and `pre-push` require `mnemosyne-cli` on `PATH`
(install via
`cargo install --path /path/to/mnemosyne/crates/mnemosyne-cli`).
The agent-session MCP server is a SEPARATE binary at the same pin --
`bash scripts/install-mnemosyne-mcp.sh`, which reads `MNEMOSYNE_REV`
through the same parser the hooks use. It is deliberately not part of
the CI installer (CI never speaks MCP), which is exactly why it can
drift; see "Stale MCP server" below.
`pre-commit` and `pre-push` additionally require `python3` -- the schema
pin reads the store's `schema_version` with a real JSON parse, which is
indifferent to serialization and type-checks the value (the literal
`schema_version` also occurs 22x in ledger prose inside that file). Its
absence is a hard FAIL, not a skip: a gate that cannot read its input
must not report green. `run-ci.sh` is split on this -- Layers D (:4603)
and F (:4873) SKIP-green on python3 -- but each sits behind a
`WZ_*_REQUIRE` arming flag with a hosted hard-fail behind it, which a
git hook has neither of; Layer C0 (:1061) FAILs, and that is the shape
here.
`commit-msg` needs only bash + GNU grep with the `-P` flag.

### Products outside the checkout (`WZ_ARTIFACT_ROOT`)

Set `WZ_ARTIFACT_ROOT` to an absolute directory outside the checkout and
`run-ci.sh`, the oracle scripts (`build-zenohd.sh`, `build-zenoh-pico-cli.sh`,
`install-mbedtls.sh`, `build-sce.sh`, ...) and the test helpers put every
product there instead: cargo target directories, CMake build directories,
installed oracles, logs, Python bytecode. The layout under the root mirrors the
tree (`target/zenohd/zenohd`, `target/debug/...`,
`deploy/<x>/target/...`), and nothing is written into the checkout, so it can be
mounted read-only. Unset, every path is where it always was. The rule is stated
once in `scripts/lib/artifact-root.sh`; its Python and Rust readings are
`scripts/lib/artifact_root.py` and `wz_codegen_build::artifact`. Under a root a
cargo shim first on PATH gives each workspace its mirrored target directory and
refuses an explicit target directory inside the checkout.

Writing a new product path: spell it `$WZ_ARTIFACTS/<rel>` in a script that
called `wz_artifact_root_init`, `artifact("<rel>")` in a gate or a test helper.
`artifact_root_lint.py` (Layer C0) fails a spelling that bypasses the root, and
Layer Ero runs Ewire and its pico oracle build in a read-only mount of the
checkout to measure it.

A root a lane picks for itself outside the checkout (Layer Ero's artifact root,
Layer C1ob's stage) is named by the tree it builds, never by the checkout's
path. One path holds many trees: every bx slot of a repository runs at the same
path, and a worktree changes branch in place. Cargo judges a path dependency
fresh by times, so a root keyed by the path keeps a build script output another
tree made there. `scripts/lib/tree_root.py` names the root by the identity of
the tree (the HEAD tree, the changed and untracked files by content, each
submodule the same way), holds the root's lock while it is used, and retires the
roots used least recently; `artifact_root_lint` fails a root keyed by the path.

### Giving test executables back from a shared target

`scripts/lib/nondefault-tests-gate.sh` builds a test executable per test
target and feature set, so it gives back what its legs link; the target is
shared with every other cargo of the checkout, and `scripts/lib/artifact_reap.py`
is the one place anything leaves it.

- A leg runs as `artifact_reap.py run-tests`: the leg's `cargo test` built
  with `--no-run --message-format=json-render-diagnostics` (messages kept,
  diagnostics rendered as before), then run as written, the whole under the
  profile's run lock `.wz-test-run-lock`, held shared.
- `artifact_reap.py evict` takes only test units that build compiled (`fresh`
  false and `profile.test` true, `artifact_filenames.built_executables`), and
  a unit whole: every entry of the profile that carries the hash the
  executable's path does, at whatever place cargo's layout puts it
  (`unit_entries`), each moved out of cargo's sight before it is deleted. It
  plans and removes under `remove_units`: the run lock and cargo's three locks
  of the directory, exclusive, in cargo's order. A name that is no unit's of
  that profile, and a directory cargo holds no lock in, are refused.
  `sweep-target.sh`'s exact reap removes through the same function. A bin
  unit a `cargo test` builds for its integration tests is not a test unit:
  cargo names its executable by the uplifted link `<profile>/<name>`, and it is
  the package's program, left to every command that runs it.
- The units of one build (package, feature arguments, environment) go after
  the last leg of that build in the invocation; an eviction that finds a lock
  held is retried after the next leg, and the run's end waits for the locks.

What was read in cargo 1.97.0 (`src/tools/cargo` at rust tag 1.97.0):

- `Layout::new` takes `.cargo-build-lock` (exclusive), `.cargo-lock`
  (shared) and `.cargo-artifact-lock` (exclusive); `BuildRunner::compile`
  consumes the layout, and `ops::run_tests` executes the binaries after that
  returns. So no cargo lock is held while a test runs, which is why the run lock
  exists and is held to the last test.
- `check_filesystem` (`fingerprint/mod.rs`) finds a unit stale when one of
  its outputs is missing, so an executable deleted with its fingerprint kept is
  linked again, not judged fresh. The `could not execute process ... (never
  executed)` failure is the other shape: an executable removed between another
  cargo's build and its run, which the old `find ... -delete` over every
  executable of the target did to any command sharing it.
- `pkg_dir` and `c_extra_filename` both return `Metadata::unit_id`, so the
  executable and the fingerprint directory of a unit carry one hash.

Where a unit's files lie is not in that list: cargo 1.97 spread them over
`deps/`, `build/` and `.fingerprint/`, and 1.100 keeps them in
`build/<pkg>/<h>/`. `artifact_reap.py --check` (layer C0) builds a package with
the cargo of this tree and holds the reap and the eviction to what that cargo
then finds current, so a toolchain that moves them again turns it red.

Why not one eviction at the end of the run: the run lock already keeps an
eviction off a runner's binaries at any moment, and holding every leg's units
to the end brings back the measured 90 GB of one `--all-legs` run.

Held by `artifact_reap.py --selftest`: an eviction defers while a runner holds
the run lock and while a cargo holds the build lock, refuses an executable of
another directory, and removes nothing in those three cases; after it, no unit
has an executable without its fingerprint or the reverse, the compiled unit
and the one whose executable was already gone are gone, and the unit found
current, the unit no message names, a library unit and a bin unit named by its
uplifted link are whole; the same over units that are one directory each.
`artifact_filenames.py --selftest` holds that a unit
found current, and a bin unit's program, are not taken as built tests.

Residue: a cargo outside `run-tests` that runs a test of the very unit a leg
built is not covered by the run lock.

### The tests owed a leg

Each test no leg runs, as the last night's census read it, a line each (`<package> <test> asks
<features>`): the newest artifact `tests-owed-a-leg` of `nightly.yml`.

```
id=$(gh api "repos/{owner}/{repo}/actions/artifacts?name=tests-owed-a-leg&per_page=1" --jq '.artifacts[0].id')
gh api "repos/{owner}/{repo}/actions/artifacts/$id/zip" > owed.zip && unzip -p owed.zip
```

### A test run by hand

`cargo test <filter>` exits 0 when the filter selects no test, so a run typed by hand goes through the
door the legs go through:
`bx -- python3 scripts/lib/test_sets.py --run -- cargo test --manifest-path Cargo.toml -p <package> [--features ...] <filter>`.
It fails unless each filter selects a test and those pass, and for one that selects none it prints where
the tests so named stand, the features they are compiled under and the command that runs them.

### Oracles a machine builds once (the oracle store)

`$WZ_ORACLE_STORE`, else `$XDG_CACHE_HOME/watching-zenoh/oracles`, else
`~/.cache/watching-zenoh/oracles`, holds what one checkout of the machine built
for all of them: zenohd per version (`scripts/lib/oracle_store.py`) and
`sce-codegen` per SCE source state, `build-sce.sh` digest and toolchain
(`<store>/sce-codegen/<rev>-<dirty>-<recipe>-<toolchain>/`, "The store" in
`scripts/lib/sce-codegen-store.sh`). A new worktree, or a build machine's copy
of the tree, at a pin another checkout built runs that binary instead of
building it again; both doors still grade its stamp against the tree. A
`vendor/sce` with local changes is built in its checkout only. Remove an
entry to have it built again. `bx.toml`'s `[view] shared` names the
`sce-codegen` part so the slots of a build machine share it. The landing's
regeneration takes no program from a store and compiles none: bx makes each once
for the fleet (`[actions.sce-codegen]`, `[actions.xtask]`) and lays it in the
copy.

### Attributing a kit image's size change

To say what moved an image's text, flash, static RAM, stack objects or
symbols between two commits (a Qzk text gate or pico ceiling red, a row to
move in `deploy/text_budget.json`), build both trees in ONE run:

```
bx --label kit-size-delta -- bash scripts/kit-size-delta.sh --base origin/main zephyr-client-heap
```

It checks the base out in a temporary worktree (its submodules from this
checkout's repositories, no network), builds each image there and here with
each tree's own `scripts/kit-lane.sh build`, and prints the pico ceiling
gate's cells for base, head and the delta, the owners that moved and the
symbols that changed, largest first (`scripts/lib/kit_size_delta.py`). Both
builds are of one machine by construction, so do not pin `--host` and do not
compare two separate runs. `--variant plain` builds the gated image instead
of the ceiling's compare build; `--symbols N` prints more movers. Fetch first:
`origin/main` is the ref the run was sent with. It exits 1 only on a build
failure; a growth is printed, not judged.

## 2. Stale MCP server and the tool pin

**If the Mnemosyne concept resources are unreachable, the MCP server is STALE,
not absent.** `mnemosyne-mcp` is pinned to the same `MNEMOSYNE_REV` as the
CLI but nothing in the CI installer installs it, so a pin bump moves
the CLI and leaves the server behind; it then dies at startup parsing
a `mnemosyne.toml` field it does not know, and the client reports only
`Connection closed` -- which reads exactly like "no server configured".
Run `bash scripts/install-mnemosyne-mcp.sh` (reads the
rev from the pin, verifies with a real `initialize` handshake) and
restart the session. Do NOT proceed treating the concepts as
unavailable, and do NOT edit `mnemosyne.toml` to make the old server
start.

`mnemosyne.toml` carries `[tool] pin`, which must equal
`MNEMOSYNE_REV` in `scripts/install-mnemosyne-cli.sh` -- one fact in two
places on purpose: the installer constant is the SSOT (both workflows
install it; `install-mnemosyne-mcp.sh` parses it out of HEAD), while the
toml key is where every binary reads it, **including the MCP server,
which the installer's schema gate never interrogates**. A build whose
rev does not prefix-match the pin refuses with an actionable error
instead of silently reinterpreting the tree. Consequence when moving
it: install the new rev's **cli AND mcp**, confirm both from cargo's own
ledger (`~/.cargo/.crates.toml`, not `--version`), then move both
constants in ONE commit. Backwards, the old binary dies in TOML parse
before it can explain itself, and `MNEMOSYNE_PIN_SKIP=1` does not
rescue that -- it is read only after the config has parsed.

`scripts/lib/validate_once.py` keys a pass of the validator by the files the
pinned build opens, a reading made of one build's source (its `READ_AT`).
After the pin moves it keys the whole checkout and says so: no pass is
wrong, and each commit runs the validator again. To take the narrow key
back, run `strace -f -e trace=openat mnemosyne-cli validate-workspace`,
hold the files it opens to `is_read` there, read what the new build asks
git for, and move `READ_AT`.

## 3. Changelog append and `--impact`

`--impact` takes STORE SECTION IDS, not the section-number you would say out
loud -- `feature-inventory--.../5-atomic-feature-catalog/5-4-session`, not
`§5.4-session`. Copy them out of `mnemosyne-cli query --list-sections`.
The wrapper `scripts/append-round.sh` exists solely to resolve those ids BEFORE
the append: the window is one call wide -- `validate_workspace` catches a bad
ref, but only after the entry has FROZEN, at which point the fix is no longer a
retype but an `[[orphan_ledger]]` row plus a whole re-citing round. Calling
`mnemosyne-cli append-changelog-entry` directly still works and is what the
wrapper calls for each round; it just gives up the only cheap moment there is.

The CLI `append-changelog-entry` is the canonical append path; the MCP
server's `append_changelog_entry` is untested here, and the `_v2` tool name
is retired. New entries use `entry_id_prefix = "Round "` (the
date-based legacy entries remain as prose under the section heading; do not
retrofit them to `Round N` form -- frozen-ledger spirit applies even though
they predate the atomic store).

## 4. Atomic store background

Mnemosyne retired the ParsedDoc validator, the `GENERATED.md` render and the
`generate-docs` cascade. The former `mnemosyne.toml::workspace.docs` member
files (ARCHITECTURE.md, README.md, docs/*.md) are now ordinary human-readable
design notes that Mnemosyne no longer parses or section-orphan-validates. Edit
them directly; they are not the validated surface and may drift from the store.
To read the SSOT, use `mnemosyne-cli query` / `query_section`, not a rendered
doc.

The registered docs live in the atomic store with typed Section bodies, and no
raw `Edit` / `Write` carve-out remains. The schema version and the section and
entry counts move, so read them from `validate_workspace`, never from prose.

No NarrativeSection / `prose_blocks` escape-hatch -- that route is
`mnemosyne://concepts/anti-patterns` #9 violation (schema extensions are out of
scope; the 4 entity types are closed-form per Round 60 ratify). If a piece of
prose appears "un-decomposable", that is a signal to restructure the prose, not
to add an escape-hatch field.

## 5. License + SPDX header policy (detail)

This project is **source-available**:
`LicenseRef-watching-zenoh-NonCommercial-1.0` (free for personal
learning, non-commercial research and an organization's evaluation
outside production) OR `LicenseRef-watching-zenoh-Commercial` (every
other use, agreed in writing). `LICENSE` is the verbatim free-tier
text and `LICENSE-COMMERCIAL.md` states the commercial alternative.
The shape follows `sce-spec-workbench`.

The free tier was `AGPL-3.0-or-later` from 2026-08-25 to 2026-10-18
and `LGPL-3.0-or-later` before that. Revisions published under them
keep those terms for the copies they were given with (their texts are
in the git history; the `LICENSE-*GPL*` files were removed); this tree
carries the non-commercial expression from the relicense commit on.
The first move (LGPL to AGPL) and the second (AGPL to this one) used the
same tool. The
substitution is rerunnable and gated --
`scripts/lib/relicense_spdx.py` (exact-literal, `--check` mode FAILs
when any tracked file still carries the old expression).

That script takes a REQUIRED mode and has no default: `--check`
reads, `--apply` writes, `--selftest` drives both against a fixture.
An unknown argument is refused by name. Read and write are opposites here,
so the program will not guess which was meant: a default once sent `--help`
and typos down the rewrite path.

**Generated files** (`out/**`, committed in-repo since R311y22) carry
whatever header `sce-codegen` emits: SCE's own header where SCE emits
one (the statechart `*_sm.rs` files; MIT before the Round 3008 pin,
AGPL-3.0-only WITH the SCE Linking Exception OR SCE Commercial since),
and NO SPDX header at all on the
codec / buffer-pool emits (SCE does not header those). Do NOT add a wz
SPDX header to any `out/**` file, and do not overwrite an SCE-emitted
one -- SCE owns the generation-time header policy (see
`LICENSE-GENERATED.md` in the SCE repo). They are regenerated by the
`xtask` codegen SSOT and gated by run-ci Layer B2. A commit that changes
what they are made of carries the sources alone: the landing queue derives
them (bx.toml's `regen-codegen`), and `bx --actions -- regen-codegen`
writes them in a tree that wants them sooner, with the generators the fleet keeps.

**Third-party vendored code** keeps its original SPDX header. When the
first vendored snippet lands, add a top-level `THIRD_PARTY.md` ledger
recording origin, version, and license.

**The zenoh family** (`crates/wz-zenoh-*`, atom `api-compat-rust`) is
derived from upstream's crates, so it is NOT under the wz header: every
source file keeps upstream's notice block, then `SPDX-License-Identifier:
EPL-2.0 OR Apache-2.0`, then our `SPDX-FileCopyrightText` and a `Modified by
... Derived from <crate> 1.10.1, file <path>` statement, and the manifests
declare that expression (`LICENSES/` holds both texts). A new file of a family
crate copies the block of the file it derives from. `scripts/lib/
family_notice_gate.py` enforces it (form in the hook and Layer C0, resolution
against the pin in Layer Z); the only exempt member is the empty `zenoh`
facade, until it declares a public item. Decided 2026-10-24 under the owner's
delegation; the reasoning is in `THIRD_PARTY.md`.

**Doc / config files** that are not source (Markdown, JSON metadata,
config TOML) inherit the repo-level `LICENSE` and do not require
in-file SPDX headers.

## 6. External references (detail)

These are **reference sources, not dependencies** -- wz is written from scratch,
so nothing below is a cargo dep of this workspace. Upstream zenoh, zenoh-c and
zenoh-pico are presets of wz, not its boundary; these sources are what those
presets are measured against. Read them
directly whenever SCE / Zenoh state is in question; never infer from memory.

**Machine-local absolute paths are deliberately NOT recorded in `CLAUDE.md`.**
That file is committed: a path that is correct on one clone is wrong on the
next, it leaks the author's home layout, and nothing gates it. R311y302 is the
proof -- the absolute zenoh checkout path that used to live there had silently
rotted to a directory that no longer exists, and it was cited for months.
Resolve the paths per machine and keep them in agent memory or a local
untracked note.

- **SCE** -- the codegen engine; pinned, and read-only from wz sessions. The
  pin moves one SCE landing at a time (SCE ADR 0078 section 4):
  `python3 scripts/lib/sce_autoroll.py plan --sce <SCE clone at origin/main>`
  names the next landing, the branch, the regeneration commands and the
  checks, and changes nothing. Whether the candidate may move is read by
  `python3 scripts/lib/pin_door.py`: `made --out FILE` in a clean checkout of
  it, then `judge --made FILE`, with `--pairs` where it builds other code
  than its base. It exits 0 (it may), 1 (this blocks it) or 2 (unknown).
- **Zenoh (Rust) core crates** (`zenoh`, `zenoh-protocol`, `zenoh-codec`,
  `zenoh-buffers`, `zenoh-keyexpr`, `zenoh-config`, `zenoh-link-*`) at the
  pinned version, `UPSTREAM_VERSION` in `scripts/lib/upstream_feature_census.py`.
  This is what §5.12-codec / §5.1-transport anchor to, and it is why those
  domains are gradable. Do NOT locate the tree yourself: `upstream_root()` in
  `scripts/lib/upstream_citation_anchor_gate.py` is the one resolver, and it
  accepts only a checkout whose manifest declares exactly that version (no
  fallback; none found is a FAIL). The tree is a cargo git checkout, the
  `build-zenohd.sh` shallow clone, or an explicit `ZENOHD_SRC`; the registry
  cache copy of the crates is last in the census chain and lacks the workspace
  layout `upstream_root()` needs. A checkout of ANY OTHER version left on the
  machine (the previous pin's, for one) is a different upstream: a person who
  finds it reads it coherently and cites it, and the citations are wrong at
  the pin. Never cite from it.
- **The router pin moves in two landings: declare, then move.** The Windows
  runs of zenoh-pico's own programs take `zenohd` at `ZENOHD_VERSION`
  (`scripts/build-zenohd.sh`) from a cache a run of main's head saved, keyed
  by version, channel and runner. A landing that moves the pin alone leaves
  every run after it to build the router inside its deadline (307 s of 28
  minutes on 2026-12-08) until one saves the new key. So:
  1. Declare: set `NEXT` in `scripts/lib/router_pin_warm.py` to the release,
     run `python3 scripts/lib/upstream_release_distance.py --fetch` (it records
     the declared release's toolchain under `declared`), and land both. The
     next run of main's head that saves (`save` of
     `.github/actions/pico-upstream-programs`) builds the declared router once,
     taking the time from that run's programs, and saves it.
  2. Move: once the cache of main holds
     `pico-upstream-zenohd-<release>-<channel>-Windows-X64`, move
     `ZENOHD_VERSION`, clear `NEXT` and `--fetch` again, in one landing.
     Pre-push gate 0w (`router_pin_warm.py --landing`) refuses the move before
     that: a release main did not declare, a router main did not save, or a
     cache list it cannot read.
- **Zenoh STORAGE upstream -- needs a DELIBERATE checkout; no build provisions
  it.** `zenoh-plugin-storage-manager` and `zenoh-backend-traits` are nobody's
  cargo dependency, so the cargo-cache route never yields them. The
  §5.11-storage / §5.24-storage-backend atoms and `adminspace.rs` anchor to
  them, so grading their A3 impl axis needs a checkout of the `zenoh` repo's
  `plugins/` tree at the pinned version. **Whether that checkout exists on THIS
  machine is machine-local state: resolve it per the rule above -- never read
  "blocked" off a note, including a prior session's.** R311y339 is the proof:
  a note said "it BLOCKS work" and an agent-memory hook said "ABSENT ->
  UNGRADABLE" for ~37 rounds after the clone had already landed; both were
  quoted instead of checked, and the domain stayed shut for months over a
  directory that was there. Absent the checkout, A3-UNAUDITED is the honest
  state, not a gap to paper over -- but "absent" is a fact to establish, not to
  inherit.
- **zenoh-pico** -- vendored as a SUBMODULE at `vendor/zenoh-pico/`, so it is
  present in a clone that initialises submodules (`--recurse-submodules`, or a
  later `git submodule update --init`) and ABSENT from one that does not: a
  bare clone leaves the directory empty, and `git ls-files vendor/zenoh-pico/`
  yields the gitlink rather than the tree. `vendor/sce` is the same shape, so
  the contrast is not pico-versus-the-rest -- it is the two SUBMODULES against
  the zenoh references above, which no submodule carries and which each need
  provisioning of their own.
