# Where wz's machine caches stay, and what the workstation keeps

Owner directive of 2026-12-18 (relayed by the bx session): the workstation's disk reached 98%. A
heavy artifact (a build tree, a disk cache, an image, a raw measurement output) stays on the
machine or at the site store that made it; the workstation receives verdicts and summaries, by
remote execution (`bx -- <cmd>`, `bx --actions`, a set's fan-out). What cannot move gets a byte
budget and last-use pruning, and this note says what stays and why.

The mechanism is one table and one pruner, `scripts/lib/cache_budget.py` (its docstring is the
rule). This note is the reading behind its rows.

## What the workstation held (2026-12-18, `du` of `~/.cache/watching-zenoh`)

| store | bytes | newest write |
|---|---|---|
| oracles/zenohd (build 6.7G, products 914M, src 13M) | 7.6G | 12-17 |
| oracles/fixtures (zenoh-c-unstable 3.1G, zenoh-pico 12 x 79M, zenoh-c 2 x 21M) | 4.1G | 12-17 |
| oracles/sce-codegen (40 entries) | 2.2G | 12-17 |
| oracles/codec-gen (2 entries) | 97M | 12-13 |
| ro-tree (one root) | 5.6G | 12-10 |
| size-receipts (2382 trees of receipts, diff/ 129M of 5154 files) | 5.1G | 12-18 |
| plan-store (lane-digest/analyses 2.0G, probes 503M, texts 420M, rust-scan 286M, the rest) | 3.6G | 12-17 |
| rocksdb-engine | 90M | 12-02 |
| selftest-twice | 4.9M | 12-11 |
| perf-receipts | 448K | 12-15 |

Beside them, not under this directory: `.claude/worktrees` (20G) holds checkouts, which `bx-wt`
owns (`bx-wt rm`, `bx-wt abandon`), not caches; `~/.cache/wz-verify-store` (972M) prunes itself (32
entries, seven days, `scripts/wz-verify.sh`); `wz-agent-checks` (157M), `wz-validate-cache` (112M),
`wz-gitlinks` (74M) and `wz-dll-lanes` (41M) are small; the package repository's own cache (39G) is that
repository's, not this one's. The source copies bx itself writes for a remote run are bx's (its
debt 641).

## Who writes and reads each store, and where it runs

The lanes do not run on the workstation: `[checks.ci]` and `[checks.preflight]` are `local = "never"`
(bx.toml:1946, bx.toml:1961), so a store a lane makes is made on a build machine. What the
workstation holds was written by what runs here: the size verdict an author runs, the planner the
hooks and the landing queue run, the integrator's derivations, and a `bx -- <cmd>` that bx placed on
this host or one run with `--local`.

| store | writer (file:line) | what it holds | reader | runs |
|---|---|---|---|---|
| size-receipts/<tree> | scripts/size-verdict.sh:150 (`lay`, through scripts/lib/size_verdict.py `keep`), into the verdict's scratch since this note | each image's receipt (section lines, symbols, fingerprint), 0.3 to 3 MB | the verdict itself, within its run | locally; the receipt is a copy of the product bx keeps at the site |
| size-receipts/diff | scripts/size-verdict.sh:175 | the per-symbol difference of a verdict, a few kB | the coordinator, documents that cite one | locally |
| oracles/zenohd/<v>/build | scripts/build-zenohd.sh:207 (under the version's lock) | cargo's target of each pinned upstream oracle | the next build of that oracle | wherever an interop test or lane asks for an oracle |
| oracles/zenohd/<v>/products | scripts/lib/oracle_store.py:245 `publish` | the installed oracles | oracle_store.py:189 `materialize_oracle` copies one into the checkout, touching its key file (:206, :216) | as above |
| oracles/fixtures | scripts/lib/fixtures.py:455 `store_root`, built in `_ensure_one` | each fixture by the key of its inputs | the test that ensures it, through the Rust door `wz_codegen_build::ensure_fixture` or the lane; the marker's time is its last use (:861) | wherever the test runs |
| oracles/sce-codegen | scripts/lib/sce-codegen-oracle.sh:353 `sce_codegen_store_publish` (scripts/build-sce.sh) | the sce-codegen of each SCE source state | `sce_codegen_binary` (touching `.used`, :373) and the codegen crates' build scripts (crates/wz-codegen-build/src/oracle_store.rs:85) | wherever a regeneration or a codegen build runs, the landing's derivation among them |
| oracles/codec-gen | scripts/build-codec-gen.sh:79 | the codec generator | the landing's regeneration (touching `.used`, :93) | as above |
| ro-tree | scripts/run-ci.sh:20416 through scripts/lib/tree_root.py `claim` | Layer Ero's artifact root: one tree's pico oracle and cargo target | the same lane, again on the same tree | where Ero runs; the workstation's root is from a direct run of 12-10 |
| offline-build | scripts/lib/offline_build.py:879 through `tree_root.held` | the offline build's stage | the same build again | where it runs (none on the workstation now) |
| plan-store | scripts/lib/plan_store.py:75 (lane_digest.py, lane_graph.py, preflight_shapes.py, dll_lanes.py, commit_verdict.py) | the planner's records by the digest of what made them | every plan of a checkout of the machine | locally: the hooks, `verify-once.sh --plan` and the landing queue plan on the workstation |
| perf-receipts | scripts/lib/perf_landings.py:1144 | each board's reading of a tree | the next reading of that tree (:1217) | the perf sheriff's machine |
| rocksdb-engine | scripts/lib/nondefault_legs.py:798, built by scripts/lib/rocksdb_engine.py | the RocksDB library the non-default legs link | those legs (`ROCKSDB_LIB_DIR`) | where the legs run |
| selftest-twice | no writer in this tree: an older Layer C0det kept its runs there | - | - | - |

## The decision, per store

**size-receipts: made and kept remote; the workstation gets the verdict and the diff.** Each
image is the product of a bx action (`size-nostd`, `size-pdef`, `size-api`, `size-ship`, bx.toml), made
once in the fleet and kept at the site; the image itself never leaves the build machine, and the
product is its receipt alone (scripts/lib/size_image.py writes `products/size-<image>/receipt` and
nothing else). The verdict needs both receipts of a pair on one machine to compare them, so it
lays them, but now in its own scratch, which goes with it (scripts/size-verdict.sh:85): a receipt is
a few MB that bx lays again in seconds (`bx --product size-<image> --at <driver> --source
measured=<commit> --source toolchain=<commit> --into <dir>`) and nothing read the kept copies across
runs. What comes back and stays is the verdict's own output and the per-symbol difference,
`size-receipts/diff/<base tree>-<head tree>-<image>.txt` (a few kB), held to 256 MiB, the least recently
written first. The receipts the older verdict kept (about 5 GB) are the row `size-receipts` of
budget 0: every verdict lets go of the ones idle six hours.

**oracles/zenohd: kept where they are built, 3 GiB of builds and 1 GiB of products per version.**
An interop test needs the oracle on the machine it runs on, so the product cannot stay at the site
without a run of its own there. The build directory is only the next build's head start (a pruned
one costs a build from the clone kept beside it, about 11 minutes); 3 GiB holds zenohd's own and one
more. The products are what tests copy; 1 GiB holds all of one recipe. Publishing an oracle prunes
both, under the version's lock it already holds. oracle_store.py's own rule (a product of another
recipe idle 14 days goes) stays: it knows which recipe is current, which a budget does not.

