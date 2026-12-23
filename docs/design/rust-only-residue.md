# The Rust-only residue, removed by construction

Status: in progress, 2026-12-10.

Design D8, written 2026-12-02 on `origin/main` `dcb03b87bf`. Nothing here was built by this lane.
Every byte figure is read from the line-annotated disassembly (`objdump -d -l -C`) of the two images
the whole-image breakdown of 2026-12-02 measured (build `int-1202w2`; the breakdown is not
committed): the api twin `pico-api-coop-nostd` and the client `pico-client-coop-nostd`, both under
the old size ruler (function bytes). Section 3 fixes the acceptance before any code, against the
base readings M0 (`origin/main` `0e84586930`, the readings lane D1 took as its M0).

## 1. The problem

### 1.1 What the breakdown counted

The breakdown's section 8.4.2 puts the cost that a C library of the same structure does not have at
about 14 KB in the api twin (2.4% of the image) and 2.5 KB in the client:

| class | api | client |
|---|---:|---:|
| bounds checks: inlined `slice::index` and panic call sites (47 / 7) | at most 5,388 | at most 1,419 |
| panic and formatting machinery | 702 | 81 |
| the allocator shim (`__rust_alloc` to `CHeap`) | 2,378 | 534 |
| `Cell` and `RefCell` borrow flags | 1,810 | 487 |
| drop, net of zenoh-pico's `_clear`/`_free` functions | about 3,700 | 0 or less |

The allocator shim is lane D5's (`session-laid-out-by-build.md`) and is not this lane's.

### 1.2 What the same images show, read per instruction

This lane read the same two disassemblies again. Each instruction is assigned to the innermost
source line its line table names. An instruction inlined from the standard library (`/rustc/...`)
is also assigned to the nearest wz line before it in the same body, which is its *owner*. A class
is a property of the innermost line or of the inlined function's name:

| class | rule | api | client |
|---|---|---:|---:|
| bounds | innermost line in `core/src/slice/index.rs` (or an `index` of `core/src/array`) | 5,114 | 1,385 |
| bounds, panic sites | a `call` or `jmp` to `panic_bounds_check`, `slice_index_fail`, `slice_*_index_len_fail`, `len_mismatch_fail`, `str::slice_error_fail` | 18 sites, 80 | 4 sites |
| cells | innermost line in `core/src/cell.rs` | 1,746 | 475 |
| of which a borrow flag | an inlined `borrow`, `borrow_mut` or `Borrow*` of `core/src/cell.rs` | 0 | 0 (one `RefCell`, below) |
| drop, bodies | out-of-line `drop_in_place`, `drop_glue`, `Drop::drop`, `bounded::drop_row` | 11,859 | 3,005 |
| drop, inlined | an instruction whose inlined function is one of those | 18,779 | 3,123 |
| panic and fmt, bodies | `core::fmt`, `core::panicking`, the `*_fail` bodies, wz's `fmt::Write` impls | 624 | 38 |
| panic and fmt, inlined | innermost line in `core/src/fmt` or `core/src/panic*` | 303 | 0 |

The breakdown's "drop" figure was a net against zenoh-pico; the drop rows here are gross, because
the structure below removes bytes, not a difference.

The rules of this table are one committed tool, `scripts/lib/rust_residue_census.py`, so M0 and
every step are read the same way. `--image` reads an unstripped library (its line tables kept, as
`debug = "line-tables-only"` keeps them; a stripped library has none, and the tool
refuses a reading with no standard-library line), `--json` keeps the reading, `--compare M0 NOW
--case api|client` judges a step and `--final` adds the floors of A2. Its selftest holds each
class and both verdicts on an inline disassembly (Layer C0). The figures above were read by hand
before the tool existed. D8.0 reads M0 again with it, and from then on its figures are the ones
compared.

Three readings change what this lane should do:

1. **The bounds class is lookups, not panics.** Of the api's 5,114 bytes, 3,076 are inlined
   `get` and `get_mut`: a test of an index against a length, which returns `None`, and the
   caller's arm for that `None`. Only 18 instructions reach a panic. The indices are minted by the
   code itself: a slot a table handed out, a link of a chain, a position a scan just found. The
   lookup tests again what the code already knows. That is what C does not pay.
