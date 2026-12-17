# Generated files have one writer: the landing's derive

Status: design, 2026-12-17, the coordinator for the owner. Companion to
docs/design/generated-output-at-build.md, which moves the declaration's Rust outputs to build time;
this note is about every generator a gate used to send a person to, and gives each file that stays
committed one writer: an action of `[land] derive` in bx.toml, run by the landing queue's integrator
on the candidate.

## 1. The rule

- A file that is a function of committed files and pinned tools is written by a derive action. A
  lane commits the inputs and never the file; the merge keeps the tip's copy (`merge=wz-derived`)
  and the landing writes it again. A lane that wants the file to build against before then runs the
  generator in its own tree, and the landing writes the same bytes.
- A gate that finds such a file stale says that the landing derives it, and names the action. On a
  landed tree a stale file means the action's inputs miss what changed; on a lane's or a merged
  tree it means the tree was not derived yet.
- Whether a generator is a function of its inputs is bx's question, not a gate's: every derive
  action that runs on each candidate whose inputs moved is `cache = true`, and bx runs such an
  action twice and refuses one whose results differ. A generator that is not deterministic is not
  derived until it is.
- What a person decides stays a person's: a reason, a ratchet's number, a row that says why. Its
  gate refuses as before.

What bx does with the set (the bx session's answer of 2026-12-17):

| Question | Answer |
|---|---|
| Order | The action graph, not the list: an action runs after each action whose outputs meet its inputs or that its `deps` names (bx `crates/bx-fleet/src/action_graph.rs`). An action the candidate's change does not reach is left out. All or nothing. |
| Where the commit goes | Once, at the end of the candidate, before the pre-push hook judges it: one commit for the whole set, through the commit hook, as `file-round`'s. |
| A failed action | The candidate is returned `derive-failed`, unjudged. The action's name is in the record only (bx debt 632). |
| Heavy actions | No time limit of their own (the run's idle and quiet limits). An action is placed by its `needs` and `capabilities`; with no machine to take it the queue waits. |
| Determinism | `cache = true` actions are run twice after the landing (`--twice`). |

## 2. The generators

Verdict: derive (an action of `[land] derive`), derive pending (declared, measured before it
joins), already derived, person, or not a generator.

| Generator | Gate that sent a person to it | Inputs | Outputs | Deterministic | Machine or oracle | Order | Verdict |
|---|---|---|---|---|---|---|---|
| `sce_feature_model.py --write` | `sce_feature_model.py` `cmd_check` and its port `tools/wz-verify/wz-verify/src/gates/sce_feature_model.rs` ("--write, and commit it with the manifest"); the preflight's gate `model` | each crate's manifest, read through `cargo metadata --no-deps` (committed files and the toolchain pin) | `sources/features/wz-session-core.scxml` | yes: a function of the `[features]` tables (`generated`) | cargo | before `regen-codegen`, which reads `sources/**` | derive: `sce-model-write` (built on branch model-derive-1217, taken over here) |
| `abi_register.py generate` and `file` | `abi_register.py` `check` ("not what abi_register.py generate writes"), pre-push gate 1b `--landed`, the preflight's gate `abi` (`--added`) | the registers, the pending records, the catalog in `deploy/wz-config.toml` and `include/` | the registers, the generated revision files, the pico baselines | yes, given the tree it numbers on | kconfiglib, zig (the baselines) | after every action that writes under `crates/` or `deploy/` | already derived: `abi-file` (`when` a pending record); `generate` stays the verification tree's |
| `wz_key_set.py --write` | `wz_key_set.py` `check` | `crates/wz-session-core/tests/key_set_data/fixture.toml`, the declaration's key limit, the modules | that directory's `fixture.rs`, `corpus.rs` | yes: sorted tables and a fixed corpus | none | after `wz-node-write` (it reads `deploy/nodes/**` through the declaration's reader) | derive: `wz-key-set-write` |
| `message_catalog.py --write` | `message_catalog.py` `check` | `crates/wz-app-frame/catalog/synthetic.json5`, `deploy/message-catalog.schema.json`, the declaration's limits | `crates/wz-app-frame/catalog/synthetic_tables.rs` | yes | none | as the key set | derive: `message-catalog-write` |
| `wz_node.py --write` | `wz_node.py` `check` and `resolve` (a package build) | `deploy/nodes/*.toml`, the declaration, the target image's cargo configuration and manifest (`cargo metadata --no-deps`) | `deploy/nodes/generated/<id>.rs`, one a declaration | yes: the file carries the declaration's digest | cargo | before `wz-config-write`, the key set and the catalog, which read `deploy/nodes/**` | derive: `wz-node-write` |
| `wz_config.py --write` | `wz_config.py` `cmd_check` ("is stale: regenerate it with --write") | the declaration, the manifests, the scripts | the generated files and the package fixtures | yes | kconfiglib | after `wz-node-write` | already derived: `wz-config-write` |
| `wz_package.py --write-fixtures` | `wz_package.py` `fixture_findings` | as `wz_config.py --write`, which runs it | `deploy/fixtures/manifests/synthetic/**`, `index.json` | yes | the host's cc for the measured fixtures | in `wz-config-write` | already derived: `wz-config-write` |
| `session_slot_bytes.py --write` | `session_slot_bytes.py` `cmd_check` ("in the commit that moves the number") | the sources two cross images compile (`deploy/mcu-admin-node`, `deploy/zephyr-admin-node/rust` and their path dependencies, `out/**`, vendored lwIP and FreeRTOS), the toolchain pin | `deploy/session_slot_bytes.json` | yes: a symbol's size as the pinned compiler lays it out | the thumb targets' standard libraries, the lwIP port's C build, `nm` | after every action that writes under those crates | derive: `session-slot-bytes-write`, measured with `bx --action ... --learn` before it joined |
| `zenoh_stats_golden.py --write` | `zenoh_stats_golden.py` `main` and `header_check` ("regenerate with --write") | `oracles/**` (the oracle workspace and its lock), the toolchain pin | `crates/wz-session-core/src/stats_registry/zenoh_stats.golden` | yes: `normalise` sorts each block's samples, which upstream emits in hash order | cargo, upstream crates fetched by the lock's pins | none before it | derive: `zenoh-stats-golden-write`, as the slot record |
| `rust_api_surface.py --write` | `rust_api_surface.py` ("emit it with --write"), Layer Z `--upstream` | the upstream checkout at the pin, which `upstream_root()` finds per machine, and the dated nightly of `scripts/rustdoc-json.pin` | `deploy/upstream-api/*.surface` | yes, given both | the upstream tree is no committed file and no tool bx provides | - | not derived: machine-dependent; reclassify when a `[tools]` entry provides the upstream tree (another lane) |
| `regen-codegen` | Layer B2 (`scripts/run-ci.sh`), `out_source_hash_gate.py` | `sources/**`, `vendor/sce`, the xtask, the switchboards | `out/**` | yes (Layer B2 measures it) | the pinned sce-codegen and codec-gen, built per machine | after `sce-model-write` | already derived: `regen-codegen`, cost aside (owner decision 2026-12-17) |
| `z8_upstream_suite.py generate` | none: Layer Z8 runs it | the upstream tree | packages under `target/` (`generate`) | - | the upstream tree | - | not a generator of a committed file: a lane's build step |
| `cache_prune.py --apply` | none | the hosted cache listing and the clock | deletions through `gh api` | no | GitHub | - | not a generator: an operation |
| `tool.py --apply` | none | - | - | - | - | - | not a generator: the text of a selftest fixture in `preflight_shapes.py` |
| a row of `docs/deterministic-tests/system-layer.tsv` | `deterministic_test_layer_gate` (run-ci.sh, the deterministic test layer) | a test module and why it reaches the host | the row | - | - | - | person: the reason is a judgement |

## 3. The actions

Every action below is `cache = true`, has no `deps` and no `needs` beyond `[platform.linux]`'s
(`cargo`, `python3`, `git`) unless it says so.

| Action | Run | Inputs | Outputs | Network |
|---|---|---|---|---|
| `wz-node-write` | `python3 -I scripts/lib/wz_node.py --write` | `wz-config-write`'s inputs with `deploy/nodes/*.toml` for `deploy/nodes/**`, and `deploy/host-slot-node/**` | the nine `deploy/nodes/generated/*.rs`, by name | none |
| `wz-key-set-write` | `python3 -I scripts/lib/wz_key_set.py --write` | `wz-config-write`'s inputs and the fixture | `fixture.rs`, `corpus.rs` | none |
| `message-catalog-write` | `python3 -I scripts/lib/message_catalog.py --write` | `wz-config-write`'s inputs, the catalog, the schema, the module | `synthetic_tables.rs` | none |
| `sce-model-write` | `python3 -I scripts/lib/sce_feature_model.py --write` | measured under strace (bx.toml) | the model | none |
| `session-slot-bytes-write` | `python3 -I scripts/lib/session_slot_bytes.py --write` | the toolchain pin, the path-dependency closure of the two images, `out/**`, vendored lwIP and FreeRTOS, the modules (bx.toml) | `deploy/session_slot_bytes.json` | none |
| `zenoh-stats-golden-write` | `python3 -I scripts/lib/zenoh_stats_golden.py --write` | `oracles/**`, the toolchain pin, the module | the golden | none |

An action that writes the tree states no `network` (bx RFC 0105, 4.2: `network` is said of an
action that makes products), so the two cargo actions reach their crates as every action does, and
the measurement found them running so.

The three new python actions take `wz-config-write`'s inputs because each reads the declaration
through `wz_config.load_decl` and imports `wz_config`, whose module closure is the script list
that action's trace measured; their own reads were read off their `--write` paths. A superset is
safe: a run is refused only for a read outside its inputs.

The edges, by bx's overlap rule over every action of bx.toml (no cycle):
`wz-node-write` -> `wz-config-write`, `wz-key-set-write`, `message-catalog-write`, `abi-file`;
`wz-key-set-write`, `message-catalog-write` -> `abi-file`; `sce-model-write` -> `regen-codegen`;
`wz-config-write` -> `abi-file`, `file-round`; `zenoh-stats-golden-write`, `wz-config-write`,
`wz-key-set-write` -> `session-slot-bytes-write` (its inputs hold `crates/wz-session-core/**`). An action declared in bx.toml joins the chain of
every action whose inputs meet its outputs, derived or not: `abi-file` reads `crates/**` and
`deploy/**`, so a declared cargo action that cannot run on the machine `abi-file` goes to returns
every candidate with a pending ABI record. The two cargo actions were therefore declared in a commit
of their own, and measured before they joined `[land] derive`. The slot record's action is reached by
every change under the images' crates, so a landing that moves one builds the two images once;
its key is shared with a preview and with the next landing of the same inputs.

A cached action runs where only its inputs are laid, so a generator makes the directory of an
output no input lays (`zenoh_stats_golden.py --write` did not, and its chained run failed).

`scripts/lib/derive_outputs_gate.py` holds each new action's outputs to its code (`WRITE_RUN` of
each module; the nodes' files read off the tree's declarations), and the literal outputs are in
`[land.merge.derived]` and `.gitattributes` as `derived_merge.derived_paths` requires.

## 4. The refusals

| Where | Said before | Says now |
|---|---|---|
| `wz_key_set.py`, `message_catalog.py`, `wz_node.py` (`DERIVED_BY`) | regenerate it with --write | the landing derives it ([actions.<name>] of bx.toml); --write writes it here to build before then |
| `sce_feature_model.py` and its port | sce_feature_model.py --write, and commit it with the manifest | the landing derives it ([actions.sce-model-write] of bx.toml) |
| `wz_config.py` `cmd_check` | regenerate it with --write | the landing derives it ([actions.wz-config-write] of bx.toml) |
| `wz_package.py` `fixture_findings` | regenerate with wz_package.py --write-fixtures | the landing derives it (wz-config-write) |
| `abi_register.py` `check` | not what `abi_register.py generate` writes | not what the filing writes; the landing writes them (abi-file) and a lane edits none |
| `out_source_hash_gate.py`, Layer B2 | run scripts/regen-codegen.sh and commit out/ | the landing derives out/ (regen-codegen) |
| `session_slot_bytes.py`, `zenoh_stats_golden.py` and its port (`DERIVED_BY`) | regenerate with --write | the landing derives it ([actions.<name>] of bx.toml); --write writes it here to build before then |

`session_slot_bytes.py` and `zenoh_stats_golden.py` changed their words in the commit that put their
actions into `[land] derive`: a refusal that names a derive that does not run sends no one anywhere.

## 5. The submission's preflight

`scripts/land.sh` runs `scripts/lib/land_preflight.py --check` before it submits. Its gates
(item 5 of its docstring) read the item's head and its merge with main's tip, and its docstring says
the derive actions "are not made here". The integrator judges the derived candidate: derive, then
the hook. So a gate of the preflight that reads a derived file judges a tree that never lands:
items were returned before submission by the feature model's gate (`model`) for a file the landing
writes, and one by the ABI gate (`abi`).

Two ways out were asked: (a) apply the same derive set to the merged tree and judge that, or (b)
read a finding confined to derived files as the integrator's and pass it.

Decision: (a). The preflight predicts the integrator's verdict, and a prediction is sound only on
the tree the verdict is given on. (b) filters findings by path on an underived tree: it cannot see
a finding that a derive output causes or removes beyond its own path (the ABI rows a filing numbers
decide the ABI gate's row findings), and it cannot see the one refusal derivation itself makes,
`derive-failed`, which step 7 of the preflight now approximates for `regen-codegen` alone, by a
lookup of a kept result and a refusal that names a command to run. (a) costs nothing more than the
landing: the actions are content-addressed, so the preflight's derive of the merged tree is the
result the integrator takes when main's tip has not moved.

(a) wants one implementation of the derive, the integrator's, run on a commit that is not landing;
a second implementation of the graph in Python would drift from it. Stages:

1. Here: the gate whose question a derive answers by construction leaves the preflight (`model`),
   and each derived file's gate says that the landing derives it.
2. bx: a derive of a given commit that does not land, keyed and served as the landing's is, that
   answers the derived commit or the action that failed (a request to the bx session).
3. wz: the preflight derives its merge of the item onto main's tip and runs its gates there; step 7
   goes, since a derive that fails is the answer.

### 5.1 Stage 3 on `bx --land-preview`

The seam bx builds (its debt 633): `bx --land-preview <item> --onto <target> [--json]` merges the
item onto the target's tip by the integrator's merge (its `item_put` chart, deterministic), runs
the target's `[land] derive` on that merge by the integrator's code path, and answers the derived
commit, or with `--json` each action's result. The item may be a commit no ref names, in the
calling clone; the derived commit is in the clone when the preview answers, held by a ref under
`refs/bx/preview/` that bx clears by its own rule. `cache = true` actions share their keys with
the landing; nothing lands, no queue ref is written and nothing is pushed.

What the preflight does with it, in `run_check`:

1. The candidate. The preflight calls `bx --land-preview <head> --onto main --json` once and
   judges the commit it answers. It makes no merge commit of its own: the merge is made by one
   code path, the integrator's. The preflight's own merges (its items 1 to 4) stay for what the
   preview does not answer: the commits of main on a path in conflict, the items ahead of the
   queue, and what of the merge is the item's own. They run first, in seconds; an item they
   refuse is not previewed. The preview is started beside the gates of the head, since it waits on
   a machine. The merge onto the items ahead is not previewed: the integrator derives once at the
   candidate's end, and an item ahead's own derive is that item's question.
2. Which gates read the derived commit. The pre-push hook judges the integrator's range, main's
   tip to the derived candidate; main's tip is the first parent of the preview's merge, the one bx
   merged onto, not the one the preflight fetched. A gate of `TIP_GATES` given a revision (`{base}`, `{range}`,
   `{head}`) is given that range: 0m, 1c, 1e, 1f, 1h, 1j, `abi`, `size` and `change`. A gate
   that reads the checkout (`clean`: 1g, 1k, `lanes`, `arms`, `tools`) keeps the head: the
   derived files are in no checkout, and none of the five reads one today. A gate given a
   revision whose `reads` meet no derive output may stay on the head; the rule above is the one
   that needs no table of which gate reads what.
3. `abi` is `abi_register.py --added <main's tip>..<derived>`: the findings of the filed tree
   that main has not. On the derived commit the pending records are filed and the generated
   files are the filing's, so a lane's generated revision files from another register (the
   returned item that asked this stage) are no finding, and a record the filing refuses is
   `derive-failed` at `abi-file`, not a gate's finding.
4. Step 7 goes: `ungenerated`, `kept_result` and the preflight's use of
   `out_source_hash_gate.py` are removed. A document `regen-codegen` refuses is the preview's
   `derive-failed` at that action; the command it named to run by hand is not needed.
5. The refusal. `derive-failed` refuses the item: "the landing's derive fails at
   [actions.<name>] of bx.toml: <its last lines>; to land it: repair what it names in a commit".
6. No preview (a bx without the flag, no bx, the fleet unreachable): a note, and the gates given a
   revision are not run on the head, since their verdict on a tree that is not derived is not the
   hook's; the integrator judges them. The gates of the checkout run as now.
7. Time. The preview is waited for to its end, as gate 1j is: what it runs is keyed as the
   landing's, so its minutes are the landing's minutes spent earlier, not spent twice.
