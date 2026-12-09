# Test fixtures: a test provides what it needs, and the lanes use the same door

Status: steps A to D are in place for the zenoh-pico oracle and the zenohd routers, the
shared-memory variant included. Step E (choosing
less than a lane) is a design, below, with nothing of it built yet.

## The defect

A test that talks to a foreign implementation found it at a path of the tree and, when nothing was
there, panicked with a step for someone else to run ("run scripts/build-zenoh-pico-cli.sh first",
"storage-manager plugin missing ... run scripts/build-zenohd.sh"). The lane that owned the test
built the artifact in a step of its own, or declined when the step had not run. That had three
consequences:

1. One test could not be run by name. Checking six Layer E tests meant running the whole lane.
2. A product built from the same inputs was built again in each worktree and each bx slot.
   `scripts/mcu-speed.sh` refused with "no zenohd at <worktree>/target/zenohd/zenohd" even though
   another worktree of the same machine held that router at the pin.
3. A subagent may not run a lane. So a test that could not provide its own artifact could not be
   judged outside a lane by anyone, and a lane run on a machine without the artifact declined and
   passed having run nothing. `run-ci.sh` now ends such a run on exit 5 (`lane_decline_read.py`,
   `NOWORK_EXIT`). The fixture structure removes the decline itself.

## The structure (textbook: Bazel `data` dependencies, a content-addressed store)

- **A. Declaration.** `scripts/lib/fixtures.toml` names each fixture and gives:
  - its recipe;
  - the inputs that decide what the recipe makes: tracked files, submodule source states, the tools
    it runs, and the variables it reads;
  - the tree paths its consumers read.

  It reuses the existing stores rather than stating their keys a second time. The zenohd routers
  are declared with `store = "oracle"`: `scripts/lib/oracle_store.py` keys them (pinned version,
  digest of `build-zenohd.sh`), builds them under its lock, and copies them into the tree.
- **B. Content-addressed store.** A fixture kept by this program lives at
  `<oracle store>/fixtures/<name>/<key>/`. The key is the sha256 of a manifest of its inputs, so
  every worktree and every bx slot of a machine shares it (`bx.toml` `[view] shared`).
  - An entry is built **in place** under a lock of its key, by the recipe run with
    `WZ_ARTIFACT_ROOT` at the entry. It is built in place because a CMake build records its own
    absolute paths.
  - An entry is read only once its marker holds the key. The marker is written last, so an
    unfinished build is started over.
  - Its products are linked into the tree, at the artifact root, at the paths the consumers
    already read.
  - A fixture built from another's products (`requires`) carries that one's key in its manifest,
    as an action carries its inputs' digests, and the store links that one's products into the
    entry at their paths before the recipe runs and removes the links after it. A store fixture
    cannot require one its store does not key (oracle, cargo).
- **C. A test asks.** `wz_codegen_build::ensure_fixture(name)` runs
  `python3 scripts/lib/fixtures.py ensure <name>` once per process and name. Every resolver of a
  fixture's product calls it first. A fixture that cannot be made fails the test with the reason;
  it is never a skip.
- **D. A lane asks through the same program.**
  - `run-ci.sh` calls `_runci_fixture` at the head of each lane that reads a fixture, and
    `_runci_fixture_unless_named` where a variable may name the caller's own copy.
  - A product still absent after that is a failure (`_pico_fixture_lacks`,
    `_zenohd_fixture_lacks`), not a decline.
  - `build-zenoh-pico-cli.sh` and `install-mbedtls.sh` hand a direct call to the store, so no
    caller can write through a link into an entry that other trees read.

## Inventory