2. **There is no borrow flag to remove.** The api twin holds no `RefCell`. Its 1,746 bytes of
   `cell.rs` are `Cell::get` (399), `Cell::new` (223) and `UnsafeCell` accessors: the loads and
   stores of the values, which C makes too. The client holds one `RefCell`:
   `RefCell<wz_runtime_posix::PosixEntropy>` (`DrawsEntropy::try_draw`).
3. **Most drop bytes are the session's ownership structure, which lanes D5 and D2 replace.** The
   rows and door objects that are left are this lane's (2.3).

## 2. Where the bytes sit, and the structure that removes them

### 2.1 Bounds: a row number tested once per operation

Where the api's 5,114 bytes sit, by owner (250 owner lines in all, 20 bytes each on average):

| owner | bytes | what is looked up |
|---|---:|---|
| `wz-session-core/src/bounded.rs` | 421 | a bounded table's row by slot, inlined into every table's caller (`admit_to`, `FacesMark`, `Onward`) |
| `wz-session-core/src/get_legs.rs` | 409 | a get's leg chain walked by `self.legs.get(at as usize)` per hop |
| `wz-session-core/src/reassembly_dispatch.rs` | 365 | the reassembly slots by index |
| `wz-session-core/src/ext_listeners.rs` | 274 | `row_at`: a row in the inline part or in a block, by index |
| `wz-session-core/src/reply_stage.rs` | 224 | the staged replies by row |
| `wz-session-core/src/face_table.rs`, `face.rs` | 388 | a face by its id, the link texts |
| `wz-ext-pubsub/src/advanced_subscriber/state/sources.rs` | 189 | `slot_of` finds a slot, then `rows.get_mut(slot)` looks it up again |
| `heapless` `Vec` | 168 | `Vec::get` in `admit_to` and `SlotObserverOf` |
| `wz-capi-coop/src/engine/registry.rs` | 162 | the registry's faces |
| `out/wz-session-core/keyexpr_*.rs` (generated) | 538 | `proven::at(k, i)` in the generated key walks |

In the client, the generated key walks are 538 of the 1,385 bytes.

The 421 bytes charged to `bounded.rs` are not its own lookups. The owner rule of 1.2 stops at the
last wz line, which is `BoundedVec`'s slice (its `Deref`); the inline chain of the line tables
names the callers: `FacesMark::group_of` 76, the engine 49 and 11, the group 27, `face_table` 23
and 23, `session_tables` 21, the ticker 20 and 14, `slot_map` 18, 11 and 6, `get_legs` 16,
`link_life` 16, and about twenty more of a few bytes each (an image of 2026-12-02 read for D8.1).

Three facts of those tables decide the structure:

1. Their length is a run-time value. The C library's tables are lent at the open, and their type
   bound bounds nothing: the direct faces' rows are `BoundedVec<DirectFace, { usize::MAX }, Lent>`.
   A type `Slot<N>` below `N` does not prove a read of them in bounds.
2. Many are filled up to a length that moves (the rows past it hold no value), or made on use
   (`OnceRows`, `wz_on_use`).
3. One row number reads several tables: a face's place reads the face table, the pump's rows and
   the room places, each lent with the session's one count of places.

The structure is a branded index, the textbook form of "one table of run-time length, its row
numbers proven in bounds with no test per read" (Beingessner, "You can't spell trust without
Rust", 6.3; the `indexing` crate; GhostCell, Yanovski et al., ICFP 2021). None of it puts a
`get_unchecked` at a call site.

1. **A scope per operation** (`wz_session_core::bounded::slot`). `places(len, ..)`, `over(rows,
   ..)` and `over_mut(rows, ..)` run a closure over a `Places<'id>` whose lifetime `'id` is
   generative and invariant, so no other scope's places type-check in it. `admit(Place)` tests a
   row number against the scope's length once and hands back a `Branded<'id>`; `column(slice)`
   tests once that a slice is at least that long. A read of a column by a branded place makes no
   test: it is the one `unsafe` read of the module, under
   `#![deny(clippy::undocumented_unsafe_blocks)]`, whose `SAFETY:` comment cites the brand's
   invariant (the place is below the scope's length, the column at least that long, both of the
   one scope). A `compile_fail` doc test holds that a place of one scope reads no column of
   another and does not outlive its scope.
