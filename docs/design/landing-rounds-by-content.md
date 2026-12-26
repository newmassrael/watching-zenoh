# A landing round does only what the merge changed

Status: design, 2026-12-24.

What a round of the landing queue spends its time on, which of it depends on the batch, and the
seven properties a round must have so that a batch costs its merges and no more. The queue's half
(keys and reuse, one item's failure, a machine's failure, reordering, waiting) is bx's, in its own
RFC. This note holds what this repository declares and runs: the forms, the derive actions and the
derived files.

## 1. One round, step by step

The round that made main `9abbb2846805` on 2026-12-24, 13 items, its times read from the machines'
run records. "Moved" counts, over 25 consecutive rounds up to that day, those whose changes meet the
step's inputs, so a kept result could not have answered.

| Step | Seconds | Kept result used | Inputs that decide it | Moved | Same in another batch |
|---|---|---|---|---|---|
| chain of seven derives, one unit | 101.3 | no | below | | no: `file-round` is in it |
| - `test-sets` | in it | not cached | records, pending files | 7 | yes, unless another item pends the layer |
| - `census-shards` | in it | after an uncached action | legs table, times | 7 | as `test-sets` |
| - `wz-config-write` | in it | none kept (section 2) | declaration, manifests, target files | 15 | yes, unless another item moves one |
| - `file-round` | in it | not cached | the ledger store | 25 | never: it gives the round its number |
| - `opcount-file` | in it | not cached | receipts | 2 | yes, unless another item pends one |
| - `size-file` | in it | not cached | size steps | 20 | yes, unless another item pends one |
| - `abi-file` | in it | not cached | deploy, crates, scripts | 25 | yes where no record is pending: it does nothing |
| `size-view` | 16.3 | after an uncached action | size register | 20 | no: it renders every row |
| `crossimpl-links` | 17.7 | not cached | integration tests | 4 | yes, unless another item moves one |
| `regen-codegen` | not called | cached | charts, generators | 4 | yes |
| gates binary `wz-verify` | 35.0 | no | its sources, toolchain | 6 | yes |
| 30 forms | 675 (755 of work) | none | what each builds | see section 3 | seldom |

The forms ran one at a time: all of them named one target directory as an exclusive key.

## 2. Why a derive ran again

Two causes, and only the first is this repository's to repair.

- **The declaration.** An action with no `cache = true` has no key, and neither has one that runs
  after it. An input wider than what is read moves the key for nothing: `formal-transport-models`
  declared `scripts/**` and `sources/**`, which 14 of the 25 rounds moved; none moved the files it
  reads.
- **The confirmation.** A result is kept once a second run confirms it, and that run had no
  submodules, so an action that reads one was never kept: `wz-config-write` ran in all 24 rounds
  that called it on 2026-12-24, though 15 of 25 moved its inputs. This is bx's.

An eighth derive, `test-legs-owed`, stood from 2026-12-24 to 2026-12-25: it wrote the tests no leg
runs from the sources of the tree the landing made. It refused nothing, its one reader was the
night's census, and its inputs were every source of the workspace, so nearly every candidate ran it.
Its unit held its chain, `file-round` and `wz-config-write`, and read the sources twice, once to
confirm, each 43 s of one CPU: 53 to 204 s of a round's derive in the eleven rounds before it went.
The census reads the list itself, once a night. A value that is a function of the tree, that refuses
nothing and that a night reads belongs to the night and to no derive.

One cause of a long derive is neither. The seven actions are one unit because `abi-file` reads
`deploy/**`, into which the six others write. A landing with no ABI record needs none of that:
`abi-file` has no work by its `when`. It ran all the same, at the end of its chain. In one judgment
of a single item that chain held 47.8 s of work and took 401.8 s, to write the two files of
`file-round`. bx has taken it up: an action with no work is to run no chain. The inputs are since
2026-12-26 what a filing reads, among which the generated configuration is the only file another
derive writes.

## 3. The forms: running side by side, not reuse

A form's key was compared on ten consecutive landings: each form asked at a landing, against the
same form on the next main. Of 258 forms 248 had other inputs and would run again. Keyed by what
the compiler opens alone, without the files a test reads when it runs, 246 would. A landing's forms
are chosen because its change reaches them, and 15 of the 25 rounds moved the session core. So no
declaration of inputs makes the judgment short; what can is running the forms at once.

