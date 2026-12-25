# The region form's rows at fixed offsets, reached through one image handle

Status: design, 2026-12-05.

The design of step D5.2 of `docs/design/session-laid-out-by-build.md` (lane PO/D5).
Sections 1 to 7 were its design; section 8 is the design of its follow-up, D5.3. The sizes are
estimates; the lane's measurement decides.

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

Each table set that the region form lays out has a rows type already (`SessionTableRows<F, P>`,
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
follow-up, not part of D5.2 (section 8, D5.3).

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

## 8. D5.3: the lent policy's set columns are the region's

Status: design, not implemented. The follow-up 4 names: a column of the lent policy holds a `u32`
offset from its set's handle instead of a pointer, so the two policies whose sets lend their tables
their rows (`Lent`, `Region`) keep one column body.

### 8.1 What a column is then

A set's column ([`Storage::VecColumn`], [`Storage::SlotColumns`]) is one generic type for both
policies, over where its rows begin, `Storage::ColumnAt`:

- `Region`: no bytes. The rows are the field of the set's rows the set lends (`lend_field`), the
  room the build's `N`. As today.
- `Lent`: `{ at: u32, room: u32 }`, the offset of the rows' span from the set's handle and the
  rows the plan lent, at most `N`. Written once, by the open's walk; never moved.

The list column is `{ at: ColumnAt, len: u32 }` (`RegionVec` today); the slot map's is
`{ meta: ColumnAt, rows: ColumnAt, slots: u32 }` (`RegionSlots` today), its two spans the two lines
a description holds for it now. The body reads a byte place from the handle and adds `at`, then
hands `(first, len, room)` to the bodies every column shares (`take_row_at` and the rest), as the
region's does now.

`Lent::Lend<R>` becomes the handle of the arena the set's rows were lent from: its first byte
(`Arena::base`, whole-arena provenance, as R (b) asks), all zero bytes a set lent nothing.
`lend_field` on the lent policy hands the same handle on: a lent column's offset is its own, not
a field of a rows type. The set holds it where the region's holds `SetRows` (`SessionTables::rows`,
`DeclObserverPair::rows`), and the open's walk writes it: a third kind of line in `RegionLines`, the
offset of a set's handle, beside the key lines (`join_keys`).

A description's lines of set columns become column lines: the same `SeqPlace`, in their own list
of `RegionLines`, whose writer stores `{ at, room }` where today's `write_seq` stores a
`LentSeq`. The arena's bytes count both lists (`seq_bytes` over each). An offset past `u32` is a
refused lend (`LendRefused`), never a truncation.

### 8.2 Acceptance

1. `<Lent as Storage>::VecColumn<T, N>` and `<Region as Storage>::VecColumn<T, N>` are one generic
   type, and the same for `SlotColumns`; a test that names one for the other compiles only so.
2. No set column of the lent policy holds a pointer: a list column is 12 B and a slot map's 20 B on
   every target (today 16 B and 32 B on 64-bit, 12 B and 24 B on 32-bit); the region's stay 4 B.
3. Every lent set behaves as today: each table holds its rows where its line's span lies, refuses a
   value past its room, refuses every value where the set was lent nothing, and its set drops the
   values its rows hold where they lie.
4. The size matrix reads no build's text larger; the RAM change is the coordinator's measure. The
   builds that keep lent sets today instantiate only the lent column; no current build instantiates
   both, so the gain is the RAM of 2, the source deleted in 8.3 and one body for a build that keeps
   both, not a text cut in today's builds.

### 8.3 What is deleted

- `Lent`'s arms `SlotColumns = OwnSlots<T, N, Lent>` and `VecColumn = BoundedVec<T, N, Lent>`,
  and its no-op `lend_field`.
- The lent branch of `OwnSlots::grow` (`lent_rows`, `as_lent`, `grow_lent_slot` there), where no
  other policy reaches it; the slot chains' head keeps `grow_lent_slot` while it is a `LentSeq`.
- `RegionVec`, `RegionSlots` and `RegionLent` as region-only types: they become the one column
  and its lend guard, generic over `ColumnAt`.
- The early return `!P::ROWS_LENT_BY_SET` no longer skips the lent policy in the sets' drops
  (`SessionTables`, `DeclObserverPair`): `ROWS_LENT_BY_SET` is true for `Lent`.
