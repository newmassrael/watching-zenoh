# D5.2: the region form's rows at fixed offsets, reached through one image handle

Status: design note for step D5.2 of `docs/design/d5-build-time-open.md` (lane PO/D5). Nothing here
is implemented yet. The sizes are estimates; the lane's measurement decides.

## 1. The invariant, as the code states it

`crates/wz-session-core/src/bounded.rs`, `Storage::ROWS_STAY_APART`:

> Whether every table of this policy keeps its rows apart from itself, behind a pointer, where none
> moves while it stands: what a reader of a row where it lies, with the tables let go (a callback's
> call on another thread), needs of the policy, since no `&mut` of a table reaches such a row.

`crates/wz-session-core/src/session_tables.rs`, `row_may_lie_in`:

> a callback whose calls read its row where it lies (`RowCallback::READS_ROW_IN_PLACE`) is read on
> another thread while the tables are held, so its row lies only where no `&mut` of the tables, nor
> of what holds them, reaches it.

Stated as the rule D5.2 must keep:

**R.** A row that a call may read where it lies, on another thread, after the tables are let go,
is (a) outside the bytes of every value of which the session's code ever makes a `&mut`
(a table, the table set, the state that holds them), (b) reached only through a pointer whose
provenance is not derived from such a `&mut`, and (c) never moved while it stands.

"Behind a pointer" in the doc text is the means today (`LentSeq`'s `base`), not the requirement.
The requirement is (a), (b) and (c). Rows that are a field of the same `#[repr(C)]` block as the
tables, beside them, satisfy (a) as long as no `&mut` of the containing struct is made, which the
region form already avoids: `StateRegion` is reached by raw pointer only (`StateRegion::registry_at`,
`places_at`), and each owner holds its own field through a `RegionField` handle. The region's
rows already lie in that block today (`RegistryRows` beside `RegistryRegion::app` in
`crates/wz-capi-coop/src/engine/registry/placed.rs`); D5.2 changes how a table finds them, not
where they are.

## 2. Why "the table refers to its rows by offset" needs a base pointer

A table cannot compute its rows' address from its own address. A pointer derived from `&mut self`
(or `&self`) carries the provenance of that reference, which covers the table's bytes only;
offsetting it to a field beside the table and reading through it is undefined behaviour under the
Rust memory model (Stacked Borrows and Tree Borrows both restrict a reference-derived pointer to the
reference's range), whatever the arithmetic. It would also break (b): the row pointer handed to a
call would be derived from the `&mut` of the table.

So the rows are reached from a pointer that has the whole block's provenance: the image block's
base, as the allocator or the arena handed it. One such pointer per table set replaces one pointer
per sequence. The offset of each table's rows from that base is a constant of the types
(`core::mem::offset_of!`), so it is not stored.

## 3. The design

### 3.1 One handle per table set, the policy's `Keys`

`Storage::Keys` is already documented as "a table is lent the owner's handle to where its rows
lie for each operation" for the peer tables (`PeerIds::lend`, `PeerSeq::lend`). D5.2 applies the
same pattern to the session's own tables in the region form:

- `Region::Keys` becomes a handle that holds the image base (`NonNull<u8>`, whole-block
  provenance, taken from the image pointer `image::take_with_arena` returns) and reaches the key
  arena at its constant offset in the block. Today's `LentKeys` holds a `KeySpace` made by
  `KeyArena::space_of` from `NonNull::from(&mut KeyArena)`; that pointer's provenance is the key
  arena field only, so the key space is re-derived from the base instead.
- Zero bytes are still the empty table: a handle of null is "lent nothing", as `LentKeys(None)` is.

### 3.2 A column holds its length only

`Region::Seq<T, N>` and `Region::Rows<T, N>` become a column of one `u32` (the rows that hold a
value). Its room is `N`, the build's bound, which is the room a region places today
(`SeqPlace::room` is `N` for every line a region places). The column holds no pointer, so it is
`ZeroEmpty` with nothing written at the open.

### 3.3 Where a table's rows are: an associated constant

Each table set that the region form lays out has a rows type already (`SessionRows<F, P>`,
`ObserverRegionRows<K, P>`, `DeclObserverRows`, `FaceRowRows`), and its description functions
already compute each table's rows offset with `offset_of!` (`SessionTables::places` at
`session_tables.rs` around `fn places`). D5.2 turns those offsets into associated constants of
the set (for example `SessionTables::<F, Region>::SUBSCRIBER_ROWS_AT`), relative to the set's rows
type, plus one constant for where the set's rows type lies in the image. Generic over `F` is
fine: an associated constant may use `offset_of!` on a generic type and is evaluated per
instantiation, as the description `const fn`s are today. No `generic_const_exprs` is needed,
because the offset is never a const generic argument of a type; it is a value the set computes.

### 3.4 Operations are lent their rows

A table's operations need its rows' address. Two forms were considered:

1. The set lends each table its rows for the call: `self.subscribers.lend(rows).insert(..)`, the
   `PeerIds::lend` pattern. The `SlotMap` and `BoundedVec` bodies that touch rows are already
   erased and out of line (`lent_is_full`, `has_room_erased`, `first_erased` over `LentSeq<u8>`);
   they would take `(rows: NonNull<u8>, len: &mut u32, room: u32)` instead of a `LentSeq` pointer,
   so the lent policy and the region policy share them.
2. A per-policy accessor on `Storage` that maps (column, handle, constant) to the rows pointer,
   called inside the shared bodies.

Form 1 is the one this note proposes: it is the pattern the peer tables use, it keeps the
callers' code one body for every policy (the other policies lend `()` and their column answers
its own rows), and it makes (b) of R visible in the types: the row pointer is computed from the
handle, never from `&mut self`.