**oracles/fixtures: kept where the test runs, 4 GiB.** A fixture is linked into the checkout the
test runs in, so it is local to that run by construction. 4 GiB holds the unstable zenoh-c build
and a dozen pico builds; a build prunes the rest by the marker each ensure touches.

**oracles/sce-codegen and codec-gen: kept where codegen runs, 512 MiB and 256 MiB, and 14 days.**
Every regeneration and codegen crate's build script runs the binary, and the landing's derivation
runs on the integrator's machine, so the workstation keeps a few. The two stores had the same age
rule written twice in shell; both now call the pruner, which keeps that window and adds the budget.

**ro-tree and offline-build: made where their lane runs, 6 GiB and 2 days idle.** A root is one
tree's build; a new tree is a new root, so an idle root is rarely reused. `tree_root.claim` with
`--budget <row>` holds the base to its row under tree_root's own locks; the workstation's 5.6 GB root
of 12-10 goes at the next prune.

**plan-store: stays local, 1 GiB of analyses and 256 MiB of every other record tree.** The planner
runs on the workstation (hooks, the queue, `verify-once.sh --plan`), and a record it does not find it
makes again, so the records are the machine's own. Their limits move from plan_store.py into the
table (2 GiB and 512 MiB before); plan_store.trim keeps trimming each record tree on its writes.

**rocksdb-engine and perf-receipts: stay local, 512 MiB and 64 MiB.** Small; a build or a reading
prunes, and each use marks its entry.

**selftest-twice: no longer written; budget 0.**

## Steady state on the workstation

With every store at its budget and the lanes' roots idle: about 256M + 4G (zenohd) + 4G
(fixtures) + 768M (codegen) + about 2.5G (planner) + 0.6G, near 12 GiB, against 28 GiB measured;
up to 24 GiB while an Ero or offline build root is in use.

## What the coordinator runs once after landing

    python3 scripts/lib/cache_budget.py report            # what each store holds and would let go
    python3 scripts/lib/cache_budget.py prune-all         # hold every store to its row

From the table above, the first `prune-all` lets go of about 5 GB of receipts, 3.8 GB of zenohd
builds, 1.7 GB of sce-codegen, the 5.6 GB ro-tree root and 1.6 GB of planner records, and of the
fixtures what is past 4 GiB: 18 to 21 GiB. An entry used within six hours is never let go, so a
run in progress keeps what it took.

## What this does not move

- A `bx -- <cmd>` that bx places on this host still writes its caches here; keeping wz's heavy runs
  off the workstation is a placement rule of bx (its machine entry), not of this repository. The
  budgets bound what such a run leaves.
- The Rust door of the sce-codegen store (crates/wz-codegen-build) takes an entry without touching
  `.used`, so an entry only build scripts take ages from its last shell use; the window and the
  budget may let go of it, and the next build makes it again.
- `docs/design/verdicts-as-content-addressed-actions.md` section 8 lists the size receipts as retiring
  at its stage 5; that is this change for the workstation's copy.