2. **A row number kept across calls is a `Place`**, which proves nothing. The next operation
   admits it once, so a stale or foreign place is refused there as `get` refuses it today; the
   test moves from every read to one per operation, and nothing that is detected now becomes a
   silent read of another row. A chain's link is a `Place` too: a walk admits each hop, which is
   also the chain's end test (`NO_ROW` is past every row), and every other read of the hop's row
   (the find, the unlink, the release) is made with no test.
3. **Columns one place reads are columns of one table, of one length.** The face table, the
   pump's rows and the room places become columns of one table, so an operation admits a face's
   place once for all of them.
4. **A scan hands back its row**, not a position to look up again (`Sources::slot_of` then
   `get_mut(slot)`, `ExtListenerRows::retract`): where the position is needed as well, the scan
   yields both from one `iter_mut().enumerate()`, or yields branded places.
5. **A fixed table of a constant `N`** keeps `Slot<N>`: a row number whose constructors test the
   bound once, read from a `[_; N]` with no test. None of the C library's hot tables is such a
   table today, so `Slot<N>` comes with its first one.

A vacant row stays its row's own state (an `Option`). The tables made on use (`OnceRows`,
`wz_on_use`) are lane D5's and are not moved here. An operation that reads a row once keeps its
one test, so the bytes this removes are the reads after the first; a class that cannot reach its
floor of A2 under this structure is reported with its numbers, not met by a weaker semantics.

The generated walks are SCE's. `proven::at` tests the index again (`xs.get(i)`) because the
generator bounds the loop by `k.len() as u32`: the compiler does not see that the narrowed bound
holds the index within the slice, so the interval proof does not reach the code. The fix is
the generator's: bound by the slice's own length (`usize`), or walk by iterator. It is named in
section 5 and is not edited from wz.

### 2.2 Cells: no flag, and one `RefCell` to remove

The `cell.rs` bytes are, by owner: `wz-runtime-coop/src/link_storage.rs` 295,
`wz-capi-coop/src/engine/group.rs` 236, `engine/direct.rs` 116, `engine.rs` 110, the group
stage 93, the links (`ip_link`, `udp_link`, `stream_link`) 191. They read and write values held
in `Cell` and `UnsafeCell`, which C reads and writes as plain fields, at the same cost. There is no
residue here to remove. The class stays as a guard: no borrow flag enters either image.

The client's `RefCell<PosixEntropy>` is drawn under the session's lock, which already proves the
borrow exclusive. The structure is a one-owner cell: the entropy is a field the lock's guard lends
(`&mut` through the guard, as the session's other fields are), with no flag and no
`panic_already_borrowed` path.

### 2.3 Drop: Copy rows, and a release made once

The api's out-of-line drop bodies by the type they drop, and who owns each:

| type | bytes | owner of the structure that removes it |
|---|---:|---|
| `CoopEngine` | 1,711 | D5 (the session image is freed once) |
| `group::GroupSlot` (`drop_row`) | 1,561 | D2 (one multicast transport) |
| `advanced_subscriber::host::Rows` | 1,038 | D8 |
| `session_tables::SubscriberRow` (`drop_row`) | 591 | D8 |
| `engine::LatchedRow` (its kinds) | 517 | D8 |
| `query::QueryMarshal` | 472 | D8 |
| `engine::LentHold` | 398 | D5 |
| `session_ext::PicoSessionExt` | 343 | D8 |
| `declare_request::EntityOrder` | 284 | D8 |
| `transport::state::ActionsCell`, `ip_link::IpLink`, `runtime_impl::RuntimeInner` | 680 | D5 |
| `scout::KeptHello` | 217 | D8 |
| `row_callback::Listener`, `session_tables::TakenRow`, `PendingGetRow` | 567 | D8 |
| `keyexpr::KeyText` | 94 | D8 |

D8's list sums to 4,123 bytes in the api and 172 in the client. The inlined drop under the doors'
and the declarations' owners (`wz-capi-pico`, `wz-capi-port`, `wz-ext-pubsub`, `session_tables`,
`row_callback`, `row_link`) is 7,260 bytes in the api and 1,233 in the client.