| Fixture | Kept by | Recipe and inputs | Products | Read by |
|---|---|---|---|---|
| `zenoh-pico` | fixture store | `build-zenoh-pico-cli.sh`, `install-mbedtls.sh`, `vendored-oracle.sh`, `artifact-root.sh`; `vendor/zenoh-pico` state; cc, cmake, tar; CC, CFLAGS, LDFLAGS | `target/zenoh-pico-cli{,-mcdecl,-reth,-nofrag}`, `target/zenoh-pico-build{,-st,-default,-local,-mcdecl,-reth,-nofrag,-integration}`, `target/mbedtls` | the pico resolvers of wz-integration-tests, `zenoh_pico_build_root` and `mbedtls_prefix` (wz-codegen-build); lanes C1bp, C1cc, C1cd, C1co, Epico, Ewire, Ero, E, E2, E5, E6*, E7*, E8*, E9 to E15, M, Z, the link-QoS lane |
| `zenohd` | oracle store | `build-zenohd.sh` with `oracle_store.py`, `oracle_pin_gate.py`, `ensure_zenohd_at_pin.py`, `upstream_release_distance.py`, `upstream_releases.json` | `target/zenohd/zenohd`, plus the plugins and examples a source build installs beside it | `zenohd_binary`, the example and plugin resolvers, the capi-c example resolvers; lanes Ewirez, M, Z, E5z, C1cd, Qa, Qza, Qzp; `mcu-speed.sh` |
| `zenohd-unixpipe`, `-vsock`, `-shm`, `-stats` | oracle store | the same, with `ZENOHD_<VARIANT>=1` | `target/zenohd-<variant>/zenohd` | their resolvers; Layer Z legs. vsock declines only on a host without `vsock_loopback` |
| `sce-codegen` | oracle store (`sce_codegen_store_entry`) | `build-sce.sh`, `sce-codegen-oracle.sh`, `artifact-root.sh` | located by `sce_codegen_binary` (the store entry, else the checkout's build) | `link_emitter_b6.rs`; codegen build scripts (`sce_codegen_ensure`) |
| RocksDB engine | `rocksdb_engine.py` store | `build-rocksdb-engine.sh` | the store entry | the non-default test legs; already per machine |
| `zenoh-c` | fixture store | `install-zenoh-c.sh` (the published archive, arm `unstable-shm`, and the tag's source, each held to the pin's SHA-256), `zenoh-c-oracle.pin`, `artifact-root.sh`; the version and checksum overrides keyed, a handed-in archive or source and the proxies passed unkeyed (`passes`) | `target/zenoh-c` (headers, `libzenohc.so`), `target/zenoh-c-ref` (the source tree and examples) | `zenoh_c_oracle`, `zenoh_c_prefix` and `zenoh_c_shared_library` (a named `WZ_ZENOH_C_PREFIX` with `WZ_ZENOH_C_EXAMPLES` or `WZ_ZENOH_C_REF` first); `zenoh-c-fixture.sh` for lanes M, C1cc, C1cd, C1ce, `install-zenoh-c-arm.sh`, `check-capi-c-opaque-arms.sh`, `pico-compare.sh`; the Python readers through `zenoh_c_archive_arm.oracle_prefix`/`oracle_source` |
| `zenoh-c-unstable` | fixture store, requires `zenoh-c` | `install-zenoh-c-arm.sh unstable` (built from the `zenoh-c` fixture's source, staged in the entry), `zenoh-c-oracle-arm.sh`, `artifact-root.sh`, `upstream_release_distance.py`, `upstream_releases.json`; the `zenoh-c` key; cc, cmake, rustup; CC, CFLAGS, LDFLAGS | `target/zenoh-c-unstable` | lane C1ce (a named `WZ_ZENOH_C_UNSTABLE_PREFIX` first); a direct `install-zenoh-c-arm.sh unstable` asks the store |
| `wz-ap-demo`, `wz-e2e-*` | cargo store | `build-wz-fixture.sh package <package>` (default features) | `crates/target/fixtures/<package>/debug/<package>` | `workspace_binary` (a lane's build in `crates/target/{debug,release}` first) |
| `wz-hold-a-listener`, `wz-dial-a-listener` | cargo store | `build-wz-fixture.sh hold-a-listener|dial-a-listener` | `crates/target/fixtures/{hold,dial}-a-listener/debug/examples/...` | the two C1co listener tests (a named `WZ_PICO_*_BIN` first); lane C1co |
| `wz-capi-pico-reference`, `-default` | cargo store, the reference form requires `zenoh-pico` | `build-wz-fixture.sh pico-library <form>` | `crates/target/wz-capi-pico-coop`, `crates/target/wz-capi-pico-default-nostd` | `wz_capi_pico_cdylib_of`; an unstated `WZ_PICO_LIBRARY_FORM` reads the reference form |
| `pico-forms` | cargo store | `pico-additional-forms.sh` (default feature list), `artifact-root.sh`, `wz_config.py` | `crates/target/pico-forms/{single,split}/...`, `crates/target/pico-forms/include` | `pico_additional_split_wire.rs`; lane Epico |
| the example cdylibs of `built_fixture.rs` | cargo | builds its own | `crates/target/...` | not yet a fixture |

## What is left, in order

1. **zenoh-c.** Done: the `zenoh-c` fixture, keyed by the installer, the pin and the overrides
   that move what it unpacks. `install-zenoh-c.sh` with neither location named asks the store for
   it, and the lanes M, C1cc, C1cd and C1ce ask before reading, so their declines on an absent
   oracle are failures now. The hosted jobs cache the store entry, not a home-directory install.
   The tests read the oracle through `zenoh_c_oracle` and fail on an absent one; the `unstable`
   arm C1ce measures against is the `zenoh-c-unstable` fixture.
2. **Binaries cargo builds.** Done for the default-feature binaries, the C1co examples and the two
   pico library forms (store `cargo`): the recipe is `scripts/build-wz-fixture.sh`, which runs the
   build `scripts/lib/wz-builds.sh` states and `run-ci.sh` sources, so a lane and a test build one
   thing in one target directory and cargo's fingerprint is the key. Each fixture has a target
   directory of its own, so a test's build never waits on the `cargo test` that runs it. Left: a
   test that needs a binary at a non-default feature set declares that form as a fixture of its
   own, and `built_fixture.rs` moves onto the store.
3. **Decline classes.** Done for `_runci_skip`: its first word is the class, and the helper and
   `lane_decline_read --audit` (the static gate, script and port) both refuse any other word.
   - environment: hardware, a kernel module, a privilege, a host tool of the machine;
   - not-asked: the caller did not ask for the work (an opt-in, a resume, `--skip-codegen`);
   - legs: the lane's own legs said they ran nothing.

   There is no class for what the tree can build: that is a fixture the lane asks for, and its
   absence afterwards is a failure. So M's absent zenohd, C1ce's absent `unstable` arm and FM's
   absent formal tools (the lane now always runs the pinned, idempotent installer) fail. Left: the
   `_*_unavailable` helpers, which decline on host tools under a `WZ_*_REQUIRE` arming, state
   their class the same way. The sce-codegen of `link_emitter_b6.rs` is the `sce-codegen` fixture,
   and a provenance the test cannot read fails it. The two pico library forms of `pico_additional_split_wire.rs` are
   the `pico-forms` fixture, so `WZ_PICO_FORMS_REQUIRE` is gone. An in-tree recipe (oracle,
   cargo) runs under a lock of its name in the tree, since it replaces its products in place.

## E. Choosing less than a lane (design)

### Today's unit

`verify-once.sh` runs the units of `bx --checks ci` whose digest D(L, t) moved
(`lane_digest.py`). The digest covers:
- the lane's spec;
- its environment;
- every input the dispatch analysis attributes to the lane.

`wz-plan` is the Rust port of that planner, and `wz-plan parity` holds the two equal. The smallest
thing judged is a lane, so a change that one test reads runs every test of its lane.

### The finer unit

A test unit is (crate, test target, test name, form), where the form is the feature set and the
lane environment the lane runs it in. Its digest is

    T(u, t) = H(form, toolchain, C(target, t), Ffile(u, t), K(u, t))

- **C(target, t)** is the compile closure of the test target: the files rustc read, which is the
  dep-info rustc already writes (`target/<profile>/deps/*.d`), not a hand-kept list. The closure
  is shared by every test of the target.
- **Ffile(u, t)** is the module file the test is defined in. `tests/it` is one binary with a
  module per file, so a change to one test file moves only the tests of that file, while a change
  to the library moves all of them.
- **K(u, t)** is the keys of the fixtures the test asks for: `fixtures.py key <name>` for this
  store, and the oracle store's key for the routers. The tests that ask for a fixture are found the
  way `crossimpl_corpus.py` finds foreign artifacts: by the named resolvers a test calls, which is
  why every resolver goes through `ensure_fixture`.
- **Runtime-read files.** A file a test opens at run time by path is not in dep-info. Like a Bazel
  `data` dependency, it is declared. A static gate holds each runtime path a test names (the
  `checkout_root().join(...)` and `artifact(...)` calls) to a declaration, and refuses the
  undeclared one.

### How it fits the current pieces

- **lane_digest.py.** A lane whose spec runs `cargo test` with a name filter (the `wz_test_args`
  legs of `run-ci.sh`) is split into its test units. The lane's digest is then the set of
  T(u, t), plus the digest of whatever else the lane does (builds, scripts), so a lane with no test
  legs keeps today's D(L, t). `select` returns test units as well as lanes; `plan_for_paths`
  answers "which tests does this path move".
- **gate_ledger.py receipts.** These are kept per test unit, under T(u, t). A lane is passed at t
  when every unit of it has a pass at its digest and its non-test part has a pass at its own digest.
  A decline is a unit with no pass, so the rule that a lane which ran nothing is not a pass carries
  over unchanged.
- **verify-once.sh.** It runs only the moved units: `cargo test -p <crate> --test <target>
  <name> --exact`, one call per target, all moved names together, inside the lane's form. A
  lane's setup (its fixtures, its demo builds) runs once for its moved units. `--only-red` becomes
  "the units whose latest verdict at their digest is a failure".
- **wz-plan.** It ports the same split, and parity covers the unit list and T(u, t).

The dep-info closure is an over-approximation of what a test reads, which is safe: it can run a
test that did not need to run, never skip one that did. The one under-approximation is the
runtime-read file, which is why it has to be declared and gated before E is turned on.
