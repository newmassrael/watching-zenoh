# Non-default test legs: build once, test many

Status: in progress, 2026-12-19.

Section 9 is the order of the work (`scripts/lib/nondefault_legs.py` holds what is built) and
section 10 the questions that need an answer before the code.

## 1. What is asked

`scripts/lib/nondefault-tests-gate.sh` (pre-push gate 2h with its `hook` legs, Layer C1bnl with
`--all-legs`, sharded by `WZ_LEGS_SHARD` of `WZ_LEGS_SHARDS`) runs each leg as its own
`cargo test`. A batch ran four shards of it in one worktree on one `CARGO_TARGET_DIR`: cargo
holds one build lock per target directory, so the four builds ran one at a time (three shards idle
for 15 min while one compiled the C++ of `librocksdb-sys`), and a build key dealt to two shards
was compiled by both. The gate is to take the shape of a test runner that builds once and runs
many times (cargo-nextest's archive and partition): a plan of build keys, a build phase that
compiles each key once, a run phase that runs the built executables per leg, and no native heavy
dependency compiled inside a leg. Its verdicts stay what they are.

## 2. The table as it stands (origin/main cab6c0196)

Read from the `LEGS` array by sourcing it, and from `cargo tree`; no leg was run.

| | count |
|---|---|
| legs | 347 (330 `hook`, 17 `lane`) |
| build keys (package, feature field, `@env` words) | 275 as spelled, 274 with features sorted |
| keys with more than one leg | 45 (at most 8 legs, a `wz-session-core` no-default key) |
| leg filters: module path / whole crate / `--test=` / `--test-target=` | 224 / 71 / 50 / 2 |
| keys whose legs all name a test target / none does / mixed | 36 / 227 / 12 |
| keys whose dependency graph holds `librocksdb-sys` | 2 (section 6) |

How today's plan deals those keys, replaying `census_shard_plan.py`'s rule (heaviest first to the
least loaded shard, ties by name, the median for a leg with no weight) over the leg keys and
`c1bnl_leg_weights.tsv`: with 4 shards, 35 of the 45 multi-leg keys land in more than one shard,
44 builds of a key more than one per key; with 8 shards (the hosted matrix), 41 keys and 60 extra
builds. On hosted runners each of those is a whole build on another machine.

Each leg today is `artifact_reap.py run-tests`: the leg's `cargo test --no-run` (messages kept),
then the same `cargo test`, which finds every unit current and runs, under the profile's run lock
held shared; after the last leg of a build in this invocation, `evict` removes the test units that
build compiled. So "build then run" exists per leg already; what does not exist is a key that is
built once across the legs and shards that need it, or two builds that do not share a lock.

## 3. The plan: build keys

A leg row is unchanged (`<pkg>|<scope>|<features>|<filter>|<handoff>`), and so is its leg key
(`--list-legs`, the name the weights use). A BUILD KEY is what cargo compiles for it:

- the package;
- `--no-default-features` or not (the `-default` token);
- the feature set cargo RESOLVES for the package (`cargo tree -p <pkg> <feature arguments> -e
  normal,build,dev -f {f}`): the named features, the defaults, every feature they imply and those
  a dev-dependency turns on for the package's tests. Two rows that spell one set differently (an
  order, a feature another implies, the defaults named or not) are one build; keyed on the spelling
  they were two keys of one cargo unit, and evicting the first key's units took the second's
  executables (a shard leg that exited 101 with no test output). A key is built with
  `--no-default-features --features <resolved set>`;
- the `@env:WZ_...=...` words, sorted (`WZ_COOP_VALUE_LOCKS=off` and its kind change the build,
  and they are passed to the run too, as today);
- the profile (`test` of `dev`) and the host target, fixed for this gate but written in the key so a
  later leg on another profile is another key and not a collision.

