# From a key to the rows that say it (token-postings)

Status: step 1 built; the rest designed. Register rows `token-postings-1` and `token-postings`
(`deploy/size-steps/register/`). Families `peers` and `open-close`: what a lost link, a snapshot
and a group member's declaration read of the liveliness tokens.

## 1. The reading

A key's block says how many token rows hold it (`TOKENS`, `crates/wz-session-core/src/key_arena.rs`)
and not which. So a token that shares its key with another node's costs a walk of every row that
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

- A token's row joins the list where it is counted now and leaves it where it is counted off. The
  count goes: a list of one row says a token is alone.
- A row is named by its place in the pool, 16 bits, and whether it is the session's own, 1 bit. Rows
  do not move while they stand (`row_pool`), so the name holds.
- The word a row gives to the list: the next row 17 bits, the row's kind 2, its face 13.
- The list's head lies in the block's header, whose two words a text's block divides as slack 2,
  kind 1, length 24, head 17, holders 20. A block of other bytes keeps its 29-bit length: a held
  answer and a joined key may be longer than a text.
- A snapshot walks the blocks in address order, so a key is told once by the walk itself. A block
  does not move while it is held, so a token that stands through the walk is passed once.
- A subscriber and a queryable of a **group's** member join the list too, for a member that comes
  back (`heard_as`). Those of a link do not: many links may subscribe to one key, and a row leaves
  a list of one direction by walking it.

**The word is paid for by the length each holder of a key repeats.** The block's header says it
already. Step 1 deletes that copy: 4 bytes less for each key held on a 32-bit core, none on a
64-bit one, where the word was the pad of a pointer. Step 3 gives the word to the list, so the
finished replacement takes what the tables take today.

## 3. What it does not solve

One peer that says one key under N ids makes a list of N, read N times as they go. A list by key and
face would take a word more for each row. No honest peer does it, and one hold of the lock reads at
most the N rows of that key, N at most `MAX_REMOTE_DECLS`.

A policy that copies each key into its row has no block and so no list; it walks as it does now.

## 4. Steps

1. A holder of a key names its block and no length. Deletes `ArenaBytes::len`.
2. Red tests: the rows a lost link and a snapshot read when two nodes say the same keys.
3. The list replaces the count. Deletes the count, both walks of `still_said`, `said_on` and the
   walk of `sourced_id` for tokens. The head lies beside the length, so from here on a holder's
   text is read under the arena's lock.
4. A snapshot walks the keys. Deletes `first_on_its_key` and `first_by_its_id`.
5. The rows of a group's subscribers and queryables join. Deletes the walk of `heard_as`.

Judged at step 5: memory no more than before step 1, stack no deeper, an image without liveliness
no larger.
