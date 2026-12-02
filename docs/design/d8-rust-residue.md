# D8: the Rust-only residue, removed by construction

Status: design, 2026-12-02, base `origin/main` `dcb03b87bf`. Nothing here was built by this lane.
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

The allocator shim is lane D5's (`d5-build-time-open.md`) and is not this lane's.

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
`debug = "line-tables-only"` keeps them; a shipped, stripped library has none, and the tool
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

### 2.1 Bounds: indices that cannot exceed their table

Where the api's 5,114 bytes sit, by owner (250 owner lines in all, 20 bytes each on average):

| owner | bytes | what is looked up |
|---|---:|---|
| `wz-session-core/src/bounded.rs` | 421 | a bounded table's row by slot, inlined into every table's caller (`admit_to`, `FacesMark`, `Onward`) |
| `wz-session-core/src/get_legs.rs` | 409 | a get's leg chain walked by `self.legs.get(at as usize)` per hop |
| `wz-session-core/src/reassembly_dispatch.rs` | 365 | the reassembly slots by index |
| `wz-capi-port/src/ext_listeners.rs` | 274 | `row_at`: a row in the inline part or in a block, by index |
| `wz-session-core/src/reply_stage.rs` | 224 | the staged replies by row |
| `wz-session-core/src/face_table.rs`, `face.rs` | 388 | a face by its id, the link texts |
| `wz-ext-pubsub/src/advanced_subscriber/state/sources.rs` | 189 | `slot_of` finds a slot, then `rows.get_mut(slot)` looks it up again |
| `heapless` `Vec` | 168 | `Vec::get` in `admit_to` and `SlotObserverOf` |
| `wz-capi-coop/src/engine/registry.rs` | 162 | the registry's faces |
| `out/wz-session-core/keyexpr_*.rs` (generated) | 538 | `proven::at(k, i)` in the generated key walks |

In the client, the generated key walks are 538 of the 1,385 bytes.

The structure has four parts. None of them puts a `get_unchecked` at a call site.

1. **An index typed by its bound.** A table of fixed capacity `N` (a `caps` constant) hands out
   a `Slot<N>`: a `u16` whose only constructors are the table's admission, which tests the bound
   once, and the table's iteration, which mints each index in range. It has no `From<usize>` and
   no public field. The table's accessor `at(&self, slot: Slot<N>) -> &T` is total: no `Option`,
   and no `None` arm in its callers. For a power-of-two `N` the accessor masks the index, which
   is safe code and a single `and`. Otherwise it is the one `unsafe` read of the table type, in
   one module (`wz_session_core::bounded::slot`), under `#![deny(clippy::undocumented_unsafe_blocks)]`.
   Its `SAFETY:` comment states the invariant the type carries: a `Slot<N>` is below `N`, and the
   table's row array is `[_; N]`. A slot of one table used in another table of the same `N` is
   still in bounds, so the proof needs no brand.
2. **Iteration in place of indexing.** A scan that finds a row hands back the row (`&mut V`),
   not a position to be looked up again: `Sources::slot_of` then `get_mut(slot)`, and
   `ExtListenerRows::retract` and `retract_owner` walking by index. Where the position is needed
   as well, the scan yields both from one `iter_mut().enumerate()`.
