# Mutation testing

Status: reference, 2026-12-17.

A test suite can run every line of a module and still depend on none of its branches. Layer Cmut
asks the question coverage cannot: when the code is changed, does a test fail? Each scope of
`deploy/mutation_ratchet.json` is a crate and files of it. cargo-mutants changes those files one
mutant at a time (a function body replaced by a value of its type, an operator swapped, a match arm
deleted), in a copy of the cargo workspace, and runs the crate's own tests against each change.
`tools/wz-verify/wz-verify/src/gates/mutation_ratchet_gate.rs` then holds the mutants no test
noticed to the list of them committed for the scope.

Layer C0mut does the same for one function, the analyzer's verdict legs
(`scripts/lib/verdict_leg_mutation.py`). Layer Cmut is the general form: any crate, any file a scope
names.

## 1. Running it

```
bash scripts/install-cargo-mutants.sh                                   # the pinned tool, once
WZ_CMUT_PART=codecs-hand-written bash scripts/run-ci.sh --layer Cmut    # one part
bash scripts/run-ci.sh --layer Cmut                                     # every part in turn
bx --checks ci -- python3 scripts/lib/runci_plan.py --only Cmut         # a fleet unit per part
```

A part is a scope, or one of the shards its mutants are dealt in (section 5):
`<scope>-shard-<k>-of-<n>`, k from 0.

| Variable | Default | What it does |
|---|---|---|
| `WZ_CMUT_PART` | unset | the one part to run; unset, every part runs in turn |
| `WZ_CMUT_JOBS` | 1 | how many mutants cargo-mutants builds at once, each in a copy of its own |
| `WZ_RUN_LAYER_CMUT` | unset | `1` runs the lane in a full sweep, which otherwise skips it |

The lane is opt-in, as Layer S is: a scope takes hours, so a full `bash scripts/run-ci.sh` skips it
unless it is asked for. On a build machine the tool is `[tools.cargo-mutants]` of `bx.toml`, built
by the same installer; a machine without it is not given a unit of the lane.

**Hosted, it runs nightly** (`.github/workflows/mutation.yml`, dispatched by `night-dispatch.yml`
once `main` has moved, one night of any workflow at a time, and by hand from the Actions tab), one job a part, never on a push. The parts are read from the table by the
workflow's first job; the list it falls back on where that job fails names them too, and
`lane_verdicts.py --check` holds the two equal. What a push pays for is the table itself: Layer C0 runs the gate's `--selftest` and `--declared` (every scope
well formed, its files present, disjoint and hand-written, each name of its list one of its files').
Each night uploads every part's `mutants.out` directory and its listing, red or green.

## 2. What it prints, and how to read it

For each part, one line of counts and one line for each missed mutant:

```
  Cmut <part>: caught <n>, missed <n>, unviable <n>, timeout <n>, kill rate <caught/(caught+missed)>
    missed: crates/<crate>/src/<file>.rs: <the change> in <the function> (line <n>)
```

What stands before the line is the mutant's name, which the table holds. It has no line and no
column, so an edit above the mutant does not move it. Where a function has several mutants of one
name, the second and later say which they are by their order in the file (`... #2`).

- **caught**: a test failed under the change. The change is noticed.
- **missed**: every test passed under the change. Nothing notices it, which is a test that does
  not exist.
- **unviable**: the change does not build. It measures nothing.
- **timeout**: the tests did not end in time (the scope's `timeout_multiplier` times how long the
  unmutated tests took). Counted, not graded: a machine's speed moves it.
- **kill rate**: caught / (caught + missed), for a person to read; nothing is held to it.

Then the verdict, of one mutant at a time. The part FAILS when it missed a mutant the scope's list
does not hold: a test stopped noticing, or the scope grew by code no test reaches. As many missed as
before is no pass where one of them is new. It fails too when the list is null, which is a scope
never measured, and the failure prints what the part missed and the commands that fill the list. A
name of the list whose mutant is caught now, or is made no more, passes and is printed as one to
take off: `mutation-ratchet TIGHTER (commit it): take off scopes.<scope>.missed ...`.

A run is refused, not read, when the unmutated tests failed in the copy (cargo-mutants exits 4),
when no mutant of it was caught or missed, when a mutant is none of the scope's listing, when one
mutant is counted twice, or when the outcomes were written by another cargo-mutants than the
table pins.

What a run left is under `target/cmut/<part>/out/` (under the artifact root when
`WZ_ARTIFACT_ROOT` is set): `listed.json`, every mutant of the scope as `cargo-mutants --list` says
them, which numbers those of one name alike in every shard; `mutants.out/outcomes.json`, which the
gate reads with it; and a log of each mutant's build and tests.

## 3. Paying a missed mutant

A missed line names a place and a change that no test of the crate can tell from the code as it is.

1. Read the change at that place, and decide what behaviour it breaks. That behaviour is what the
   missing test asserts: an edge (the boundary the swapped operator moves), a value (the one the
   replaced body returns instead), or a branch (the arm that was deleted).
2. Write the test in the crate, beside the module's own tests. Check it the way the mutant does:
   make the change by hand, see the test fail, take the change back.
3. Run the part again. The missed line is gone, and the gate names the mutant as one to take off.
4. Take the name off the list in the commit of the test, so that the list only shrinks.

