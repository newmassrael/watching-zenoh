# ABI numbers assigned at landing

Status: proposed, 2026-12-05. Acceptance criteria are fixed in section 8 before any code.

## 1. The problem

Every change of the pico C ABI moves numbers that are written by hand today:

- the revision, `WZ_CAPI_PICO_ABI_REVISION` in `crates/wz-capi-pico/src/revision.rs` and
  `ZEXT_ABI_REVISION` in `crates/wz-capi-core/include/zext/version.h` (rule V1 of
  `docs/design/zext-conventions.md`);
- the id of each new capability, `ZEXT_CAP_*` in `zext/version.h` and the row of the
  `capabilities!` table in `crates/wz-capi-pico/src/capability.rs` (rule D1), and the list of
  retired ids in both;
- the history prose of `revision.rs` ("It moved to N when ...");
- the baselines `docs/abi/capi-pico/*.json`, whose `revision`, `changes` rows and the values of
  the `ZEXT_ABI_REVISION` and `ZEXT_CAP_*` macros carry those numbers
  (`scripts/lib/capi_abi_baseline_gate.py --write`).

A lane takes "the next number" on the base it branched from. Lanes run in parallel, so several
lanes take the same next number (on 2026-12-04 three lanes each wrote 17, 18 and 19 from one
base), every one of those files conflicts at the merge, and the merge renumbers by hand: the
headers, the Rust table, the prose and the thirty baselines. The number is not a fact of the
lane's change. It is a fact of the order in which changes reach `main`, which only the landing
queue knows.

The ledger round number had the same shape and is solved by the queue: a lane commits a round
descriptor without a number (`docs/rounds/pending/<slug>.toml`, `scripts/lib/round_descriptor.py`)
and the integrator files it with the number the store gives it on the candidate
(`scripts/file-round.sh`, the `file-round` derive of `[land]` in `bx.toml`). This design does
the same for the ABI numbers.

## 2. The rule

A lane never writes an ABI number. It declares its change in a pending ABI record. The landing
queue assigns the numbers, in queue order, on the candidate, and records them in the ABI
register. Every file that states a number is generated from the register and the pending
records, and a file that is generated is never edited by hand.

Three kinds of file, each with one writer:

| kind | path | written by |
|---|---|---|
| pending record | `docs/abi/pending/<name>.toml` | the lane |
| register | `docs/abi/capi-pico/register.toml` | the landing filer only |
| generated | section 5 | the generator only |

## 3. The pending record

`docs/abi/pending/<name>.toml`, one file per change, named by the lane (its branch name is a good
name; two lanes cannot pick the same file without seeing it in review, and a clash is a plain
add/add conflict that names the file). Exactly these keys; an unknown key is refused, as
`round_descriptor.py` refuses one, because a typo would otherwise drop a field silently:

```toml
summary = "The reassembly router: a door that ..."   # required; one or more sentences
change  = "addition"            # required: "addition" or "break"
reason  = "..."                 # required for "break", refused for "addition"
adds    = ["reassembly-router"] # optional: capabilities to number, catalog ids
retires = ["tx-probe"]          # optional: capabilities to retire, catalog ids
release = false                 # optional: the current major has shipped (section 4.4)
```

- `summary` becomes the revision's line of history (what `revision.rs` prose says today).
- `change = "addition"` is any change `capi_abi_baseline_gate.py` classifies as an addition; a
  record with no `adds` and no `retires` is still a revision move (a new door, a member appended
  to a sized struct). `"break"` is any other change, and `reason` is the `--reason` the
  baseline gate records.
- `adds`: each id is a `[[capability]]` of `deploy/wz-config.toml` whose `abis` hold `"pico"`
  and which has no id in the register.
- `retires`: each id has an id in the register and is not retired.
- A header comment that says when a door arrived writes the token `@abi-revision` where the
  number goes ("Since revision @abi-revision."); the filer replaces it (section 4.3). Code never
  names a revision or an id as a literal; it names the constant.

## 4. Who assigns, and when

### 4.1 The filer

`scripts/lib/abi_register.py file`, run as the bx action `abi-file`, which `[land]` derives
before `file-round`:

```toml
[land]
derive = ["abi-file", "file-round"]
```

The integrator runs it on each candidate after it merges the item onto the tip, as it runs
`file-round`. A candidate with no pending record changes nothing. The numbers are a function of
the candidate's tree (the register plus the pending records), so a candidate rebased onto a new
tip and filed again gets the numbers right for that tip; nothing outside the tree enters.

### 4.2 What it assigns

All the pending records of one candidate are one landing and make one revision:

- **revision**: the register's last revision + 1.
- **major**: the register's current major, + 1 when a record is a `"break"` and the current
  major is a released one. A break of a major no release has shipped moves the revision alone
  (as `capi_abi_baseline_gate.py` section "The ABI major" rules today), so two lanes that each
  break the same unreleased major do not move it twice.