### 3.5 What the open does then

`StateRegion::place` writes the handle into each table set (a few pointer writes: the
application's half, the observer's three watcher pairs, the face set) and opens the key arena.
`place_region`, `place_seqs`, `write_seq` and the region's walk of `join_keys` are no longer
called in the region form, and `StateRegion::DESCRIPTION`, `RegistryRegion::places` and
`REGISTRY_REGION_LINES` are deleted. `RegistryRegion::bind` keeps only the limits it writes.

## 4. Types that change

| type or item | today (region form) | after D5.2 |
|---|---|---|
| `Region::Seq<T, N>`, `Region::Rows<T, N>` | `LentSeq<T>`: `Option<NonNull<T>>`, `len: u32`, `room: u32` (16 B on 64-bit) | a column of `len: u32` (4 B), room `N` |
| `Region::Keys` | `LentKeys(Option<KeySpace>)` | a handle of the image base, the key space at a constant offset |
| `SlotMap`, `BoundedVec`, `HeldReplies`, `DeclObserverPair` of `Region` | rows behind each column's pointer | lent their rows by the owning set per call |
| `SessionTables<F, Region>`, `SlotObserverOf<K, Region, M>`, the face set | hold `LentSeq`s | hold one handle each; associated constants for their rows |
| erased row bodies (`lent_is_full`, `has_room_erased`, `first_erased`) | take a `LentSeq<u8>` pointer | take the rows pointer, the length and the room |
| `SeqPlace`, `RegionLines`, `place_seqs`, `place_region` | used by the region and the lent forms | used by the lent form only (`lend_region`, `lend_seqs`, `seq_bytes`) |

The lent policy (`Lent`, the spans form and `runtime-plan`) keeps `LentSeq`: there the rows'
place is chosen at the open, so it is data. Its column could later hold a `u32` offset from the
same handle instead of a pointer, which would make the two forms one column body; that is a
follow-up, not part of D5.2.

## 5. Expected bytes (estimates; the coordinator measures)

- Image RAM, dial-only client in the region form: the application's half holds 17 sequence lines
  (`APP_LINES` = `SLOT_OBSERVER_LINES` 6 + `SESSION_TABLE_LINES` 11) and the one face set 6
  (`FACE_ROW_LINES`). 23 columns go from 16 B to 4 B: about -276 B per session on 64-bit, about
  -184 B on a 32-bit target (12 B to 4 B), plus the key handles that become one per set.
- Read-only data: `StateRegion::DESCRIPTION` is a `RegionLines<17>` (17 `SeqPlace` of 20 B and 17
  key offsets of a word, about 0.5 KB on 64-bit) and the face set's description: about -0.5 to
  -0.7 KB where the region form is the only form in the build.
- Code: the region's walk (`place_region`, `place_seqs`, `write_seq`, `join_keys`'s region use),
  `StateRegion::place`'s walk and `RegistryRegion::bind`'s part, and the null checks of an unlent
  column (`refuse_unlent`) at each region operation: estimated -0.6 to -1.5 KB on the client.
- Risk, stated: in a build that also keeps the lent form (`listen` or `group`, `wz_face_spans`),
  both column kinds are present. If the erased bodies are not shared as 3.4 requires, that build
  grows instead (estimated +0.2 to +0.6 KB). The step is not accepted unless each build of the
  size matrix reads a net decrease.

## 6. Steps, each landable alone

1. D5.2a: the erased row bodies take `(rows, len, room)`; `LentSeq` calls them with its own
   fields. No behaviour change; the shared seam the rest builds on.
2. D5.2b: the region handle (`Region::Keys`), derived from the image base, with the key space at
   its constant offset; `StateRegion::place` writes it. Tables still hold `LentSeq`.
3. D5.2c: `Region`'s column of a length; `SessionTables<F, Region>` lends each table its rows from
   the handle and associated constants; its `places` lines leave the region description.
4. D5.2d: the observer's watcher pairs and `HeldReplies`, the same way.
5. D5.2e: the face set's rows (`FaceRowRows`, `SetSource::build` in the region form).
6. D5.2f: delete `StateRegion::DESCRIPTION`, `RegistryRegion::places`, `REGISTRY_REGION_LINES` and
   the region's call of `place_region`.

Each step's tests: a zeroed region whose set is given the handle holds each table's rows where the
rows type says (the test reads the row's address against `offset_of!`), refuses past `N`, and a
row read in place by a call after the tables are let go is read through the handle-derived
pointer (a test under Miri where the lane runs one).

## 7. What R forbids, so no step does it

- A table finding its rows from its own address (2).
- A `&mut StateRegion`, `&mut RegistryRegion` or any `&mut` of a struct that contains both a
  table set and its rows, at any point after the open.
- A row pointer handed to a call that is derived from the table's `&mut` (the reason form 1
  lends the rows from the handle).