Its id is `<pkg>:<8 hex of the CRC of the canonical spelling>`, stable when rows move. Its TARGET
SELECTION is the union over its legs: every test target when any leg has no `--test` /
`--test-target` (cargo's default `cargo test` selection: lib, bins, integration tests, examples
built, doctests), otherwise exactly the targets its legs name (`wz_test_args` resolves a
`--test=<file>` to its target, merged or not). One invocation over the union compiles the same
units the legs compiled one by one: the package and its features are the same, and `cargo test`
activates dev-dependencies for every test target alike.

The plan is a pure function of the tree, so every shard computes the same one.

## 4. The build phase

Per key: `env <@env words> cargo test -p <pkg> <feature args> <target selection> --no-run
--message-format=json-render-diagnostics`. From the messages it keeps, per key, a manifest:
each `compiler-artifact` with `profile.test` and an `executable` (target name and kind, the
executable, the package's manifest directory), and each `build-script-executed`'s `linked_paths`
and `out_dir` of that package (what cargo puts in a test's environment, section 5). A key whose build
fails does not fail its legs by itself: each leg then runs its own `cargo test` through
`artifact_reap.py run-tests`, as today, so a leg whose own target builds keeps today's verdict when
another target of its key does not.

### 4.1 One target directory per concurrent writer, not per key

The brief asked for a target sub-directory per key. Measured, that multiplies the compilation by
the number of keys, because every dependency is compiled again in every directory. Proxy: the
distinct (package, resolved feature set) pairs `cargo tree -e normal,build,dev -f '{p} {f}'`
lists for each key, which is a lower bound of cargo's units (a unit's hash also holds its
dependencies'):

| layout | package builds |
|---|---|
| one shared target (today) | 1,171 |
| four directories, keys grouped by package | about 1,500 |
| one directory per package | 3,595 |
| one directory per key | 20,791 |

So the unit of isolation is the WRITER: one target directory per cargo that may build at the same
time as another on one checkout. A gate process takes a slot by a non-blocking `flock` on
`<dir>/.wz-ndt-slot`, trying in order:

- slot 0, the gate's target today (`${CARGO_TARGET_DIR:-$WZ_ARTIFACTS/crates/target}`): a hosted
  runner, which holds one shard, keeps the `rust-cache` restore it reads there;
- slot n >= 1, `$WZ_ARTIFACTS/target/nondefault-legs/slot-<n>`: outside the crates' target, so
  `sweep-target.sh`'s reap, which walks every profile directory under that target, does not reach
  it, and under the root's `/target/`, which the checkout ignores when no artifact root is set.

Four shards started in one tree take four slots and build side by side with no shared lock, with
no flag to set; the verdict does not depend on the slot, only the time does. The slots stay for
the next run (warm), and a worktree's removal takes them with its artifact root.

### 4.2 Shards split keys

`census_shard_plan.py` deals KEY ids, not leg keys; a key's weight is its build plus the runs of
its legs (section 7). A key is built by exactly one shard and its legs run there, so the 44 and 60
extra builds of section 2 are gone. Within a shard the keys are built in an order that keeps a
package's keys together (they share most units), heaviest package first.

### 4.3 Pipelined with the run, bounded on disk

All keys built before any run would hold every test executable at once; the table took 90 GB of
one build machine's disk before eviction existed (the measurement in the gate's comment). So the
phases overlap per slot: while the runner runs the legs of key k, the builder builds key k+1, and
at most `WZ_LEGS_AHEAD` (default 2) keys are built and not yet run. After a key's last leg the
key's test units are evicted by `artifact_reap.py evict`, under the locks it takes today, by the
builder between two of its builds (no cargo of the slot holds a lock then). The slot is one
process's, so the run lock that guards a runner against ANOTHER process's eviction is not taken
between the builder and the runner of one slot. A key with `@env` words may rebuild a unit in
place under the same name, so it is built only once every key before it has run, and the key after
it waits for it the same way.

## 5. The run phase

A leg runs ONLY what the build phase recorded for its key. Two drivers, one verdict rule:

- **exec** (the target): for each executable of the key that the leg's selection includes (the
  named target, or every test executable for a module path or a whole crate), in cargo's order
  (lib, bins, integration tests by name), run `<exe> [<filter>] --quiet [--skip ...]` with the
  working directory and environment cargo gives a test: cwd the package's manifest directory;
  `CARGO`, `CARGO_MANIFEST_DIR`, `CARGO_MANIFEST_PATH`, `CARGO_PKG_*`, `CARGO_CRATE_NAME`,
  `CARGO_PRIMARY_PACKAGE`, `OUT_DIR` when the package has a build script; the dynamic library
  path extended with the profile's `deps`, the `linked_paths` inside the target and the
  toolchain's library directory; the leg's `@env` words. That is the list cargo-nextest documents
  for the same job. A leg whose selection holds the library and the library has doc tests also
  runs `cargo test --doc -p <pkg> <feature args> [<filter>] --quiet -- <skips>` on its slot, as its
  `cargo test` does today (doc tests are compiled when run, by rustdoc; they cannot be archived).