- **capability ids**: for each id of `adds`, records in name order and ids in the order the record
  lists them, the largest id the register has ever given (retired ids included) + 1. An id is
  never reused.
- **retired**: each id of `retires` is marked retired at this revision; its constant and table row
  go, its id stays taken.
- **released majors**: a record with `release = true` adds the current major (before any move of
  this landing) to the released majors.

### 4.3 What it writes

1. the register: one `[[revision]]` row (revision, major, summaries and reasons of the records,
   their names) and one `[[capability]]` row per added id, the retire marks, the released majors;
2. the generated files (section 5), from the register;
3. every `@abi-revision` token in the files the action declares as outputs
   (`crates/wz-capi-core/include/**`, `crates/wz-capi-pico/src/**`, `docs/design/**`), replaced by
   the revision;
4. the baselines: `capi_abi_baseline_gate.py --write`, with the records' break reasons as
   `--reason`, judged against the tip's baselines (section 6.2);
5. deletes the pending records.

A refusal of any step (a record that does not parse, an id the catalog lacks, a baseline write
the gate refuses, a missing pinned compiler) returns the item with the filer's own sentence and
writes nothing.

## 5. What is generated

From the register, and on a lane's tree from the register plus its pending records numbered as
the filer would number them on that tree (section 6.1):

| file | holds |
|---|---|
| `crates/wz-capi-core/include/zext/revision.h` (new, included by `zext/version.h`) | `ZEXT_ABI_MAJOR`, `ZEXT_ABI_REVISION`, every `ZEXT_CAP_*` in id order, the comment listing the retired ids with their revisions |
| `crates/wz-capi-pico/src/revision_generated.rs` (included by `revision.rs`) | `WZ_CAPI_PICO_ABI_MAJOR`, `WZ_CAPI_PICO_ABI_REVISION`, `WZ_CAPI_PICO_RELEASED_MAJORS` |
| `crates/wz-capi-pico/src/capabilities_generated.rs` (included by `capability.rs`) | the `capabilities!` rows and the retired list |
| `docs/abi/capi-pico/*.json` | written by `capi_abi_baseline_gate.py --write`, as today |

Each generated file opens with a line saying it is generated, by what, from what.
`zext/version.h` keeps its prose (rules V1, V2, V5, D1) and loses its numbers; `revision.rs`
keeps `LAYOUT_SWITCHES`, the stamp and the facts, and its history prose moves into the register
as data. The readers of the constants move with them, in the same commit:
`pico_windows_package.REVISION_RS` (and through it `capi_abi_baseline_gate.source_version`),
`wz-cdylib-build`'s `PICO_REVISION_SOURCE`, the table of `abi_stamp_gate.py`, and the tests of
`version_info.rs` and `capability.rs` that read `VERSION_H`.

The ids stay in the register and not in the catalog (`deploy/wz-config.toml`): the catalog is
what a lane edits, and a number there would be a number a lane writes.

## 6. Two lanes at once

### 6.1 On the lane

The lane writes its change, its pending record and its `@abi-revision` tokens, then runs
`abi_register.py generate`, which numbers the pending records on the lane's tree (base 19: the
lane sees revision 20 and the next free id), and `capi_abi_baseline_gate.py --write`. It commits
the generated files with those provisional numbers so its tree builds and passes every gate as it
will after landing. The provisional numbers are a preview: the filer writes the numbers again on
the candidate.

### 6.2 At the merge

The generated files and the baselines are merged by a driver that keeps the base side (the tip
the item lands on) and exits 0, `abi_register.py merge-generated %O %A %B %P`, declared once for
both mergers:

- the landing queue: `[land.merge.abi-generated]` in `bx.toml`, as `[land.merge.atomic-store]`;
- a local `git merge` (a lane taking `origin/main`, the main session merging a lane onto main
  to verify it): `merge=wz-abi-generated` in `.gitattributes`, and the driver's
  `git config merge.wz-abi-generated.driver` set by the one-time clone setup beside
  `core.hooksPath`.

Nothing the lane wrote by hand is in those files, so keeping the tip's side drops nothing; the
filer (at landing) or `generate` and `--write` (in a local merge) writes them again from the
merged tree. Pending records are separate files and merge without conflict. The register is
written only by the filer, so a lane's diff never touches it.

### 6.3 Worked example

Main is at revision 19, last id 109. Lane A adds capability `a`, lane B adds `b`, both from 19;
each previews revision 20, id 110.

1. A lands first: no conflict; the filer gives revision 20, `a` = 110.
2. B is merged onto the tip: its pending record merges cleanly; its generated files and
   baselines take the tip's side by the driver; its doors, catalog entry and Cargo feature merge
   as text. The filer gives revision 21, `b` = 111, writes the generated files, writes the
   baselines judged against A's (the additions are B's doors and `ZEXT_CAP_B`, the revision
   raised from 20 to 21), replaces B's tokens with 21.