3. **Links typed by their pool.** A chain (the get's legs, the reply stage) links its rows by
   `Option<Slot<N>>` minted by the pool that owns them, not by a `u32` with a `NO_ROW`
   sentinel, so each hop is `at(slot)`.
4. **Lent tables.** A table whose room is fixed at the open (`LentSeq`, `placed_rows`; the room
   is an open-time value under `runtime-plan`) cannot type its bound by a constant. Its slot is
   minted against the room the table holds, which never changes after the table is lent. The
   accessor's proof is the same, read from the table's own field. Where lane D5's session image
   makes the room a constant (`[MaybeUninit<Row>; N]`), these tables become part 1.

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
- `Slot<N>` has a `compile_fail` doc test: no slot is made from a `usize`.
- Each step's tests (section 4) include the refused cases: a full table admits no slot, and a
  retracted row's slot reads nothing.

**A6 The rest.** The MCU footprint (`deploy/session_slot_bytes.json`, the no-allocator images) and
the stack gates (`stack_frame_gate.py`'s worst chain, `stack_bound_gate.py`) at or under M0 at
every step.

## 4. Steps

Each step lands alone, keeps every row of section 3 at or under M0, and names its own figure.

| step | change | removes | tests | expected (api / client) |
|---|---|---|---|---|
| D8.0 | the class census of 1.2 as `scripts/lib/rust_residue_census.py`, and M0 read by it on `0e84586930`, both cells, recorded in this note | nothing | the tool's selftest (Layer C0) | the baseline |
| D8.1 | `bounded::slot`: `Slot<N>` and the total accessor; `bounded`'s own tables take it | the `Option` arm of every caller of a bounded row | `a_full_table_admits_no_slot`, `a_slot_reads_the_row_it_was_admitted_to`, the `compile_fail` doc test | bounds -600 / -120 |
| D8.2 | scans hand back their row: `Sources`, `ExtListenerRows` (`retract`, `retract_owner`, `row_at`), `reply_stage`, `face_table` | the second lookup after a find | the tables' existing suites; `a_retracted_row_is_not_found` per table | bounds -800 / -150 |
| D8.3 | chains linked by `Option<Slot<N>>`: `get_legs`, the reassembly slots, the registry's faces | the per-hop `get(at as usize)` and its sentinel | `a_chain_walks_every_leg_once`, the reassembly suites | bounds -1,000 / -180 |
| D8.4 | the callback a Copy record, released once at retraction or refusal; the `needs_drop` assertions | the glue of `LatchedRow`, `Listener`, `SubscriberRow`, `TakenRow`, `PendingGetRow` | `a_callback_is_released_once_after_its_last_call`, `a_refused_declaration_hands_its_callback_back_unreleased` (K3), both for C and for the shared form | drop -1,500 and inlined -1,200 / -100 and -200 |
| D8.5 | door objects as plain data: `EntityOrder`, `QueryMarshal`, `KeptHello`, `PicoSessionExt`, `KeyText`, the advanced subscriber's `Rows` | their glue | each door's suite; `a_query_marshal_owns_nothing` (the `needs_drop` assertion) | drop -1,600 and inlined -800 / -50 |
| D8.6 | the client's entropy as a field the session's lock lends | `RefCell<PosixEntropy>` | `entropy_is_drawn_under_the_session_lock` | a few dozen bytes; the guard row of A2 |
| D8.7 | ASCII text sliced as bytes where a `str` is sliced today | `slice_error_fail_rt` | `a_text_is_ascii_or_refused_where_it_enters` | -283 / 0 |

The estimates sum above A2's floors: each floor is about two thirds of its estimate.

## 5. Overlaps

D8 changes a file another lane owns only after telling that lane's owner, and in the order that
owner sets. Where a lane removes a type outright, D8's step for that type is dropped and the bytes
are counted to that lane.

| lane | where D8 meets it | what is agreed before code |
|---|---|---|
| D1 (one reader) | `reply_stage`, `reassembly_dispatch`, `face_table` and `face` lookups (D8.2, D8.3) | D1 restructures the receive path. D8.2 and D8.3 on these files wait for D1's step that replaces them, or are taken into it |
| D2 (one multicast transport) | the group slot's drop, the group engine's cells | D2's. D8 counts neither |
| D3 (one call path) | `ext_listeners`, `EntityOrder`, `QueryMarshal`, the doors' drop (D8.2, D8.5) | D3 collapses the facade. A door object it removes needs no D8.5 |
| D4 (declarations) | `session_tables` rows, the registry (D8.3, D8.4) | the row layout D8.4 makes `Copy` is the one D4's rows keep |
| D5 (the open, the image) | the session structure's drop, the allocator path's panic sites, the lent tables of 2.1 (4) | D5's image makes the lent tables' room a constant. D8.1 lands first, and D5 moves its tables onto `Slot<N>` |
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
- `docs/design/d5-build-time-open.md` (lane D5), sections 2.2 and 6.
- Lane D1's receive design (`receive-one-reader.md`), section 7, for the M0 readings and their
  commands.
- A lock's guard lending `&mut` with no flag: *The Rustonomicon*, "Aliasing".
- A permission made once and carried by a type: "GhostCell: Separating Permissions from Data in
  Rust" (Yanovski, Dang, Jung, Dreyer, ICFP 2021), whose tokens carry a brand. `Slot<N>` carries
  only the bound, which is all the read needs, so it has no brand.