- **cargo** (the oracle): the leg's `cargo test` exactly as today, after the build phase; cargo
  finds every unit current and runs. Its verdict is today's by construction.

`ran=` is summed from every `test result: ok. N passed` line of the leg, as now, and `ran < 1`
is a FAIL. The exec driver is the default (2026-12-02). `WZ_LEGS_DRIVER=both` on the four shards of the batch
of int-1202a read every leg equal but where the driver itself was wrong (a key that dropped a
row's dependency features, the jobserver's descriptors closed) and two tests that failed alike
under either driver, which were fixed in the tests' own code. The doc tests of a leg that selects
the library are run by the builder right after its key's build, so the runner takes no lock of
cargo: under the cargo driver a key's first leg waited for the builder's next build.

Runners per slot: `WZ_LEGS_RUNNERS` (default 1), legs dealt to them by recorded run time, longest
first. The default is 1 because legs bind ports, map shared memory and raise `RLIMIT_MEMLOCK`, and
two legs at once is an environment no verdict has been read in yet.

## 6. RocksDB

**Why a nondefault leg compiles it.** `rocksdb` and `librocksdb-sys` are already optional in
`crates/wz-runtime-tokio/Cargo.toml`, enabled only by `storage-backend-filesystem` (the
`.zenoh_datainfo` sidecar of the filesystem backend). `crates/wz/Cargo.toml`'s
`storage-backend-rocksdb = []` pulls nothing. `cargo tree -i librocksdb-sys` over all 275 keys
finds exactly two that hold it, and both name `storage-backend-filesystem` in their own row: the
`wz-ap-demo` whole-crate `hook` leg (44 features) and the wide `wz-runtime-tokio` `lane` leg (90
features). No default feature leaks it, so no manifest change is proposed: those two legs need
the engine.

**Why the batch compiles it and hosted CI does not.** The hosted `nondefault-legs` job runs
`.github/actions/rocksdb-engine` (`scripts/build-rocksdb-engine.sh` ->
`scripts/lib/rocksdb_engine.py`), which builds RocksDB once per (source checksum, recipe,
compiler, OS) with CMake as a shared library with five codecs, caches it, probes it, and exports
`ROCKSDB_LIB_DIR` and `LD_LIBRARY_PATH`. `runci_plan.py` runs `run-ci.sh --layer C1bnl` and not
that step, so in the batch `librocksdb-sys`'s build script compiles its own static engine (with
bundled snappy) inside the leg's build, under the target's lock. The two engines differ today:
hosted legs run the shared five-codec engine, batch legs the crate's static one. Why that compile
used one core was not established here (`cc` is built with `parallel`); both proposals below
remove the compile from the leg, which removes the lock held over it.