3. Had B landed first, B would hold 20 and 110 and A 21 and 111. No hand renumbering in either
   order.

A lane that merges `origin/main` after the other landed gets the tip's generated files from the
driver and runs `generate` and `--write` again to refresh its preview.

## 7. What the gates check

`abi_register.py --check`, compiler-free, in the pre-commit hook beside the store validation and
as a lane:

1. **records**: each pending record parses with exactly the keys of section 3, and its `adds`,
   `retires` and `reason` hold the rules there;
2. **generated**: every generated file of section 5 but the baselines is byte for byte what
   `generate` writes from the tree;
3. **register append-only**: against the merge base with `origin/main`, every row the base holds
   is unchanged, the new revision rows are consecutive, every new id is the next free one, and a
   retired id never returns;
4. **catalog**: the pico capabilities of `deploy/wz-config.toml` are exactly the ids of the
   register that are not retired plus the `adds` of the pending records;
5. **tokens**: an `@abi-revision` token is present only where a pending record is; a tree with no
   pending record holds none;
6. **main holds no pending record**: the pre-push gate refuses a push to `main` whose tree holds
   a file under `docs/abi/pending/`.

`capi_abi_baseline_gate.py` keeps every rule it has; it reads the revision, major and released
majors from the generated file through the package script's readers, as today from `revision.rs`.

## 8. Acceptance criteria

Each is held by a case of `abi_register.py --selftest` (fixture trees in a temporary
directory) or a named test, which the step that implements it adds:

- **AC1** A record with an unknown key, a missing `summary` or `change`, a break without
  `reason`, an addition with one, an `adds` id the catalog lacks or numbered already, or a
  `retires` id unnumbered or retired, is refused by name.
- **AC2** Filing a tree with one record moves the revision by one and gives each added id the
  next free id; retired ids are never given again; a tree with no record files nothing and
  writes nothing.
- **AC3** Filing a tree with two records gives one revision, ids in record-name order.
- **AC4** A break moves the major only when the current major is released; two breaks of one
  unreleased major leave it.
- **AC5** Two lanes adding a capability each from one base, merged in either order with the
  driver and filed after each merge, land without a conflict and with revisions 20 and 21 and
  ids 110 and 111, given in queue order (the fixture runs both orders on a temporary git
  repository).
- **AC6** `generate` on the register alone writes generated files whose numbers equal today's:
  revision 19, major 1, released majors empty, ids 1 to 109 with 79 and 83 retired, and the
  baselines `--check` passes with no rewrite (the first implementation step changes no number
  and no baseline byte).
- **AC7** Each gate of section 7 fails on the one fixture that breaks it and passes on the
  others.
- **AC8** The existing tests stay green unchanged in what they assert:
  `the_header_states_this_crates_revision_and_major`,
  `every_pico_capability_of_the_catalog_has_one_id`, `a_retired_id_is_never_given_again`,
  `the_table_is_the_headers_ids`, `each_id_answers_its_feature`.
- **AC9** A refused filing returns the item and leaves the candidate's tree as it was.

## 9. Steps, each landing alone

1. The register, backfilled from `revision.rs` prose (revisions 2 to 19), `zext/version.h` (ids
   1 to 109, retired 79 and 83) and `capability.rs`; `abi_register.py` with `generate`,
   `--check` and `--selftest`; the three generated files; the readers moved (AC1, AC2, AC6,
   AC7, AC8).
2. `file`, `merge-generated`, the `abi-file` action and its derive, the merge drivers, the
   pre-commit and pre-push hooks, the clone setup (AC3, AC4, AC5, AC9).
3. The prose: rule V1 and D1 of `zext-conventions.md`, `capi-abi-baseline.md` and the
   docstring of `capi_abi_baseline_gate.py` say where the numbers come from.

## 10. Decisions this asks for

- **The baselines are written at landing.** Writing them needs the pinned zig on the machine
  that runs `abi-file`, and a landing that carries a record pays the probe. The alternative, a
  key-by-key merge of the baseline JSON with the numbers rewritten without the probe, was
  rejected: the baseline that lands would then be judged against the lane's base and not against
  the tip it lands on, and a merge of facts no compiler read is the hand edit this design removes.
- **One revision per landed item**, whatever the number of records it carries.
- **The generator is a lane's tool**: `abi_register.py generate` joins
  `wz_config.py --write` among the scripts a coding lane may run.

## 11. Not in scope

- `capi-c` keeps its revision by hand (`WZ_CAPI_C_ABI_REVISION`, `capi_c_abi_pin.EXPECTED_REVISION`).
  The register is keyed by family (`docs/abi/<family>/register.toml`) so it can join later.
- Text conflicts in lists a lane appends to by name (the catalog, Cargo features) are ordinary
  merges; no number is in them.
