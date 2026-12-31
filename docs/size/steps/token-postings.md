# From a key to the rows that say it (token-postings)

Status: steps 1 to 3 built; the rest designed. Register rows `token-postings-1` and `token-postings`
(`deploy/size-steps/register/`). Families `peers` and `open-close`: what a lost link, a snapshot
and a group member's declaration read of the liveliness tokens.

## 1. The reading

Before step 3 a key's block said how many token rows held it and not which. So a token that shares its key with another node's costs a walk of every row that
stands, for each such token:

| where | when | rows read for one token |
|---|---|---|
| `still_said` (`engine/pinned.rs`) | a link is lost, another node says the key under another id | all that stand |
| `first_on_its_key` (`engine/registry.rs`) | a snapshot that answers with the session's own tokens too | all before it |
| `said_on` (`engine/registry.rs`), `sourced_id` (`declare/remote.rs`) | a group member declares by a key | all of the table |

The three are one question: which rows say this key. The tables are indexed by id alone.

## 2. The structure

An inverted file (Knuth, The Art of Computer Programming, volume 3, section 6.5). The dictionary
is there already: the arena keeps one block for each text. The posting list is missing: it is
threaded through the rows that hold the key, so it allocates nothing.

- A token's row joins the list where it was counted. The key names its own row by its address, so it
  leaves the list where it lies, as it is dropped there (`ArenaBytes::leave`): whichever body lets
  go of a row, no list names it after. A body that moves a key out of its row takes it off first.
  The count goes: a list of one row says a token is alone.
- A row is named by its place in the pool, 16 bits, and whether it is the session's own, 1 bit. Rows
  do not move while they stand (`row_pool`), so the name holds.
- The word a row gives to the list: the next row 17 bits, the row's kind 2, its face 13.
- The list's head lies in the block's header, whose two words a text's block divides as slack 2,
  kind 1, length 24, head 17, holders 20. The words are read and written whole (`AtomicU32`,
  relaxed), so a holder reads its text without the lock while the lock's holder moves the head. A block of other bytes keeps its 29-bit length: a held
  answer and a joined key may be longer than a text.
- A snapshot walks the blocks in address order, so a key is told once by the walk itself. A block
  does not move while it is held, so a token that stands through the walk is passed once.
- A subscriber and a queryable of a **group's** member join the list too, for a member that comes
  back (`heard_as`). Those of a link do not: many links may subscribe to one key, and a row leaves
  a list of one direction by walking it.

**The word is paid for by the length each holder of a key repeats.** The block's header says it
already. Step 1 deletes that copy: 4 bytes less for each key held on a 32-bit core, none on a
64-bit one, where the word was the pad of a pointer. Step 3 gives the word to the list, so the
finished replacement takes what the tables take today. Where the session's own rows lie is kept in
the arena's state, 12 bytes on a 64-bit target and 8 on a 32-bit one, with the arena's longest key
in the one word its snapshot keeps it in: the state's span is the 64 bytes it was. A build whose
limits are fixed and that shares its peers' rows in pools held 48 there, and holds 64.

## 3. What it does not solve

One peer that says one key under N ids makes a list of N, read N times as they go. A list by key and
face would take a word more for each row. No honest peer does it, and one hold of the lock reads at
most the N rows of that key, N at most `MAX_REMOTE_DECLS`.

A policy that copies each key into its row has no block and so no list; it walks as it does now.

## 4. Steps

1. A holder of a key names its block and no length. Deletes `ArenaBytes::len`.
2. Red tests: the rows a lost link and a snapshot read when two nodes say the same keys.
3. The list replaces the count. Deletes the count and the walks of every row in `still_said`,
   `said_on` and `first_on_its_key`, with `first_by_its_id`: each reads the rows on its key. The
   walk of `sourced_id` stays, for it finds the greatest id of a member too.
4. A snapshot walks the keys, and reads the rows of each once. Deletes `first_on_its_key`.
5. The rows of a group's subscribers and queryables join. Deletes the walk of `heard_as`.

Judged at step 5: memory no more than before step 1, stack no deeper, an image without liveliness
no larger.