Why these rows have drop glue: a row of the session's tables holds its entity's callback
(`SubscriberSink`, `LivelinessSink`, `QueryableSink`, `ReplyCallback`). In the C library the
callback is already plain data (`SubscriberSink::Plain(PlainCallback)`: a marshal, a function, a
context, the program's `CDrop` and a `LetGo`), but `PlainCallback` has a `Drop` that calls them. Each layer that
holds it (`LatchedRow`, `Listener`, `SubscriberRow`, `TakenRow`, `Option<_>`, `EntityOrder`)
gets its own glue, which matches the kind again and calls down.

The structure:

1. **The callback is a Copy record, and its release is a step of the retraction.** The
   same fields as one `Copy` record with no `Drop`, and the program's `drop(context)` and the
   `LetGo` called by one function, `release(callback)`, at the place the row's life already ends: the
   last call's end after the undeclare (P11's latch), or the refusal that hands the callback back
   (K3). Every row that holds a callback is then `Copy`. Its glue disappears, and the program's
   drop runs from one call site.
2. **The proof is a compile-time assertion.** Each row type carries
   `const _: () = assert!(!core::mem::needs_drop::<Row>());`, so a field that brings drop glue
   back fails the build where it is added, not in a size reading.
3. **The Rust program's shared form stays where it is.** `SubscriberSink::Shared(Arc<..>)` exists
   only under `shared-sinks`, which no C library build turns on. That build keeps an owned
   callback, as upstream zenoh's `Arc<dyn Fn>` is. The `Copy` rows are the C library's form,
   chosen by the same feature.
