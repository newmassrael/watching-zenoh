# ABI numbers assigned at landing

Status: approved 2026-12-05, with the decisions of section 10. Acceptance criteria are fixed in
section 8 before any code.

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
change  = "addition"            # required: "addition", "meaning" or "break"
reason  = "..."                 # required for "meaning" and "break", refused for "addition"
approved_by = "..."             # required for "meaning" and "break", refused for "addition"
adds    = ["reassembly-router"] # optional: capabilities to number, catalog ids
retires = ["tx-probe"]          # optional: capabilities to retire, catalog ids
turns_on = ["peer-slots"]       # optional: numbered capabilities an arm's profile turns on
release = false                 # optional: the current major has shipped (section 4.4)
```

- `summary` becomes the revision's line of history (what `revision.rs` prose says today).
- `change = "addition"` is any change `capi_abi_baseline_gate.py` classifies as an addition: a
  new name, or a capability the record numbers; a record with no `adds` and no `retires` is
  still a revision move (a new door, a member appended to a sized struct). `"meaning"` changes
  what a door does as its documentation states it and leaves every signature, value and layout
  as it was: no probe sees it, so the record is the only place it is declared. It moves the
  revision and never the major. `"break"` is a change of a signature, a value or a layout, or a
  retired capability, and `reason` is the `--reason` the baseline gate records.
- A meaning and a break are the coordinator's to approve: `approved_by` names who approved it,
  on one line, and `reason` says why. The revision's line of history carries both.
- `adds`: each id is a `[[capability]]` of `deploy/wz-config.toml` whose `abis` hold `"pico"`
  and which has no id in the register.
- `retires`: each id has an id in the register and is not retired.
- `turns_on`: each id has an id in the register, is not retired, and is neither added nor
  retired by the same record; only a record of `"addition"` or `"break"` of a family with
  baselines holds it. It names a capability a registered profile (`configs/profiles/`) turns on,
  so its `ZEXT_FEATURE_*` macro, or the zenoh-pico switch its `maps` rows give it, moves from 0
  to 1 in that arm's `config.h`: the arm gains the doors under that guard, which is an addition
  to that arm's ABI and a revision of its own, said to a reader by the record's summary.
- A translation of what a revision says is no part of a record: a manual of the library is its
  package maker's, made from the reference facts `capi_manual.py --export` writes, where each
  revision's words carry the hash a translation of them is keyed by.
- A header comment that says when a door arrived names the record that brought it where the
  number goes ("Since revision @abi-revision(<record>)."), and keeps it: the register's row that
  lists the record is the revision, and the copy a package ships has the number written in
  (`scripts/lib/capi_headers.py`; docs/design/derived-values-in-derived-files.md). Code never
  names a revision or an id as a literal; it names the constant.

## 4. Who assigns, and when

### 4.1 The filer

`scripts/lib/abi_register.py file`, run as the bx action `abi-file`, which `[land]` derives
before `file-round`:

```toml
[land]
derive = ["abi-file", "file-round"]
```

The action runs `scripts/abi-file.sh`. It asks the filer first (`abi_register.py --pending`)
and exits with nothing written when the candidate holds no record, so such a landing runs no tool.
Otherwise it puts the pinned zig of `[tools.zig]` first on `PATH`, arms the baseline gate
(`WZ_C0_REQUIRE`) and runs the filer with the interpreter of `[tools.kconfiglib]`, the pinned
kconfiglib's environment; both are bx tools that `bx-provision` installs and bx places the action
by, so a landing installs nothing and reaches no network, and a missing tool refuses. zig's caches
go to a scratch directory, so nothing is written to the home directory.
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

1. the register: one `[[revision]]` row (revision, major, the summaries of the records, their
   names) and one `[[capability]]` row per added id, the retire marks, the released majors;
2. the generated files (section 5), from the register;
3. no source: a token names its record, whose revision is the register's row (section 3);
4. the baselines: `capi_abi_baseline_gate.py --write`, with the records' break reasons as
   `--reason`, judged against the tip's baselines (section 6.2);
5. deletes the pending records.

A candidate with no pending record is not filed, so nothing above reads its headers. What such a
candidate can still move is a capability macro, by a profile of the release library that turns the
capability on: `capi_abi_baseline_gate.py --macros <base>..<commit>` reads each arm's macros from
its profile and refuses one the baselines record otherwise and no record names, with no compiler.
The preflight of `scripts/land.sh` asks it of the item and gate 1j of the pre-push hook of the filed
candidate, so neither lands its debt on the next item.

A refusal of any step (a record that does not parse, an id the catalog lacks, a baseline write
the gate refuses, a missing pinned compiler) returns the item with the filer's own sentence; the
files it wrote before the refusal are put back as they were, so the candidate's tree is unchanged.

## 5. What is generated

From the register by the filer, and on a verification tree from the register plus its pending
records numbered as the filer would number them on that tree (section 6.1):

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

### 6.1 On the lane, and in its verification

A lane writes its change, its pending record and its `@abi-revision(<record>)` tokens, and nothing else of
the ABI's numbers: it never runs `generate`, and never writes a generated file, a baseline or the
register. Those are written at landing alone, which is the point of the design.

The tree that verifies a lane (the lane merged onto main, by the main session) runs
`abi_register.py --check` on the tree as merged, then `abi_register.py generate`, which numbers
the pending records on that tree (base 19: revision 20 and the next free id), then
`capi_abi_baseline_gate.py --write` and the lanes. Nothing that verification writes is committed;
the filer writes the numbers again on the landing candidate. `--check` accepts the generated files
either as the register states them (the tree as committed) or as `generate` numbers the pending
records (the tree after `generate`), and refuses a mix of the two.

### 6.2 At the merge

A lane's diff holds no generated file, no baseline and no register row, so two lanes meet in none
of them and no merge driver is needed. Pending records are separate files. The landing queue
serialises the filings: each candidate is filed on the tip, which holds every filing before it.

### 6.3 Worked example

Main is at revision 19, last id 109. Lane A adds capability `a`, lane B adds `b`, both from 19.

1. A lands first: no conflict; the filer gives revision 20, `a` = 110, writes the generated
   files and the baselines; A's tokens name A's record, which the register's revision 20 lists.
2. B is merged onto the tip: its pending record, doors, catalog entry and Cargo feature merge as
   text; the generated files and baselines are the tip's, which B never touched. The filer gives
   revision 21, `b` = 111, writes the generated files, writes the baselines judged against A's
   (the additions are B's doors and `ZEXT_CAP_B`, the revision raised from 20 to 21); B's tokens
   name B's record, which revision 21 lists.
3. Had B landed first, B would hold 20 and 110 and A 21 and 111. No hand renumbering in either
   order.

## 7. What the gates check

`abi_register.py --check`, compiler-free, as a leg of Layer C0, which hosted CI runs on each push
to main (it left the pre-commit hook with the owner decision of 2026-12-05 that keeps local
verification to minutes):

1. **records**: each pending record parses with exactly the keys of section 3, and its `adds`,
   `retires`, `reason` and `approved_by` hold the rules there;
2. **generated**: the generated files of section 5 but the baselines are, all of them, byte for
   byte what `generate` writes from the register, or all of them what it writes from the register
   and the pending records (section 6.1); the register is in the one form the filer writes;
3. **register append-only**: against the merge base with `origin/main`, every row the base holds
   is unchanged, the new revision rows are consecutive, every new id is the next free one, and a
   retired id never returns;
4. **catalog**: the pico capabilities of `deploy/wz-config.toml` are exactly the ids of the
   register that are not retired, less the `retires` of the pending records, plus their `adds`;
5. **tokens**: each `@abi-revision(<record>)` token names a record a revision of the family lists,
   a correction that names a revision filed before the register kept records, or a pending record
   of the family that does; a token that names no record is refused, and no note states a
   revision by its number;
6. **public words**: what each revision says to a reader (its last correction's words, else its
   own), the reasons the baselines record and what each pending record says hold public names alone:
   no path of the repository, no file, module or type of a source tree, no option of a program, no
   commit, round or debt item, and no name of wz's that the family's shipped headers do not hold.
   What is public is read from those headers, so no list is kept. A filed revision that says one is
   corrected by a correction record; the row itself never changes. The name of each role of the
   library's threads is read where the sources declare it (`ThreadRole::new("<role>")`) and held to
   the rules a package holds the library's bytes to (`shipped_names.py`), since a debugger and the
   host's process tools show it and the library that ships holds it: a role named by the core is
   refused, and one in the extension's namespace (`zext-<what it does>`) is public. A role is the
   one way a thread of a library is named, whichever engine starts it: a source of any crate that
   builds a thread of std's itself, names a runtime's workers or hands the system a name is refused,
   unless it is listed with why no library holds it (`NAMED_PAST_A_ROLE`). The comments of
   the headers a family ships are held to public names too, where the headers of a library shipped
   beside them and the package's examples are public as well; a header no package ships
   (`zext_testing.h`) is not read. The headers of the libraries a release ships beside them that no
   register numbers (the dissection's and the replay's) name no path, file, module, round, commit or
   debt item of this repository and no name of wz's that no shipped header holds; they describe
   zenoh's messages, so a type, a citation of a file of zenoh's public repository, a value of
   hexadecimal digits in quotes or cut short and an address are public there. And a name of an API
   (`zext_*`, `z_*`, `zp_*`, `ze_*`, `zc_*`) that a comment of any of those headers says is one a
   program can use: a header shipped with it declares it, a header of the pico ABI does, or it is
   zenoh-pico's or zenoh-c's own, which is read from the baselines and the sources of the library that
   exports it, since their headers are not in this repository. A name with a part left open
   (`zext_X_options_default`, `z_ring_channel_*_new`) is held to be the shape of one that is there;
7. **main holds no pending record**: pre-push gate 1b (`abi_register.py --landed <sha>:`)
   refuses a push to `main` whose commit holds a file under `docs/abi/pending/`.

`capi_abi_baseline_gate.py` keeps every rule it has; it reads the revision, major and released
majors from the generated file through the package script's readers, as today from `revision.rs`.
It also holds the declared kind to the headers (its section "Declared changes"), over every arm
and target and the records of one landing together: a break the probe finds needs a
`"break"` record, an addition needs an `"addition"` or a `"break"`, an `"addition"` needs a new
name or a capability it numbers, and a `"break"` needs a break or a capability it retires; the
numbers the landing writes (`ZEXT_ABI_REVISION`, `ZEXT_ABI_MAJOR`, the interface minor) are no
change a record declares. A capability macro an arm turns on needs a record that names that
capability, or one that implies it, in `adds` or `turns_on`; a record of another change does not
cover it. Without that rule a profile that turned four doors on and landed with no record was
written, at the next filing, into the revision of an unrelated record, whose summary did not
name them. On a lane tree that holds pending records, `--check` judges these rules
in place of reading the difference as a stale baseline; `--write` writes nothing when they fail,
so a landing whose record misnames its change is refused.

**Words before the landing.** Rules 1 to 6 were judged by a lane after the landing alone, and the
filing numbered a record whatever it said, so a summary that named a word rule 6 refuses became a
frozen row of main (revision 82) that every later item's check found red. Two places judge it now.
`land.sh` refuses, before it submits, an item that adds a finding to `--check`
(`abi_register.py --added <merge base>..<commit>`, run by `land_preflight.py`): a finding main has
already is not the item's, so one red row holds no other item back. And `abi_register.py file`
refuses a record whose words or approval line rule 6 refuses, before it writes anything, for an
item that was submitted by another way or whose words the tree it lands on judges otherwise.

**A profile's change of the ABI before its record.** The unit of Layer C0 that runs
`capi_abi_baseline_gate.py --check` (`C0:zig`) is already keyed by the profiles: the reader of a
lane's reads follows the gate through `abi_register.py` to `wz_config.py`, which reads
`configs/profiles/` (`lane_digest.py --explain C0:zig` on a commit that changed one profile alone
selects it). Layer C0 is postsubmit, so a profile that turns a capability on without its record
lands and the unit is red on main after it; the rule above keeps the next filing from writing that
change into another record's revision, since `--write` refuses a turn-on no record names.

Folded alternative: a pre-push gate beside 1b, run on the integrator's candidate when the pushed
range changes a profile, judging the same header with zig and kconfiglib on the integrator's
machine (one to two minutes, 2 GB). Folded on 2026-12-13: the lane's key already selects the unit
for a profile change, and the filing refuses an unnamed turn-on, so the hook would repeat both at
the cost of a tool and its memory on every integrator.

## 8. Acceptance criteria

Each is held by a case of `abi_register.py --selftest` (fixture trees in a temporary
directory) or a named test, which the step that implements it adds:

- **AC1** A record with an unknown key, a missing `summary` or `change`, a meaning or a break
  without `reason` or `approved_by`, an `approved_by` on two lines, an addition with either,
  an `adds` id the catalog lacks or numbered already, or a `retires` id unnumbered or retired,
  is refused by name.
- **AC2** Filing a tree with one record moves the revision by one and gives each added id the
  next free id; retired ids are never given again; a tree with no record files nothing and
  writes nothing.
- **AC3** Filing a tree with two records gives one revision, ids in record-name order.
- **AC4** A break moves the major only when the current major is released; two breaks of one
  unreleased major leave it.
- **AC5** Two lanes adding a capability each from one base, merged in either order and filed
  after each merge, land without a conflict and with revisions 20 and 21 and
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
- **AC10** `capi_abi_baseline_gate.py --selftest` refuses, with no compiler: a break under an
  addition record or a meaning record, a new name under a meaning alone, a change no record
  declares, an addition record with no new name and no capability, and a break record with no
  break and no retired capability; it passes each kind matched to its change, a meaning with no
  change of the surface, an addition and a meaning landing together, and a change of the
  landing's numbers alone. `abi_register.py --selftest` holds that a meaning keeps a released
  major and that the revision's line carries the approval.

## 9. Steps, each landing alone

None of them needs a lane to run `generate`: the first writes the generated files once, with the
numbers main holds today, and from the second on only the filer writes them.

1. The register, backfilled from `revision.rs` prose (revisions 2 to 19; revision 1 is the
   first), `zext/version.h` (ids 1 to 109, retired 79 and 83 at 18) and `capability.rs`, with
   `since` where the prose names the revision that gave an id (104 to 109);
   `abi_register.py` with `assign`, `generate`, `--check` and `--selftest`; the three
   generated files, `zext/version.h`, `revision.rs` and `capability.rs` including them; the
   readers moved (`pico_windows_package.REVISION_RS`, `wz-cdylib-build`'s
   `PICO_REVISION_SOURCE`). No number and no baseline byte changes (AC6). AC1, AC2, AC3, AC4,
   AC7 (gates 1 to 5) and AC8, and the numbering half of AC5, held by the selftest.
2. `file`, the `abi-file` action with the pinned zig as its declared need and its derive, the
   pre-commit and pre-push hooks (AC5 on a temporary git repository, AC7 gate 6, AC9).
3. The prose: rule V1 and D1 of `zext-conventions.md`, `capi-abi-baseline.md`, the docstring of
   `capi_abi_baseline_gate.py` and the table of `abi_stamp_gate.py` say where the numbers come
   from.

## 10. Decisions (2026-12-05)

- **The baselines are written at landing**, by the probe. The pinned zig is a declared need of
  the `abi-file` action in `bx.toml`, so bx places the action only on a host that has it, and a
  machine without it refuses, which fails closed. The alternative, a key-by-key merge of the
  baseline JSON with the numbers rewritten without the probe, was rejected: the baseline that
  lands would then be judged against the lane's base and not against the tip it lands on, and a
  merge of facts no compiler read is the hand edit this design removes.
- **One landing is one revision**, whatever the number of records it carries.
- **A lane never runs `generate`.** It writes its pending record and its `@abi-revision(<record>)`
  tokens only; the generated files and baselines are written at landing. The verification of a
  lane runs `generate` and `--check` (section 6.1).

## 11. Not in scope

- `capi-c` joined the register on 2026-12-07, after the owner's decision of 2026-12-06 that the
  interface of the library is stable and that a change of meaning or a break names who approved
  it: `docs/abi/capi-c/register.toml`, family `capi-c` of `abi_register.py`. Its revisions 1 to 21
  were backfilled from the history prose of `crates/wz-capi-c/src/abi.rs` and the revision of each
  door from `capi_c_abi_pin.EXPECTED_SYMBOLS`, so no number moved. Its rows are `[[symbol]]`
  rows, the `wz_capi_c_*` doors `wz_capi_c.h` declares (read with no compiler; the built
  library's export list stays `capi_c_abi_pin.py`'s, by `nm`). The filer generates
  `WZ_CAPI_C_ABI_REVISION` into `crates/wz-capi-c/include/wz_capi_c_revision.h` (included by
  `wz_capi_c.h`) and `crates/wz-capi-c/src/revision_generated.rs` (included by `abi.rs`), and
  `capi_c_abi_pin.py` and `abi_stamp_gate.py` read the revision and the doors from the register.
  A pending record of the family names `family = "capi-c"`; a record without one is capi-pico's.
  It has no baselines, so its filing needs no compiler.
- `wz-capi-dissect` and `wz-capi-replay` keep their revisions by hand (`capi_abi_pin.py`,
  `capi_replay_abi_pin.py`): each pins a record layout beside its symbols, a row kind no register
  has, and the dissect pin's table is read from the script's syntax by its port in
  `tools/wz-verify` (`capi_abi_pin.rs`), which would move in the same commit. The register is
  keyed by family (`docs/abi/<family>/register.toml`) so either can join later.
  `wz-capi-pico-lib` and `wz-capi-pico-ext` are forms of the pico ABI, whose family covers them.
- Text conflicts in lists a lane appends to by name (the catalog, Cargo features) are ordinary
  merges; no number is in them.
