# Generated output is made where it is used, not merged

Status: design, 2026-12-17, owner decision of the same day given through the coordinator:
generated output that every landing must merge again is the root cause of the landing queue's low
throughput, and no generated artifact is to be a merge surface. Section 6 is the order of the
steps; each is one branch from origin/main, keeps the four size images unchanged (it is build
plumbing: the bytes compiled are the same) and leaves its gates green. Section 7 holds the
coordinator's decisions of the same day; step 1 is built.

## 1. The measure

The non-merge commits of origin/main in the seven days to 2026-12-17: 711, of which 135 are the
landing's derive commits ("File the landed item's round, ABI numbers and test records"). Changes
to each generated path, by lane commits and by derive commits:

| Path | lanes | derives |
|---|---:|---:|
| `deploy/fixtures/manifests/**` (file changes) | 1988 | 0 |
| `deploy/size-steps/register/*` | 262 | 0 |
| `deploy/size_register.toml` | 218 | 0 |
| `out/wz-codecs/**` | 133 | 1 |
| `crates/wz-conformance-build/statement_vectors.json` | 113 | 0 |
| `out/wz-session-core/**` | 110 | 66 |
| `crates/wz-conformance-build/src/items_generated.rs` | 104 | 0 |
| `deploy/Kconfig.capabilities` | 80 | 0 |
| `crates/wz-session-core/src/policy_generated.rs` | 67 | 0 |
| `deploy/Kconfig.policies` | 57 | 0 |
| `deploy/wz-config.schema.json` | 51 | 0 |
| `docs/size/README.md` | 48 | 68 |
| `out/wz-keyexpr-match/**` | 38 | 0 |
| `deploy/Kconfig.limits` | 28 | 0 |
| `configs/zenoh-c_defconfig`, `configs/zenoh_defconfig` | 27 each | 0 |
| `deploy/size_ledger.json` | 25 | 0 |
| `crates/wz-session-core/src/{limits,caps,caps_binding}_generated.rs` | 19, 15, 13 | 0 |
| `crates/wz-capi-pico/src/revision_generated.rs` | 0 | 62 |
| `crates/wz-capi-pico/src/capabilities_generated.rs` | 0 | 38 |
| `deploy/nodes/generated/*`, `seams/*_generated/**`, `zenoh_calibration_generated.rs` | 0 | 0 |

The merges that failed on 2026-12-17 failed in `policy_generated.rs`, `statement_vectors.json`,
`capabilities_generated.rs`, `revision_generated.rs`, the size register, and on
`out/wz-session-core/*_sm.rs` read as stale by `out_source_hash_gate.py`.

## 2. How a generated file stops a merge

Three ways, and the structure already built (`derived_merge.py`, the `[land] derive` actions,
docs/design/merge-conflict-structure.md S1) answers each only in part:

- M1. Both sides commit the file. A file derived from a shared input (`deploy/wz-config.toml`)
  is written again by every lane that moves the input, so two lanes meet in it though their
  inputs merge. The `wz-derived` driver derives it again from the merged tree, but only in a
  clone that registered the driver, only where the generator's inputs merged and its tools
  (the pinned kconfiglib) are there, and a digest file such as the statement vectors changes on
  every line at once.
- M2. Two lineages each derive. The landing writes a derive output (`abi-file`,
  `regen-codegen`) on main; a branch started from a tree that was merged and derived elsewhere (a
  verification tree that ran `abi_register.py generate`) holds another copy. `landing_derived`
  leaves out every output an input pattern covers and every pattern output, so
  `revision_generated.rs`, `capabilities_generated.rs` and `out/**` have no driver in a
  session's clone; only the integrator settles them (bx RFC 0024, 4.5a).
- M3. A merged tree is read before it is derived. The coordinator verifies a lane merged onto
  main before the landing derives it; every gate that holds a generated file to its inputs
  (`wz_config.py --check`, `abi_register.py --check`, `out_source_hash_gate.py`, Layer B2) is red
  there on a file nobody edited.

A file that is not in the tree is in none of the three.

## 3. The rule

A generated file is a function of its inputs, and the step that reads it makes it:

- Rust a crate compiles: the crate's build script, into `OUT_DIR`, from the inputs, with
  `cargo:rerun-if-changed` on each. A build script is Rust and runs no interpreter, so no build
  (no_std and MCU targets, the Windows DLL, the Zephyr Rust application) gains a requirement.
- An oracle a test compares against: made by the test, from the other implementation, when it
  runs (the differential form). The test declares what it reads (`wz_codegen_build::data`).
- A file a package ships (a C header, the config schema): made by the package step, which
  already rewrites what it ships (`capi_headers.py`).
- A file a tool reads (a Kconfig tree, a defconfig): made by the tool in memory or in a scratch
  directory before it reads it.
- Output whose generator is not part of a build (SCE's `sce-codegen`, an upstream measurement):
  committed, written only by the landing's derive, never by a lane, merged by keeping main's copy
  in every clone, and derived before anything verifies a merged tree.

A digest of the inputs is committed only where a gate must name staleness without the generator;
SCE's source-hash header in `out/**` is the one such digest, and it is SCE's.

Constraints kept by every step: the SCE ownership of `out/**` and of the headers SCE emits; what
the release package ships (it is built by the package step, which makes what it ships); no_std and
MCU builds (no interpreter, no network, no file outside the checkout); the hooks and gates of
section 5.

## 4. Inventory

Class: (a) made at build, test or use time; (b) committed but merge-free; (c) committed as now,
for the reason given.

| Files | Generator and inputs | Readers | Why committed today | Class |
|---|---|---|---|---|
| `crates/wz-conformance-build/statement_vectors.json` | `wz_config.py --emit statement-vectors`; the declaration | one test of wz-conformance-build (`include_str!`) | the test read it at compile time | (a) test time: the test runs the emitter (step 1) |
| `crates/wz-capi-pico/src/{revision,capabilities}_generated.rs`, `crates/wz-capi-c/src/revision_generated.rs` | `abi_register.py` (`abi-file` at landing, `generate` in a verification tree); `docs/abi/<family>/register.toml` and `docs/abi/pending/*.toml` | the two ABI crates (`include!`), `wz-cdylib-build/src/pico.rs` (`PICO_REVISION_SOURCE`: a pinning repository's build reads the file by its path), `pico_windows_package.py`, `capi_abi_baseline_gate.py`, `pico-compare.sh` | builds read them; numbers are the landing's | (c) one generation with the headers below: `version_info.rs` holds `zext/revision.h` to the constants, so a build script that wrote the Rust alone would leave the header and the register, the files two lineages meet in, where they are. Landing-only writer, keep-main merge (step 3) |
| `crates/wz-capi-core/include/zext/revision.h`, `crates/wz-capi-c/include/wz_capi_c_revision.h` | `abi_register.py`; the register | C programs compiled against `include/`, the package (`capi_headers.py stage`), the baselines | a C compile has no build script | (c) committed, landing-only writer; M2 closed by a keep-main merge in every clone (step 3) |
| `docs/abi/<family>/register.toml`, baselines | `abi-file` at landing | `abi_register.py`, the baseline gate, manuals | it is the record, not a derivation | (c) as now |
| `deploy/fixtures/manifests/synthetic/**`, `index.json` | `wz_package.py --write-fixtures`; the declaration, the entry | `wz_package.py --check-fixtures` (selftest), and the analyzer's tests, which read the corpus from the pinned wz tree (`tests/unit/lab/BUILD.bazel` of zenoh-analyzer, `ZA_WZ_MANIFEST_FIXTURES`) | the corpus is the contract two readers are held to; a surface shared with the analyzer | (c) committed; written by the landing's derive alone, a lane's commit that changes it refused, keep-main merge (step 3) |
| `crates/wz-session-core/src/{caps,caps_binding,limits,feature_bits,policy}_generated.rs`, `crates/wz-quic/src/limits_generated.rs`, `crates/wz-conformance-build/src/items_generated.rs`, `crates/wz-session-core/src/static_key_ids/*_generated.rs` | `wz_config.py --write`; the declaration (and `static_key_ids/fixture.json`) | the crates (`#[path]`, `include!`), `wz-capi-pico/src/version_info.rs` (`include_str!` of the items), `feature_gate_diagnostic.py`, `tools/wz-verify` gates `policy_read_gate`, `limit_read_gate`, `mutation_ratchet_gate`, `text.rs` | a cargo build cannot run the Python generator | (a) a build-dependency crate that reads the declaration and writes `OUT_DIR`, one output a step, each held byte for byte to the Python emit until that emitter is removed (step 5, after Q1) |
| `deploy/Kconfig`, `deploy/Kconfig.{axes,capabilities,limits,policies}`, `configs/{zenoh,zenoh-c,zenoh-pico}_defconfig`, `deploy/wz-config.schema.json`, `deploy/zephyr-admin-node/{Kconfig.axes,Kconfig.policies,wz_axes.cmake}`, `scripts/lib/lane_forms_derived.toml` | `wz_config.py --write`; the declaration | kconfiglib in the scripts, the Zephyr build (`rsource`, `include`), workflows and lanes that name a defconfig, the package (schema), `zephyr_board_table_gate`, `verify_plan.py`, `run-ci.sh` | a Kconfig or CMake reader opens a file | (a) each reader makes it: the scripts in a scratch tree, the Zephyr CMake before `find_package(Zephyr)` into the build directory (`rsource "$(WZ_KCONFIG_GEN)/..."`), the package step the schema, a defconfig by `--emit` (step 6) |
| `out/**` | `regen-codegen` (pinned `sce-codegen`, `codec-gen`); `sources/**`, the switchboards, `vendor/sce` | the crates (`include!`), Layer B2, `out_source_hash_gate.py` | SCE owns the files and their headers; a build of wz needs no SCE toolchain (libxml2) | (c) committed, landing-only writer; keep-main merge in every clone, derived before a merged tree is verified (step 3, Q3) |
| `crates/wz-session-core/src/seams/{session,transport}_generated/**` | `sce-codegen generate` by hand | the session core | SCE output outside `out/**` | (c) no churn measured; joins `regen-codegen` when it next moves |
| `crates/wz-capture/src/zenoh_calibration_generated.rs` | `regen-calibration.sh`; a run of upstream zenoh at the pin | wz-capture | a measurement, not a function of the tree | (c) |
| `deploy/nodes/generated/slot-*.rs` | `wz_node.py`; `deploy/nodes/*.toml` | the slot node build, `run-ci.sh` | the node build has no build script | (c) no churn measured; (a) by a build script when a node lane next moves it |
| `deploy/size_register.toml`, `deploy/size-steps/**` | a person and `size_register_gate.py --refresh` | the size gates | it is the record | (b) built (merge-conflict-structure S2: one file a step, a case's readings one); the head remains (S4 form) |
| `docs/size/README.md` | `size-view` at landing | readers | a document | (c) landing-only writer, keep-ours merge (built) |
| `deploy/size_ledger.json` | the sheriff and repays | the size gates | it is the record | (b) built (`--merge` key by key) |
| `Cargo.lock` (every workspace) | cargo | cargo | reproducible builds | (c) with the derived merge (built) |

## 5. The hooks and gates that read these files

- `.githooks/pre-commit`: `out_source_hash_gate.py --check ':' --owed` (names, refuses nothing),
  `cargo fmt --check` of staged generated Rust. `.githooks/pre-push`: gate 1b
  `abi_register.py --landed`, gate 0m (`merge_keeps_parents_gate.py`, reads `landing_derived`),
  gate 0d (`merge_drivers.py --clone`).
- `wz_config.py --check` (generated files current, `check_policy_reads`), `--write`, `--emit`.
- `derived_merge.py --check` and `merge_drivers.py --check`: the `wz-derived` paths of
  `.gitattributes` against `[land.merge.derived]` and the generators' outputs.
- `derive_outputs_gate.py`: each derive action's `outputs` against its code.
- `abi_register.py --check`, `capi_abi_baseline_gate.py`, `pico_windows_package.py`,
  `capi_manual.py`, `pico-compare.sh`.
- `out_source_hash_gate.py`, Layer B2 (regen diff), `wz_package.py --check-fixtures`.
- `feature_gate_diagnostic.py`, `changed_gate_selftests.py` (historical incident paths, data),
  `zephyr_board_table_gate.py`, `verify_plan.py`, `size_ledger_gate.py`,
  `size_register_gate.py`, `run-ci.sh`, the workflows that name a defconfig.
- `tools/wz-verify`: `policy_read_gate`, `limit_read_gate`, `mutation_ratchet_gate`,
  `zephyr_board_table_gate`, `runtime_read_gate` (a test's runtime reads are declared).

A step that removes a file changes each reader of it in the same commit, so that the reader asks
the generator (in memory) instead of the tree; none of them changes what it judges.

## 6. Steps, smallest first

1. Built. The statement vectors at test time. The test of wz-conformance-build runs
   `wz_config.py --emit statement-vectors` and reads its output; the file, its `--write`,
   `--check`, `.gitattributes` and `bx.toml` entries go. `--emit statement-vectors` stays,
   printed and written nowhere. The test declares the declaration, the generator's modules and the
   ABI crates' roots it reads.
2. The verification of a merged tree derives first (M3): `scripts/verify-once.sh` runs the
   landing's derives of what builds and gates read (`wz-config-write`, `regen-codegen`, each
   served from its key) and `abi_register.py generate`, and commits what they wrote before it
   plans the lanes, so a lane judges the tree the landing will hold.
3. Every landing-only output (the ABI files of `abi-file`, `out/**`, the fixture corpus) merged by
   keeping main's copy in every clone, declared in `.gitattributes` and `[land.merge.derived]` as
   one list, and only for files a derive is sure to write after the merge. A lane's commit that
   changes the fixture corpus is refused; `wz_config.py --write` stops writing it in a lane.
   Built: the corpus (the landing's `package-fixtures` its one writer, pre-push gates 1l and 1m)
   and `out/**` (`landing_derived` reads `regen-codegen`'s output pattern, so every file under it
   keeps our copy in a merge and gate 0m does not compare it). The ABI files: the landing's
   `abi-file` derive, whose `when` names what they are made from (a pending record, the two
   registers, abi_register.py) and the five files, writes them on every landing that moves one
   (`abi_register.py generate --whole` when no record is pending), a lane's commit that changes one
   is refused (gate 1l, `derived_merge.landing_written`), and a branch's copy from before that keeps
   our copy in a merge. A second action that wrote them would make a cycle with `abi-file` (each
   reads what the other writes), which bx refuses.
4. The declaration's Rust outputs at build time (R1), one output a step, smallest first:
   `feature_bits`, the limits of each crate, `caps` and `caps_binding`, the conformance items,
   `static_key_ids`, `policy`. Each is held byte for byte to its Python emitter, which is then
   removed; while Python still writes a non-Rust output of the declaration, one shared-schema test
   holds the two readers to the same meaning of it. When the build makes the ABI files too, they
   leave the commit, and `abi-file`'s `generate --whole` and the five files in its `when` and
   outputs, their rows in `[land.merge.derived]` and `.gitattributes` and their entry in
   `landing_written` are deleted with them.
5. The Kconfig tree, the defconfigs, the schema and the Zephyr image files made by their readers.

## 7. Decisions (2026-12-17, the coordinator for the owner)

- Q1, R1: a Rust build-dependency crate reads `deploy/wz-config.toml` and writes the declaration's
  Rust outputs into `OUT_DIR`; each output is held byte for byte to its Python emitter, which is
  then removed, so each output has one generator. No cargo build requires Python (the MCU and
  package builds). R2 (the build script runs `python3 wz_config.py --emit`) was declined.
- Q2: a reader outside this repository takes the fixture corpus from the pinned tree (the
  analyzer's tests, above). The corpus stays committed as a surface shared with it; the landing's
  derive is its one writer, and a lane's commit that changes it is red (step 3).
- Q3, approved: `scripts/verify-once.sh` derives a merged tree before its lanes (step 2), which is
  the right order (a merge of two branches' feature lists made a feature model neither had and left
  `out/**` stale). A keep-main merge is declared only for files a derive is sure to write after
  the merge, in exactly the list the merge declarations hold, and a missing derive is red.
- Q4: the head of the size register (S4 of merge-conflict-structure.md) belongs to the size lane.