- `write_seq` and `seq_rows` no longer see a set column: they keep the plain sequence lines.

Kept, with the reason: `LentSeq` stays `Lent::Seq`, for the sequences no set lends: those made one
by one (`Arena::lend`, `TableLender::table`), a registry's own table (`ReplyRegistry::pending`,
`FinalHolds::holds`, the liveliness gets' two tables), the runtime's port and group rows and the
slot chains' head. None has an owner that hands it a base for each operation; making each a set's
column is work per owner, not part of D5.3.

### 8.4 Tests that go red if it regresses

- `a_lent_and_a_region_column_are_one_type`: names each policy's column as the one generic type;
  it stops compiling if either policy gets a column of its own again (acceptance 1).
- `a_lent_column_holds_offsets_not_a_pointer`: the sizes of acceptance 2; red if a pointer returns.
- `a_lent_sets_rows_lie_at_its_handle_and_each_columns_offset`: a set lent by its description from
  an arena; each column's first row is the arena's first byte plus its `at`, inside the span its
  line was lent; it takes its room of values and refuses the next.
- `a_lent_set_lent_no_rows_refuses_every_value`: a set of zero bytes holds no handle; every insert
  is refused and no room is reported.
- `a_lent_set_drops_the_values_its_rows_hold`: values that count their drops; red if the set's drop
  skips the lent policy.
- `an_offset_past_32_bits_is_refused`: the offset of a span past `u32::MAX` from the base is a
  refusal, read on addresses alone (no 4 GiB arena).
- Unchanged, and kept green: `a_lent_pair_refuses_an_observer_past_its_rows`,
  `a_description_lent_at_its_bounds_holds_each_tables_rows`,
  `a_plan_lends_each_line_the_rows_its_count_states`,
  `requesters_describe_each_registrys_table_inside_them`,
  `a_set_names_one_key_handle_its_tables_share` and the `LaidOut` doctests (a region still has no
  description).

### 8.5 Steps, each landable alone

1. D5.3a: the region's columns become the generic column over `ColumnAt`, `Region` the only one
   to instantiate it (`Fixed`). No behaviour change.
2. D5.3b: column lines and handle lines in `RegionLines`, their writer and their count of bytes;
   nothing uses them yet but their tests.
3. D5.3c: `Lent`'s list column (`VecColumn`) and handle: `DeclObserverPair` and `HeldReplies`
   of the lent policy, the drops, their descriptions' lines.
4. D5.3d: `Lent`'s slot map columns (`SlotColumns`): `SessionTables<F, Lent>`'s slot maps.
5. D5.3e: delete what 8.3 names, `LaidOut`'s contract restated for the column lines.

### 8.6 Where the application's half's rows lie

The rule: a size the build knows lies in the image's static layout; the arena's plan holds only
what the open's config sizes.

The application's half lays its rows out from its callback set's own description
(`app_row_bytes::<Abi>()`, a constant of the set's types). A field of the region cannot hold them:
an array sized by a generic constant needs `generic_const_exprs`, and the earlier field
(`LaidRows<APP_ROW_BYTES>`) needed one global size and the fixed point of the port's set
(`LaidCallbacks`) to compute it. So the rows lie after the image's head, on a span's alignment,
ahead of the arena (`image::take_with_arena`, which takes their bytes as a constant of its caller).
The block's layout folds to a constant, the rows' address is the block's base and a constant, and
`StateRegion::place` hands them to the half.

They are not a row of the arena's plan. A first form laid them out as one (`ArenaPart::AppRows`)
and lent them through the open's lender. That cost each build's open a lend call and the pointer
held across the rest of the lend, about 50 B of text in `lend_session` against rows at a fixed
place. It also had a plan row whose size no config can change. The image's layout keeps what that
form was for: each set's rows are its own size, as a constant, with no fixed point.

Costs that remain:

- The block a session asks its memory for still counts the rows: the image's head, then the
  rows, then the arena, each on a span's alignment. The plan's `reserved_bytes` does not.
- Where the memory does not give its blocks zero, the take zeroes the rows with the head. That
  costs time at the open only; a column writes each row before it reads it, so zero is not needed.