The ten that could have been kept were not either: bx keeps no pass of a unit that read outside its
inputs, and every form's run looked for files of the account (cargo's, clippy's and git's
configuration, and python's own packages). The runner is started isolated (`python3 -I`), which
ends python's; the others are looked for by the tools themselves, and bx is to answer for them.

The step is a target directory for each of a few forms (`shape_runner.py`, a commit of its own), so
they exclude nothing. The work of the round above is 755 s, so four at once cannot take less than
189 s of the 675. What is reached, and the disk, memory and extra compiling of the directories, is
being measured; their number is set from that and not from this note.

## 4. The properties, and what violates each today

| | Property | Violated by | Repair |
|---|---|---|---|
| P1 | a batch does its merges and the work of the keys the merge changed | section 1: every step called ran | keys per action (section 5); preparing by item is bx's |
| P2 | one item's failure removes that item alone | seven derives in one unit: one that fails loses the work of six | an action with no work runs nothing; an action is alone in its unit unless it reads another's output |
| P3 | a failure of a machine or a tool is no red of an item | a tool's failure and an item's give the same exit status | bx's; this repository's recipes that need a network say so by a status of their own |
| P4 | a new order redoes only the merges after the change | keys that hold the batch | bx's |
| P5 | two items that do not compile together are seen before they meet | the forms were compiled only in the batch | `queue_forms.py`: an item's forms are compiled on the queue it will land behind |
| P6 | nothing waits for a party that is gone | the queue's waits | bx's |
| P7 | a derived file is no place where two items meet | two items that carried one test run held two texts under one name | section 6 |

## 5. Preparing one item

What an item can have made before its turn, on itself merged onto main, is every action whose result
names no other item:

- `wz-config-write`, `regen-codegen`, `crossimpl-links`, the gates binary, and the forms: their keys
  hold the content of their inputs, so where no item ahead moves one, the batch takes the result.
- Never `file-round`, nor `abi-file` with a record: each gives a number that is a fact of the order.
  `file-round` is also no function of its declared inputs (it checks the citations of the round's
  prose against the whole tree and the home directory of the account), and its store moves in every
  round, so it is not cached and a key would serve nothing.
- `test-sets`, `census-shards`, `size-file`, `opcount-file`, `counts-file` and `size-view` may take a key but no
  preparation: the rows of the whole batch decide them.

## 6. Derived files: committed, written by the landing alone

Two structures were compared for the files a landing derives (`out/**`, what the declaration
generates, the size view, the test records).

- **Not committed, made by key where they are read.** No item can meet another in them. But every
  build reads `out/**` and the generated limits and capabilities, so every checkout, hosted job and
  package build needs the generator first, and a consumer who pins a commit needs it as well.
- **Committed, and only the landing writes them.** A checkout builds as it stands. The cost is a
  derive in the round that moves an input: for `regen-codegen` 4 rounds of 25.

The second stands, and the rest of P7 is that no item carries such a file, or carries it in a form
that cannot meet another's:

1. A file the landing writes whole is no item's to commit; where two items carry one, the
   integrator derives it again (`derived-values-in-derived-files.md`).
2. A file an item pends for the landing is named by its content and holds nothing its name does not
   say. The pending test records broke the second half: each held a comment naming its run, so two
   items that carried one growth met in a conflict under one name.
3. The size view stays: it costs 16 s beside a chain of 101 s, so removing it shortens no round.

## 7. Expected, and how each is measured

The run records of a round give the seconds of each unit; the round above is the measure before.

| Step | Expected | Read as |
|---|---|---|
| forms into directories of their own | not under 189 s, from 675, with four | the wall time of the same 30 forms |
| `abi-file` with no record runs nothing | `file-round` runs without the six others where none of them is called | the units a round names |
| a key on `crossimpl-links` | its 17.7 s gone in the 21 rounds of 25 that move no integration test | the round's kept results |
| the pending files' names | no add/add conflict under `deploy/test-sets/pending` | the merge's lines |

## 8. A test that breaks each property

- P5: `queue_forms.py --selftest`.
- P7: `test_sets.py --selftest`: two writers of one growth write one file, byte for byte; a line that
  names the run makes it fail.
- P2, this repository's half: `derive_outputs_gate.py` holds each action's outputs to its code, so a
  wider output cannot join two chains unseen. An input of `abi-file` wide enough to join them is
  refused by `capi_abi_baseline_gate.py --check`, which reads what a filing opens; no other
  action's inputs are held so.
- P1, P3, P4 and P6 are tested where they are built, in bx.
