# Derived values live in derived files

Status: reference, 2026-12-11.

A value the landing derives (the number of a ledger round, the revision of a C ABI) is written by
the landing into a file the landing writes whole, and a source that states the value names that
file's row instead of holding the number. No landing action writes into a file an item edits.

## Why

The landing queue's integrator settles a merge conflict confined to a derive action's outputs by
taking main's side and deriving again (bx RFC 0024, 4.5a). That is right for a file the action
writes whole: both sides are derived, and deriving again on the merged tree writes what the
merged tree says. It is wrong for a file the action edits in place, because the rest of that file
is an item's work, and main's side drops it: the gate headers whose `R<landing>` the filing
numbered, and the headers and sources whose `@abi-revision` it replaced. So every gate under
`scripts/lib` and every source of the four token directories was a derive output, and an item's
change to one of them met main's in a conflict only the comparison of both sides' derived trees
(4.5b) stood between and a silent drop.

## Gate landings

- A gate written before its landing cites `R<landing> (<item>)`, and keeps it: the header is
  never written by the landing.
- `deploy/gate-landings.toml` is a row table (`scripts/lib/row_table.py`'s form), one row a
  gate, `"<gate file name>" = "<round>"`: the round the gate's landing filed. Only the filing
  writes it.
- The filing (`gate_provenance_lint.py --fill <round>`, which `scripts/file-round.sh` runs after
  it files the landing's rounds) writes the table whole: a row for each gate whose header cites
  `R<landing>`, the row it had or else the first round filed; the rows of any other name go.
- The readers: `gate_provenance_lint.py --check` reads the table in its form; `--landed <rev>:`
  (pre-push gate 1d) refuses a commit for main that holds a gate citing `R<landing>` with no row.
- A citation that states its round (`R5030 (no register item)`) stays a citation; the author
  writes one where the round is known.
- The rows are pruned only by a landing that files a round, since the action runs only then. A
  gate removed by a landing that files none keeps its row until the next filing, and a gate of the
  same name added in between would be read with the removed gate's round; no landing has done so.

## ABI revisions

- A note of a C header or a source that says since which revision a declaration is there names
  the pending record that brought it: `Since revision @abi-revision(<record>).` The table is the
  register: `docs/abi/<family>/register.toml`, whose `[[revision]]` rows list their
  `records`, written whole by the `abi-file` action. The filing writes no source.
- The number is written only into the staged copy a package build holds, by one function,
  `scripts/lib/capi_headers.py` (`shipped_text`, and `stage DST CONFIG_H` for a whole include tree),
  which `scripts/pico-additional-forms.sh`, `pico_windows_package.py` and `capi_manual.py` call.
  The number is the one the tree's generated files state, so the copy, its `zext/revision.h` and
  the library built of the tree say one revision: a pending record has the next one once
  `abi_register.py generate` has numbered it, and the last one filed until then. A token that names
  no record is refused there, so a staged copy holds no token.
- A revision filed before the register kept records (the pico revisions 1 to 19, the wz-capi-c
  revisions 1 to 21) lists none, so a correction record names it: its `[[correction]]` row's
  record is a name of that revision, and a correction that only names one states no summary, so
  what a reader is told of the revision is unchanged. Which revision a note belongs to is read
  from git: the commit that wrote the note and the commit that moved the number to that revision.
- `abi_register.py --check` (check 5): each token in a family's token directories names a record
  of one of the family's revisions, a correction that names one, or a pending record of the family
  that does; a token that names no record is refused; and no note there states a revision by its
  number.

## The outputs

Each derive action's `outputs` in `bx.toml` are what its code writes, and only these kinds,
which `scripts/lib/derive_outputs_gate.py` holds:

- a file the action writes whole (the store's sealed ledger segments, a register, a generated
  file, a baseline, the gate landings table, a test set's record, the size register's view);
- a pending input it consumes and deletes (a round descriptor, a pending ABI record, a pending
  test set file), which main never holds;
- a file it edits in place only where a `[land.merge]` driver merges that path (the store,
  `atomic_store_merge.py`), which takes the path before the derive rule does.

## The move

- The 33 gate headers the filing had numbered (rounds 4972 to 5038) cite `R<landing>` again,
  and their rounds are their rows.
- The 32 notes whose revision has a record name it. Of the 54 whose revision had none, 52 name
  one of 20 correction records that give their revisions a name, and two that were no note of a
  revision (an example message, a document's own revision) say it without a number. The pico
  notes said 11 where git shows the declarations arrived at 12, and the replay counts' note said
  6 of the pico ABI, not of the replay library.