**Proposal A (chosen, 2026-12-01): the gate provisions the hosted engine itself.** In the build phase,
before the first key whose graph holds `librocksdb-sys` (known from the plan), the gate runs
`build-rocksdb-engine.sh` and builds and runs that key with the `ROCKSDB_LIB_DIR` and
`LD_LIBRARY_PATH` it prints; an engine the environment already names and `--verify` accepts (the
hosted step) is taken as is. Batch and hosted then run one engine. `rocksdb_engine.py` changes:

- the store the gate names (`WZ_ROCKSDB_ENGINE_STORE`) is per machine and content-addressed,
  `${XDG_CACHE_HOME:-~/.cache}/watching-zenoh/rocksdb-engine/<identity sha>`, listed in
  `bx.toml` `[view] shared` beside the sce-codegen store, so a new worktree does not build it
  again; with the variable unset the store stays `target/rocksdb-engine`, the hosted cache path;
- an entry is published by rename and a valid entry is never removed (today `build` removes
  `out` before the rename, which can pull a library from under a concurrent run), and a `flock`
  per identity keeps two shards from building it twice;
- the source is read from cargo's registry cache (`$CARGO_HOME/registry/cache/*/
  librocksdb-sys-<v>.crate`, checked against `Cargo.lock`'s checksum as now) before `curl`.

SYSTEM DEPENDENCY, stated as asked: the engine needs `cmake`, a C++ compiler and the development
packages of the five codecs (`libsnappy-dev`, `liblz4-dev`, `zlib1g-dev`, `libzstd-dev`,
`libbz2-dev`; their runtime libraries when a test runs), and `curl` only when the registry holds
no copy. `.github/apt-packages/ci/nondefault-legs.list` already lists all of them for the hosted
job. Whether the machines that take C1bnl units in the batch have them was not checked here; the
unit would ask for them through `runci_plan.py`'s `LANE_PACKAGES`, which is the change that adds a
dependency to those machines. Decided: the programs are `LANE_COMMANDS` and the codec packages
`LANE_PACKAGES` of C1bnl, and the machines are checked with `bx-provision` before it lands. An
engine that cannot be had FAILs every leg of the keys that need it, with the script's reason; no
leg runs on the crate's own engine.

**Proposal B (no new package): prebuild the crate's own engine.** Once per (`librocksdb-sys`
version, rustc, C++ compiler): `cargo build -p librocksdb-sys` with the two keys' features into a
fixed directory under the same shared store, then build the keys with `ROCKSDB_LIB_DIR=<its
out_dir>` and `ROCKSDB_STATIC=1` (its build script then links that `librocksdb.a` and compiles
only the bundled snappy). It keeps the batch's present engine and needs nothing new, but leaves
two recipes, the hosted one and this one.

## 7. The timing files

Two tables in the format `census_shard_plan.read_weights` reads, so its own selftest keeps reading
the first: `scripts/lib/c1bnl_leg_weights.tsv`, the run of each leg by its leg key, as before, and
`scripts/lib/c1bnl_build_weights.tsv`, the build of each key by its key id. The gate prints
`nondefault-tests: build <key id> -> <s>s` after a build and keeps printing `[<leg key>, <s>s]` after
a leg (now the run alone), and `nondefault_legs.py weights-from-log <log>...` writes both tables from
run logs, keeping their header comments and the rows the logs do not mention. A key's planning
weight is its build plus its legs' runs; a leg with no row is planned at the median run and named,
a key with no build row at the median build. Until the first refresh no build has a row, and the
leg rows, measured with their builds, carry them (builds counted once per leg, so heavy keys are
over-weighted; balance only).

The weights decide balance and no verdict: a plan whose tables weigh under 90 percent of its keys or
legs is said before and after the legs, and a run whose legs all pass passes (a shard dealt so much
that it overruns its time fails by that). A run given `--times` (the gate's `WZ_LEGS_TIMES_DIR`, one
file a shard) writes there every build and passed-leg line, and the hosted shard keeps that file as
the artifact `c1bnl-times-<n>` whatever its verdict, so every run can refresh the tables:
`weights-from-log` reads those files as it reads a log. What a commit can repay is held by
`nondefault_legs.py --check`: the head of the leg table states how many legs may have no row
(`# Legs with no row, at most: <n>`), the count is held to it both ways, and a refresh lowers it.