When a mutant changes nothing anyone could observe, the code it changes is usually redundant, and
the repair is to remove the redundancy rather than to add a test. When it is truly equivalent (no
input can tell the two apart), its name stays on the list, and the commit that puts it there says
why. There is no list of mutants to skip, since a skip list is an exemption the
gate could not hold.

## 4. The table

```
{
  "cargo_mutants_version": "<the pin>",
  "scopes": {
    "<scope>": {
      "package": "<crate>",
      "files": ["crates/<crate>/src/<file>.rs", ...],
      "features": ["<feature of the crate>", ...],
      "timeout_multiplier": 3,
      "shards": <how many parts its mutants are dealt in>,
      "why": "<what the scope measures and why these files>",
      "missed": null | ["<the name of a mutant its tests miss>", ...]
    }
  }
}
```

A scope's files are hand-written sources of its package: a file under `src/` of the crate, never a
`*_generated.rs` file (a test it lacks is owed by the source it is generated from), and never in two
scopes. Test code in such a file stands under a `#[cfg(test)]` of its own: cargo-mutants passes over
that, and mutates what stands under `cfg(all(test, ..))` as if it shipped, so the table is refused.
The oracle is the package's own suite, as cargo-mutants runs it by default: the package's
unit and integration tests at its default features and the scope's `features`. A body no feature of
the build compiles can be changed with no test the wiser, and stays missed whatever is written, so a
scope names the features that compile each body of its files (an empty list where the default ones
do). Changing them changes which mutants are missed, so the list is measured again with them. A test in
another crate that would catch a mutant does not count here, which is the point: the scope measures
the crate's own suite.

The first scopes, chosen because each holds protocol decisions whose failure a peer sees and whose
tests live in the same crate:

| Scope | Files | What it holds |
|---|---|---|
| `session-core-sequence` | `sn.rs`, `wrapping_ticks.rs`, `stream_window.rs` | the sequence-number ring, a tick span over a wrapping counter, stream framing |
| `session-core-establishment` | `accept_state.rs`, `link_step.rs`, `link_admission.rs` | what an acceptor's cookie carries, what a link takes where it stands, which of two links stays |
| `session-core-liveness` | `lease.rs`, `retry_period.rs`, `admission_retry.rs` | the lease deadline, the redial period, a publish offered again |
| `codecs-hand-written` | `vle.rs`, `whatami.rs`, `encoding_ids.rs` of wz-codecs | the part of the codec crate not generated from `sources/codecs` |
| `capi-pico-doors` | `encoding.rs`, `string_array.rs`, `zid.rs` of wz-capi-pico | door glue whose edge cases a C program relies on |

Every list starts null and is filled by the first measured run: of all the scope's parts, whose
directories `--rows <part>=<directory> ...` reads into the one list to commit.

**Adding a scope**: add the object with `"missed": null` and its name to the workflow's list, run
its parts, commit its list. **Adding a name to a list**: only in a commit whose message says why.

**Moving the pin**: another cargo-mutants version generates other mutants of the same code, so the
lists are only comparable with runs of their own version, and the gate refuses outcomes that state
another. Move `cargo_mutants_version`, run every part, and commit the new lists in the same commit;
`[tools.cargo-mutants]` rebuilds the tool from the new pin.

## 5. A scope in shards

cargo-mutants splits one run into shards (`--shard k/n`), each taking a run of consecutive mutants of
the list of all of them. One mutant added anywhere moves later ones to another shard, so no shard can
be held to a count, nor to a rate. The list of names is what makes a shard's verdict sound: whether a
mutant was missed that the scope does not hold is a question of that mutant alone, so the parts
together judge what one run of the whole judges, however they are dealt. A count per name would not
do: two shards that hold a mutant of the same name each see one, where the list allows one.

`shards` says how many parts, each a fleet unit and a nightly job, so that a part is to end within 90
minutes on the slowest machine of the fleet. It is set from the seconds the scope's mutants took on
the hosted runner's four cores, a machine that has one core to give being allowed four times that:

| Scope | Mutants | Seconds, hosted | Shards |
|---|---|---|---|
| `session-core-establishment` | 335 | 12,470 | 12 |
| `session-core-sequence` | 205 | 6,155 | 6 |
| `session-core-liveness` | 115 | 3,724 | 4 |
| `capi-pico-doors` | 120 | 1,250 | 1 |
| `codecs-hand-written` | 130 | 724 | 1 |

(Nights of 2026-12-30 and 2026-12-31, before the features of the first two scopes were named; the
first without its 85 mutants of test code, which are mutated no more. A build and test of the
unmutated copy, about 65 seconds there, is added to each part.)

## 6. Why a copy, and what surrounds it

cargo-mutants never mutates the checkout here (`--in-place` is not used): it copies the cargo
workspace, `crates/`, and builds the copy. The workspace reaches files outside itself by relative
path (wz-codecs includes `../../out/wz-codecs/*.rs`, and path dependencies go into `vendor/sce`),
which a bare copy would not find. The lane therefore makes the copy inside a directory holding a link
to every other top-level entry of the checkout (`out`, `vendor`, `deploy`, `rust-toolchain.toml`,
`.cargo`, ...), so that from the copy `..` is what it is from `crates/`, and points cargo-mutants'
temporary directory at it. A test that reads a file of `crates/` by its path in the tree reads it
there too: `crates` in that directory is a directory of links to the checkout's own entries, all but
`target`, so what such a test reads is the unmutated file. Each copy builds in a target directory of its own: the lane clears any
target directory a caller chose, which every copy would otherwise share.