4. **Door objects hold what they borrow as borrowed.** `QueryMarshal` lives for one callback, and
   `EntityOrder` lives from the door to the row it becomes. Each owned field is moved to the record
   that owns it (the query's own record, the row), so the transient object is plain data.
   `KeptHello`, `PicoSessionExt` and `KeyText` keep one explicit release at their door's drop.
   Which fields of `QueryMarshal` own memory (`encoding: Option<EncodingState>`) is read in step
   D8.5 before it is changed. Anything owned that cannot move goes into that step's own figure.

The session structure's drop (`CoopEngine`, `LentHold`, the links, `RuntimeInner`) is removed by
D5's image, which is one value whose zero is the empty session and which is freed once. The group
slot's drop is removed by D2. This lane does not change them, and their bytes are not counted
against its acceptance.

### 2.4 Panics and formatting: small, and mostly another lane's

| body or site | api bytes | owner |
|---|---:|---|
| `core::str::slice_error_fail_rt` (a `str` sliced off a char boundary) | 283 | D8 |
| `FixedText<N>`, `SliceText` `fmt::Write::write_str` and the inlined `core::fmt` of `text_out.rs` | 580 | D7 (`text_out`) |
| 32 calls of `panic_nounwind_fmt`, inlined from `alloc/src/alloc.rs:573` (the allocation layout's precondition) | in the sites | D5 (the allocator path) |

`core::fmt::write` is not in either image. The structure for D8's part is a text type that is
ASCII by construction (validated once where the text enters: a key, an endpoint, a config value).
It is sliced as bytes, so no slice of it can fall off a char boundary and the `str` slicing panic
leaves the image.

## 3. Acceptance, fixed before code

Read on M0 by step D8.0 and again after each step. A step that moves any row the wrong way does not
land. No criterion changes after D8.0's commit.

**Cells.** `pico-api-coop-nostd` and `pico-client-coop-nostd` (at-open); and the on-use twins once
D5.0 adds them.

**A1 Areas.** Per cell, every area of the size ledger's explain at or under M0. M0 (the readings of
`0e84586930`, the old ruler):

| area | api | client |
|---|---:|---:|
| sessions | 244,783 | 60,258 |
| doors | 122,676 | 32,535 |
| transport | 39,307 | 20,572 |
| driver | 73,316 | 20,312 |
| keyexpr | 11,334 | 9,609 |
| codec | 63,826 | 31,926 |
| language | 33,887 | 8,900 |
| heap | 5,705 | 3,022 |
| total | 594,868 | 187,134 |

When the 12-02 ruler (loaded bytes) is read on M0, A1 is held on it as well.

**A2 The classes.** Read by `scripts/lib/rust_residue_census.py` (the rules of 1.2) on the case's
unstripped image. Each step: `--compare` of M0's reading and the step's, every row at or under M0.
The last step adds `--final`, which holds the amounts below. The amounts are from M0's reading, and
the figures of 1.2 (`int-1202w2`) are expected within a few percent of it:

| row | api | client |
|---|---|---|
| bounds bytes (owners outside `out/`) | down by at least 2,400 | down by at least 450 |
| bounds panic sites owned by a wz line (`crates/`, `vendor/sce`) | 0 | 0 |
| borrow-flag bytes, and `RefCell` symbols | 0, 0 | 0, 0 |
| `cell.rs` bytes | at or under M0 | at or under M0 |
| D8's drop list (2.3) bodies | at most 1,000 | at most 100 |
| inlined drop under the doors' and declarations' owners (2.3) | down by at least 2,000 | down by at least 300 |
| `core::str::slice_error_fail_rt` | absent | absent |
| D8's classes together | down by at least 7,500 | down by at least 800 |

The generated walks' 538 bytes are SCE's row: at most 100 per cell once SCE's generator lands the
change of 2.1, and not counted in this lane's floor.

**A3 Instructions.** The same workloads as M0's readings, through `scripts/pico-compare.sh`
(callgrind, toggle-collect): `subprofile 8` over TCP and multicast (receive Ir per message),
`subprofile 4000` (fragment rejoin), `opprofile open`, and the query reading. Each step: every
count at or under M0. A total accessor and a scan that hands back its row take instructions off
the receive and declare paths, so a rise is a finding and stops the step. M0's counts are read
again before D8.1: the first reading lost three of its jobs to host faults.

**A4 Unsafe.**
- No `unsafe` is added outside `wz_session_core::bounded::slot`. That module denies
  `clippy::undocumented_unsafe_blocks`, and each block in it has a `SAFETY:` comment naming the
  invariant its type carries.
- `get_unchecked` call sites in `crates/` outside that module: at or under M0's count (21 lines at
  `dcb03b87bf`, none of them D8's).
- Clippy with `-D warnings` on every crate a step touches, in every feature set its legs build.

**A5 Construction.**
- Every row type of 2.3 carries the `needs_drop` assertion.
- `bounded::slot` has `compile_fail` doc tests: a place of one scope reads no column of another,
  and does not outlive its scope.
- Each step's tests (section 4) include the refused cases: a place at or past the length, a column
  shorter than the scope, a full table, and a retracted row's place.

**A6 The rest.** The MCU footprint (`deploy/session_slot_bytes.json`, the no-allocator images) and
the stack gates (`stack_frame_gate.py`'s worst chain, `stack_bound_gate.py`) at or under M0 at
every step.

## 4. Steps

Each step lands alone, keeps every row of section 3 at or under M0, and names its own figure.

| step | change | removes | tests | expected (api / client) |
|---|---|---|---|---|
| D8.0 | the class census of 1.2 as `scripts/lib/rust_residue_census.py`, and M0 read by it on `0e84586930`, both cells, recorded in this note | nothing | the tool's selftest (Layer C0) | the baseline |
| D8.1 | `bounded::slot` (2.1, 1 and 2); `get_legs` takes it: a walk admits each hop, the find hands back branded places, and the unlink, link and release read by them | the reads after the first in `end_leg`, `get_of`, `forget`, `forget_on`, `end_every_leg_of`, `let_go_of` | the module's tests and `compile_fail` doc tests; the legs' suite unchanged | read by the census |
| D8.2 | scans hand back their row (2.1, 4): `Sources`, `ExtListenerRows` (`retract`, `retract_owner`, `row_at`), `reply_stage` | the second lookup after a find | the tables' existing suites; `a_retracted_row_is_not_found` per table | bounds -800 / -150 |
| D8.3 | the face columns as one table (2.1, 3): the face table, the pump's rows, the room places; then the reassembly slots and the registry's faces | a face's place tested once per operation for every column | the face table's and the engine's suites; `a_stale_place_is_refused_once` | bounds -1,000 / -180 |
| D8.4 | the callback a Copy record, released once at retraction or refusal; the `needs_drop` assertions | the glue of `LatchedRow`, `Listener`, `SubscriberRow`, `TakenRow`, `PendingGetRow` | `a_callback_is_released_once_after_its_last_call`, `a_refused_declaration_hands_its_callback_back_unreleased` (K3), both for C and for the shared form | drop -1,500 and inlined -1,200 / -100 and -200 |
| D8.5 | door objects as plain data: `EntityOrder`, `QueryMarshal`, `KeptHello`, `PicoSessionExt`, `KeyText`, the advanced subscriber's `Rows` | their glue | each door's suite; `a_query_marshal_owns_nothing` (the `needs_drop` assertion) | drop -1,600 and inlined -800 / -50 |
| D8.6 | the client's entropy as a field the session's lock lends | `RefCell<PosixEntropy>` | `entropy_is_drawn_under_the_session_lock` | a few dozen bytes; the guard row of A2 |
| D8.7 | ASCII text sliced as bytes where a `str` is sliced today | `slice_error_fail_rt` | `a_text_is_ascii_or_refused_where_it_enters` | -283 / 0 |

The estimates sum above A2's floors: each floor is about two thirds of its estimate.

D8.1's module was removed in lane D9 (2026-12-03): main moved a get's legs into a column of the
get's row (`get_legs.rs`), so the legs' table D8.1 walked is gone and nothing read the module. The
scope of 2.1 comes back with the first step that has a table for it (D8.2's scans, D8.3's face
columns), with its tests and `compile_fail` doc tests (A5).

## 5. Overlaps

D8 changes a file another lane owns only after telling that lane's owner, and in the order that
owner sets. Where a lane removes a type outright, D8's step for that type is dropped and the bytes
are counted to that lane.

| lane | where D8 meets it | what is agreed before code |
|---|---|---|
| D1 (one reader) | `reply_stage`, `reassembly_dispatch` (D8.2, D8.3); `face_table` and `face`, whose places become columns of the one face table (D8.3) | D1 restructures the receive path. D8.2 and D8.3 on these files wait for D1's step that replaces them, or are taken into it; the one face table is agreed with D1's owner before code |
| D2 (one multicast transport) | the group slot's drop, the group engine's cells | D2's. D8 counts neither |
| D3 (one call path) | `ext_listeners`, `EntityOrder`, `QueryMarshal`, the doors' drop (D8.2, D8.5) | D3 collapses the facade. A door object it removes needs no D8.5 |
| D4 (declarations) | `session_tables` rows, the registry (D8.3, D8.4) | the row layout D8.4 makes `Copy` is the one D4's rows keep |
| D5 (the open, the image) | the session structure's drop, the allocator path's panic sites, the tables made on use (`OnceRows`, `wz_on_use`) | D5's. D8 reads its tables through branded places where they are filled; a table D5's image gives a constant `N` takes `Slot<N>` |
| D7 (language support) | `text_out`'s `fmt::Write` bodies, `heapless::Vec::get` | D7's. D8.7 touches only the slicing of texts |
| SCE | the generated key walks' `proven::at` (2.1) | a change of SCE's generator, reviewed by an SCE session, then a pin move (5.1) |

### 5.1 The request to SCE

The change is SCE's generator's, made and reviewed in an SCE session; wz takes it by a pin move
and regenerates `out/`. Nothing under `out/` is edited by hand.

**What the generated code does.** The algorithm units of the key walks
(`sources/algorithms/keyexpr_*.scxml`) take their bytes as `&[u8]` and their positions as `u32`.
The generator narrows the slice's length to the positions' type and compares there: either
`let n: u32 = k.len() as u32;` and `while i < n && ...` (`keyexpr_chunk_end`, `keyexpr_shape`,
`keyexpr_walk`, `keyexpr_relation_dp`), or a guard `if e > k.len() as u32 { return ...; }`
before a loop to `e` (`keyexpr_chunk_kind`, `keyexpr_range_equal`, `keyexpr_chunk_intersects`,
`keyexpr_chunk_includes`, `keyexpr_chunk_matches`, `keyexpr_dsl_matches`, `keyexpr_has_dsl`). Each
read is `proven::at(&k, i)`, which converts the index and calls `get`
(`forge-runtime/src/algorithm.rs`, `at_ref`). The optimizer does not carry `i < k.len() as u32`
back to `(i as usize) < k.len()`, so every read tests the bound again and keeps its `None` arm.

**What it costs.** 538 bytes of the api image and 538 of the client's (the reading of 1.2):
`keyexpr_chunk_kind` 152, `keyexpr_chunk_end` 121, `keyexpr_chunk_intersects` 96,
`keyexpr_range_equal` 91, `keyexpr_dsl_matches` 78.

**What is asked.** The generator emits the bound in the slice's own width: the length guard and
the loop bound compare `usize` (`(e as usize) > k.len()`, `(i as usize) < k.len()`), or the walk
iterates the slice (`k[i as usize..e as usize].iter()`) where the body reads positions in order.
Either way the read after it is one the optimizer can prove in range. The positions' type in the
document stays `u32`. No `get_unchecked` in the generated code.

**How it is accepted.** In wz, after the pin move, on both cells:
- the census's `bounds_generated_bytes` at most 100;
- the keyexpr area of A1 and every Ir count of A3 at or under M0;
- the key-expression suites of `wz-session-core` and the generated units' own tests unchanged and
  passing.

## 6. References

- The whole-image breakdown of 2026-12-02 (not committed), sections 1, 5 and 8.4.
- `docs/design/session-laid-out-by-build.md` (lane D5), sections 2.2 and 6.
- Lane D1's receive design (`receive-one-reader.md`), section 7, for the M0 readings and their
  commands.
- A lock's guard lending `&mut` with no flag: *The Rustonomicon*, "Aliasing".
- A permission made once and carried by a type: "GhostCell: Separating Permissions from Data in
  Rust" (Yanovski, Dang, Jung, Dreyer, ICFP 2021), whose tokens carry a generative brand.
- The branded index: A. Beingessner, "You can't spell trust without Rust" (2015), section 6.3,
  and the `indexing` crate (bluss), which `bounded::slot` follows.

## 7. What is left, read on main `66025eb6bf` (lane sz-dleft-1210, 2026-12-10)

Read by the source at that commit, not by a build.

| step | on main | evidence |
|---|---|---|
| D8.0 | in | `443772d4e4` |
| D8.1 | removed with lane D9 (section 4) | section 4 |
| D8.6 | in: the entropy holds its own lock where reads lead, no `RefCell<PosixEntropy>` is left | `832dc66aba` |
| D8.5, `KeptHello` | in: plain data, held by a `needs_drop` assertion | `crates/wz-capi-pico/src/scout.rs` |
| D8.2 | not in: `ExtListenerRows::retract`, `retract_owner` and `row_at` still find then look up | `crates/wz-session-core/src/ext_listeners.rs` |
| D8.3 | not in | section 2.1, 3 |
| D8.4 | not in: `PlainCallback` lets itself go in a `Drop`, so every row that holds it carries glue | `crates/wz-capi-port/src/lib.rs` @ `impl<M> Drop for PlainCallback<M>` |
| D8.5, the rest | not in: `PicoSessionExt` keeps its `Drop`; `QueryMarshal`, `KeyText`, `EntityOrder` to read | `crates/wz-capi-pico/src/session_ext.rs` |
| D8.7 | not in: the `str` slicing sites stand | `crates/wz-session-core/src/keyexpr_canon.rs`, `transport_refusal.rs` |

**Why the cells stand.** The residue cells (sessions 1,807 B, driver 1,396 B, against zenoh-pico's 0)
are drop glue (`drop_in_place`, `::drop`) and iterator adapters inlined under wz's owners, and
the rest cells (sessions 3,612 against 1,080; transport 755 against 400) what no family names.
Since D3-3 the pico library holds its callbacks in its own set (`PicoCallbacks`, `CClosure`), so
which of 2.3's types are still in the pico images is read on the lane's explain reports before each
step: a type the image no longer holds is not a step of this row.

| step | change | test, red when | estimate (api / client) |
|---|---|---|---|
| D8-L1 | D8.7: a text that enters as ASCII is sliced as bytes | `a_text_is_ascii_or_refused_where_it_enters` (red when a non-ASCII text is let in and sliced off a boundary) | 0 to 283 / 0 |
| D8-L2 | D8.4 for the types the images still hold: the callback a `Copy` record released once at retraction or refusal, each row with the `needs_drop` assertion | 4's two tests (red when a callback is released twice or not at all; red at build when a row regains glue) | 0 to 2,700 / 0 to 300 |
| D8-L3 | D8.5's rest: `PicoSessionExt` and what else the images hold as plain data with one release at its door | each door's suite; the `needs_drop` assertions | 0 to 1,600 / 0 to 50 |
| D8-L4 | D8.2: a scan hands back its row | `a_retracted_row_is_not_found` per table | 0 to 800 / 0 to 150 |

Order: D8-L1, then D8-L2 to D8-L4 as the explain reports name their types; D8.3 (the face
columns as one table) waits on the face row the sessions lane's steps rewrite (rem-P8, cfg-L1).

### 7.1 The residue the images hold, read on the explain reports (lane sized-1210, 2026-12-10)

Read on the explain reports of the register's reading (`f4a5cf0e13`, both cells), by the bodies the
register's family `residue` takes, not by the source alone. Section 7's table named types by the
source; these are what the images carry.

| body (api) | sessions | driver | client | the step that takes it |
|---|---:|---:|---:|---|
| `core::str::slice_error_fail_rt` | 0 | 0 | 0 | none: D8-L1 closes with no code. The `str` sites of section 7 slice by `get` and fall back, so no panic body is linked; A2's row "absent" holds |
| `ext_listeners::Block` and its boxes' drop glue (`Block`, `Box<Block>`, `Option<Box<Block>>`) | 331 | 140 | 0 | D8-L4a below |
| the session's own drop glue (`Session`, `DirectFace`, `OpenHold`, `Seated`, `RowSession`, `Arrival`) | 1,293 | 524 | 422 + 80 | D8-L2, read again on the close rem-P5 leaves |
| `PicoSessionExt`, `AbiValue` `Drop` bodies, inlined at more than one owner | 112 | 82 | 40 + 26 | D8-L3 |
| the scout's address walk (`Filter<FilterMap<Map<BytePieces, ..>>>::next`, `Inspect::next`) | 139 | 180 | 0 | none of D8's: the scouting work's own walk of its interface names, named `residue` by its adapter type; the scouting family's steps read it |

No type of 2.3's list (`LatchedRow`, `Listener`, `SubscriberRow`, `TakenRow`, `PendingGetRow`,
`PlainCallback`) is in either image: since D3-3 the pico library's callbacks are its own set. D8.4
is reached in these images only by the rows that still hold a callback with a drop of its own, the
extension listener rows, which D8-L4a makes plain data.

D8.2 for the extension listener rows is in: `retract` finds a row by its name's index and its
`taken` count, with no scan, and `retract_owner`'s scan hands back the row it stops at; the test
`a_retracted_row_is_not_found` holds it. What the images still carry of that table is its chain of
blocks' drop glue, inlined into each owner whose end drops the table.

| step | change | deletes | test, red when | estimate (api / client) |
|---|---|---|---|---|
| D8-L4a | a listener row keeps its callback as plain parts (`HeldListener`, `Copy`), released once at its retraction or, still held, by the table's end in one out-of-line body (`Drop for ExtListenerRows`, `Drop for Blocks`); `Row` holds no drop (`needs_drop` assertion) | the drop glue of `Block`, `Box<Block>`, `Option<Box<Block>>` and `ExtListener` under each owner | `a_retracted_rows_callback_is_let_go_of_once_and_not_again_at_the_tables_end` (red when a retraction leaves the callback in its row: a second drop at the table's end); the module's suite in both forms; the build when a row regains glue | 200 to 470 / 0 |
| D8-L3 | the session's handle is let go of where its place keeps it (`HeldPlace::let_go`), so the close's door moves no handle out and `PicoSessionExt`'s glue is the one body | the move of the handle to the closing call's frame, and the glue's copy there (`AbiValue` is gone, and `PicoSessionExt::drop` is already one body, as read on the images) | `a_place_is_vacant_to_what_its_values_drop_runs` (red when the place still holds the value its drop runs in); each door's suite unchanged | 50 to 120 / 0 to 40 |
| D8-L2 | the session's fields that need a drop, read by field on the report, each made plain data the region's release lets go of or released by the close that holds it | the session's drop glue | the close's suites; a `needs_drop` assertion per field made plain | 300 to 1,500 / 100 to 400, read again on rem-P5's tree |

Order: D8-L4a, D8-L3, then D8-L2 on the close rem-P5 leaves (`docs/design/sessions-remainder.md`
4e), which writes the session's end this step reads.