A run given `--names` (the gate's `WZ_LEGS_NAMES_DIR`, one file a shard) writes there the tests each
leg listed, read as it runs them: a block `leg <key>`, `test <name>` lines, `end <key> <count>`. The
hosted shard keeps that file as the artifact `c1cn-leg-names-<n>` whatever its verdict, and the census
of Layer C1cn judges those names over what each crate holds (`nondefault_census.py`). So a leg is
built once a night, by the lane that runs it: the census built each one a second time to list the
same names. A leg whose block never came, or came without its last line, is not heard, and a test that
only an unheard leg may run is reported as not known, which is red and is not a test no leg runs.

## 8. What stays identical, and what is checked

Unchanged: the `LEGS` and `SKIPS` rows; the row checks (malformed row, scope word, a bare name
prefix, an undeclared `--test-target`, `--all-features` refused by name, the `@env` word shape);
each leg's feature arguments, filter, `--skip` arguments from `SKIPS` and handoffs, and `@env`
words; `runtime-tokio-uring`'s memlock provisioning and its verdict; `ran < 1` is a FAIL; the
leg's label line; `--list`, `--list-legs` and `--all-legs`; `WZ_LEGS_SHARD(S)` and
`shard_matrix_binding.py`'s hold on the matrix; `WZ_KEEP_TEST_EXECUTABLES=1`.

`--plan` prints the plan and runs nothing:

    key<TAB><key id><TAB><shard><TAB><slot order><TAB><cargo argv of the build><TAB><targets>
    leg<TAB><leg key><TAB><key id><TAB><scope><TAB><label><TAB><the leg's cargo test argv>

`--plan | awk -F'\t' '$1=="leg"{print $2}'` is byte-for-byte `--list-legs` of the old script, and
the last field of a `leg` line is the argv today's loop builds for that leg (feature, filter and
skip arguments, `env` words), so the old and new leg sets diff line by line. `--plan` also
refuses its own plan when a leg is in no key or two, when two legs of a key disagree on package,
feature arguments or `@env` words, or when a key's target selection misses a leg's target.

Verdict environment that does change, named: the exec driver's process environment (held to the
cargo driver's `ran=` before it is the default), and under proposal A the batch's engine (it
becomes the one hosted legs already run).

## 9. Order of the work, one commit each

1. The plan and `--plan` (sections 3 and 8): no behaviour change.
2. The build phase with the cargo driver, slots and key sharding (sections 4 and 5, cargo
   driver): the lock and the duplicate builds go.
3. The engine (section 6, A or B).
4. The exec driver behind `WZ_LEGS_DRIVER`, with `both`.
5. The timing file and `--weights-from-log` (section 7).

The orchestration (plan, slots, pipeline, drivers, eviction calls, timing) is a new Python module
beside the gate, `scripts/lib/nondefault_legs.py` with a `--selftest`; the gate keeps the tables
and the row checks (one spelling of a leg) and hands the module one record per leg. Files touched
outside `scripts/lib`: this note; `bx.toml` (`[view] shared`, proposal A);
`scripts/build-rocksdb-engine.sh` only if A changes its arguments. No workflow change is needed:
the hosted job keeps its engine step and its single slot.

## 10. Questions

1. Target directories per concurrent writer (section 4.1) instead of per key: agreed?
2. Engine A (one engine everywhere; the batch machines need cmake and five codec packages) or B
   (no new package, two recipes)?
3. Exec driver as the default once `both` agrees on one tree, or keep cargo as the driver and
   take only the build-phase and engine gains?
4. Follow-up, not in this work: `--census` builds every leg again to list it (`-- --list`);
   it could list from the plan's executables.
